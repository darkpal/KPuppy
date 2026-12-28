//! Is there a newer version? Once a day the app reads the list that Homebrew
//! Channel reads (homebrew/apps.json of the repository): what stands there is
//! what the viewer can update to. GitHub learns the app's name and version,
//! as from any request of its own (`people::USER_AGENT`), and nothing of the
//! TV or of the account. The answer is kept in `newest.json`; until the app
//! is updated, the menu's sign of the settings has a dot, the settings have a
//! line that opens Homebrew Channel, and a short message comes once a day.
//!
//! The owner asked for it on 28 December 2026: a TV still had 0.7.3, which
//! cannot tell why a film is refused, and another 0.7.5.

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::net::{Request, Transport};

pub const FEED: &str = "https://raw.githubusercontent.com/darkpal/KPuppy/main/homebrew/apps.json";
pub const FILE: &str = "newest.json";
/// Homebrew Channel, where the update is.
const STORE: &str = "org.webosbrew.hbchannel";

const DAY: u64 = 24 * 3600;
/// The home screen comes first after a start, s.
const AFTER_START: f64 = 20.0;
/// After an answer that did not come, s.
const AGAIN: f64 = 3600.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// "0.7.6", and nothing else.
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.').map(|p| p.parse().ok());
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(Some(a)), Some(Some(b)), Some(Some(c)), None) => Some(Version(a, b, c)),
            _ => None,
        }
    }

    pub fn mine() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// What the list says of this app: the version is in the address of its
/// manifest, ".../download/native-v0.7.6/…". The manifest itself is left
/// alone: GitHub counts how often it is fetched, for how many installed it.
fn listed(feed: &[u8]) -> Option<Version> {
    let feed: serde_json::Value = serde_json::from_slice(feed).ok()?;
    let this = feed["packages"].as_array()?.iter().find(|p| p["id"] == crate::report::APP_ID)?;
    let (_, tag) = this["manifestUrl"].as_str()?.split_once("/native-v")?;
    Version::parse(tag.split('/').next()?)
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// When the list was read last, and when the viewer was told, unix s.
    asked: u64,
    told: u64,
    version: String,
}

pub struct Newest {
    dir: Option<PathBuf>,
    transport: Option<Arc<dyn Transport>>,
    /// The viewer wants to know (settings.rs).
    pub on: bool,
    mine: Version,
    kept: Kept,
    going: Option<mpsc::Receiver<Result<Version, String>>>,
    /// Not before, by the app's clock.
    next: f64,
    /// For the journal.
    pub log: Vec<String>,
}

impl Default for Newest {
    fn default() -> Self {
        Newest {
            dir: None,
            transport: None,
            on: true,
            mine: Version::mine(),
            kept: Kept::default(),
            going: None,
            next: AFTER_START,
            log: Vec::new(),
        }
    }
}

impl Newest {
    pub fn new(dir: Option<PathBuf>, transport: Option<Arc<dyn Transport>>, on: bool) -> Newest {
        let kept = dir.as_ref().and_then(|d| std::fs::read(d.join(FILE)).ok());
        let kept = kept.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Newest { dir, transport, on, kept, ..Newest::default() }
    }

    /// The version there is to update to.
    pub fn newer(&self) -> Option<Version> {
        Version::parse(&self.kept.version).filter(|v| self.on && *v > self.mine)
    }

