//! Requests to KinoPub on worker threads, with the web app's cache
//! (src/api/cache.ts): answers are kept 5 minutes, parallel askers of the
//! same thing share one request, and an answer that arrives after its
//! cache entry was invalidated is delivered but not cached.
//!
//! The render thread calls `request` and, once a frame, `poll`; nothing
//! here blocks it. Workers log each request with `net::sanitize_url`.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::details::{self, Device, Folder, MediaLinks, Watching};
use crate::kinopub::{self, Country, DeviceCode, Genre, Item, Page, Poll, Query, User};
use crate::lists;
use crate::net::{Request, Response, Transport, sanitize_path};
use crate::session::{AuthError, Session};
use crate::subtitles::{self, Cue};

/// Who asked: answers are handed back with it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ticket {
    DeviceCode,
    Poll,
    Notify,
    User,
    /// A home row's page.
    Row {
        row: usize,
        page: u32,
    },
    /// Ratings and quality for a "Continue watching" card.
    Meta {
        id: u64,
    },
    /// A grid page; `version` changes with the filters, so pages of old
    /// filters are recognised and dropped.
    Grid {
        section: usize,
        page: u32,
        version: u64,
    },
    Genres,
    Countries,
    /// A title's details: the card, its seasons, the player.
    Details {
        id: u64,
    },
    /// Files and subtitles of a video or episode.
    MediaLinks {
        media_id: String,
    },
    Similar {
        id: u64,
    },
    /// The series in "I'm watching", to tell whether one is there.
    WatchingSerials,
    ToggleWatchlist {
        id: u64,
    },
    Folders,
    ItemFolders {
        id: u64,
    },
    Bookmark {
        item: u64,
        folder: u64,
        add: bool,
    },
    /// Where a video or episode stopped, before playing it.
    Progress {
        id: u64,
    },
    Device,
    DeviceSettings,
    MarkTime,
    ToggleWatched {
        id: u64,
        season: Option<u32>,
        video: Option<u32>,
    },
    Subtitles {
        url: String,
    },
    /// A card's details fetched ahead, while the focus rests on it.
    Preload {
        id: u64,
    },
    /// The device's details, to give it the web app's settings once.
    DeviceDefaults,
    /// Whether a live channel that does not play answers at all.
    Playlist,
    // Stage 5's screens.
    History {
        page: u32,
    },
    ClearHistory {
        id: u64,
    },
    BookmarkItems {
        folder: u64,
        page: u32,
    },
    CreateFolder,
    RemoveFolder {
        folder: u64,
    },
    Collections {
        page: u32,
    },
    CollectionItems {
        id: u64,
    },
    Types,
    /// A search; `seq` tells an old answer from the latest.
    Search {
        seq: u64,
    },
    Tv,
    /// «I'm watching» page's list, and the card fields of its titles.
    WatchingPage,
    PageMeta {
        id: u64,
    },
    /// The settings page's own copy of the device's settings.
    SettingsDevice,
    /// The device's settings, to work out the recommended ones from.
    SettingsRecommend,
    /// A setting changed on the settings page, or the recommended ones.
    SettingsSave {
        recommended: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    DeviceCode,
    Poll(String),
    /// Registers the device, with its hardware line.
    Notify(String),
    Items(Query),
    /// /v1/items/fresh and the like.
    Shortcut {
        path: &'static str,
        kind: Option<&'static str>,
        page: u32,
        perpage: u32,
    },
    /// Both "I'm watching" lists, movies then series (getWatching).
    Watching,
    Meta(u64),
    Genres,
    Countries,
    User,
    Details(u64),
    MediaLinks(String),
    Similar(u64),
    WatchingSerials,
    ToggleWatchlist(u64),
    Folders,
    ItemFolders(u64),
    Bookmark {
        item: u64,
        folder: u64,
        add: bool,
    },
    Progress {
        id: u64,
        video: Option<u32>,
        season: Option<u32>,
    },
    Device,
    /// New settings for the device (JSON), by its id.
    DeviceSettings(u64, String),
    MarkTime {
        id: u64,
        time: u32,
        video: Option<u32>,
        season: Option<u32>,
    },
    ToggleWatched {
        id: u64,
        video: Option<u32>,
        season: Option<u32>,
    },
    /// A subtitle file, read into cues.
    Subtitles(String),
    History {
        page: u32,
    },
    ClearHistory(u64),
    BookmarkItems {
        folder: u64,
        page: u32,
    },
    CreateFolder(String),
    RemoveFolder(u64),
    Collections {
        page: u32,
    },
    CollectionItems(u64),
    Types,
    Search {
        q: String,
        field: Option<&'static str>,
        kind: Option<String>,
    },
    Tv,
    /// A stream that does not play: does its playlist answer?
    Playlist(String),
}

/// What the cache keys of collections' titles begin with.
const COLLECTION: &str = "collection:";

/// The cache key of a title's details (the web app's `item:nolinks:<id>`).
pub fn details_key(id: u64) -> String {
    format!("item:nolinks:{id}")
}

