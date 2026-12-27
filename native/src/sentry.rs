//! Crashes and errors of the app go to its owner's Sentry project, and so
//! does a report that somebody sends by hand (native/SPEC.md, section 8; the
//! owner's wish of 22 Dec 2026). The project's address, its DSN, is given to
//! the build (`KPUPPY_SENTRY_DSN`); without it nothing is ever sent.
//!
//! What goes out is the place of the error, the TV's model, the versions
//! and lines of the journal, which are cleaned when they are written and
//! once more here: no account, no titles, no searches, no addresses, and
//! nothing by which a TV could be known again.
//!
//! Errors alone do not tell whether the app works for anybody, so each
//! version also says once that a film plays (the owner's wish of 26 Dec
//! 2026): the TV's model, the versions of webOS and the app, and that is all.
//!
//! It is a few lines of JSON for Sentry's envelope endpoint, not Sentry's
//! library: <https://develop.sentry.dev/sdk/data-model/envelopes/>.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::journal::sanitize;
use crate::net::{Body, Http, Request, Transport};

/// The project's address, if the build was given one.
pub const DSN: &str = match option_env!("KPUPPY_SENTRY_DSN") {
    Some(dsn) => dsn,
    None => "",
};
/// What is not sent yet: of a crash found at the start, or an error told of
/// without a network.
pub const KEPT_FILE: &str = "unsent-event";
/// The version that has told of a film that plays.
pub const PLAYED_FILE: &str = "film-played";
/// The last line of a run that has told of its end itself.
pub const TOLD: &str = "told of its end";
/// Lines of the journal that go with an event, and how many of them may be
/// about slow frames: those come every two seconds and leave no room for what
/// happened (36 of 80 from a viewer's TV, 26 Dec 2026).
const LINES: usize = 80;
const SLOW_LINES: usize = 8;
/// A run this short may have ended at once, and this one may too: its crash
/// is told of before anything else, s.
const SHORT_RUN: f64 = 15.0;

/// An answer is waited for so long; where the app waits for it, shorter.
const PATIENCE: Duration = Duration::from_secs(15);
const AT_ONCE: Duration = Duration::from_secs(4);
/// What is kept goes once the first pages have loaded, s.
const AFTER_START: f64 = 8.0;
/// A report that does not go is sent again after so long: somebody waits
/// for its number.
const REPORT_AGAIN: [Duration; 2] =
    if cfg!(test) { [Duration::ZERO; 2] } else { [Duration::from_secs(1), Duration::from_secs(4)] };
/// Errors told of in one run: the first ones say enough.
const TROUBLES: usize = 3;

/// Where a project takes events, by its DSN: `https://<key>@<host>/<project>`.
fn address(dsn: &str) -> Option<String> {
    let (key, place) = dsn.trim().strip_prefix("https://")?.split_once('@')?;
    let (host, project) = place.trim_end_matches('/').rsplit_once('/')?;
    let fits = |t: &str, more: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
    (fits(key, "") && fits(host, ".-/:") && fits(project, "")).then(|| {
        let client = concat!("kpuppy-native%2F", env!("CARGO_PKG_VERSION"));
        format!("https://{host}/api/{project}/envelope/?sentry_version=7&sentry_client={client}&sentry_key={key}")
    })
}

/// What is told with every event: the TV and the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub version: String,
    /// The commit.
    pub build: String,
    pub test: bool,
    /// "5.4.1".
    pub webos: String,
    /// "OLED55GX3LA" and "04.40.10", once the TV has told them.
    pub model: String,
    pub firmware: String,
    pub language: &'static str,
}

/// Lines of a run's journal, and when the run began (Unix seconds).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub lines: Vec<String>,
    pub began: f64,
}

impl About {
    fn environment(&self) -> &'static str {
        if self.test { "test" } else { "production" }
    }
}

impl Run {
    /// The end of a journal that began then.
    pub fn end(lines: impl DoubleEndedIterator<Item = String>, began: f64) -> Run {
        let mut slow = 0;
        let mut told = |line: &String| {
            let is_slow = line.contains(" slow frame(s)");
            slow += usize::from(is_slow);
            !is_slow || slow <= SLOW_LINES
        };
        let mut lines: Vec<String> = lines.rev().filter(|l| told(l)).take(LINES).collect();
        lines.reverse();
        Run { lines, began }
    }

