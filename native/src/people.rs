//! Photos of directors and actors, whom KinoPub knows by name only (the
//! owner's request, 22 Dec 2026). They come from TMDB, with the app's key,
//! which the build is given (`KPUPPY_TMDB_KEY`), or with one's own in
//! `tmdb.txt` of the data folder: from the people it lists for the title,
//! known by the spelling of their names (`spelling`), else by a search for
//! the name. Without a key, where TMDB does not answer (it is blocked in
//! some countries) and for whom it has no photo, from the Russian Wikipedia
//! by the name, then from Wikidata, which lists the people of a title by its
//! number on IMDb; who took these photos, and under what licence, is told
//! with them. When a card opens, only the title's number goes to TMDB, so
//! that the photos are there by the time their row is seen; names go out when
//! the full information is opened, and never into the journal. Whose photo is
//! where is kept on the TV for three months.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::net::{NetError, Request, Transport};
use crate::spelling;

pub const FILE: &str = "people.json";
pub const KEY_FILE: &str = "tmdb.txt";
const TMDB: &str = "https://api.themoviedb.org/3";
const TMDB_PHOTOS: &str = "https://image.tmdb.org/t/p/w185";
const WIKIPEDIA: &str = "https://ru.wikipedia.org/w/api.php";
const WIKIDATA: &str = "https://query.wikidata.org/sparql";
/// Both services want to know who asks.
pub const USER_AGENT: &str =
    concat!("KPuppyNative/", env!("CARGO_PKG_VERSION"), " (https://github.com/darkpal/KPuppy)");
/// How long an answer may take. Wikidata's comes within a second, now and
/// then not at all: asking again is quicker than waiting on.
pub const PATIENCE: Duration = Duration::from_secs(7);
/// Days before a photo, or that there is none, is asked for again.
const FRESH: (u32, u32) = (90, 14);
/// How people are looked for: by the spelling of their names too. Whoever
/// had no photo when it was done in a lesser way is asked for again.
const WAY: u8 = 2;
/// People remembered; the oldest go first.
const KEPT: usize = 3000;
/// How much nearer than the next one's the spelling of a name must be.
const CLEARLY: u32 = 80;
/// The longest name of an author, in letters: some tell their whole story.
const AUTHOR: usize = 60;
/// Searches for names that go on at the same time.
const SEARCHES: usize = 6;
/// TMDB is left alone so long after it did not answer.
const TMDB_REST: Duration = Duration::from_secs(600);

/// The app's key for TMDB, if the build was given one: a secret of the
/// repository, never in the source (the owner's decision, 22 Dec 2026).
const BUILT_IN: &str = match option_env!("KPUPPY_TMDB_KEY") {
    Some(key) => key,
    None => "",
};
/// It is not in the package as plain text: that hides it from programs that
/// go through packages for keys, not from a person who wants it.
static MASKED: [u8; BUILT_IN.len()] = masked(BUILT_IN);

const fn mask(i: usize) -> u8 {
    (i as u8).wrapping_mul(73) ^ 0xa5
}

const fn masked<const N: usize>(text: &str) -> [u8; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        out[i] = text.as_bytes()[i] ^ mask(i);
        i += 1;
    }
    out
}

fn unmasked(masked: &[u8]) -> String {
    masked.iter().enumerate().map(|(i, b)| (b ^ mask(i)) as char).collect()
}