impl Call {
    /// Cached and shared under this key; None: never cached.
    fn key(&self) -> Option<String> {
        match self {
            Call::Items(q) => Some(q.cache_key()),
            Call::Shortcut { path, kind, page, perpage } => {
                Some(format!("items:{path}:{}:{page}:{perpage}", kind.unwrap_or("")))
            }
            Call::Watching => Some("watching_base_v2".into()),
            // The card fields come from the title's details: a card whose
            // ratings were filled opens at once.
            Call::Meta(id) => Some(details_key(*id)),
            Call::Genres => Some("genres".into()),
            Call::Countries => Some("countries".into()),
            Call::Details(id) => Some(details_key(*id)),
            Call::MediaLinks(mid) => Some(format!("media-links:{mid}")),
            Call::Similar(id) => Some(format!("similar:{id}")),
            Call::WatchingSerials => Some("watching_serials".into()),
            Call::Folders => Some("bookmarks".into()),
            Call::Device => Some("device:info".into()),
            Call::Subtitles(url) => Some(format!("subtitles:{url}")),
            Call::History { page } => Some(format!("history:{page}")),
            Call::BookmarkItems { folder, page } => Some(format!("bookmarks:{folder}:{page}")),
            Call::Collections { page } => Some(format!("collections:{page}")),
            Call::CollectionItems(id) => Some(format!("{COLLECTION}{id}")),
            Call::Types => Some("types".into()),
            Call::Search { q, field, kind } => {
                Some(format!("search:{q}:{}:{}", field.unwrap_or(""), kind.as_deref().unwrap_or("")))
            }
            Call::Tv => Some("tv".into()),
            Call::ClearHistory(_) | Call::CreateFolder(_) | Call::RemoveFolder(_) | Call::Playlist(_) => None,
            Call::DeviceCode
            | Call::Poll(_)
            | Call::Notify(_)
            | Call::User
            | Call::ToggleWatchlist(_)
            | Call::ItemFolders(_)
            | Call::Bookmark { .. }
            | Call::Progress { .. }
            | Call::DeviceSettings(..)
            | Call::MarkTime { .. }
            | Call::ToggleWatched { .. } => None,
        }
    }

    /// Lower runs first: card details wait behind rows and pages.
    fn priority(&self) -> u8 {
        match self {
            Call::Meta(_) => 2,
            Call::Genres | Call::Countries | Call::Notify(_) | Call::Similar(_) | Call::DeviceSettings(..) => 1,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    DeviceCode(DeviceCode),
    Poll(Poll),
    Done,
    Page(Page),
    Items(Vec<Item>),
    Genres(Vec<Genre>),
    Countries(Vec<Country>),
    User(User),
    Details(Box<details::Details>),
    MediaLinks(MediaLinks),
    Folders(Vec<Folder>),
    /// Where a video stopped; None when the server does not say.
    Progress(Option<Watching>),
    Device(Device),
    Cues(Vec<Cue>),
    History(lists::HistoryPage),
    Collections(lists::CollectionsPage),
    Types(Vec<lists::ContentType>),
    Channels(Vec<lists::Channel>),
    /// A bookmark folder just made.
    Folder(Folder),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// No session, or the server ended it: the login screen.
    LoggedOut,
    /// No answer from the server (no network, timeout).
    Offline(String),
    Http(u16),
    /// An answer that could not be read.
    Bad(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::LoggedOut => f.write_str("logged out"),
            Failure::Offline(e) => write!(f, "offline ({e})"),
            Failure::Http(s) => write!(f, "HTTP {s}"),
            Failure::Bad(e) => write!(f, "bad answer ({e})"),
        }
    }
}

pub type Answer = Result<Arc<Data>, Failure>;

const TTL: Duration = Duration::from_secs(5 * 60);
/// Titles of collections kept at a time: one can have 800 of them, and the
/// pages leaf through dozens.
const COLLECTION_TITLES: usize = 2000;

struct Job {
    id: u64,
    call: Call,
}

struct Finished {
    id: u64,
    answer: Answer,
    log: Vec<String>,
}

struct Queue {
    jobs: VecDeque<Job>,
    stop: bool,
}

pub struct Api {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    finished: mpsc::Receiver<Finished>,
    workers: Vec<JoinHandle<()>>,
    /// Job id → its cache key and who waits for it.
    waiting: HashMap<u64, (Option<String>, Vec<Ticket>)>,
    /// Cache key → the job fetching it.
    inflight: HashMap<String, u64>,
    cache: HashMap<String, (Instant, Arc<Data>)>,
    /// Cache hits, handed out at the next poll.
    ready: Vec<(Ticket, Answer)>,
    next_id: u64,
    pub session: Arc<Session>,
    /// Sanitized request lines for the journal.
    pub log: Vec<String>,
    /// A request found the session ended.
    pub logged_out: bool,
    stopped: Arc<AtomicBool>,
}

impl Api {
    pub fn new(transport: Arc<dyn Transport>, session: Arc<Session>, base: String, workers: usize) -> Api {
        let queue = Arc::new((Mutex::new(Queue { jobs: VecDeque::new(), stop: false }), Condvar::new()));
        let (tx, finished) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let workers = (0..workers.max(1))
            .filter_map(|i| {
                let (queue, tx, transport, session, base) =
                    (Arc::clone(&queue), tx.clone(), Arc::clone(&transport), Arc::clone(&session), base.clone());
                std::thread::Builder::new()
                    .name(format!("kpuppy-api-{i}"))
                    .spawn(move || worker(&queue, &tx, transport.as_ref(), &session, &base))
                    .ok()
            })
            .collect();
        Api {
            queue,
            finished,
            workers,
            waiting: HashMap::new(),
            inflight: HashMap::new(),
            cache: HashMap::new(),
            ready: Vec::new(),
            next_id: 1,
            session,
            log: Vec::new(),
            logged_out: false,
            stopped,
        }
    }