    /// Its length by the last line, s.
    pub fn length(&self) -> f64 {
        self.lines.iter().rev().find_map(|l| parts(l)).map_or(0.0, |p| p.0)
    }
}

/// When a line of the journal was written, in seconds of its run, what kind
/// it is and what it says.
fn parts(line: &str) -> Option<(f64, &str, &str)> {
    let (time, rest) = line.trim_start().split_once(' ')?;
    let (kind, text) = rest.trim_start().split_once(' ').unwrap_or((rest, ""));
    Some((time.parse().ok()?, kind, text.trim_start()))
}

/// Without numbers: the same error of two TVs is one.
fn without_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

fn release(version: &str) -> String {
    format!("com.kpuppy.native@{version}")
}

/// Said to be nowhere: otherwise Sentry notes the country and the town of the
/// address it came from (seen on 22 Dec 2026; an empty address or
/// `infer_ip: never` do not prevent it).
fn nowhere() -> Value {
    json!({"geo": {}})
}

fn enclosed(id: &str, event: &Value) -> String {
    let event = event.to_string();
    format!("{{\"event_id\":\"{id}\"}}\n{{\"type\":\"event\",\"length\":{}}}\n{event}\n", event.len())
}

/// A film plays on this TV.
fn played(about: &About, id: &str, now: u64) -> String {
    let what = "A film plays";
    let event = json!({
        "event_id": id,
        "timestamp": now,
        "platform": "native",
        "level": "info",
        "release": release(&about.version),
        "environment": about.environment(),
        "fingerprint": [what],
        "user": nowhere(),
        "tags": {"model": about.model, "webos": about.webos},
        "logentry": {"formatted": what},
    });
    enclosed(id, &event)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// "fatal", "error" or "info".
    level: &'static str,
    kind: &'static str,
    text: String,
    /// Events of one kind with the same mark are one issue.
    mark: String,
    /// The version it happened in.
    version: String,
    run: Run,
    /// A report's number and text.
    report: Option<(String, String)>,
}

impl Event {
    /// How a run ended, by the line of its journal that tells it.
    pub fn crash(cause: &str, version: &str, run: Run) -> Event {
        // Up to 0.5.0 a signal had no time: "? fatal signal 11".
        let cause = cause.trim().replacen('?', "0", usize::from(cause.trim().starts_with('?')));
        let (kind, text) = match parts(&cause).map_or(("", cause.as_str()), |p| (p.1, p.2)) {
            ("panic", text) => ("Panic", text.trim_start_matches("at ").to_owned()),
            (_, text) if !text.starts_with("signal ") => return Event::end(text, version, run),
            (_, text) => {
                let text = text.trim_start_matches("signal ");
                let (number, place) = text.split_once(' ').unwrap_or((text, ""));
                let kind = match number {
                    "4" => "SIGILL",
                    "6" => "SIGABRT",
                    "7" => "SIGBUS",
                    "8" => "SIGFPE",
                    "11" => "SIGSEGV",
                    _ => "Signal",
                };
                (kind, if place.is_empty() { text.to_owned() } else { place.to_owned() })
            }
        };
        // The place without what was said there; a library without the
        // address in it.
        let mark = if kind == "Panic" { text.split(": ").next() } else { text.split(" at ").next() };
        let mark = mark.unwrap_or("").to_owned();
        Event { level: "fatal", kind, text, mark, version: version.to_owned(), run, report: None }
    }

    /// The app cannot start.
    pub fn end(why: &str, version: &str, run: Run) -> Event {
        Event { level: "fatal", kind: "Start", ..Event::error("Start", why, version, run) }
    }

    /// An error the app goes on after.
    pub fn error(kind: &'static str, text: &str, version: &str, run: Run) -> Event {
        let mark = without_numbers(text);
        Event { level: "error", kind, text: text.to_owned(), mark, version: version.to_owned(), run, report: None }
    }

    /// A report sent by hand: its number and what is in it.
    pub fn report(id: &str, contents: String, version: &str, run: Run) -> Event {
        let text = format!("Report {id}");
        Event {
            level: "info",
            kind: "Report",
            mark: text.clone(),
            text,
            version: version.to_owned(),
            run,
            report: Some((id.to_owned(), contents)),
        }
    }