/// The key to ask TMDB with, and whose it is, for the journal.
fn key_for_tmdb(dir: Option<&Path>) -> (Option<String>, &'static str) {
    let usable = |text: String| Some(text.trim().to_owned()).filter(|k| k.len() >= 20 && k.is_ascii());
    if let Some(key) = dir.and_then(|d| std::fs::read_to_string(d.join(KEY_FILE)).ok()).and_then(usable) {
        return (Some(key), "TMDB, with the key of tmdb.txt");
    }
    match usable(unmasked(std::hint::black_box(&MASKED))) {
        Some(key) => (Some(key), "TMDB, with the app's key"),
        None => (None, "Wikipedia, without a key for TMDB"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum From {
    Tmdb,
    Wikipedia,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Photo<'a> {
    /// Asked for.
    Waiting,
    Nowhere,
    At(&'a str, From),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Known {
    /// Its address, and from whom; none: nobody has one.
    photo: Option<(String, From)>,
    /// The day it was found, since 1970.
    day: u32,
    /// Whether TMDB answered when it was asked; none: there was no key.
    #[serde(default)]
    tmdb: Option<bool>,
    /// Who took a photo of Wikipedia's, and its licence; none: not asked.
    #[serde(default)]
    credit: Option<String>,
    /// `WAY` at that time.
    #[serde(default)]
    way: u8,
}

impl Known {
    /// To be asked for again. With a key, those too whom TMDB was never
    /// asked about, or not today if it did not answer; and a photo whose
    /// author is unknown.
    fn stale(&self, day: u32, key: bool) -> bool {
        let lacking = match &self.photo {
            Some((_, From::Wikipedia)) => self.credit.is_none(),
            Some((_, From::Tmdb)) => false,
            None => self.way < WAY,
        };
        if lacking {
            return true;
        }
        let unasked = match self.tmdb {
            None => true,
            Some(answered) => !answered && self.day != day,
        };
        let fresh = if self.photo.is_some() { FRESH.0 } else { FRESH.1 };
        key && unasked || day.abs_diff(self.day) >= fresh
    }
}

enum Job {
    /// By the title alone: whom TMDB lists for it.
    Expect {
        names: Vec<String>,
        imdb: u32,
    },
    Find {
        names: Vec<String>,
        imdb: u32,
    },
    Save(String),
}

enum Told {
    Person(String, Known),
    /// No network: asked again the next time.
    Unknown(String),
    /// Not found quickly; Wikidata is asked, which may take many seconds.
    Later(String),
    Note(String),
}

pub struct People {
    known: HashMap<String, Known>,
    waiting: HashSet<String>,
    /// Asked for still, while their initials stand there.
    later: HashSet<String>,
    dir: Option<PathBuf>,
    http: Option<Arc<dyn Transport>>,
    jobs: Option<Sender<Job>>,
    told: Option<Receiver<Told>>,
    changed: bool,
    key: Option<String>,
    /// Lines for the journal: how many were found, never who.
    pub log: Vec<String>,
}

fn today() -> u32 {
    (crate::probe::unix_now() / 86_400) as u32
}

impl People {
    /// Without `http` nobody has a photo (tests).
    pub fn new(dir: Option<PathBuf>, http: Option<Arc<dyn Transport>>) -> People {
        let text = dir.as_ref().and_then(|d| std::fs::read_to_string(d.join(FILE)).ok());
        let known = text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let (key, from) = key_for_tmdb(dir.as_deref());
        People {
            known,
            waiting: HashSet::new(),
            later: HashSet::new(),
            dir,
            http,
            jobs: None,
            told: None,
            changed: false,
            key,
            log: vec![format!("photos of people: {from}")],
        }
    }

    /// TMDB is asked: its notice must stand in the settings.
    pub fn tmdb(&self) -> bool {
        self.key.is_some()
    }

    /// Those of the names nothing is known of, or not lately.
    fn unknown(&self, names: &[&str]) -> Vec<String> {
        let (day, key) = (today(), self.key.is_some());
        let names = names.iter().map(|n| n.trim()).filter(|n| !n.is_empty());
        let to_ask = |n: &&str| {
            let asked = self.waiting.contains(*n) || self.later.contains(*n);
            !asked && self.known.get(*n).is_none_or(|k| k.stale(day, key))
        };
        let mut out: Vec<String> = Vec::new();
        for name in names.filter(to_ask) {
            if !out.iter().any(|n| n == name) {
                out.push(name.to_owned());
            }
        }
        out
    }

    /// A title's card is open: its people may be seen soon.
    pub fn expect(&mut self, names: &[&str], imdb: u32) {
        let names = self.unknown(names);
        if self.key.is_some() && imdb > 0 && !names.is_empty() {
            self.send(Job::Expect { names, imdb });
        }
    }

    /// The people of a title are about to be seen. `imdb`: the title's
    /// number there, 0 if unknown.
    pub fn ask(&mut self, names: &[&str], imdb: u32) {
        let names = self.unknown(names);
        if !names.is_empty() && self.http.is_some() {
            self.waiting.extend(names.iter().cloned());
            self.send(Job::Find { names, imdb });
        }
    }

    fn send(&mut self, job: Job) {
        let Some(http) = &self.http else { return };
        if self.jobs.is_none() {
            let (jobs, take) = channel();
            let (tell, told) = channel();
            let (http, dir, key) = (Arc::clone(http), self.dir.clone(), self.key.clone());
            let thread = std::thread::Builder::new().name("people".into());
            if thread.spawn(move || work(&take, &tell, &http, dir, key)).is_ok() {
                (self.jobs, self.told) = (Some(jobs), Some(told));
            }
        }
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }

    /// Takes what was found since the last call.
    pub fn update(&mut self) {
        let Some(told) = &self.told else { return };
        for t in told.try_iter() {
            match t {
                Told::Person(name, known) => {
                    self.waiting.remove(&name);
                    self.later.remove(&name);
                    self.known.insert(name, known);
                    self.changed = true;
                }
                Told::Unknown(name) => {
                    self.waiting.remove(&name);
                    self.later.remove(&name);
                }
                Told::Later(name) => {
                    self.waiting.remove(&name);
                    self.later.insert(name);
                }
                Told::Note(line) => self.log.push(line),
            }
        }
        if self.changed && self.waiting.is_empty() {
            self.changed = false;
            if self.known.len() > KEPT {
                let mut days: Vec<u32> = self.known.values().map(|k| k.day).collect();
                days.sort_unstable();
                let from = days[days.len() - KEPT * 4 / 5];
                self.known.retain(|_, k| k.day >= from);
            }
            if let (Some(jobs), Ok(text)) = (&self.jobs, serde_json::to_string(&self.known)) {
                let _ = jobs.send(Job::Save(text));
            }
        }
    }

    /// «Имя автора, лицензия» of a photo of Wikipedia's, if they are known.
    pub fn credit(&self, name: &str) -> Option<&str> {
        self.known.get(name.trim())?.credit.as_deref().filter(|c| !c.is_empty())
    }

    pub fn photo(&self, name: &str) -> Photo<'_> {
        let name = name.trim();
        match self.known.get(name).map(|k| &k.photo) {
            Some(Some((url, from))) => Photo::At(url, *from),
            _ if self.waiting.contains(name) => Photo::Waiting,
            _ => Photo::Nowhere,
        }
    }
}

// ---------- On the thread that asks ----------

/// People of a title whose photos are looked for; told as they are found.
struct Wanted {
    left: Vec<String>,
    imdb: u32,
    /// Whether TMDB answered; none: there is no key for it.
    tmdb: Option<bool>,
    /// Somebody did not answer: those left may have a photo there.
    unsure: bool,
    tell: Sender<Told>,
}

impl Wanted {
    fn known(&self, photo: Option<(String, From)>) -> Known {
        Known { photo, day: today(), tmdb: self.tmdb, credit: None, way: WAY }
    }

    /// Those just found, each with the photo.
    fn found(&mut self, mut photos: HashMap<String, Found>, from: From) -> Vec<(String, Found)> {
        let mut out = Vec::new();
        self.left.retain(|name| match photos.remove(name) {
            Some(photo) => {
                out.push((name.clone(), photo));
                false
            }
            None => true,
        });
        for (name, photo) in &out {
            let known = self.known(Some((photo.url.clone(), from)));
            let _ = self.tell.send(Told::Person(name.clone(), known));
        }
        out
    }

    /// The authors of photos of Wikipedia's.
    fn sign(&self, http: &dyn Transport, photos: Vec<(String, Found)>) {
        if photos.is_empty() {
            return;
        }
        let files: Vec<&str> = photos.iter().map(|(_, f)| f.file.as_str()).collect();
        match authors(http, &files) {
            Ok(credits) => {
                for ((name, photo), credit) in photos.into_iter().zip(credits) {
                    let known = self.known(Some((photo.url, From::Wikipedia)));
                    let _ = self.tell.send(Told::Person(name, Known { credit: Some(credit), ..known }));
                }
            }
            Err(e) => self.note(format!("photos: their authors are not known: {e}")),
        }
    }

    fn fails(&mut self, who: &str, e: &NetError) {
        self.unsure = true;
        self.note(format!("photos: {who} does not answer: {e}"));
    }

    fn note(&self, text: String) {
        let _ = self.tell.send(Told::Note(text));
    }

    /// There is nobody else to ask.
    fn end(mut self) {
        for name in std::mem::take(&mut self.left) {
            let known = self.known(None);
            let _ = self.tell.send(if self.unsure { Told::Unknown(name) } else { Told::Person(name, known) });
        }
    }
}

fn work(
    jobs: &Receiver<Job>,
    tell: &Sender<Told>,
    http: &Arc<dyn Transport>,
    dir: Option<PathBuf>,
    key: Option<String>,
) {
    crate::images::lower_thread_priority();
    // Wikidata has a thread of its own: some evenings it takes seconds or
    // does not answer at all, and the next title's people would wait.
    let (later, slow) = channel::<Wanted>();
    let from = Arc::clone(http);
    let _ = std::thread::Builder::new().name("people-later".into()).spawn(move || {
        crate::images::lower_thread_priority();
        slow.iter().for_each(|wanted| ask_wikidata(wanted, &*from));
    });
    let http = &**http;
    let mut tmdb = Tmdb { key, ..Tmdb::default() };
    for job in jobs {
        let (names, imdb, expected) = match job {
            Job::Save(text) => {
                if let Some(dir) = &dir {
                    crate::app::write_private(dir, FILE, text.as_bytes());
                }
                continue;
            }
            Job::Expect { names, imdb } => (names, imdb, true),
            Job::Find { names, imdb } => (names, imdb, false),
        };
        let begun = Instant::now();
        let left = tmdb.not_told(names, imdb);
        let all = left.len();
        let asked = tmdb.key.as_ref().map(|_| false);
        let mut wanted = Wanted { left, imdb, tmdb: asked, unsure: false, tell: tell.clone() };
        let mut of_tmdb = tmdb.by_title(http, &mut wanted);
        if expected {
            let ms = begun.elapsed().as_millis();
            wanted.note(format!("photos of people: {of_tmdb} of {all} from TMDB with the card, {ms} ms"));
            continue;
        }
        // The rest by their names, there and on Wikipedia at once; whoever
        // both have is taken from TMDB.
        let names = wanted.left.clone();
        let answer = std::thread::scope(|s| {
            let asked = (!names.is_empty()).then(|| s.spawn(|| wikipedia(http, &names)));
            of_tmdb += tmdb.by_name(http, &mut wanted);
            asked.and_then(|a| a.join().ok())
        });
        let of_wikipedia = match answer {
            Some(Ok(photos)) => wanted.found(photos, From::Wikipedia),
            Some(Err(e)) => {
                wanted.fails("Wikipedia", &e);
                Vec::new()
            }
            None => Vec::new(),
        };
        wanted.note(format!(
            "photos of people: {of_tmdb} of {all} from TMDB, {} from Wikipedia, {} ms",
            of_wikipedia.len(),
            begun.elapsed().as_millis()
        ));
        wanted.sign(http, of_wikipedia);
        if wanted.left.is_empty() || imdb == 0 {
            wanted.end();
        } else {
            wanted.left.iter().for_each(|name| drop(tell.send(Told::Later(name.clone()))));
            if let Err(back) = later.send(wanted) {
                back.0.end();
            }
        }
    }
}

fn ask_wikidata(mut wanted: Wanted, http: &dyn Transport) {
    let begun = Instant::now();
    let all = wanted.left.len();
    match wikidata(http, &wanted.left, wanted.imdb) {
        Ok(photos) => {
            let found = wanted.found(photos, From::Wikipedia);
            let ms = begun.elapsed().as_millis();
            wanted.note(format!("photos of people: {} of the {all} others by Wikidata, {ms} ms", found.len()));
            wanted.sign(http, found);
        }
        Err(e) => wanted.fails("Wikidata", &e),
    }
    wanted.end();
}

/// A photo found: its address and the name of its file on Wikipedia.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    url: String,
    file: String,
}

/// A JSON answer; one the service refused is an error too.
fn json(http: &dyn Transport, request: &Request) -> Result<Value, NetError> {
    let r = http.send(request)?;
    if r.status == 404 {
        return Ok(Value::Null);
    }
    if !r.ok() {
        return Err(NetError::Connection(format!("status {}", r.status)));
    }
    serde_json::from_slice(&r.body).map_err(|_| NetError::Connection("not JSON".into()))
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Both kinds of key TMDB gives: a token goes into the header, the older
/// short key into the address (the journal keeps no values of those).
fn tmdb_request(key: &str, path: &str) -> Request {
    if key.contains('.') {
        Request { bearer: Some(key.to_owned()), ..Request::get(format!("{TMDB}{path}")) }
    } else {
        let and = if path.contains('?') { '&' } else { '?' };
        Request::get(format!("{TMDB}{path}{and}api_key={key}"))
    }
}

/// TMDB, as the thread that asks knows it.
#[derive(Default)]
struct Tmdb {
    key: Option<String>,
    rests_until: Option<Instant>,
    /// The last title's number on IMDb, whom TMDB lists for it (none: it does
    /// not know the title), and who of them was told of.
    title: u32,
    crew: Option<Vec<Listed>>,
    told: HashSet<String>,
}

impl Tmdb {
    /// The names without those told of when the title's card opened.
    fn not_told(&mut self, mut names: Vec<String>, imdb: u32) -> Vec<String> {
        if imdb != self.title || imdb == 0 {
            (self.title, self.crew) = (0, None);
            self.told.clear();
        }
        names.retain(|name| !self.told.contains(name));
        names
    }

    fn may_be_asked(&self) -> bool {
        self.key.is_some() && self.rests_until.is_none_or(|t| Instant::now() > t)
    }

    /// The people it lists for the title, known by the spelling of their
    /// names. How many of those wanted have a photo.
    fn by_title(&mut self, http: &dyn Transport, wanted: &mut Wanted) -> usize {
        if !self.may_be_asked() {
            return 0;
        }
        let key = self.key.as_deref().unwrap_or("");
        if wanted.imdb > 0 && wanted.imdb != self.title {
            match credits(http, key, wanted.imdb) {
                Ok(crew) => (self.title, self.crew) = (wanted.imdb, crew),
                Err(e) => return self.does_not_answer(wanted, &e),
            }
        }
        wanted.tmdb = Some(true);
        let crew = self.crew.as_deref().unwrap_or(&[]);
        let known = wanted.left.iter().filter_map(|n| Some((n.clone(), spelt(n, crew)?.photo.clone()?)));
        let found = wanted.found(known.collect(), From::Tmdb);
        self.told.extend(found.iter().map(|(name, _)| name.clone()));
        found.len()
    }

    /// Those left are searched for, and told as they are found. Whoever is
    /// found must be among those it lists for the title, if it knows that:
    /// this tells namesakes apart.
    fn by_name(&mut self, http: &dyn Transport, wanted: &mut Wanted) -> usize {
        if !self.may_be_asked() {
            return 0;
        }
        let (key, crew) = (self.key.as_deref().unwrap_or(""), self.crew.as_deref());
        // Not those it has listed without a photo.
        let listed = |name: &&String| crew.is_some_and(|crew| spelt(name, crew).is_some());
        let names: Vec<String> = wanted.left.iter().filter(|n| !listed(n)).cloned().collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let (tell, answers) = channel::<Result<(String, Found), NetError>>();
        let mut count = 0;
        let mut failed = None;
        std::thread::scope(|s| {
            for _ in 0..SEARCHES.min(names.len()) {
                let (tell, next, names) = (tell.clone(), &next, &names);
                s.spawn(move || {
                    while let Some(name) = names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        let path = format!("/search/person?include_adult=false&query={}", encode(name));
                        let answer = match json(http, &tmdb_request(key, &path)) {
                            Ok(v) => choose(&v, crew).map(|photo| Ok((name.clone(), photo))),
                            Err(e) => Some(Err(e)),
                        };
                        let stop = matches!(answer, Some(Err(_)));
                        if answer.is_some_and(|a| tell.send(a).is_err()) || stop {
                            break;
                        }
                    }
                });
            }
            drop(tell);
            for answer in answers {
                match answer {
                    Ok(one) => count += wanted.found(HashMap::from([one]), From::Tmdb).len(),
                    Err(e) => failed = Some(e),
                }
            }
        });
        if let Some(e) = failed {
            self.does_not_answer(wanted, &e);
        }
        count
    }

    fn does_not_answer(&mut self, wanted: &mut Wanted, e: &NetError) -> usize {
        self.rests_until = Some(Instant::now() + TMDB_REST);
        wanted.tmdb = Some(false);
        wanted.note(format!("photos: TMDB does not answer: {e}"));
        0
    }
}

/// Somebody TMDB lists for a title.
struct Listed {
    id: u64,
    /// As it writes the name, and as they do where the person is from.
    names: [String; 2],
    photo: Option<Found>,
    /// Plays in it, directs it or writes it: a card names nobody else.
    named: bool,
}

fn photo_of(person: &Value) -> Option<Found> {
    let photo = person["profile_path"].as_str().filter(|p| p.starts_with('/'))?;
    Some(Found { url: format!("{TMDB_PHOTOS}{photo}"), file: String::new() })
}

/// Everyone TMDB lists for a title; None if it does not know it.
fn credits(http: &dyn Transport, key: &str, imdb: u32) -> Result<Option<Vec<Listed>>, NetError> {
    let v = json(http, &tmdb_request(key, &format!("/find/tt{imdb:07}?external_source=imdb_id")))?;
    let id = |kind: &str| v[kind][0]["id"].as_u64();
    let path = match (id("movie_results"), id("tv_results")) {
        (Some(id), _) => format!("/movie/{id}/credits"),
        (None, Some(id)) => format!("/tv/{id}/aggregate_credits"),
        _ => return Ok(None),
    };
    let v = json(http, &tmdb_request(key, &path))?;
    let mut all: Vec<Listed> = Vec::new();
    let mut places: HashMap<u64, usize> = HashMap::new();
    for (list, p) in ["cast", "crew"].iter().flat_map(|l| v[l].as_array().into_iter().flatten().map(move |p| (*l, p))) {
        let Some(id) = p["id"].as_u64() else { continue };
        let named = list == "cast" || matches!(p["department"].as_str(), Some("Directing" | "Writing" | "Creator"));
        if let Some(at) = places.get(&id) {
            all[*at].named |= named;
            continue;
        }
        places.insert(id, all.len());
        let names = ["name", "original_name"].map(|n| p[n].as_str().unwrap_or("").to_owned());
        all.push(Listed { id, names, photo: photo_of(p), named });
    }
    Ok(Some(all).filter(|a| !a.is_empty()))
}

/// The one of a title's people whose name this is, whatever its letters.
fn spelt<'a>(name: &str, crew: &'a [Listed]) -> Option<&'a Listed> {
    let is = letters(name);
    let far = |p: &Listed| {
        let one = |n: &String| if letters(n) == is { Some(0) } else { spelling::distance(name, n) };
        p.names.iter().filter(|n| !n.is_empty()).filter_map(one).min()
    };
    let mut near: Vec<(u32, &Listed)> = crew.iter().filter(|p| p.named).filter_map(|p| Some((far(p)?, p))).collect();
    near.sort_by_key(|n| n.0);
    let (first, second) = (near.first()?, near.get(1));
    second.is_none_or(|s| s.0 - first.0 >= CLEARLY).then_some(first.1)
}