    /// Once a frame; `quiet`: nothing plays, and the home screen is there.
    pub fn update(&mut self, now: f64, unix: u64, quiet: bool) {
        match self.going.as_ref().map(|answer| answer.try_recv()) {
            Some(Ok(Ok(version))) => {
                self.going = None;
                self.log.push(format!("the newest version is {version}, this is {}", self.mine));
                (self.kept.asked, self.kept.version) = (unix, version.to_string());
                self.save();
            }
            Some(Ok(Err(why))) => {
                self.going = None;
                self.next = now + AGAIN;
                self.log.push(format!("the newest version is not known: {why}"));
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => (self.going, self.next) = (None, now + AGAIN),
            Some(Err(mpsc::TryRecvError::Empty)) => {}
            None if self.on && quiet && now >= self.next && days_since(self.kept.asked, unix) => self.ask(now),
            None => {}
        }
    }

    fn ask(&mut self, now: f64) {
        self.next = now + AGAIN;
        let Some(transport) = self.transport.clone() else { return };
        let (tx, rx) = mpsc::channel();
        self.going = Some(rx);
        let _ = std::thread::Builder::new().name("kpuppy-newest".into()).spawn(move || {
            let answer = match transport.send(&Request::get(FEED.to_owned())) {
                Ok(r) if r.status == 200 => listed(&r.body).ok_or_else(|| "the list does not say".to_owned()),
                Ok(r) => Err(format!("HTTP {}", r.status)),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(answer);
        });
    }

    /// The version to tell of now: once a day.
    pub fn tell(&mut self, unix: u64) -> Option<Version> {
        let version = self.newer().filter(|_| days_since(self.kept.told, unix))?;
        self.kept.told = unix;
        self.save();
        Some(version)
    }

    fn save(&self) {
        if let (Some(dir), Ok(json)) = (&self.dir, serde_json::to_vec(&self.kept)) {
            crate::app::write_private(dir, FILE, &json);
        }
    }

    /// As on the next day.
    #[cfg(feature = "test-channel")]
    pub fn forget(&mut self) {
        self.kept = Kept::default();
        self.next = 0.0;
    }
}

/// A day or more, or a time that is yet to come: the TV's clock was wrong.
fn days_since(then: u64, now: u64) -> bool {
    now.checked_sub(then).is_none_or(|s| s >= DAY)
}

/// Opens Homebrew Channel on a thread; the answer says whether it is there.
pub fn open_store() -> mpsc::Receiver<Result<(), String>> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("kpuppy-store".into()).spawn(move || {
        let payload = serde_json::json!({ "id": STORE }).to_string();
        let asked = crate::bus::ask(crate::sysplayer::LAUNCH, &payload, Duration::from_secs(5));
        let _ = tx.send(asked.and_then(|out| crate::sysplayer::answer(&out)));
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::NetError;
    use crate::session::tests::{Script, answer};

    const LIST: &str = r#"{"packages":[
        {"id":"com.kpuppy.app","manifestUrl":"https://github.com/darkpal/KPuppy/releases/download/v9.1.12/com.kpuppy.app.manifest.json"},
        {"id":"com.kpuppy.native","manifestUrl":"https://github.com/darkpal/KPuppy/releases/download/native-v9.8.7/com.kpuppy.native.manifest.json"}]}"#;

    #[test]
    fn reads_the_list_of_homebrew_channel() {
        assert_eq!(listed(LIST.as_bytes()), Some(Version(9, 8, 7)));
        // The list as it is in the repository: this version, or the one
        // that was out before it.
        let feed = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../homebrew/apps.json")).unwrap();
        assert!(listed(&feed).is_some_and(|v| v <= Version::mine()));
        for odd in ["", "[]", "{}", r#"{"packages":[]}"#, &LIST.replace("9.8.7", "9.8"), &LIST.replace("native", "n")] {
            assert_eq!(listed(odd.as_bytes()), None, "{odd}");
        }
        assert!(Version::parse("0.10.0") > Version::parse("0.9.12"));
        assert_eq!((Version::parse("0.7.6-test"), Version::parse("1.2.3.4")), (None, None));
    }

    fn wait(n: &mut Newest, now: f64, unix: u64) {
        for _ in 0..200 {
            n.update(now, unix, true);
            if n.going.is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no answer");
    }

    const TODAY: u64 = 1_798_480_000;

    #[test]
    fn asks_once_a_day_and_when_all_is_quiet() {
        let dir = std::env::temp_dir().join(format!("kpuppy-newest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = Arc::new(Script::new(vec![answer(200, LIST), answer(200, LIST)]));
        let mut n = Newest::new(Some(dir.clone()), Some(script.clone()), true);
        n.update(AFTER_START - 1.0, TODAY, true);
        n.update(AFTER_START + 1.0, TODAY, false);
        assert!(n.going.is_none() && n.newer().is_none(), "the start and a film come first");
        n.update(AFTER_START + 2.0, TODAY, true);
        assert!(n.going.is_some());
        wait(&mut n, AFTER_START + 3.0, TODAY);
        assert_eq!(n.newer().unwrap().to_string(), "9.8.7");
        assert_eq!(n.log.len(), 1);
        // It is told of once a day, in the next run as well.
        assert!(n.tell(TODAY + 5).is_some() && n.tell(TODAY + 6).is_none());
        let mut n = Newest::new(Some(dir.clone()), Some(script.clone()), true);
        assert!(n.newer().is_some() && n.tell(TODAY + DAY / 2).is_none());
        n.update(100.0, TODAY + DAY - 1, true);
        assert!(n.going.is_none(), "not twice a day");
        n.update(101.0, TODAY + DAY, true);
        wait(&mut n, 102.0, TODAY + DAY);
        assert!(n.tell(TODAY + DAY + 5).is_some());
        // GitHub is told nothing: no body, no key, no address but the list's.
        let sent = script.seen.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert!(sent.iter().all(|r| r.url == FEED && r.body.is_none() && r.bearer.is_none()));
        // Updated, there is nothing newer.
        n.mine = Version(9, 8, 7);
        assert!(n.newer().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The list as GitHub gives it, asked for as the app does.
    #[test]
    #[ignore = "needs the internet"]
    fn real_servers_are_reached_for_the_list() {
        let http = crate::net::Http::within(crate::people::PATIENCE, crate::people::USER_AGENT.to_owned());
        let mut n = Newest::new(None, Some(Arc::new(http)), true);
        n.mine = Version(0, 0, 0);
        for i in 1..=3 {
            let (now, began) = (i as f64 * 2.0 * AGAIN, std::time::Instant::now());
            n.update(now, TODAY, true);
            while n.going.is_some() && began.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(20));
                n.update(now, TODAY, true);
            }
            println!("{:?} after {:?}", n.log, began.elapsed());
            if n.newer().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_secs(5));
        }
        panic!("GitHub did not give the list");
    }

    #[test]
    fn a_viewer_who_does_not_care_and_a_network_that_fails() {
        let script = Arc::new(Script::new(vec![answer(404, ""), Err(NetError::Timeout), answer(200, LIST)]));
        let mut n = Newest::new(None, Some(script.clone()), false);
        n.update(100.0, TODAY, true);
        assert!(n.going.is_none(), "switched off");
        n.on = true;
        let mut now = 100.0;
        for _ in 0..2 {
            n.update(now, TODAY, true);
            wait(&mut n, now, TODAY);
            assert!(n.newer().is_none() && n.log.pop().unwrap().starts_with("the newest version is not known"));
            n.update(now + AGAIN - 1.0, TODAY, true);
            assert!(n.going.is_none(), "not at once");
            now += AGAIN + 1.0;
        }
        n.update(now, TODAY, true);
        wait(&mut n, now, TODAY);
        assert!(n.newer().is_some());
        n.on = false;
        assert!(n.newer().is_none() && n.tell(TODAY).is_none());
        // The TV's clock was ahead when it was asked.
        assert!(days_since(TODAY + 5 * DAY, TODAY) && !days_since(TODAY, TODAY));
    }
}