    /// The run ended as soon as it began, and so may the next.
    pub fn soon(&self) -> bool {
        self.run.length() < SHORT_RUN
    }

    fn envelope(&self, about: &About, id: &str, now: u64) -> String {
        let crumbs: Vec<Value> = self
            .run
            .lines
            .iter()
            .filter_map(|l| parts(l))
            .map(|(time, kind, text)| {
                let level = match kind {
                    "warn" => "warning",
                    "panic" | "fatal" => "fatal",
                    _ => "info",
                };
                json!({"timestamp": self.run.began + time, "category": kind, "message": sanitize(text), "level": level})
            })
            .collect();
        let ended = self.run.began + self.run.length();
        let text = sanitize(&self.text);
        let mut event = json!({
            "event_id": id,
            "timestamp": if self.level == "fatal" && ended > 0.0 { ended } else { now as f64 },
            "platform": "native",
            "level": self.level,
            "release": release(&self.version),
            "environment": about.environment(),
            "fingerprint": [self.kind, sanitize(&self.mark)],
            "user": nowhere(),
            "tags": {
                "model": about.model,
                "webos": about.webos,
                "firmware": about.firmware,
                "language": about.language,
            },
            "contexts": {
                "os": {"type": "os", "name": "webOS", "version": about.webos, "build": about.firmware},
                "device": {"type": "device", "brand": "LG", "model": about.model, "arch": std::env::consts::ARCH},
            },
            "breadcrumbs": {"values": crumbs},
        });
        if self.version == about.version {
            event["dist"] = json!(about.build);
        }
        if self.report.is_some() {
            event["logentry"] = json!({"formatted": text});
        } else {
            event["exception"] = json!({"values": [{"type": self.kind, "value": text}]});
        }
        let mut out = enclosed(id, &event);
        if let Some((number, contents)) = &self.report {
            let head = json!({
                "type": "attachment",
                "length": contents.len(),
                "filename": format!("report-{number}.txt"),
                "content_type": "text/plain",
            });
            out.push_str(&format!("{head}\n{contents}\n"));
        }
        out
    }
}

/// 32 digits that no other event has.
fn new_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_err() {
        let moment = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        bytes = (moment ^ (u128::from(std::process::id()) << 96)).to_le_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Why it did not go, and whether it may go later.
struct Not {
    why: String,
    later: bool,
}

fn post(http: &dyn Transport, address: &str, envelope: String) -> Result<(), Not> {
    let body = Body::Other("application/x-sentry-envelope", envelope);
    match http.send(&Request::post(address.to_owned(), body)) {
        Ok(r) if r.ok() => Ok(()),
        // Too many at once, or something of theirs; else it is of no use.
        Ok(r) => Err(Not { why: format!("HTTP {}", r.status), later: r.status == 429 || r.status >= 500 }),
        Err(e) => Err(Not { why: e.to_string(), later: true }),
    }
}

fn keep(dir: Option<&Path>, envelope: &str) {
    if let Some(dir) = dir {
        crate::app::write_private(dir, KEPT_FILE, envelope.as_bytes());
    }
}

fn internet(patience: Duration) -> Http {
    Http::within(patience, crate::people::USER_AGENT.to_owned())
}

/// Knows where to and whether it may.
#[derive(Clone, Debug, Default)]
pub struct Teller {
    address: Option<String>,
    pub about: About,
    /// «Tell of crashes» in the settings.
    pub on: bool,
    dir: Option<PathBuf>,
}

impl Teller {
    pub fn new(dsn: &str, about: About, on: bool, dir: Option<PathBuf>) -> Teller {
        Teller { address: address(dsn), about, on, dir }
    }

    /// Whether the build knows where to send anything.
    pub fn works(&self) -> bool {
        self.address.is_some()
    }

    fn envelope(&self, event: &Event) -> String {
        event.envelope(&self.about, &new_id(), crate::probe::unix_now())
    }

    /// Tells it while the app waits, a few seconds at most, or keeps it for
    /// the next run. False: it may not be told.
    pub fn tell(&self, event: &Event) -> bool {
        self.tell_by(&internet(AT_ONCE), event)
    }

    fn tell_by(&self, http: &dyn Transport, event: &Event) -> bool {
        let Some(address) = self.address.as_ref().filter(|_| self.on) else { return false };
        let envelope = self.envelope(event);
        if post(http, address, envelope.clone()).is_err_and(|not| not.later) {
            keep(self.dir.as_deref(), &envelope);
        }
        true
    }
}

/// For the thread that sends.
enum Parcel {
    /// What an earlier run, or the start of this one, has kept.
    Kept,
    Error(String),
    /// A report's number and envelope.
    Report(String, String),
    /// A film plays: the envelope and the version that says so.
    Played(String, String),
}

/// How a report sent by hand is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sending {
    /// This build has nowhere to send it: it is shown only.
    #[default]
    Nowhere,
    Going,
    Sent,
    Failed,
}