/// The photo of the right one among those TMDB found for a name.
fn choose(found: &Value, crew: Option<&[Listed]>) -> Option<Found> {
    let mut people = found["results"].as_array()?.iter();
    let person = match crew {
        Some(crew) => people.find(|p| p["id"].as_u64().is_some_and(|id| crew.iter().any(|c| c.id == id)))?,
        None => people.next()?,
    };
    photo_of(person)
}

/// The titles under which the Russian Wikipedia may have a person:
/// «Фамилия, Имя», with a surname of one word or of two, and as written.
fn article_titles(name: &str) -> Vec<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let turned = |n: usize| {
        let (first, last) = words.split_at(words.len() - n);
        format!("{}, {}", last.join(" "), first.join(" "))
    };
    let mut out = Vec::new();
    if words.len() >= 2 {
        out.push(turned(1));
    }
    if words.len() >= 3 {
        out.push(turned(2));
    }
    out.push(words.join(" "));
    out
}

/// Asks the Russian Wikipedia about articles.
fn articles(http: &dyn Transport, titles: &[&str], what: &str) -> Result<Value, NetError> {
    let titles = encode(&titles.join("|"));
    let url = format!("{WIKIPEDIA}?action=query&format=json&formatversion=2&redirects=1&{what}&titles={titles}");
    Ok(json(http, &Request::get(url))?["query"].take())
}