    /// Asks for `call` on behalf of `ticket`: from the cache at the next
    /// poll, by joining a request already under way, or by a new one.
    pub fn request(&mut self, call: Call, ticket: Ticket) {
        let key = call.key();
        if let Some(key) = &key {
            if let Some((at, data)) = self.cache.get(key) {
                if at.elapsed() < TTL {
                    self.ready.push((ticket, Ok(Arc::clone(data))));
                    return;
                }
                self.cache.remove(key);
            }
            if let Some(id) = self.inflight.get(key)
                && let Some((_, tickets)) = self.waiting.get_mut(id)
            {
                tickets.push(ticket);
                return;
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        if let Some(key) = &key {
            self.inflight.insert(key.clone(), id);
        }
        self.waiting.insert(id, (key, vec![ticket]));
        let (lock, wake) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            let priority = call.priority();
            let at = q.jobs.iter().position(|j| j.call.priority() > priority).unwrap_or(q.jobs.len());
            q.jobs.insert(at, Job { id, call });
            wake.notify_one();
        }
    }

    /// Answers that arrived since the last poll.
    pub fn poll(&mut self) -> Vec<(Ticket, Answer)> {
        let mut out = std::mem::take(&mut self.ready);
        while let Ok(done) = self.finished.try_recv() {
            self.log.extend(done.log);
            if done.answer == Err(Failure::LoggedOut) {
                self.logged_out = true;
            }
            let Some((key, tickets)) = self.waiting.remove(&done.id) else { continue };
            if let Some(key) = key {
                // Only the request the cache still expects may write it.
                if self.inflight.get(&key) == Some(&done.id) {
                    self.inflight.remove(&key);
                    if let Ok(data) = &done.answer {
                        let collection = key.starts_with(COLLECTION);
                        self.cache.insert(key, (Instant::now(), Arc::clone(data)));
                        if collection {
                            self.trim_collections();
                        }
                    }
                }
            }
            for ticket in tickets {
                out.push((ticket, done.answer.clone()));
            }
        }
        out
    }

    /// Lets the collections read longest ago go, but never the latest.
    fn trim_collections(&mut self) {
        let size = |data: &Data| if let Data::Items(items) = data { items.len() } else { 0 };
        loop {
            let kept = || self.cache.iter().filter(|(k, _)| k.starts_with(COLLECTION));
            if kept().count() < 2 || kept().map(|(_, (_, data))| size(data)).sum::<usize>() <= COLLECTION_TITLES {
                return;
            }
            let oldest = kept().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone());
            let Some(oldest) = oldest else { return };
            self.cache.remove(&oldest);
        }
    }

    /// Drops cached answers whose key contains `pattern` (all with ""), and
    /// stops requests under way from caching theirs: bookmarks and progress
    /// change what lists show.
    pub fn invalidate(&mut self, pattern: &str) {
        self.cache.retain(|k, _| !k.contains(pattern));
        self.inflight.retain(|k, _| !k.contains(pattern));
    }

    /// The same for one key exactly (`item:nolinks:7` and not
    /// `item:nolinks:70`).
    pub fn invalidate_key(&mut self, key: &str) {
        self.cache.remove(key);
        self.inflight.remove(key);
    }

    /// Whether an answer for `call` is cached and fresh.
    pub fn cached(&self, call: &Call) -> bool {
        call.key().and_then(|k| self.cache.get(&k)).is_some_and(|(at, _)| at.elapsed() < TTL)
    }

    /// Forgets queued requests nobody waits for any more.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn cancel_queued(&mut self, keep: impl Fn(&Ticket) -> bool) {
        let (lock, _) = &*self.queue;
        let Ok(mut q) = lock.lock() else { return };
        let waiting = &mut self.waiting;
        let inflight = &mut self.inflight;
        q.jobs.retain(|job| {
            let Some((key, tickets)) = waiting.get_mut(&job.id) else { return false };
            tickets.retain(|t| keep(t));
            if tickets.is_empty() {
                if let Some(key) = key {
                    inflight.remove(key);
                }
                waiting.remove(&job.id);
                false
            } else {
                true
            }
        });
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn busy(&self) -> usize {
        self.waiting.len()
    }