/// Sends on a thread of its own, which starts with the first thing to send.
#[derive(Default)]
pub struct Telling {
    pub teller: Teller,
    http: Option<Arc<dyn Transport>>,
    parcels: Option<Sender<Parcel>>,
    gone: Option<Receiver<(Option<String>, bool, String)>>,
    /// Something is kept from before.
    kept: bool,
    /// Errors told of in this run.
    troubles: Vec<String>,
    /// That a film plays was told in this run, or by an earlier one.
    played: bool,
    /// For the journal.
    pub log: Vec<String>,
}

impl Telling {
    /// `http`: a stand-in for tests.
    pub fn new(teller: Teller, http: Option<Arc<dyn Transport>>) -> Telling {
        let file = teller.dir.as_ref().map(|d| d.join(KEPT_FILE)).filter(|f| f.exists());
        if !(teller.on && teller.works())
            && let Some(file) = &file
        {
            let _ = std::fs::remove_file(file);
        }
        let kept = file.is_some_and(|f| f.exists());
        Telling { teller, http, kept, ..Telling::default() }
    }

    /// How the last run ended: told once this one has started.
    pub fn crashed(&mut self, event: &Event) {
        if self.teller.on && self.teller.works() {
            keep(self.teller.dir.as_deref(), &self.teller.envelope(event));
            self.kept = self.teller.dir.is_some();
        }
    }

    /// An error the app goes on after: each kind once in a run, and only the
    /// first few.
    pub fn error(&mut self, event: &Event) {
        let mark = format!("{} {}", event.kind, event.mark);
        if self.teller.on && self.teller.works() && self.troubles.len() < TROUBLES && !self.troubles.contains(&mark) {
            self.troubles.push(mark);
            let envelope = self.teller.envelope(event);
            self.send(Parcel::Error(envelope));
        }
    }

    /// A report somebody sends: whatever the settings say of crashes.
    pub fn report(&mut self, id: &str, event: &Event) -> Sending {
        if !self.teller.works() {
            return Sending::Nowhere;
        }
        let envelope = self.teller.envelope(event);
        self.send(Parcel::Report(id.to_owned(), envelope));
        Sending::Going
    }

    /// A film plays here. Each version tells it once, at its first film; if
    /// that does not go, the next run tries again.
    pub fn plays(&mut self) {
        if self.played || !(self.teller.on && self.teller.works()) {
            return;
        }
        self.played = true;
        // Without a data folder every run would tell it anew.
        let Some(file) = self.teller.dir.as_ref().map(|d| d.join(PLAYED_FILE)) else { return };
        let version = self.teller.about.version.clone();
        if std::fs::read_to_string(file).is_ok_and(|told| told == version) {
            return;
        }
        let envelope = played(&self.teller.about, &new_id(), crate::probe::unix_now());
        self.send(Parcel::Played(envelope, version));
    }

    fn send(&mut self, parcel: Parcel) {
        if self.parcels.is_none() {
            let (Some(address), dir) = (self.teller.address.clone(), self.teller.dir.clone()) else { return };
            let http = self.http.clone().unwrap_or_else(|| Arc::new(internet(PATIENCE)));
            let (parcels, take) = channel();
            let (tell, gone) = channel();
            let thread = std::thread::Builder::new().name("kpuppy-telling".into()).spawn(move || {
                crate::images::lower_thread_priority();
                for parcel in take {
                    if tell.send(deliver(&*http, &address, dir.as_deref(), parcel)).is_err() {
                        break;
                    }
                }
            });
            if thread.is_ok() {
                (self.parcels, self.gone) = (Some(parcels), Some(gone));
            }
        }
        if let Some(parcels) = &self.parcels {
            let _ = parcels.send(parcel);
        }
    }