const WITH_PHOTO: &str = "prop=pageimages%7Cpageprops%7Cdescription&ppprop=disambiguation&piprop=thumbnail%7Cname\
                          &pithumbsize=250&pilimit=50";

fn wikipedia(http: &dyn Transport, names: &[String]) -> Result<HashMap<String, Found>, NetError> {
    let mut out = HashMap::new();
    // Pages that only list people of one name, and for whom they were found.
    let mut lists: Vec<(String, &String)> = Vec::new();
    // Fifty titles at most in one question.
    for some in names.chunks(16) {
        let titles: Vec<(&String, Vec<String>)> = some.iter().map(|n| (n, article_titles(n))).collect();
        let all: Vec<&str> = titles.iter().flat_map(|t| t.1.iter().map(String::as_str)).collect();
        let query = articles(http, &all, WITH_PHOTO)?;
        for (name, titles) in titles {
            let pages: Vec<&Value> = titles.iter().filter_map(|t| article(&query, t)).collect();
            if let Some(photo) = pages.iter().find_map(|p| portrait(p)) {
                out.insert(name.clone(), photo);
            } else if let Some(list) = pages.iter().find(|p| is_list(p)).and_then(|p| p["title"].as_str()) {
                lists.push((list.to_owned(), name));
            }
        }
    }
    if lists.is_empty() {
        return Ok(out);
    }
    // The one of that name who makes films, if there is one only.
    lists.truncate(16);
    let all: Vec<&str> = lists.iter().map(|l| l.0.as_str()).collect();
    let query = articles(http, &all, "generator=links&gpllimit=500&gplnamespace=0&prop=description")?;
    let right: Vec<(&str, &String)> =
        lists.iter().filter_map(|(list, name)| Some((only_filmmaker(&query, list)?, *name))).collect();
    if !right.is_empty() {
        let all: Vec<&str> = right.iter().map(|r| r.0).collect();
        let query = articles(http, &all, WITH_PHOTO)?;
        for (title, name) in right {
            if let Some(photo) = article(&query, title).and_then(portrait) {
                out.insert(name.clone(), photo);
            }
        }
    }
    Ok(out)
}

/// The article a title leads to.
fn article<'a>(query: &'a Value, title: &'a str) -> Option<&'a Value> {
    let follow = |list: &str, from: &str| {
        let steps = query[list].as_array()?;
        steps.iter().find(|s| s["from"] == from)?["to"].as_str()
    };
    let title = follow("normalized", title).unwrap_or(title);
    let title = follow("redirects", title).unwrap_or(title);
    query["pages"].as_array()?.iter().find(|p| p["title"] == title)
}

fn is_list(page: &Value) -> bool {
    !page["pageprops"]["disambiguation"].is_null()
}

/// How the trades of those a card names begin, and the trades of namesakes
/// that such people have as well.
const FILM: [&str; 11] = [
    "актёр",
    "актер",
    "актрис",
    "режисс",
    "сценарист",
    "продюсер",
    "оператор",
    "кинема",
    "киноак",
    "каскад",
    "мультипликат",
];
const STAGE: [&str; 9] = ["комик", "юморист", "певец", "певиц", "музыкант", "рэпер", "телеведущ", "модель", "театр"];

fn does(about: &str, trades: &[&str]) -> bool {
    let about = about.to_lowercase();
    trades.iter().any(|t| about.contains(t))
}

/// The photo of an article, if it is about somebody who makes films.
fn portrait(page: &Value) -> Option<Found> {
    let about = page["description"].as_str().unwrap_or("");
    if is_list(page) || !(does(about, &FILM) || does(about, &STAGE)) {
        return None;
    }
    let photo = page["thumbnail"]["source"].as_str().filter(|u| u.starts_with("https://"))?;
    // What follows the address says only who asked.
    let url = photo.split('?').next().unwrap_or(photo).to_owned();
    Some(Found { url, file: page["pageimage"].as_str().unwrap_or("").to_owned() })
}