    pub fn shutdown(&mut self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        let (lock, wake) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            q.stop = true;
            q.jobs.clear();
        }
        wake.notify_all();
        // Workers may be inside a request with a 20 s timeout: they are
        // not joined, so leaving the app never waits for the network.
        self.workers.clear();
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker(
    queue: &(Mutex<Queue>, Condvar),
    done: &mpsc::Sender<Finished>,
    transport: &dyn Transport,
    session: &Session,
    base: &str,
) {
    // Reading a long answer must not take time from the drawing.
    crate::images::lower_thread_priority();
    loop {
        let job = {
            let (lock, wake) = queue;
            let Ok(mut q) = lock.lock() else { return };
            loop {
                if q.stop {
                    return;
                }
                if let Some(job) = q.jobs.pop_front() {
                    break job;
                }
                q = match wake.wait(q) {
                    Ok(q) => q,
                    Err(_) => return,
                };
            }
        };
        let mut log = Vec::new();
        let answer = run(&job.call, transport, session, base, &mut log);
        if done.send(Finished { id: job.id, answer, log }).is_err() {
            return;
        }
    }
}

/// Sends one request, authorised when `auth`, and logs it.
fn send(
    request: Request,
    auth: bool,
    transport: &dyn Transport,
    session: &Session,
    base: &str,
    log: &mut Vec<String>,
) -> Result<Response, Failure> {
    let mut request = request;
    if auth {
        match session.access(transport, base) {
            Ok(token) => request.bearer = Some(token),
            Err(AuthError::LoggedOut | AuthError::Refused) => {
                log.push(format!("{} {} → not logged in", request.method, sanitize_path(&request.url)));
                return Err(Failure::LoggedOut);
            }
            Err(AuthError::Offline(e)) => {
                log.push(format!("token refresh failed: {e}"));
                return Err(Failure::Offline(e));
            }
        }
    }
    let line = format!("{} {}", request.method, sanitize_path(&request.url));
    match transport.send(&request) {
        Ok(r) => {
            log.push(format!(
                "{line} → {} ({} ms, {} KB)",
                r.status,
                r.elapsed.as_millis(),
                r.body.len().div_ceil(1024)
            ));
            if auth && r.status == 401 {
                session.rejected();
                return Err(Failure::LoggedOut);
            }
            Ok(r)
        }
        Err(e) => {
            log.push(format!("{line} → {e}"));
            Err(Failure::Offline(e.to_string()))
        }
    }
}

/// What a stream is, for the journal: whether its playlist, the one that
/// names and a piece of it can be had, and what is inside. The addresses
/// are not told: they are the user's own.
fn check_playlist(transport: &dyn Transport, url: &str) -> String {
    let mut said = Vec::new();
    let get = |said: &mut Vec<String>, what: &str, url: &str| {
        let answer = transport.send(&Request::get(url.to_owned()));
        let (word, body) = match answer {
            Ok(r) if r.ok() => (format!("{} in {} ms", r.status, r.elapsed.as_millis()), Some(r.body)),
            Ok(r) => (r.status.to_string(), None),
            Err(crate::net::NetError::Timeout) => ("no answer".to_owned(), None),
            Err(_) => ("no connection".to_owned(), None),
        };
        said.push(format!("{what} {word}"));
        body
    };
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
    let address = |l: &&str| !l.is_empty() && !l.starts_with('#');
    let Some(mut list) = get(&mut said, "playlist", url).map(text) else { return said.join(", ") };
    let mut base = url.to_owned();
    if let Some(level) = list.lines().find(|l| l.starts_with("#EXT-X-STREAM-INF")) {
        for name in ["CODECS=\"", "RESOLUTION=", "FRAME-RATE="] {
            let end = if name.ends_with('"') { '"' } else { ',' };
            if let Some((_, value)) = level.split_once(name) {
                said.push(value.split(end).next().unwrap_or("").to_owned());
            }
        }
        let lines = list.lines().map(str::trim).skip_while(|l| !l.starts_with("#EXT-X-STREAM-INF"));
        let Some(inner) = lines.skip(1).find(address) else { return said.join(", ") };
        base = beside(url, inner);
        match get(&mut said, "the one in it", &base) {
            Some(b) => list = text(b),
            None => return said.join(", "),
        }
    }
    let count = |what: &str| list.lines().filter(|l| l.starts_with(what)).count();
    said.push(format!("{} segments", count("#EXTINF")));
    if list.lines().any(|l| l.starts_with("#EXT-X-KEY") && !l.contains("METHOD=NONE")) {
        said.push("encrypted".into());
    }
    for tag in ["#EXT-X-MAP", "#EXT-X-DISCONTINUITY", "#EXT-X-BYTERANGE", "#EXT-X-PART"] {
        if count(tag) > 0 {
            said.push(format!("{} {}", &tag["#EXT-X-".len()..], count(tag)));
        }
    }
    if let Some(piece) = list.lines().map(str::trim).rfind(|l| address(&l))
        && let Some(b) = get(&mut said, "a segment", &beside(&base, piece))
    {
        said.push(describe_segment(&b));
    }
    said.join(", ")
}

/// What a segment is made of.
fn describe_segment(b: &[u8]) -> String {
    let size = b.len() / 1024;
    match b {
        [0x47, ..] if b.get(188) == Some(&0x47) => format!("{size} KB of TS: {}", ts_streams(b)),
        _ if b.len() > 8 && [&b"ftyp"[..], b"styp", b"moof", b"sidx"].contains(&&b[4..8]) => {
            format!("{size} KB of fragmented MP4")
        }
        [b'I', b'D', b'3', ..] => format!("{size} KB of bare audio"),
        _ => format!("{size} KB of something else, {:02x?}", &b[..b.len().min(8)]),
    }
}

/// The streams of an MPEG transport stream: their types, from its tables,
/// and how many packets each has.
fn ts_streams(b: &[u8]) -> String {
    let mut packets: HashMap<u16, usize> = HashMap::new();
    let (mut table, mut kinds, mut clock) = (None, Vec::new(), None);
    let mut scrambled = 0;
    for p in b.as_chunks::<188>().0 {
        let pid = u16::from_be_bytes([p[1], p[2]]) & 0x1fff;
        *packets.entry(pid).or_default() += 1;
        scrambled += usize::from(p[3] & 0xc0 != 0);
        let begins = p[1] & 0x40 != 0;
        let from = if p[3] & 0x20 != 0 { 5 + p[4] as usize } else { 4 };
        if !begins || p[3] & 0x10 == 0 || from + 1 >= 188 || !(pid == 0 || Some(pid) == table) {
            continue;
        }
        // The section after the pointer.
        let s = &p[(from + 1 + p[from] as usize).min(187)..];
        if s.len() < 12 {
            continue;
        }
        let end = (3 + (usize::from(s[1] & 0x0f) << 8 | s[2] as usize)).saturating_sub(4).min(s.len());
        let word = |at: usize| u16::from_be_bytes([s[at], s[at + 1]]);
        if pid == 0 {
            table = (8..end.saturating_sub(3)).step_by(4).find(|&i| word(i) != 0).map(|i| word(i + 2) & 0x1fff);
        } else if kinds.is_empty() {
            clock = Some(word(8) & 0x1fff);
            let mut i = 12 + usize::from(word(10) & 0x0fff);
            while i + 5 <= end {
                kinds.push((s[i], word(i + 1) & 0x1fff));
                i += 5 + usize::from(word(i + 3) & 0x0fff);
            }
        }
    }
    let name = |kind: u8| match kind {
        0x01 | 0x02 => "MPEG-2 video",
        0x03 | 0x04 => "MPEG audio",
        0x0f => "AAC",
        0x11 => "AAC in LATM",
        0x1b => "H.264",
        0x24 => "HEVC",
        0x81 => "AC-3",
        0x87 => "E-AC-3",
        0x15 => "ID3",
        0x86 => "SCTE-35",
        0x06 => "private data",
        _ => "other",
    };
    let of = |pid: &u16| packets.get(pid).copied().unwrap_or(0);
    let mut said: Vec<String> =
        kinds.iter().map(|(k, pid)| format!("{} ({k:#04x}) {} packets", name(*k), of(pid))).collect();
    if said.is_empty() {
        said.push("no program table".into());
    }
    if !kinds.iter().any(|(_, pid)| Some(*pid) == clock) {
        said.push("the clock on its own".into());
    }
    if scrambled > 0 {
        said.push(format!("{scrambled} scrambled"));
    }
    said.join(" + ")
}

/// An address given relative to another.
fn beside(base: &str, to: &str) -> String {
    if to.contains("://") {
        return to.to_owned();
    }
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let host = base.find("://").map_or(0, |i| i + 3);
    let host_end = base[host..].find('/').map_or(base.len(), |i| host + i);
    if to.starts_with('/') {
        format!("{}{to}", &base[..host_end])
    } else {
        let dir = base.rfind('/').filter(|i| *i >= host_end).unwrap_or(host_end);
        format!("{}/{to}", &base[..dir])
    }
}

fn ok(r: Response) -> Result<Response, Failure> {
    if r.ok() { Ok(r) } else { Err(Failure::Http(r.status)) }
}

fn run(call: &Call, transport: &dyn Transport, session: &Session, base: &str, log: &mut Vec<String>) -> Answer {
    let bad = |e: String| Failure::Bad(e);
    let data = match call {
        Call::DeviceCode => {
            let r = ok(send(kinopub::device_code_request(base), false, transport, session, base, log)?)?;
            Data::DeviceCode(kinopub::parse_device_code(&r.body).map_err(bad)?)
        }
        Call::Poll(code) => {
            let r = send(kinopub::poll_request(base, code), false, transport, session, base, log)?;
            Data::Poll(
                kinopub::parse_poll(r.status, &r.body)
                    .map_err(|e| if r.ok() { Failure::Bad(e) } else { Failure::Http(r.status) })?,
            )
        }
        Call::Notify(hardware) => {
            ok(send(kinopub::notify_request(base, hardware), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::Items(query) => {
            let r = ok(send(kinopub::items_request(base, query), true, transport, session, base, log)?)?;
            let page = query.page.unwrap_or(0);
            Data::Page(kinopub::parse_page(&r.body, page, query.perpage.unwrap_or(0)).map_err(bad)?)
        }
        Call::Shortcut { path, kind, page, perpage } => {
            let request = kinopub::shortcut_request(base, path, *kind, *page, *perpage);
            let r = ok(send(request, true, transport, session, base, log)?)?;
            Data::Page(kinopub::parse_page(&r.body, *page, *perpage).map_err(bad)?)
        }
        Call::Watching => {
            // As getWatching: a failed list counts as empty, unless the
            // session is gone or there is no network at all.
            let mut items = Vec::new();
            for serials in [false, true] {
                let r = send(kinopub::watching_request(base, serials), true, transport, session, base, log)?;
                if r.ok() {
                    items.extend(kinopub::parse_watching(&r.body));
                    // Which fields the lists carry (names only): whether a
                    // watched bar for movies is possible (proposal 6).
                    if let Some(fields) = kinopub::first_item_fields(&r.body) {
                        let list = if serials { "serials" } else { "movies" };
                        log.push(format!("watching/{list} item fields: {fields}"));
                    }
                }
            }
            Data::Items(items)
        }
        Call::Meta(id) | Call::Details(id) => {
            let r = ok(send(kinopub::item_request(base, *id), true, transport, session, base, log)?)?;
            Data::Details(Box::new(details::parse_details(&r.body).map_err(bad)?))
        }
        Call::Genres => {
            let r = ok(send(kinopub::genres_request(base), true, transport, session, base, log)?)?;
            Data::Genres(kinopub::parse_genres(&r.body).map_err(bad)?)
        }
        Call::Countries => {
            let r = ok(send(kinopub::countries_request(base), true, transport, session, base, log)?)?;
            Data::Countries(kinopub::parse_countries(&r.body).map_err(bad)?)
        }
        Call::User => {
            let r = ok(send(kinopub::user_request(base), true, transport, session, base, log)?)?;
            Data::User(kinopub::parse_user(&r.body).map_err(bad)?)
        }
        Call::MediaLinks(mid) => {
            let r = ok(send(details::media_links_request(base, mid), true, transport, session, base, log)?)?;
            Data::MediaLinks(details::parse_media_links(&r.body).map_err(bad)?)
        }
        Call::Similar(id) => {
            let r = ok(send(details::similar_request(base, *id), true, transport, session, base, log)?)?;
            Data::Items(details::parse_items(&r.body).map_err(bad)?)
        }
        Call::WatchingSerials => {
            let r = ok(send(kinopub::watching_request(base, true), true, transport, session, base, log)?)?;
            Data::Items(kinopub::parse_watching(&r.body))
        }
        Call::ToggleWatchlist(id) => {
            ok(send(details::toggle_watchlist_request(base, *id), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::Folders => {
            let r = ok(send(details::folders_request(base), true, transport, session, base, log)?)?;
            Data::Folders(details::parse_folders(&r.body).map_err(bad)?)
        }
        Call::ItemFolders(id) => {
            let r = ok(send(details::item_folders_request(base, *id), true, transport, session, base, log)?)?;
            Data::Folders(details::parse_folders(&r.body).map_err(bad)?)
        }
        Call::Bookmark { item, folder, add } => {
            ok(send(details::bookmark_request(base, *item, *folder, *add), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::Progress { id, video, season } => {
            // As getWatchingProgress: a failed answer means "unknown".
            let r = send(details::progress_request(base, *id, *video, *season), true, transport, session, base, log)?;
            Data::Progress(if r.ok() { details::parse_progress(&r.body, *video, *season) } else { None })
        }
        Call::Device => {
            let r = ok(send(details::device_request(base), true, transport, session, base, log)?)?;
            Data::Device(details::parse_device(&r.body).map_err(bad)?)
        }
        Call::DeviceSettings(id, json) => {
            let settings: serde_json::Value = serde_json::from_str(json).map_err(|e| Failure::Bad(e.to_string()))?;
            let request = details::device_settings_request(base, *id, &settings);
            ok(send(request, true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::MarkTime { id, time, video, season } => {
            let request = details::marktime_request(base, *id, *time, *video, *season);
            ok(send(request, true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::ToggleWatched { id, video, season } => {
            // As toggleWatched: the answer is not checked.
            send(details::toggle_watched_request(base, *id, *video, *season), true, transport, session, base, log)?;
            Data::Done
        }
        Call::Subtitles(url) => {
            // A file on KinoPub's servers: no token goes with it.
            let r = ok(send(crate::net::Request::get(url.clone()), false, transport, session, base, log)?)?;
            Data::Cues(subtitles::parse(&r.body))
        }
        Call::History { page } => {
            let r = ok(send(lists::history_request(base, *page, 50), true, transport, session, base, log)?)?;
            Data::History(lists::parse_history(&r.body).map_err(bad)?)
        }
        Call::ClearHistory(id) => {
            ok(send(lists::clear_history_request(base, *id), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::BookmarkItems { folder, page } => {
            let r = ok(send(
                lists::bookmark_items_request(base, *folder, *page, 50),
                true,
                transport,
                session,
                base,
                log,
            )?)?;
            Data::Page(lists::parse_bookmark_items(&r.body, *page, 50).map_err(bad)?)
        }
        Call::CreateFolder(title) => {
            let r = ok(send(lists::create_folder_request(base, title), true, transport, session, base, log)?)?;
            Data::Folder(lists::parse_created_folder(&r.body, title).map_err(bad)?)
        }
        Call::RemoveFolder(folder) => {
            ok(send(lists::remove_folder_request(base, *folder), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::Collections { page } => {
            let r = ok(send(lists::collections_request(base, *page, 40), true, transport, session, base, log)?)?;
            Data::Collections(lists::parse_collections(&r.body).map_err(bad)?)
        }
        Call::CollectionItems(id) => {
            let r = ok(send(lists::collection_items_request(base, *id), true, transport, session, base, log)?)?;
            Data::Items(details::parse_items(&r.body).map_err(bad)?)
        }
        Call::Types => {
            let r = ok(send(lists::types_request(base), true, transport, session, base, log)?)?;
            Data::Types(lists::parse_types(&r.body).map_err(bad)?)
        }
        Call::Search { q, field, kind } => {
            let request = lists::search_request(base, q, *field, kind.as_deref(), 48);
            let r = ok(send(request, true, transport, session, base, log)?)?;
            Data::Items(details::parse_items(&r.body).map_err(bad)?)
        }
        Call::Playlist(url) => {
            log.push(format!("live channel: {}", check_playlist(transport, url)));
            Data::Done
        }
        Call::Tv => {
            let r = ok(send(lists::tv_request(base), true, transport, session, base, log)?)?;
            Data::Channels(lists::parse_channels(&r.body).map_err(bad)?)
        }
    };
    Ok(Arc::new(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinopub::Tokens;
    use crate::session::tests::{Script, answer};

    /// One program: H.264 with the clock, and MPEG audio.
    fn transport_stream() -> Vec<u8> {
        let packet = |pid: u16, section: Option<&[u8]>| {
            let mut p = [0xffu8; 188];
            let begins = if section.is_some() { 0x40 } else { 0 };
            p[..4].copy_from_slice(&[0x47, begins | (pid >> 8) as u8, pid as u8, 0x10]);
            if let Some(s) = section {
                p[4] = 0;
                p[5..5 + s.len()].copy_from_slice(s);
            }
            p
        };
        let programs = [0, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xe1, 0x00, 0, 0, 0, 0];
        let streams = [
            2, 0xb0, 23, 0, 1, 0xc1, 0, 0, 0xe1, 0x01, 0xf0, 0, 0x1b, 0xe1, 0x01, 0xf0, 0, 0x03, 0xe1, 0x02, 0xf0, 0,
            0, 0, 0, 0,
        ];
        let parts =
            [(0, Some(&programs[..])), (0x100, Some(&streams[..])), (0x101, None), (0x101, None), (0x102, None)];
        parts.into_iter().flat_map(|(pid, section)| packet(pid, section)).collect()
    }

    #[test]
    fn a_segment_tells_what_is_in_it() {
        let ts = transport_stream();
        assert_eq!(describe_segment(&ts), "0 KB of TS: H.264 (0x1b) 2 packets + MPEG audio (0x03) 1 packets");
        assert_eq!(describe_segment(b"\0\0\0\x18styp...."), "0 KB of fragmented MP4");
        assert!(describe_segment(b"<html>").contains("something else"));
        // Cut or broken ones do not matter.
        for cut in [0, 1, 188, 189, 300, 500] {
            describe_segment(&ts[..cut]);
        }
        let mut broken = ts.clone();
        for i in (0..broken.len()).filter(|i| i % 188 > 3) {
            broken[i] = 0xff;
        }
        describe_segment(&broken);
        broken[4] = 200;
        describe_segment(&broken);
    }

    #[test]
    fn a_channel_that_does_not_play_is_asked_without_telling_its_address() {
        assert_eq!(beside("https://h/a/b.m3u8?t=1", "c/d.m3u8"), "https://h/a/c/d.m3u8");
        assert_eq!(beside("https://h/a/b.m3u8", "/d.m3u8"), "https://h/d.m3u8");
        assert_eq!(beside("https://h", "d.m3u8"), "https://h/d.m3u8");
        assert_eq!(beside("https://h/a", "https://i/d"), "https://i/d");
        let url = "https://h/secret/index.m3u8?token=xyz";
        let t = Script::new(vec![
            answer(200, "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nlow/list.m3u8\n"),
            answer(200, "#EXTM3U\n#EXTINF:6,\n1.ts\n#EXTINF:6,\n2.ts\n"),
        ]);
        let said = check_playlist(&t, url);
        assert_eq!(said, "playlist 200 in 5 ms, the one in it 200 in 5 ms, 2 segments, a segment no connection");
        assert_eq!(t.seen.lock().unwrap()[1].url, "https://h/secret/low/list.m3u8");
        assert_eq!(check_playlist(&Script::new(vec![answer(403, "")]), url), "playlist 403");
        assert_eq!(check_playlist(&Script::new(vec![]), url), "playlist no connection");
        // The journal's line from a worker: no part of the address.
        let mut log = Vec::new();
        let t = Script::new(vec![answer(404, "")]);
        let _ = run(&Call::Playlist(url.into()), &t, &logged_in(), "https://api", &mut log);
        assert_eq!(log, ["live channel: playlist 404"]);
    }

    fn logged_in() -> Arc<Session> {
        let s = Arc::new(Session::open(None));
        s.set(&Tokens { access: "tok".into(), refresh: "ref".into(), expires_in: 3600 });
        s
    }

    fn wait(api: &mut Api, n: usize) -> Vec<(Ticket, Answer)> {
        let mut out = Vec::new();
        let started = Instant::now();
        while out.len() < n && started.elapsed() < Duration::from_secs(5) {
            out.extend(api.poll());
            std::thread::sleep(Duration::from_millis(2));
        }
        out
    }

    const PAGE: &str = r#"{"items":[{"id":1,"title":"A","posters":{"medium":"m"}}],"pagination":{"current":1,"total":3,"total_items":120,"perpage":48}}"#;

    #[test]
    fn caches_and_shares_requests() {
        let t = Arc::new(Script::new(vec![answer(200, PAGE)]));
        let mut api = Api::new(t.clone(), logged_in(), "https://h".into(), 1);
        let q = Query { kind: Some("movie"), page: Some(1), perpage: Some(48), ..Query::default() };
        api.request(Call::Items(q.clone()), Ticket::Grid { section: 0, page: 1, version: 1 });
        api.request(Call::Items(q.clone()), Ticket::Grid { section: 0, page: 1, version: 2 });
        let got = wait(&mut api, 2);
        assert_eq!(got.len(), 2, "both askers answered");
        assert!(got.iter().all(|(_, a)| matches!(a.as_deref(), Ok(Data::Page(p)) if p.items.len() == 1)));
        // From the cache: no second request.
        api.request(Call::Items(q), Ticket::Grid { section: 0, page: 1, version: 3 });
        assert_eq!(api.poll().len(), 1);
        let seen = t.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].bearer.as_deref(), Some("tok"));
        assert!(api.log.iter().any(|l| l.contains("/v1/items?type&page&perpage → 200")), "{:?}", api.log);
    }

    #[test]
    fn an_invalidated_answer_is_delivered_but_not_cached() {
        let t = Arc::new(Script::new(vec![answer(200, r#"{"items":[]}"#), answer(200, r#"{"items":[]}"#)]));
        let mut api = Api::new(t.clone(), logged_in(), "https://h".into(), 1);
        api.request(Call::Genres, Ticket::Genres);
        api.invalidate("genres");
        assert_eq!(wait(&mut api, 1).len(), 1);
        api.request(Call::Genres, Ticket::Genres);
        assert_eq!(wait(&mut api, 1).len(), 1);
        assert_eq!(t.seen.lock().unwrap().len(), 2, "asked again: the first answer was not cached");
    }

    #[test]
    fn a_rejected_token_ends_the_session() {
        let t = Arc::new(Script::new(vec![answer(401, "{}")]));
        let session = logged_in();
        let mut api = Api::new(t, Arc::clone(&session), "https://h".into(), 1);
        api.request(Call::User, Ticket::User);
        let got = wait(&mut api, 1);
        assert_eq!(got[0].1, Err(Failure::LoggedOut));
        assert!(api.logged_out && !session.logged_in());
    }

    #[test]
    fn no_network_is_offline_and_logged_without_details() {
        let t = Arc::new(Script::new(vec![Err(crate::net::NetError::Timeout)]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        api.request(Call::Meta(4242), Ticket::Meta { id: 4242 });
        let got = wait(&mut api, 1);
        assert!(matches!(&got[0].1, Err(Failure::Offline(_))));
        assert!(api.log.iter().all(|l| !l.contains("4242")), "{:?}", api.log);
    }

    #[test]
    fn device_login_needs_no_session() {
        let t = Arc::new(Script::new(vec![
            answer(200, r#"{"code":"c","user_code":"U1","verification_uri":"v","expires_in":300,"interval":5}"#),
            answer(400, r#"{"error":"authorization_pending"}"#),
        ]));
        let mut api = Api::new(t.clone(), Arc::new(Session::open(None)), "https://h".into(), 1);
        api.request(Call::DeviceCode, Ticket::DeviceCode);
        api.request(Call::Poll("c".into()), Ticket::Poll);
        let got = wait(&mut api, 2);
        assert!(matches!(got[0].1.as_deref(), Ok(Data::DeviceCode(c)) if c.user_code == "U1"));
        assert!(matches!(got[1].1.as_deref(), Ok(Data::Poll(Poll::Pending))));
        assert!(t.seen.lock().unwrap().iter().all(|r| r.bearer.is_none()));
    }

    #[test]
    fn queued_requests_nobody_wants_are_cancelled() {
        // No workers can take jobs while the only one is stopped below.
        let t = Arc::new(Script::new(vec![]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        {
            let (lock, _) = &*api.queue;
            lock.lock().unwrap().stop = true;
        }
        std::thread::sleep(Duration::from_millis(20));
        api.request(Call::Meta(1), Ticket::Meta { id: 1 });
        api.request(Call::Genres, Ticket::Genres);
        api.cancel_queued(|t| !matches!(t, Ticket::Meta { .. }));
        assert_eq!(api.busy(), 1);
        let (lock, _) = &*api.queue;
        assert_eq!(lock.lock().unwrap().jobs.len(), 1);
    }
}