    /// Sends what is kept when its time has come; the reports that went, or
    /// did not, since the last call.
    pub fn update(&mut self, now: f64) -> Vec<(String, Sending)> {
        if self.kept && now >= AFTER_START {
            self.kept = false;
            if self.teller.on {
                self.send(Parcel::Kept);
            }
        }
        let mut out = Vec::new();
        for (report, went, note) in self.gone.iter().flat_map(Receiver::try_iter) {
            self.log.push(note);
            out.extend(report.map(|id| (id, if went { Sending::Sent } else { Sending::Failed })));
        }
        out
    }
}

/// Which report it was, whether it went, and a line for the journal.
fn deliver(http: &dyn Transport, address: &str, dir: Option<&Path>, parcel: Parcel) -> (Option<String>, bool, String) {
    let begun = Instant::now();
    let file = dir.map(|d| d.join(KEPT_FILE));
    let (what, report, result) = match parcel {
        Parcel::Kept => {
            let envelope = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
            let result = post(http, address, envelope);
            if let Some(file) = file.filter(|_| !result.as_ref().is_err_and(|not| not.later)) {
                let _ = std::fs::remove_file(file);
            }
            ("an error of an earlier run", None, result)
        }
        Parcel::Error(envelope) => {
            let result = post(http, address, envelope.clone());
            // One that waits already says more than this one.
            if result.as_ref().is_err_and(|not| not.later) && file.is_some_and(|f| !f.exists()) {
                keep(dir, &envelope);
            }
            ("an error", None, result)
        }
        Parcel::Report(id, envelope) => {
            let mut result = post(http, address, envelope.clone());
            for wait in REPORT_AGAIN {
                if !result.as_ref().is_err_and(|not| not.later) {
                    break;
                }
                std::thread::sleep(wait);
                result = post(http, address, envelope.clone());
            }
            ("a report", Some(id), result)
        }
        Parcel::Played(envelope, version) => {
            let result = post(http, address, envelope);
            if let Some(dir) = dir.filter(|_| !result.as_ref().is_err_and(|not| not.later)) {
                crate::app::write_private(dir, PLAYED_FILE, version.as_bytes());
            }
            ("that a film plays", None, result)
        }
    };
    let how = result.as_ref().map_or_else(|not| format!("was not sent: {}", not.why), |()| "was sent".to_owned());
    (report, result.is_ok(), format!("{what} {how} ({} ms)", begun.elapsed().as_millis()))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::net::{NetError, Response};

    /// Takes everything, or answers `status`; 0: no network.
    struct Post {
        status: u16,
        sent: Mutex<Vec<Request>>,
    }

    impl Post {
        fn new(status: u16) -> Arc<Post> {
            Arc::new(Post { status, sent: Mutex::default() })
        }

        fn events(&self) -> Vec<Value> {
            let sent = self.sent.lock().unwrap();
            sent.iter()
                .map(|r| {
                    let Some(Body::Other("application/x-sentry-envelope", text)) = &r.body else { panic!("{r:?}") };
                    serde_json::from_str(text.lines().nth(2).unwrap()).unwrap()
                })
                .collect()
        }
    }

    impl Transport for Post {
        fn send(&self, request: &Request) -> Result<Response, NetError> {
            self.sent.lock().unwrap().push(request.clone());
            match self.status {
                0 => Err(NetError::Timeout),
                status => Ok(Response { status, body: Vec::new(), elapsed: Duration::ZERO }),
            }
        }
    }

    const PLACE: &str = "https://0a1b2c@o1.ingest.de.sentry.io/77";

    fn about() -> About {
        About {
            version: "0.6.0".into(),
            build: "abc1234".into(),
            webos: "5.4.1".into(),
            model: "OLED55GX3LA".into(),
            ..About::default()
        }
    }

    fn run() -> Run {
        let lines = [
            "    0.004 info  start com.kpuppy.native 0.6.0",
            "   61.250 net   GET https://api.example.com/v1/items/77?q=слово → 200",
            "   62.000 warn  2 slow frame(s)",
        ];
        Run { lines: lines.map(str::to_owned).to_vec(), began: 1_000_000.0 }
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kpuppy-sentry-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// With the project's address in `KPUPPY_SENTRY_DSN`: a release goes out
    /// only if a report and the word of a film get through
    /// (native-release.yml).
    #[test]
    #[ignore = "sends a report to the real Sentry"]
    fn the_real_project_takes_a_report() {
        let dsn = std::env::var("KPUPPY_SENTRY_DSN").expect("KPUPPY_SENTRY_DSN");
        let version = env!("CARGO_PKG_VERSION");
        let about = About { version: version.into(), test: true, ..about() };
        let dir = folder("real");
        let mut t = Telling::new(Teller::new(&dsn, about, true, Some(dir.clone())), None);
        let run = Run { began: crate::probe::unix_now() as f64 - 62.0, ..run() };
        let contents = format!("## Summary\nSent while {version} was built, to see that reports arrive.");
        assert_eq!(t.report("CHECK", &Event::report("CHECK", contents, version, run)), Sending::Going);
        t.plays();
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(500));
            t.update(1.0);
            if t.log.len() == 2 {
                break;
            }
        }
        let _ = std::fs::remove_dir_all(dir);
        assert!(t.log.len() == 2 && t.log.iter().all(|l| l.contains(" was sent (")), "{:?}", t.log);
    }

    /// What came back, once it is there.
    fn wait(t: &mut Telling, now: f64) -> Vec<(String, Sending)> {
        for _ in 0..200 {
            let news = t.update(now);
            if !t.log.is_empty() {
                return news;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing was sent");
    }

    #[test]
    fn a_project_s_address_says_where_events_go() {
        let to = address(PLACE).unwrap();
        assert!(to.starts_with("https://o1.ingest.de.sentry.io/api/77/envelope/?sentry_version=7&"), "{to}");
        assert!(to.ends_with("&sentry_key=0a1b2c"), "{to}");
        for wrong in ["", "http://a@b/1", "https://b/1", "https://a@b", "https://a@b/1?x=2", "https://a b@c/1"] {
            assert_eq!(address(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_end_of_a_run_is_told_by_its_place() {
        let end = |cause: &str| {
            let e = Event::crash(cause, "0.6.0", Run::default());
            (e.kind, e.text, e.mark)
        };
        let own = |a: &'static str, b: &str, c: &str| (a, b.to_owned(), c.to_owned());
        assert_eq!(
            end("12.345 panic at src/ui.rs:10: index 5 of 4: no"),
            own("Panic", "src/ui.rs:10: index 5 of 4: no", "src/ui.rs:10")
        );
        assert_eq!(
            end("4521.250 fatal signal 11 in libGLESv2.so.2 at 0x1a2b from kpuppy-native at 0x3c4d touching 0x0"),
            own(
                "SIGSEGV",
                "in libGLESv2.so.2 at 0x1a2b from kpuppy-native at 0x3c4d touching 0x0",
                "in libGLESv2.so.2"
            )
        );
        // Of versions up to 0.5.0.
        assert_eq!(end("? fatal signal 6"), own("SIGABRT", "6", "6"));
        assert_eq!(
            end("0.120 fatal SDL_Init: 7 displays"),
            own("Start", "SDL_Init: 7 displays", "SDL_Init: # displays")
        );
    }

    #[test]
    fn slow_frames_do_not_crowd_out_what_happened() {
        let line = |n: u32| match n % 2 {
            0 => format!("{n:9.3} play  event {n}"),
            _ => format!("{n:9.3} warn  31 slow frame(s), worst 34 ms (swap 30 · wait 2 ms)"),
        };
        let run = Run::end((0..300).map(line), 5.0);
        let slow = run.lines.iter().filter(|l| l.contains("slow")).count();
        assert_eq!((run.lines.len(), slow, run.length()), (LINES, SLOW_LINES, 299.0));
        assert!(run.lines[0].ends_with("event 156") && run.lines[LINES - 1] == line(299), "{:?}", run.lines[0]);
        assert_eq!(Run::end(["a".to_owned(), "b".to_owned()].into_iter(), 0.0).lines, ["a", "b"]);
    }

    #[test]
    fn an_event_holds_what_is_told_and_nothing_else() {
        let event = Event::error("Player", "cannot play https://cdn.example.com/film/77.m3u8", "0.6.0", run());
        let text = event.envelope(&about(), "0123", 1_000_100);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!((lines.len(), lines[0]), (3, r#"{"event_id":"0123"}"#));
        let head: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!((head["type"].as_str(), head["length"].as_u64()), (Some("event"), Some(lines[2].len() as u64)));
        let v: Value = serde_json::from_str(lines[2]).unwrap();
        assert_eq!(v["exception"]["values"][0]["value"], "cannot play https://cdn.example.com/…");
        assert_eq!((v["release"].as_str(), v["dist"].as_str()), (Some("com.kpuppy.native@0.6.0"), Some("abc1234")));
        assert_eq!((v["timestamp"].as_f64(), v["tags"]["model"].as_str()), (Some(1_000_100.0), Some("OLED55GX3LA")));
        let crumbs = v["breadcrumbs"]["values"].as_array().unwrap();
        assert_eq!(crumbs[1]["timestamp"], 1_000_061.25);
        assert_eq!(crumbs[1]["message"], "GET https://api.example.com/… → 200");
        assert_eq!((crumbs[2]["level"].as_str(), crumbs.len()), (Some("warning"), 3));
        // Nobody and no TV in particular.
        let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        keys.sort();
        let told = "breadcrumbs contexts dist environment event_id exception fingerprint level platform release tags \
                    timestamp user";
        assert_eq!(keys, told.split_whitespace().collect::<Vec<_>>());
        assert_eq!(v["user"], json!({"geo": {}}));
        assert!(!text.contains("слово") && !text.contains("items") && !text.contains("m3u8"));
        // The commit is this version's; a crash is told at its own time.
        let old = Event::crash("62.1 panic at src/a.rs:1: x", "0.5.0", run()).envelope(&about(), "0123", 1_000_100);
        let v: Value = serde_json::from_str(old.lines().nth(2).unwrap()).unwrap();
        assert_eq!((&v["dist"], v["timestamp"].as_f64()), (&Value::Null, Some(1_000_062.0)));
        assert_ne!(new_id(), new_id());
        assert_eq!(new_id().len(), 32);
    }

    #[test]
    fn a_crash_waits_for_the_network() {
        let dir = folder("crash");
        let crash = Event::crash("62.1 panic at src/a.rs:1: x", "0.5.0", run());
        assert!(!crash.soon());
        // No network: it stays for the next run.
        let teller = Teller::new(PLACE, about(), true, Some(dir.clone()));
        let nobody = Post::new(0);
        let mut t = Telling::new(teller.clone(), Some(nobody.clone()));
        t.crashed(&crash);
        assert!(t.update(1.0).is_empty() && nobody.sent.lock().unwrap().is_empty(), "the pages come first");
        wait(&mut t, 9.0);
        assert!(dir.join(KEPT_FILE).exists());
        // The next one sends it.
        let sentry = Post::new(200);
        let mut t = Telling::new(teller.clone(), Some(sentry.clone()));
        wait(&mut t, 9.0);
        assert_eq!(sentry.events()[0]["exception"]["values"][0]["type"], "Panic");
        assert!(!dir.join(KEPT_FILE).exists() && t.log[0].contains("was sent"), "{:?}", t.log);
        // What they do not want is not sent for ever.
        let refused = Post::new(400);
        let mut t = Telling::new(teller.clone(), Some(refused));
        t.crashed(&crash);
        wait(&mut t, 9.0);
        assert!(!dir.join(KEPT_FILE).exists());
        // Told while the app waits: the same.
        assert!(teller.tell_by(&*Post::new(0), &crash) && dir.join(KEPT_FILE).exists());
        // Switched off: nothing, and nothing is kept.
        let off = Teller { on: false, ..teller };
        let mut t = Telling::new(off.clone(), Some(sentry.clone()));
        t.crashed(&crash);
        t.error(&crash);
        t.update(9.0);
        assert!(t.parcels.is_none() && !dir.join(KEPT_FILE).exists());
        assert!(!off.tell_by(&*sentry, &crash) && sentry.events().len() == 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn errors_are_told_once_and_not_without_end() {
        let sentry = Post::new(200);
        let mut t = Telling::new(Teller::new(PLACE, about(), true, None), Some(sentry.clone()));
        for what in ["refused 404", "refused 500", "a", "b", "c"] {
            t.error(&Event::error("Player", what, "0.6.0", run()));
        }
        for _ in 0..200 {
            t.update(1.0);
            if t.log.len() == 3 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let told: Vec<String> =
            sentry.events().iter().map(|e| e["exception"]["values"][0]["value"].as_str().unwrap().into()).collect();
        assert_eq!(told, ["refused 404", "a", "b"]);
    }

    #[test]
    fn each_version_tells_once_that_a_film_plays() {
        let dir = folder("played");
        let teller = Teller::new(PLACE, about(), true, Some(dir.clone()));
        let run = |teller: &Teller, sentry: &Arc<Post>| {
            let mut t = Telling::new(teller.clone(), Some(sentry.clone()));
            // Once a frame while it goes on.
            t.plays();
            t.plays();
            if t.parcels.is_some() {
                wait(&mut t, 1.0);
            }
            t.log
        };
        // Switched off: nothing, and nothing is noted.
        let sentry = Post::new(200);
        let off = Teller { on: false, ..teller.clone() };
        assert!(run(&off, &sentry).is_empty() && !dir.join(PLAYED_FILE).exists());
        // No network: the next run tries again.
        assert!(run(&teller, &Post::new(0))[0].starts_with("that a film plays was not sent"));
        assert!(!dir.join(PLAYED_FILE).exists() && !dir.join(KEPT_FILE).exists());
        assert!(run(&teller, &sentry)[0].starts_with("that a film plays was sent"));
        assert!(run(&teller, &sentry).is_empty(), "told already");
        // The model, the versions, and nothing else.
        let told = sentry.events();
        let mut v = told[0].clone();
        assert_eq!(told.len(), 1);
        for of_the_moment in ["event_id", "timestamp"] {
            v.as_object_mut().unwrap().remove(of_the_moment);
        }
        let all = json!({
            "platform": "native",
            "level": "info",
            "release": "com.kpuppy.native@0.6.0",
            "environment": "production",
            "fingerprint": ["A film plays"],
            "user": {"geo": {}},
            "tags": {"model": "OLED55GX3LA", "webos": "5.4.1"},
            "logentry": {"formatted": "A film plays"},
        });
        assert_eq!(v, all);
        // The next version tells it again; what they do not want goes once.
        let next = Teller { about: About { version: "0.6.1".into(), ..about() }, ..teller.clone() };
        let refused = Post::new(400);
        assert_eq!((run(&next, &refused).len(), run(&next, &refused).len()), (1, 0));
        // Nowhere to note it: rather not at all than with every run.
        assert!(run(&Teller { dir: None, ..teller }, &sentry).is_empty());
        assert_eq!(sentry.events().len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_report_goes_whatever_is_said_of_crashes() {
        let sentry = Post::new(200);
        let report = Event::report("7K2M9Q", "## Summary\nuptime 5 s".into(), "0.6.0", run());
        let mut t = Telling::new(Teller::new(PLACE, about(), false, None), Some(sentry.clone()));
        assert_eq!(t.report("7K2M9Q", &report), Sending::Going);
        assert_eq!(wait(&mut t, 1.0), [("7K2M9Q".to_owned(), Sending::Sent)]);
        assert_eq!(sentry.events()[0]["logentry"]["formatted"], "Report 7K2M9Q");
        let Some(Body::Other(_, text)) = sentry.sent.lock().unwrap()[0].body.clone() else { panic!() };
        let head: Value = serde_json::from_str(text.lines().nth(3).unwrap()).unwrap();
        assert_eq!((head["filename"].as_str(), head["length"].as_u64()), (Some("report-7K2M9Q.txt"), Some(21)));
        assert!(text.ends_with("## Summary\nuptime 5 s\n"));
        // Without a network it is tried a few times; what is no good, once.
        for (status, times) in [(0, 3), (400, 1)] {
            let nobody = Post::new(status);
            let mut t = Telling::new(Teller::new(PLACE, about(), true, None), Some(nobody.clone()));
            t.report("7K2M9Q", &report);
            assert_eq!(wait(&mut t, 1.0), [("7K2M9Q".to_owned(), Sending::Failed)]);
            assert_eq!(nobody.events().len(), times);
        }
        // A build without an address.
        let mut t = Telling::new(Teller::new("", about(), true, None), None);
        assert_eq!(t.report("7K2M9Q", &report), Sending::Nowhere);
    }
}