/// Among the links of a page listing people of one name, the only one of a
/// filmmaker, else of somebody from the stage.
fn only_filmmaker<'a>(query: &'a Value, list: &str) -> Option<&'a str> {
    let base = list.split(" (").next().unwrap_or(list);
    let of_that_name = |p: &&Value| {
        let title = p["title"].as_str().unwrap_or("");
        let about = p["description"].as_str().unwrap_or("");
        title.starts_with(base) && title != list && !about.contains("страница значений")
    };
    let people: Vec<&Value> = query["pages"].as_array()?.iter().filter(of_that_name).collect();
    for trades in [&FILM[..], &STAGE[..]] {
        let is = |p: &&&Value| {
            does(p["title"].as_str().unwrap_or(""), trades) || does(p["description"].as_str().unwrap_or(""), trades)
        };
        let some: Vec<&&Value> = people.iter().filter(is).collect();
        match some[..] {
            [] => {}
            [one] => return one["title"].as_str(),
            _ => return None,
        }
    }
    None
}

/// Photos of the people Wikidata lists for the title of that number on IMDb,
/// by all the names it has for them.
fn wikidata(http: &dyn Transport, names: &[String], imdb: u32) -> Result<HashMap<String, Found>, NetError> {
    let latin = names.iter().any(|n| n.chars().any(|c| c.is_ascii_alphabetic()));
    let languages = if latin { r#""ru","uk","en""# } else { r#""ru","uk""# };
    // Cast, directors, creators, writers; labels and other names.
    let query = format!(
        "SELECT ?n ?img WHERE {{ ?f wdt:P345 \"tt{imdb:07}\"; wdt:P161|wdt:P57|wdt:P170|wdt:P58 ?p . \
         ?p wdt:P18 ?img ; rdfs:label|skos:altLabel ?n . FILTER(LANG(?n) IN ({languages})) }}"
    );
    let ask = Request::get(format!("{WIKIDATA}?format=json&query={}", encode(&query)));
    let again = |r| if matches!(r, Err(NetError::Timeout)) { json(http, &ask) } else { r };
    let v = again(again(json(http, &ask)))?;
    let rows = v["results"]["bindings"].as_array().map_or(&[][..], Vec::as_slice);
    let known: Vec<(Vec<char>, &str)> =
        rows.iter().filter_map(|r| Some((letters(r["n"]["value"].as_str()?), r["img"]["value"].as_str()?))).collect();
    let mut out = HashMap::new();
    for name in names {
        let is = letters(name);
        let one = known.iter().find(|k| k.0 == is).or_else(|| known.iter().find(|k| nearly(&k.0, &is)));
        if let Some(file) = one.and_then(|k| k.1.rsplit_once("/Special:FilePath/")) {
            let url = format!("https://commons.wikimedia.org/wiki/Special:FilePath/{}?width=250", file.1);
            out.insert(name.clone(), Found { url, file: decoded(file.1) });
        }
    }
    Ok(out)
}

/// Text of an address, whose other signs than letters are written in numbers.
fn decoded(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&b, more)) = rest.split_first() {
        let number = (b == b'%').then(|| more.get(..2)).flatten();
        let number = number.and_then(|n| u8::from_str_radix(std::str::from_utf8(n).ok()?, 16).ok());
        out.push(number.unwrap_or(b));
        rest = if number.is_some() { &more[2..] } else { more };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Who took each of these photos and under what licence, as Wikipedia tells
/// it; empty if it does not.
fn authors(http: &dyn Transport, files: &[&str]) -> Result<Vec<String>, NetError> {
    let titles: Vec<String> = files.iter().map(|f| format!("File:{f}")).collect();
    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
    let mut out = Vec::with_capacity(files.len());
    for some in titles.chunks(50) {
        let query =
            articles(http, some, "prop=imageinfo&iiprop=extmetadata&iiextmetadatafilter=Artist%7CLicenseShortName")?;
        out.extend(some.iter().map(|t| article(&query, t).map_or(String::new(), signed)));
    }
    Ok(out)
}

/// «Имя автора, CC BY-SA 4.0».
fn signed(page: &Value) -> String {
    let told = |what: &str| plain(page["imageinfo"][0]["extmetadata"][what]["value"].as_str().unwrap_or(""));
    let mut author = told("Artist");
    if author.chars().count() > AUTHOR {
        author = author.chars().take(AUTHOR).collect::<String>().trim_end().to_owned() + "…";
    }
    [author, told("LicenseShortName")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ")
}

/// The words of a piece of a web page.
fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut within = false;
    for c in html.chars() {
        match c {
            '<' => within = true,
            '>' if within => {
                within = false;
                out.push(' ');
            }
            c if !within => out.push(c),
            _ => {}
        }
    }
    for (sign, is) in
        [("&nbsp;", " "), ("&quot;", "\u{22}"), ("&#39;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&")]
    {
        out = out.replace(sign, is);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ").replace(" ,", ",")
}

fn letters(name: &str) -> Vec<char> {
    let small = name.chars().flat_map(char::to_lowercase).filter(|c| c.is_alphanumeric());
    small.map(|c| if c == 'ё' { 'е' } else { c }).collect()
}

/// The same name spelt another way: one letter in eight may differ.
fn nearly(a: &[char], b: &[char]) -> bool {
    let allowed = a.len().min(b.len()) / 8;
    if allowed == 0 || a.len().abs_diff(b.len()) > allowed {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let cost = (before + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            before = std::mem::replace(&mut row[j + 1], cost);
        }
    }
    row[b.len()] <= allowed
}

/// The letters that stand for somebody without a photo.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = |w: Option<&&str>| w.and_then(|w| w.chars().find(|c| c.is_alphanumeric()));
    let last = if words.len() > 1 { words.last() } else { None };
    first(words.first()).into_iter().chain(first(last)).flat_map(char::to_uppercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Response;
    use std::sync::Mutex;

    /// Answers by the first part of an address that fits.
    struct Service {
        answers: Vec<(&'static str, u16, String)>,
        asked: Mutex<Vec<Request>>,
        /// Wikidata's answer waits for this.
        held: Mutex<()>,
    }

    impl Transport for Service {
        fn send(&self, r: &Request) -> Result<Response, NetError> {
            self.asked.lock().unwrap().push(r.clone());
            if r.url.contains("wikidata") {
                drop(self.held.lock().unwrap());
            }
            let (_, status, body) =
                self.answers.iter().find(|a| r.url.contains(a.0)).ok_or(NetError::Connection("Dns Failed".into()))?;
            Ok(Response { status: *status, body: body.clone().into_bytes(), elapsed: Duration::ZERO })
        }
    }

    fn service(answers: &[(&'static str, u16, &str)]) -> Service {
        let answers = answers.iter().map(|a| (a.0, a.1, a.2.to_owned())).collect();
        Service { answers, asked: Mutex::default(), held: Mutex::default() }
    }

    /// The photos TMDB has of them, by name.
    fn tmdb(http: &Service, key: &str, names: &[String], imdb: u32) -> HashMap<String, String> {
        let (tell, told) = channel();
        let mut wanted = Wanted { left: names.to_vec(), imdb, tmdb: None, unsure: false, tell };
        let mut tmdb = Tmdb { key: Some(key.into()), ..Tmdb::default() };
        let many = tmdb.by_title(http, &mut wanted) + tmdb.by_name(http, &mut wanted);
        assert_eq!(wanted.tmdb, Some(true));
        let photo = |t| match t {
            Told::Person(name, Known { photo: Some((url, From::Tmdb)), .. }) => Some((name, url)),
            _ => None,
        };
        let photos: HashMap<String, String> = told.try_iter().filter_map(photo).collect();
        assert_eq!((photos.len(), wanted.left.len()), (many, names.len() - many));
        photos
    }

    /// Waits for the thread that asks.
    fn until(p: &mut People, done: &dyn Fn(&People) -> bool) {
        let begun = Instant::now();
        while !done(p) {
            assert!(begun.elapsed().as_secs() < 5, "{:?}", p.log);
            p.update();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    const TWO: &str = r#"{"results":[{"id":5,"profile_path":"/five.jpg"},{"id":9,"profile_path":"/nine.jpg"}]}"#;

    #[test]
    fn tmdb_tells_namesakes_apart_by_the_title() {
        let names = vec!["Анна Пример".to_owned()];
        let answers = [
            ("/find/tt0000123", 200, r#"{"movie_results":[{"id":77}],"tv_results":[]}"#),
            ("/movie/77/credits", 200, r#"{"cast":[{"id":9}],"crew":[{"id":2}]}"#),
            ("/search/person", 200, TWO),
        ];
        let s = service(&answers);
        let photos = tmdb(&s, "aa.bb.cc", &names, 123);
        assert_eq!(photos["Анна Пример"], "https://image.tmdb.org/t/p/w185/nine.jpg");
        let asked = s.asked.lock().unwrap();
        assert!(asked.iter().all(|r| r.bearer.as_deref() == Some("aa.bb.cc") && !r.url.contains("aa.bb")));
        // The older key; a title TMDB does not know: the first of them.
        let s = service(&[("/find/", 200, r#"{"movie_results":[],"tv_results":[]}"#), ("/search/person", 200, TWO)]);
        let photos = tmdb(&s, "0123456789abcdef0123", &names, 123);
        assert_eq!(photos["Анна Пример"], "https://image.tmdb.org/t/p/w185/five.jpg");
        assert!(s.asked.lock().unwrap().iter().all(|r| r.url.ends_with("api_key=0123456789abcdef0123")));
        // Somebody else of this name only: no photo is better than a wrong one.
        let other = Listed { id: 4, names: Default::default(), photo: None, named: true };
        assert_eq!(choose(&serde_json::from_str(TWO).unwrap(), Some(&[other])), None);
    }

    #[test]
    fn those_listed_for_the_title_are_known_by_the_spelling() {
        let list = r#"{"cast":[
                {"id":1,"name":"Anna Primer","original_name":"Anna Primer","profile_path":"/anna.jpg"},
                {"id":2,"name":"Jerzy Wzorski","original_name":"Jerzy Wzorski","profile_path":null},
                {"id":3,"name":"Ivan Testov","original_name":"Иван Тестов","profile_path":"/ivan.jpg"},
                {"id":4,"name":"Olha Nova","original_name":"Ольга Нова","profile_path":"/olha.jpg"},
                {"id":5,"name":"Olga Nova","original_name":"Olga Nova","profile_path":"/olga.jpg"}],
            "crew":[
                {"id":6,"name":"Emma Lichtmann","department":"Lighting","profile_path":"/light.jpg"},
                {"id":7,"name":"Björn Skissberg","department":"Directing","profile_path":"/bjorn.jpg"},
                {"id":1,"name":"Anna Primer","department":"Writing","profile_path":"/anna.jpg"}]}"#;
        let s = service(&[
            ("/find/tt0000123", 200, r#"{"movie_results":[{"id":77}],"tv_results":[]}"#),
            ("/movie/77/credits", 200, list),
            ("/search/person", 200, r#"{"results":[{"id":4,"profile_path":"/olha.jpg"}]}"#),
        ]);
        let names = ["Анна Пример", "Ежи Взорский", "Иван Тестов", "Ольга Новая", "Эмма Лихтман", "Бьёрн Скиссберг"];
        let photos = tmdb(&s, "0123456789abcdef0123", &names.map(str::to_owned), 123);
        let of = |name: &str| photos.get(name).map(|url| url.rsplit('/').next().unwrap());
        assert_eq!(of("Анна Пример"), Some("anna.jpg"));
        assert_eq!(of("Бьёрн Скиссберг"), Some("bjorn.jpg"));
        assert_eq!(of("Иван Тестов"), Some("ivan.jpg"), "in his own letters");
        assert_eq!(of("Ежи Взорский"), None, "TMDB has no photo of him");
        // Two of nearly one name, and one no card names, are searched for.
        assert_eq!(of("Ольга Новая"), Some("olha.jpg"));
        assert_eq!(s.asked.lock().unwrap().iter().filter(|r| r.url.contains("/search/")).count(), 2);
    }

    #[test]
    fn wikipedia_is_asked_for_both_ways_of_a_name_and_only_filmmakers_count() {
        assert_eq!(article_titles("Анна Пример"), ["Пример, Анна", "Анна Пример"]);
        assert_eq!(article_titles("Хуан Дель Пример"), ["Пример, Хуан Дель", "Дель Пример, Хуан", "Хуан Дель Пример"]);
        let page = |title: &str, about: &str, more: &str| {
            format!(
                r#"{{"title":"{title}","description":"{about}","thumbnail":{{"source":"https://u/{title}.jpg"}}{more}}}"#
            )
        };
        let answer = format!(
            r#"{{"query":{{"redirects":[{{"from":"Борис Образцов","to":"Образцов, Борис Петрович"}}],"pages":[{},{},{},{}]}}}}"#,
            page("Пример, Анна", "вымышленная актриса", ""),
            page("Образцов, Борис Петрович", "вымышленный режиссёр", ""),
            page("Тестов, Иван", "вымышленный политик", ""),
            page("Макетов, Пётр", "страница значений", r#","pageprops":{"disambiguation":""}"#)
        );
        let links = r#"{"query":{"pages":[
            {"title":"Макетов, Пётр Петрович","description":"вымышленный певец"},
            {"title":"Макетов, Пётр Ильич (актёр)"},
            {"title":"Макетов, Пётр Ильич","description":"страница значений актёров"},
            {"title":"Макетова, Анна","description":"актриса"},
            {"title":"Макетов","description":"страница значений"}]}}"#;
        let chosen = format!(
            r#"{{"query":{{"pages":[{}]}}}}"#,
            page("Макетов, Пётр Ильич (актёр)", "вымышленный киноактёр", "")
        );
        let s = service(&[
            ("generator=links", 200, links),
            ("titles=%D0%9C%D0%B0%D0%BA%D0%B5%D1%82%D0%BE%D0%B2%2C%20%D0%9F%D1%91%D1%82%D1%80%20", 200, &chosen),
            ("ru.wikipedia.org", 200, &answer),
        ]);
        let names = ["Анна Пример", "Борис Образцов", "Иван Тестов", "Пётр Макетов"].map(str::to_owned);
        let photos = wikipedia(&s, &names).unwrap();
        assert_eq!(photos.len(), 3, "{photos:?}");
        assert_eq!(photos["Пётр Макетов"].url, "https://u/Макетов, Пётр Ильич (актёр).jpg");
        assert_eq!(photos["Борис Образцов"].url, "https://u/Образцов, Борис Петрович.jpg");
        assert_eq!(s.asked.lock().unwrap().len(), 3, "all names, whom the list means, his photo");
        // Two filmmakers of one name: nobody knows which.
        let two = r#"{"pages":[{"title":"Ю, А (актёр)"},{"title":"Ю, А (режиссёр)"},{"title":"Ю, А (певец)"}]}"#;
        assert_eq!(only_filmmaker(&serde_json::from_str(two).unwrap(), "Ю, А"), None);
    }

    #[test]
    fn wikidata_knows_the_people_of_a_title_under_all_their_names() {
        let row = |name: &str, file: &str| {
            format!(r#"{{"n":{{"value":"{name}"}},"img":{{"value":"http://c/wiki/Special:FilePath/{file}"}}}}"#)
        };
        let rows = [row("Пак Приме Рын", "One%20photo.jpg"), row("Эмма Образцова", "b.jpg"), row("Ян Ли", "c.jpg")];
        let answer = format!(r#"{{"results":{{"bindings":[{}]}}}}"#, rows.join(","));
        let s = service(&[("query.wikidata.org", 200, &answer)]);
        let names = ["Пак Приме-рын", "Эма Образцова", "Ян Лу", "Emma"].map(str::to_owned);
        let photos = wikidata(&s, &names, 123).unwrap();
        let one = &photos["Пак Приме-рын"];
        assert_eq!(one.url, "https://commons.wikimedia.org/wiki/Special:FilePath/One%20photo.jpg?width=250");
        assert_eq!(one.file, "One photo.jpg");
        assert!(photos.contains_key("Эма Образцова"), "one letter less");
        assert_eq!(photos.len(), 2, "a short name must be the same: {photos:?}");
        let asked = s.asked.lock().unwrap();
        assert!(asked[0].url.contains("tt0000123") && asked[0].url.contains("%22en%22"));
    }

    #[test]
    fn what_was_found_is_kept_and_what_could_not_be_asked_is_asked_again() {
        let dir = std::env::temp_dir().join(format!("kpuppy-people-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(KEY_FILE), "0123456789abcdef0123456789abcdef\n").unwrap();
        let wait = |p: &mut People| {
            let begun = Instant::now();
            while !p.waiting.is_empty() && begun.elapsed().as_secs() < 5 {
                p.update();
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        // TMDB is blocked, Wikipedia knows one of two.
        let answer = r#"{"query":{"pages":[{"title":"Пример, Анна","description":"актриса","pageimage":"A.jpg","thumbnail":{"source":"https://u/a.jpg"}}]}}"#;
        let taken = r#"{"query":{"normalized":[{"from":"File:A.jpg","to":"Файл:A.jpg"}],"pages":[{"title":"Файл:A.jpg","imageinfo":[{"extmetadata":{
            "Artist":{"value":"<a href=\"//u\">Борис\nОбразцов</a> &amp; <b>Ко</b>"},"LicenseShortName":{"value":"CC BY-SA 4.0"}}}]}]}}"#;
        let http: Arc<dyn Transport> =
            Arc::new(service(&[("prop=imageinfo", 200, taken), ("ru.wikipedia.org", 200, answer)]));
        let mut p = People::new(Some(dir.clone()), Some(http));
        p.ask(&["Анна Пример", "Иван Тестов"], 0);
        assert_eq!(p.photo("Анна Пример"), Photo::Waiting);
        wait(&mut p);
        assert_eq!(p.photo("Анна Пример"), Photo::At("https://u/a.jpg", From::Wikipedia));
        assert_eq!(p.photo("Иван Тестов"), Photo::Nowhere);
        std::thread::sleep(Duration::from_millis(50));
        p.update();
        assert_eq!(p.credit("Анна Пример"), Some("Борис Образцов & Ко, CC BY-SA 4.0"));
        assert!(p.log.iter().all(|l| !l.contains("Пример")), "{:?}", p.log);
        // The next run knows it without asking; without a network nothing is
        // taken for an answer.
        let begun = Instant::now();
        while !dir.join(FILE).exists() && begun.elapsed().as_secs() < 5 {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(50));
        let http: Arc<dyn Transport> = Arc::new(service(&[]));
        let mut p = People::new(Some(dir.clone()), Some(http));
        p.ask(&["Анна Пример", "Ольга Новая"], 0);
        assert_eq!(p.photo("Анна Пример"), Photo::At("https://u/a.jpg", From::Wikipedia));
        wait(&mut p);
        assert!(!p.known.contains_key("Ольга Новая"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn with_the_card_only_the_title_is_asked_about() {
        let list = r#"{"cast":[{"id":1,"name":"Anna Primer","profile_path":"/anna.jpg"}],"crew":[]}"#;
        let s = Arc::new(service(&[
            ("/find/tt0000123", 200, r#"{"movie_results":[{"id":77}],"tv_results":[]}"#),
            ("/movie/77/credits", 200, list),
            ("/search/person", 200, r#"{"results":[]}"#),
            ("ru.wikipedia.org", 200, r#"{"query":{"pages":[]}}"#),
            ("query.wikidata.org", 200, r#"{"results":{"bindings":[]}}"#),
        ]));
        let asked = || s.asked.lock().unwrap().iter().map(|r| r.url.clone()).collect::<Vec<_>>();
        let mut p = People::new(None, Some(Arc::clone(&s) as Arc<dyn Transport>));
        p.key = None;
        p.expect(&["Анна Пример"], 123);
        assert!(p.jobs.is_none(), "without a key there is nobody to ask by the title");
        p.key = Some("0123456789abcdef0123".into());
        p.expect(&["Анна Пример"], 0);
        assert!(p.jobs.is_none(), "nor without its number");
        p.expect(&["Анна Пример", "Иван Тестов", "Анна Пример"], 123);
        assert!(p.waiting.is_empty(), "nobody waits yet");
        until(&mut p, &|p| p.log.iter().any(|l| l.contains("1 of 2 from TMDB with the card")));
        assert_eq!(p.photo("Анна Пример"), Photo::At("https://image.tmdb.org/t/p/w185/anna.jpg", From::Tmdb));
        assert_eq!(p.photo("Иван Тестов"), Photo::Nowhere);
        assert_eq!(asked().len(), 2, "{:?}", asked());
        assert!(asked().iter().all(|u| !u.contains('%')), "no name went out");
        // Then their row is seen: who was found is not asked for again, nor
        // is whom TMDB lists.
        p.ask(&["Анна Пример", "Иван Тестов"], 123);
        assert_eq!(p.photo("Иван Тестов"), Photo::Waiting);
        until(&mut p, &|p| p.waiting.is_empty() && p.later.is_empty());
        let now = asked();
        assert_eq!(now.iter().filter(|u| u.contains("/find/") || u.contains("/credits")).count(), 2);
        assert_eq!(now.iter().filter(|u| u.contains("/search/person")).count(), 1, "{now:?}");
    }

    #[test]
    fn nobody_waits_for_wikidata() {
        let people = r#"{"query":{"pages":[{"title":"Пример, Анна","description":"актриса","pageimage":"A.jpg","thumbnail":{"source":"https://u/a.jpg"}}]}}"#;
        let others = r#"{"results":{"bindings":[{"n":{"value":"Иван Тестов"},"img":{"value":"http://c/wiki/Special:FilePath/b.jpg"}}]}}"#;
        let s = Arc::new(service(&[("query.wikidata.org", 200, others), ("ru.wikipedia.org", 200, people)]));
        let mut p = People::new(None, Some(Arc::clone(&s) as Arc<dyn Transport>));
        p.key = None;
        let held = s.held.lock().unwrap();
        p.ask(&["Иван Тестов"], 1);
        until(&mut p, &|p| p.waiting.is_empty());
        assert_eq!(p.photo("Иван Тестов"), Photo::Nowhere, "his initials meanwhile");
        let asked = s.asked.lock().unwrap().len();
        p.ask(&["Иван Тестов"], 1);
        assert!(p.waiting.is_empty(), "he is asked for already");
        p.ask(&["Анна Пример"], 2);
        until(&mut p, &|p| p.photo("Анна Пример") == Photo::At("https://u/a.jpg", From::Wikipedia));
        assert!(s.asked.lock().unwrap().len() > asked);
        drop(held);
        until(&mut p, &|p| matches!(p.photo("Иван Тестов"), Photo::At(..)));
        until(&mut p, &|p| p.later.is_empty());
    }

    #[test]
    fn with_a_key_tmdb_is_asked_about_those_found_without_it() {
        let photo = Some(("https://u/a.jpg".to_owned(), From::Wikipedia));
        let known = |tmdb| Known { photo: photo.clone(), day: 100, tmdb, credit: Some("Она, CC0".into()), way: WAY };
        // Kept by a build without a key, or by one that did not ask who took it.
        let old: Known = serde_json::from_str(r#"{"photo":["https://u/a.jpg","Wikipedia"],"day":100}"#).unwrap();
        assert!(old.stale(100, false));
        let old = Known { credit: Some("Она, CC0".into()), way: WAY, ..old };
        assert_eq!(old, known(None));
        assert!(old.stale(100, true) && !old.stale(100, false));
        // TMDB did not answer (it is blocked): once a day is enough.
        assert!(!known(Some(false)).stale(100, true) && known(Some(false)).stale(101, true));
        assert!(!known(Some(true)).stale(101, true) && known(Some(true)).stale(190, true));
        let nobody = Known { photo: None, ..known(Some(true)) };
        assert!(nobody.stale(114, true) && !nobody.stale(113, true));
        // Nobody had a photo when names were not compared by their spelling.
        assert!(Known { way: 0, ..nobody }.stale(100, true));
    }

    #[test]
    fn the_app_s_key_is_masked_and_one_s_own_comes_first() {
        const KEY: &str = "0123456789abcdef0123456789abcdef\n";
        static HIDDEN: [u8; KEY.len()] = masked(KEY);
        assert!(!HIDDEN.windows(4).any(|w| KEY.as_bytes().windows(4).any(|k| k == w)));
        assert_eq!(unmasked(&HIDDEN), KEY);
        assert_eq!(key_for_tmdb(None).0.is_some(), BUILT_IN.trim().len() >= 20);
        let dir = std::env::temp_dir().join(format!("kpuppy-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(KEY_FILE), " fedcba9876543210fedcba9876543210 \n").unwrap();
        assert_eq!(key_for_tmdb(Some(&dir)).0.as_deref(), Some("fedcba9876543210fedcba9876543210"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Requests by `curl`, which knows this computer's proxy and its
    /// certificate; the key goes through its input.
    struct Curl;

    impl Transport for Curl {
        fn send(&self, r: &Request) -> Result<Response, NetError> {
            use std::io::Write;
            let begun = Instant::now();
            let failed = |e: std::io::Error| NetError::Connection(e.to_string());
            let mut curl = std::process::Command::new("curl")
                .args(["-sS", "-m", "10", "-A", USER_AGENT, "-w", "\n%{http_code}", "--config", "-"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .map_err(failed)?;
            let bearer =
                r.bearer.as_ref().map_or(String::new(), |b| format!("header = Authorization:\\ Bearer\\ {b}\n"));
            let config = format!("url = {}\n{bearer}", r.url);
            curl.stdin.take().expect("piped").write_all(config.as_bytes()).map_err(failed)?;
            let mut body = curl.wait_with_output().map_err(failed)?.stdout;
            let at = body.iter().rposition(|b| *b == b'\n').unwrap_or(0);
            let status = String::from_utf8_lossy(&body[at..]).trim().parse().unwrap_or(0);
            body.truncate(at);
            Ok(Response { status, body, elapsed: begun.elapsed() })
        }
    }

    /// Asks the services themselves, for a look at how many are found: a
    /// file of lines "tt0000000: name, name, …". With KPUPPY_CURL set it asks
    /// by `curl`.
    #[test]
    #[ignore = "needs a network and a list of people in KPUPPY_PEOPLE"]
    fn how_many_are_found() {
        let list = std::fs::read_to_string(std::env::var("KPUPPY_PEOPLE").unwrap()).unwrap();
        let http: Arc<dyn Transport> = match std::env::var_os("KPUPPY_CURL") {
            Some(_) => Arc::new(Curl),
            None => Arc::new(crate::net::Http::within(PATIENCE, USER_AGENT.into())),
        };
        let mut p = People::new(None, Some(http));
        println!("{}", p.log.remove(0));
        for (imdb, names) in list.lines().filter_map(|l| l.split_once(':')) {
            let names: Vec<&str> = names.split(',').map(str::trim).collect();
            p.ask(&names, imdb.trim_start_matches("tt").parse().unwrap());
            while !p.waiting.is_empty() || !p.later.is_empty() || p.log.is_empty() {
                p.update();
                std::thread::sleep(Duration::from_millis(5));
            }
            let nobody: Vec<&&str> = names.iter().filter(|n| p.photo(n) == Photo::Nowhere).collect();
            println!("{imdb}: {}; no photo: {nobody:?}", p.log.drain(..).collect::<Vec<_>>().join("; "));
        }
    }

    #[test]
    fn a_long_story_of_an_author_is_cut() {
        let page = |artist: &str| serde_json::json!({"imageinfo": [{"extmetadata": {"Artist": {"value": artist}}}]});
        assert_eq!(signed(&page("Анна <i>Пример</i>, фотограф")), "Анна Пример, фотограф");
        let long = signed(&page(&"слово ".repeat(40)));
        assert!(long.ends_with('…') && long.chars().count() <= AUTHOR + 1, "{long}");
        assert_eq!(signed(&serde_json::json!({"missing": true})), "");
        assert_eq!(decoded("%D0%90%2C%20b%zz%"), "А, b%zz%");
    }

    #[test]
    fn initials_stand_for_a_photo() {
        assert_eq!(initials("анна Мария Пример"), "АП");
        assert_eq!(initials("Яша"), "Я");
        assert_eq!(initials("50 Cent"), "5C");
        assert_eq!(initials(""), "");
    }
}
