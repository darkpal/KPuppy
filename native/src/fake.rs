//! Test builds only: a made-up KinoPub inside the app, so the card, the
//! seasons and the player can be checked on the TV and on a computer
//! without touching the owner's account (native/SPEC.md sections 9 and 11).
//!
//! It answers the requests the app makes at `BASE` with titles
//! from native/testdata, and its streams are public test streams (Big Buck
//! Bunny at Mux, Apple's bipbop with two voices and subtitles; Unified
//! Streaming's test live stream for the channels). Positions,
//! "watched" marks, "I'm watching", bookmarks and their folders, the history
//! and the device's settings live in memory, and `state()` reports them for
//! the scenarios.
//!
//! With KPUPPY_SHOWCASE=<folder> the titles come from that folder
//! (showcase.rs), for pictures of the interface.
//!
//! It is switched on for one launch by the control channel (`FAKE next`)
//! or by `KPUPPY_FAKE=1`; the app then keeps its session, home screen and
//! playback file in a separate folder.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};

use crate::net::{Body, Giver, Http, NetError, Open, Request, Response, Transport};
use crate::showcase::Showcase;

/// Reserved, so nothing that slips past the fake can reach a real server.
pub const BASE: &str = "https://kinopub.fake.invalid";
/// The marker in the data folder that turns it on for the next launch.
pub const MARKER: &str = "fake-kinopub";
/// The folder its session and data live in, inside the data folder.
pub const DIR: &str = "fake";

const MUX: &str = "https://test-streams.mux.dev/x36xhzz";
/// Mux's variants by quality.
const MUX_FILES: [(&str, &str); 3] = [
    ("1080p", "url_8/193039199_mp4_h264_aac_fhd_7.m3u8"),
    ("720p", "url_0/193039199_mp4_h264_aac_hd_7.m3u8"),
    ("480p", "url_6/193039199_mp4_h264_aac_hq_7.m3u8"),
];
const MUX_SECONDS: u32 = 634;
/// Apple's example with two voices in one group, as KinoPub's hls4 has
/// them: the media server switches the track itself. 30 minutes.
const BIPBOP: &str =
    "https://devstreaming-cdn.apple.com/videos/streaming/examples/bipbop_16x9/bipbop_16x9_variant.m3u8";
const BIPBOP_SECONDS: u32 = 1800;
/// Live TV: a public test live stream, a film as a channel, and one
/// channel without an address.
const LIVE: &str = "https://demo.unified-streaming.com/k8s/live/stable/scte35.isml/.m3u8";
const CHANNELS: [(&str, &str, Option<&str>); 6] = [
    ("Тестовый канал 1", LIVE, Some("tobor-the-great")),
    ("Тестовый канал 2", LIVE, Some("time-machine")),
    ("Фильм по кругу", "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8", None),
    ("Канал с очень длинным названием, которое не помещается в две строки карточки", LIVE, Some("vertigo")),
    ("Без адреса", "", Some("robot-monster")),
    ("Ёлка", LIVE, None),
];
/// Content types of the search filter (/v1/types).
const TYPE_TITLES: [(&str, &str); 7] = [
    ("movie", "Фильмы"),
    ("serial", "Сериалы"),
    ("concert", "Концерты"),
    ("3D", "3D"),
    ("documovie", "Документальные фильмы"),
    ("docuserial", "Документальные сериалы"),
    ("tvshow", "ТВ шоу"),
];

const CATALOG: &str = include_str!("../testdata/catalog.tsv");
const POSTERS: [(&str, &[u8]); 44] = [
    ("bucket-of-blood", include_bytes!("../testdata/posters/bucket-of-blood.jpg")),
    ("anatomy-of-a-murder", include_bytes!("../testdata/posters/anatomy-of-a-murder.jpg")),
    ("atomic-submarine", include_bytes!("../testdata/posters/atomic-submarine.jpg")),
    ("attack-of-the-puppet-people", include_bytes!("../testdata/posters/attack-of-the-puppet-people.jpg")),
    ("beginning-of-the-end", include_bytes!("../testdata/posters/beginning-of-the-end.jpg")),
    ("carnival-of-souls", include_bytes!("../testdata/posters/carnival-of-souls.jpg")),
    ("day-of-the-triffids", include_bytes!("../testdata/posters/day-of-the-triffids.jpg")),
    ("deadly-mantis", include_bytes!("../testdata/posters/deadly-mantis.jpg")),
    ("fabulous-world-of-jules-verne", include_bytes!("../testdata/posters/fabulous-world-of-jules-verne.jpg")),
    ("fighting-devil-dogs", include_bytes!("../testdata/posters/fighting-devil-dogs.jpg")),
    ("forbidden-planet", include_bytes!("../testdata/posters/forbidden-planet.jpg")),
    ("giant-gila-monster", include_bytes!("../testdata/posters/giant-gila-monster.jpg")),
    ("house-on-haunted-hill", include_bytes!("../testdata/posters/house-on-haunted-hill.jpg")),
    ("teenage-werewolf", include_bytes!("../testdata/posters/teenage-werewolf.jpg")),
    ("incredible-shrinking-man", include_bytes!("../testdata/posters/incredible-shrinking-man.jpg")),
    ("invasion-of-the-body-snatchers", include_bytes!("../testdata/posters/invasion-of-the-body-snatchers.jpg")),
    ("jason-and-the-argonauts", include_bytes!("../testdata/posters/jason-and-the-argonauts.jpg")),
    ("king-dinosaur", include_bytes!("../testdata/posters/king-dinosaur.jpg")),
    ("lost-planet-airmen", include_bytes!("../testdata/posters/lost-planet-airmen.jpg")),
    ("masked-marvel", include_bytes!("../testdata/posters/masked-marvel.jpg")),
    ("monster-on-the-campus", include_bytes!("../testdata/posters/monster-on-the-campus.jpg")),
    ("night-tide", include_bytes!("../testdata/posters/night-tide.jpg")),
    ("plan-9-from-outer-space", include_bytes!("../testdata/posters/plan-9-from-outer-space.jpg")),
    ("time-machine", include_bytes!("../testdata/posters/time-machine.jpg")),
    ("reptilicus", include_bytes!("../testdata/posters/reptilicus.jpg")),
    ("radar-men-from-the-moon", include_bytes!("../testdata/posters/radar-men-from-the-moon.jpg")),
    ("robot-monster", include_bytes!("../testdata/posters/robot-monster.jpg")),
    ("silent-enemy", include_bytes!("../testdata/posters/silent-enemy.jpg")),
    ("tarantula", include_bytes!("../testdata/posters/tarantula.jpg")),
    ("target-earth", include_bytes!("../testdata/posters/target-earth.jpg")),
    ("teenagers-from-outer-space", include_bytes!("../testdata/posters/teenagers-from-outer-space.jpg")),
    ("7th-voyage-of-sinbad", include_bytes!("../testdata/posters/7th-voyage-of-sinbad.jpg")),
    ("creation-of-the-humanoids", include_bytes!("../testdata/posters/creation-of-the-humanoids.jpg")),
    ("day-the-earth-stood-still", include_bytes!("../testdata/posters/day-the-earth-stood-still.jpg")),
    ("magnificent-seven", include_bytes!("../testdata/posters/magnificent-seven.jpg")),
    ("monolith-monsters", include_bytes!("../testdata/posters/monolith-monsters.jpg")),
    ("thing-from-another-world", include_bytes!("../testdata/posters/thing-from-another-world.jpg")),
    ("war-of-the-worlds", include_bytes!("../testdata/posters/war-of-the-worlds.jpg")),
    ("land-unknown", include_bytes!("../testdata/posters/land-unknown.jpg")),
    ("tobor-the-great", include_bytes!("../testdata/posters/tobor-the-great.jpg")),
    ("vertigo", include_bytes!("../testdata/posters/vertigo.jpg")),
    ("west-side-story", include_bytes!("../testdata/posters/west-side-story.jpg")),
    ("world-without-end", include_bytes!("../testdata/posters/world-without-end.jpg")),
    ("zombies-of-the-stratosphere", include_bytes!("../testdata/posters/zombies-of-the-stratosphere.jpg")),
];
const TYPES: [(&str, usize); 7] =
    [("movie", 60), ("serial", 30), ("concert", 10), ("3D", 6), ("documovie", 10), ("docuserial", 8), ("tvshow", 8)];

#[derive(Clone, Debug)]
struct Title {
    id: u64,
    kind: &'static str,
    title: String,
    year: u32,
    poster: String,
    quality: u32,
    /// The showcase's own data for this title, else null.
    info: Value,
}

#[derive(Default)]
struct State {
    /// (id, season, video) → (time, status).
    progress: BTreeMap<(u64, u32, u32), (u32, i32)>,
    watchlist: BTreeSet<u64>,
    folders: BTreeMap<u64, BTreeSet<u64>>,
    folder_names: BTreeMap<u64, String>,
    streaming_type: u64,
    server: u64,
    /// support4k, supportHevc, supportHdr, supportSsl, mixedPlaylist.
    device_toggles: [u8; 5],
    marks: Vec<String>,
    toggles: u32,
    settings_applied: u32,
    /// What was watched, newest first: (id, season, episode).
    history: Vec<(u64, u32, u32)>,
    history_cleared: u32,
    searches: u32,
}

pub struct Fake {
    titles: Vec<Title>,
    pub showcase: Option<Showcase>,
    state: Mutex<State>,
    /// FAKE slow:<ms>: every answer waits this long (on the network thread).
    pub delay_ms: std::sync::atomic::AtomicU64,
    /// FAKE refuse:<n>:<status>: so many times a video's addresses are of a
    /// server that answers so.
    pub refuse: std::sync::atomic::AtomicU32,
    pub refuse_with: std::sync::atomic::AtomicU32,
    /// FAKE servers:<status>:<id>…: these servers answer so, to every
    /// address made while the device is set to one of them.
    pub bad_servers: Mutex<(u32, Vec<u64>)>,
    /// FAKE only:<status>:<quality>: a server that answers so has all the
    /// other qualities.
    pub only: Mutex<Option<(u32, u32)>>,
    /// FAKE account:<0 or 1>:<n>: whether the subscription is active, and
    /// how many devices the account has.
    pub account: Mutex<(bool, u32)>,
    /// FAKE blocked:<0 or 1>: connections to it are cut.
    pub blocked: std::sync::atomic::AtomicBool,
    /// FAKE hang:<n>: so many requests for a video's addresses, or for its
    /// place, get no answer.
    pub hang: std::sync::atomic::AtomicU32,
    /// The servers of the public streams are real, and so is a look at them.
    net: OnceLock<Http>,
}

/// A series' seasons and episodes: 2 seasons of 4 (3 seasons for every
/// third id).
fn shape(id: u64) -> Vec<u32> {
    if id.is_multiple_of(3) { vec![4, 4, 3] } else { vec![4, 4] }
}

fn is_series(kind: &str) -> bool {
    matches!(kind, "serial" | "docuserial" | "tvshow")
}

fn response(status: u16, body: Vec<u8>) -> Result<Response, NetError> {
    Ok(Response { status, body, elapsed: Duration::from_millis(5) })
}

/// Wikipedia for the made-up KinoPub: every other name has a drawn
/// portrait, never a photo of anybody, by a made-up author.
pub struct Portraits;

/// FAKE newest:<a>:<b>:<c>: the version that the list of Homebrew Channel
/// has; otherwise this one.
pub static NEWEST: Mutex<Option<[u32; 3]>> = Mutex::new(None);

/// The list that Homebrew Channel reads (src/newest.rs).
fn list() -> Vec<u8> {
    let version = match *NEWEST.lock().unwrap_or_else(|e| e.into_inner()) {
        Some([a, b, c]) => format!("{a}.{b}.{c}"),
        None => env!("CARGO_PKG_VERSION").to_owned(),
    };
    let manifest = format!("https://list.test/download/native-v{version}/manifest.json");
    json!({"packages": [{"id": crate::report::APP_ID, "manifestUrl": manifest}]}).to_string().into_bytes()
}

impl Transport for Portraits {
    fn send(&self, request: &Request) -> Result<Response, NetError> {
        if request.url == crate::newest::FEED {
            std::thread::sleep(Duration::from_millis(300));
            return Ok(Response { status: 200, body: list(), elapsed: Duration::from_millis(300) });
        }
        const FACES: [&[u8]; 6] = [
            include_bytes!("../testdata/faces/0.jpg"),
            include_bytes!("../testdata/faces/1.jpg"),
            include_bytes!("../testdata/faces/2.jpg"),
            include_bytes!("../testdata/faces/3.jpg"),
            include_bytes!("../testdata/faces/4.jpg"),
            include_bytes!("../testdata/faces/5.jpg"),
        ];
        std::thread::sleep(Duration::from_millis(300));
        let body = if let Some(n) = request.url.strip_prefix("https://portraits.test/") {
            FACES[n.parse::<usize>().unwrap_or(0) % FACES.len()].to_vec()
        } else {
            let titles = request.url.rsplit_once("titles=").map_or("", |t| t.1);
            let titles = percent_decode(titles);
            let of_files = request.url.contains("prop=imageinfo");
            let page = |(i, title): (usize, &str)| {
                if of_files {
                    let artist = json!({"value": "<a href=\"https://portraits.test\">Анна Рисовальщик</a>"});
                    let meta = json!({"Artist": artist, "LicenseShortName": {"value": "CC BY-SA 4.0"}});
                    return json!({"title": title, "imageinfo": [{"extmetadata": meta}]});
                }
                let photo = json!({"source": format!("https://portraits.test/{}", i / 2)});
                let photo = if i / 2 % 4 == 2 { json!({}) } else { photo };
                let file = format!("Portrait {}.jpg", i / 2);
                let about = "актёр, нарисованный для проверки";
                json!({"title": title, "description": about, "thumbnail": photo, "pageimage": file})
            };
            let pages: Vec<Value> = titles.split('|').enumerate().map(page).collect();
            json!({"query": {"pages": pages}}).to_string().into_bytes()
        };
        Ok(Response { status: 200, body, elapsed: Duration::from_millis(300) })
    }
}

/// Sentry for the made-up KinoPub: takes everything after a moment and
/// tells nobody; with `KPUPPY_SENTRY=none` there is no network to it.
pub struct Sentry;

impl Sentry {
    /// An address that leads nowhere.
    pub const DSN: &str = "https://test@sentry.invalid/1";
}

impl Transport for Sentry {
    fn send(&self, _request: &Request) -> Result<Response, NetError> {
        std::thread::sleep(Duration::from_millis(900));
        if std::env::var("KPUPPY_SENTRY").is_ok_and(|v| v == "none") {
            return Err(NetError::Connection("made up: no network".into()));
        }
        Ok(Response { status: 200, body: b"{}".to_vec(), elapsed: Duration::from_millis(900) })
    }
}

fn percent_decode(text: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let hex = [bytes.next().unwrap_or(b'0'), bytes.next().unwrap_or(b'0')];
        out.push(std::str::from_utf8(&hex).ok().and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(b'?'));
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The names of a showcase title's countries or genres as KinoPub has them.
fn named(v: &Value) -> Value {
    let names = v.as_array().into_iter().flatten().enumerate();
    names.map(|(i, n)| json!({"id": i + 1, "title": n, "type": "movie"})).collect()
}

fn json_response(v: Value) -> Result<Response, NetError> {
    response(200, v.to_string().into_bytes())
}

/// %XX escapes as UTF-8 (the search words).
fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query(url: &str) -> BTreeMap<String, String> {
    url.split_once('?')
        .map(|(_, q)| q)
        .unwrap_or("")
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.replace("%2C", ",").replace('+', " ")))
        .collect()
}

impl Default for Fake {
    fn default() -> Self {
        Fake::new()
    }
}

impl Fake {
    pub fn new() -> Fake {
        let films: Vec<(String, u32, String)> = CATALOG
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .filter_map(|l| {
                let mut f = l.split('\t');
                Some((f.next()?.to_owned(), f.next()?.parse().ok()?, f.next()?.to_owned()))
            })
            .collect();
        let mut titles = Vec::new();
        let mut id = 1000u64;
        for (kind, count) in TYPES {
            for i in 0..count {
                let (poster, year, title) = &films[(i * 7 + kind.len()) % films.len()];
                let embedded = POSTERS.iter().any(|(n, _)| n == poster);
                titles.push(Title {
                    id,
                    kind,
                    title: title.clone(),
                    year: (*year + (i as u32 * 13) % 60).min(2026),
                    poster: if embedded { format!("{BASE}/posters/{poster}.jpg") } else { String::new() },
                    quality: [2160, 1080, 1080, 720][i % 4],
                    info: Value::Null,
                });
                id += 1;
            }
        }
        let mut state = State { streaming_type: 4, server: 7, device_toggles: [1, 1, 0, 1, 0], ..State::default() };
        state.folder_names = [(1u64, "Избранное"), (2, "Посмотреть позже"), (3, "Для детей")]
            .into_iter()
            .map(|(id, t)| (id, t.to_owned()))
            .collect();
        // A history to start with: films, and episodes of series.
        for t in titles.iter().filter(|t| t.kind == "movie").skip(5).take(14) {
            state.history.push((t.id, 0, 1));
        }
        for (i, t) in titles.iter().filter(|t| is_series(t.kind)).take(22).enumerate() {
            state.history.insert(i * 2 % (state.history.len() + 1), (t.id, 1 + i as u32 % 2, 1 + i as u32 % 4));
        }
        let mut fake = Fake {
            titles,
            showcase: None,
            state: Mutex::new(state),
            delay_ms: Default::default(),
            refuse: Default::default(),
            refuse_with: 403.into(),
            only: Mutex::new(None),
            bad_servers: Mutex::default(),
            account: Mutex::new((true, 2)),
            blocked: Default::default(),
            hang: Default::default(),
            net: OnceLock::new(),
        };
        if let Some(showcase) = Showcase::from_env() {
            fake.show(showcase);
        }
        fake
    }

    /// The showcase's titles, positions, folders and history take the place
    /// of the made-up ones.
    fn show(&mut self, showcase: Showcase) {
        let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
        let kind_of = |k: &str| TYPES.iter().map(|(n, _)| *n).find(|n| *n == k).unwrap_or("movie");
        self.titles = showcase.data["titles"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| Title {
                id: t["id"].as_u64().unwrap_or(0),
                kind: kind_of(t["kind"].as_str().unwrap_or("")),
                title: text(&t["title"]),
                year: t["year"].as_u64().unwrap_or(0) as u32,
                poster: format!("{BASE}/posters/{}.jpg", text(&t["slug"])),
                quality: t["quality"].as_u64().unwrap_or(0) as u32,
                info: t.clone(),
            })
            .collect();
        let s = self.state.get_mut().unwrap_or_else(|e| e.into_inner());
        s.history = showcase.data["lists"]["history"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|h| {
                let n = |i: usize| h[i].as_u64().unwrap_or(0);
                (n(0), n(1) as u32, n(2) as u32)
            })
            .collect();
        for t in &self.titles {
            if let Some(time) = t.info["seen"].as_u64() {
                s.progress.insert((t.id, 0, 1), (time as u32, 0));
            }
            for (si, season) in t.info["seasons"].as_array().into_iter().flatten().enumerate() {
                for (ei, e) in season.as_array().into_iter().flatten().enumerate() {
                    if let Some(time) = e["seen"].as_u64() {
                        let status = i32::from(e["done"].as_bool() == Some(true));
                        s.progress.insert((t.id, si as u32 + 1, ei as u32 + 1), (time as u32, status));
                    }
                }
            }
        }
        for (i, f) in showcase.data["folders"].as_array().into_iter().flatten().enumerate() {
            let id = i as u64 + 1;
            s.folder_names.insert(id, text(&f["title"]));
            s.folders.insert(id, f["items"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect());
        }
        self.showcase = Some(showcase);
    }

    /// The titles of a named list of the showcase; without one, all of `kind`.
    fn listed(&self, name: &str, kind: &str) -> Vec<&Title> {
        match self.showcase.as_ref().and_then(|s| s.list(name)) {
            Some(ids) => ids.iter().filter_map(|id| self.title(*id)).collect(),
            None => self.of_kind(kind),
        }
    }

    fn title(&self, id: u64) -> Option<&Title> {
        self.titles.iter().find(|t| t.id == id)
    }

    fn card(&self, t: &Title) -> Value {
        if !t.info.is_null() {
            let wide = t.info["wide"].as_str().map(|w| format!("{BASE}/files/{w}")).unwrap_or_default();
            return json!({
                "id": t.id, "title": t.title, "type": t.kind, "year": t.year,
                "posters": {"small": "", "medium": t.poster, "big": t.poster, "wide": wide},
                "imdb_rating": t.info["imdb"], "kinopoisk_rating": t.info["kp"],
                "rating_percentage": t.info["like"], "quality": t.quality,
                "countries": named(&t.info["countries"]), "genres": named(&t.info["genres"]),
                "director": t.info["director"], "cast": t.info["cast"], "plot": t.info["plot"],
            });
        }
        json!({
            "id": t.id, "title": t.title, "type": t.kind, "year": t.year,
            "posters": {"small": "", "medium": t.poster, "big": t.poster, "wide": t.poster},
            "imdb_rating": 3.5 + (t.id % 50) as f64 / 10.0, "kinopoisk_rating": 5.5 + (t.id % 35) as f64 / 10.0,
            "rating_percentage": 50 + t.id % 50, "quality": t.quality,
            "countries": [{"id": 1, "title": "США"}, {"id": 2, "title": "Франция"}],
            "genres": [{"id": 2, "title": "Драма", "type": "movie"}, {"id": 4, "title": "Фантастика", "type": "movie"}],
        })
    }

    fn of_kind(&self, kind: &str) -> Vec<&Title> {
        self.titles.iter().filter(|t| t.kind == kind).collect()
    }

    fn page(&self, items: Vec<Value>, q: &BTreeMap<String, String>) -> Value {
        let perpage = q.get("perpage").and_then(|p| p.parse().ok()).unwrap_or(20usize).max(1);
        let page = q.get("page").and_then(|p| p.parse().ok()).unwrap_or(1usize).max(1);
        let total = items.len().div_ceil(perpage).max(1);
        let slice: Vec<Value> = items.into_iter().skip((page - 1) * perpage).take(perpage).collect();
        json!({"items": slice, "pagination": {"total": total, "current": page, "perpage": perpage, "total_items": total * perpage}})
    }

    /// One video or episode as /v1/items/<id> sends it.
    fn video(&self, s: &State, id: u64, season: u32, number: u32, title: &str, links: bool) -> Value {
        let media = id * 100 + season as u64 * 10 + number as u64;
        let (time, status) = s.progress.get(&(id, season, number)).copied().unwrap_or((0, -1));
        let info = self.title(id).map_or(&Value::Null, |t| &t.info);
        // Films play Big Buck Bunny in three qualities (classic hls, one
        // voice); series with an even id play Apple's stream with two voices
        // (hls4), the others Big Buck Bunny.
        let two_voices = self.title(id).is_some_and(|t| is_series(t.kind)) && id.is_multiple_of(2);
        let files: Vec<Value> = if !info.is_null() {
            let best = self.title(id).map_or(0, |t| t.quality);
            [2160, 1080, 720, 480]
                .iter()
                .filter(|q| **q <= best)
                .map(|q| {
                    let url = format!("{MUX}/x36xhzz.m3u8#{}", info["minutes"].as_u64().unwrap_or(10) * 60);
                    json!({"quality": format!("{q}p"), "url": {"hls4": url, "hls": url, "http": url}})
                })
                .collect()
        } else if two_voices {
            vec![json!({"quality": "1080p", "url": {"hls4": BIPBOP, "hls2": BIPBOP}})]
        } else {
            MUX_FILES
                .iter()
                .map(|(q, path)| {
                    let variant = format!("{MUX}/{path}");
                    json!({"quality": q, "url": {"hls4": format!("{MUX}/x36xhzz.m3u8"), "hls": variant, "http": variant}})
                })
                .collect()
        };
        let episode = &info["seasons"][season.saturating_sub(1) as usize][number.saturating_sub(1) as usize];
        let title = episode["title"].as_str().unwrap_or(title);
        let thumbnail = episode["thumb"].as_str().map(|n| format!("{BASE}/files/{n}")).unwrap_or_default();
        let dub = json!({"id": 1, "index": 1, "codec": "aac", "channels": 2, "lang": "rus", "type": {"id": 1, "title": "Дубляж"}, "author": {"id": 5, "title": "Студия"}});
        let original = json!({"id": 2, "index": 2, "codec": "aac", "channels": 2, "lang": "eng", "type": {"id": 3, "title": "Оригинал"}, "author": null});
        let audios = match info["voices"].as_array() {
            Some(voices) => voices
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let author = if v[1].is_string() { json!({"id": i + 10, "title": v[1]}) } else { Value::Null };
                    json!({"id": i + 1, "index": i + 1, "codec": v[4], "channels": v[3], "lang": v[2],
                        "type": {"id": i + 1, "title": v[0]}, "author": author})
                })
                .collect(),
            None if two_voices => json!([dub, original]),
            None => json!([original]),
        };
        let seconds = match info["minutes"].as_u64() {
            Some(m) => m as u32 * 60,
            None if two_voices => BIPBOP_SECONDS,
            None => MUX_SECONDS,
        };
        // Like nolinks=1: the qualities without their addresses.
        let files: Vec<Value> =
            if links { files } else { files.iter().map(|f| json!({"quality": f["quality"], "url": {}})).collect() };
        json!({
            "id": media, "number": number, "title": title,
            "thumbnail": thumbnail, "duration": seconds,
            "watched": if status == 1 { 1 } else { 0 },
            "watching": {"status": status, "time": time},
            "audios": audios,
            "subtitles": [
                {"lang": "rus", "shift": 0, "embed": false, "forced": false, "file": "rus.srt", "url": format!("{BASE}/subs/{media}-rus.srt")},
                {"lang": "eng", "shift": 0, "embed": false, "forced": false, "file": "eng.srt", "url": format!("{BASE}/subs/{media}-eng.srt")},
            ],
            "files": files,
        })
    }

    fn details(&self, t: &Title, s: &State) -> Value {
        let mut item = self.card(t);
        item["plot"] = Value::String(format!(
            "Подставной KinoPub тестовой сборки. {} — описание в три строки, чтобы проверить, как карточка обрезает длинный текст и что видно в полной информации. Видео — открытые тестовые потоки.",
            t.title
        ));
        item["director"] = "Анна Режиссёрова, Пётр Постановщиков".into();
        item["cast"] =
            "Актёр Первый, Актриса Вторая, Актёр Третий, Актриса Четвёртая, Актёр Пятый, Актриса Шестая, Актёр Седьмой"
                .into();
        item["countries"] = json!([{"id": 1, "title": "США"}, {"id": 2, "title": "Франция"}]);
        item["genres"] =
            json!([{"id": 2, "title": "Драма", "type": "movie"}, {"id": 4, "title": "Фантастика", "type": "movie"}]);
        item["duration"] = json!({"average": if is_series(t.kind) { 2700 } else { 5400 }, "total": 54000});
        item["finished"] = json!(t.id % 2);
        let info = &t.info;
        if !info.is_null() {
            item["plot"] = info["plot"].clone();
            item["director"] = info["director"].clone();
            item["cast"] = info["cast"].clone();
            item["countries"] = named(&info["countries"]);
            item["genres"] = named(&info["genres"]);
            let minutes = info["minutes"].as_u64().unwrap_or(90);
            item["duration"] = json!({"average": minutes * 60, "total": minutes * 60});
            item["finished"] = json!(u8::from(info["finished"].as_bool() == Some(true)));
        }
        if t.id.is_multiple_of(2) {
            item["trailer"] = json!({"id": 1, "url": format!("{MUX}/{}", MUX_FILES[1].1)});
        }
        if is_series(t.kind) {
            let own: Vec<u32> = info["seasons"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| s.as_array().map_or(0, Vec::len) as u32)
                .collect();
            let seasons: Vec<Value> = if own.is_empty() { shape(t.id) } else { own }
                .iter()
                .enumerate()
                .map(|(si, &n)| {
                    let season = si as u32 + 1;
                    let episodes: Vec<Value> =
                        (1..=n).map(|e| self.video(s, t.id, season, e, &format!("Серия номер {e}"), false)).collect();
                    json!({"number": season, "episodes": episodes})
                })
                .collect();
            item["seasons"] = Value::Array(seasons);
        } else {
            let named: Vec<&str> =
                info["versions"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let versions = match (named.is_empty(), t.id.is_multiple_of(5) && info.is_null()) {
                (false, _) => named,
                (true, true) => vec!["", "Режиссёрская версия"],
                _ => vec![""],
            };
            let videos = versions.iter().enumerate().map(|(i, name)| self.video(s, t.id, 0, i as u32 + 1, name, false));
            item["videos"] = Value::Array(videos.collect());
        }
        item
    }

    fn media(&self, mid: u64) -> Option<(u64, u32, u32)> {
        let (id, rest) = (mid / 100, mid % 100);
        self.title(id).map(|_| (id, (rest / 10) as u32, (rest % 10) as u32))
    }

    fn subtitles(media: &str) -> Vec<u8> {
        let lang = if media.ends_with("eng.srt") { "Subtitle" } else { "Субтитр" };
        let mut out = String::new();
        for i in 0..160u32 {
            let (a, b) = (i * 4 + 1, i * 4 + 3);
            out.push_str(&format!(
                "{}\r\n00:{:02}:{:02},000 --> 00:{:02}:{:02},500\r\n{lang} {}\r\n\r\n",
                i + 1,
                a / 60,
                a % 60,
                b / 60,
                b % 60,
                i + 1
            ));
        }
        out.into_bytes()
    }

    /// What the scenarios check: positions sent, marks and lists.
    pub fn state(&self) -> String {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        json!({
            "marks": s.marks.len(),
            "last_marks": s.marks.iter().rev().take(5).collect::<Vec<_>>(),
            "toggles": s.toggles,
            "watchlist": s.watchlist.len(),
            "bookmarked": s.folders.values().map(BTreeSet::len).sum::<usize>(),
            "folders": s.folder_names.len(),
            "settings_applied": s.settings_applied,
            "streaming_type": s.streaming_type,
            "server": s.server,
            "device_toggles": s.device_toggles,
            "history": s.history.len(),
            "history_cleared": s.history_cleared,
            "searches": s.searches,
            "refuse": self.refuse.load(std::sync::atomic::Ordering::Relaxed),
            "hang": self.hang.load(std::sync::atomic::Ordering::Relaxed),
        })
        .to_string()
    }

    fn get(&self, path: &str, url: &str) -> Result<Response, NetError> {
        if self.showcase.as_ref().is_some_and(|s| s.fail.as_deref() == Some(path)) {
            return response(502, b"<html>502 Bad Gateway</html>".to_vec());
        }
        let q = query(url);
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let num = |k: &str| q.get(k).and_then(|v| v.parse::<u64>().ok());
        match path {
            "/v1/items" => {
                let kind = q.get("type").map_or("movie", String::as_str).to_owned();
                let list = match q.get("sort").map(String::as_str) {
                    Some("views-" | "watchers-") => "popular",
                    _ => "all",
                };
                let titles = self.listed(&format!("{list}/{kind}"), &kind);
                let items: Vec<Value> = titles.into_iter().map(|t| self.card(t)).collect();
                json_response(self.page(items, &q))
            }
            "/v1/items/fresh" | "/v1/items/hot" | "/v1/items/popular" => {
                let kind = q.get("type").map_or("movie", String::as_str).to_owned();
                let mut titles = self.listed(&format!("fresh/{kind}"), &kind);
                if self.showcase.is_none() {
                    titles.reverse();
                }
                let items: Vec<Value> = titles.into_iter().map(|t| self.card(t)).collect();
                json_response(self.page(items, &q))
            }
            "/v1/items/similar" => {
                let id = num("id").unwrap_or(0);
                let kind = self.title(id).map_or("movie", |t| t.kind);
                let titles = self.listed("similar", kind);
                let items: Vec<Value> =
                    titles.into_iter().filter(|t| t.id != id).take(10).map(|t| self.card(t)).collect();
                json_response(json!({"items": items}))
            }
            "/v1/items/media-links" => {
                let Some((id, season, number)) = num("mid").and_then(|m| self.media(m)) else {
                    return response(404, b"{}".to_vec());
                };
                let v = self.video(&s, id, season, number, "", true);
                use std::sync::atomic::Ordering::Relaxed;
                let mut files = v["files"].clone();
                let bad = self.bad_servers.lock().unwrap_or_else(|e| e.into_inner());
                let bad = bad.1.contains(&s.server).then_some(bad.0);
                let counted = self.refuse.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok();
                let bad = bad.or(counted.then(|| self.refuse_with.load(Relaxed)));
                let only = *self.only.lock().unwrap_or_else(|e| e.into_inner());
                for file in files.as_array_mut().into_iter().flatten() {
                    let there = only.is_none_or(|(_, there)| file["quality"] == format!("{there}p"));
                    let bad = bad.or(only.filter(|_| !there).map(|(status, _)| status));
                    if let Some(status) = bad {
                        let at = if status == NOBODY { "http://127.0.0.1:1" } else { refusing() };
                        let there = format!("{at}/refused-{status}");
                        let bipbop = BIPBOP.rsplit_once('/').map_or(BIPBOP, |(folder, _)| folder);
                        let moved = file.to_string().replace(MUX, &there).replace(bipbop, &there);
                        *file = serde_json::from_str(&moved).unwrap_or_default();
                    }
                }
                json_response(json!({"id": num("mid"), "files": files, "subtitles": v["subtitles"]}))
            }
            "/v1/watching/movies" => {
                let items: Vec<Value> = match &self.showcase {
                    Some(_) => self.listed("watching/movie", "movie").into_iter().map(|t| self.card(t)).collect(),
                    None => self.of_kind("movie").into_iter().skip(2).take(4).map(|t| self.card(t)).collect(),
                };
                json_response(json!({"items": items}))
            }
            "/v1/watching/serials" => {
                let mut items: Vec<Value> = Vec::new();
                for t in self
                    .listed("watching/serial", "serial")
                    .into_iter()
                    .take(if self.showcase.is_some() { 20 } else { 3 })
                    .chain(self.titles.iter().filter(|t| s.watchlist.contains(&t.id)))
                {
                    let own: usize = t.info["seasons"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_array)
                        .map(Vec::len)
                        .sum();
                    let total: u32 = if own > 0 { own as u32 } else { shape(t.id).iter().sum() };
                    let watched =
                        s.progress.iter().filter(|((id, _, _), (_, st))| *id == t.id && *st == 1).count() as u32;
                    let mut c = self.card(t);
                    c["total"] = json!(total);
                    c["watched"] = json!(watched);
                    c["new"] = json!(total - watched.min(total));
                    if !items.iter().any(|i| i["id"] == c["id"]) {
                        items.push(c);
                    }
                }
                json_response(json!({"items": items}))
            }
            "/v1/watching" => {
                let Some(t) = num("id").and_then(|id| self.title(id)) else { return response(404, b"{}".to_vec()) };
                json_response(json!({"item": self.details(t, &s)}))
            }
            "/v1/watching/marktime" => {
                let (id, time) = (num("id").unwrap_or(0), num("time").unwrap_or(0) as u32);
                let (video, season) = (num("video").unwrap_or(1) as u32, num("season").unwrap_or(0) as u32);
                let minutes = self.title(id).and_then(|t| t.info["minutes"].as_u64());
                let length = if let Some(m) = minutes {
                    m as u32 * 60
                } else if is_series(self.title(id).map_or("", |t| t.kind)) && id.is_multiple_of(2) {
                    BIPBOP_SECONDS
                } else {
                    MUX_SECONDS
                };
                let status = if time + 60 >= length { 1 } else { 0 };
                s.progress.insert((id, season, video), (time, status));
                s.marks.push(format!("s{season}e{video} {time}"));
                s.history.retain(|h| h.0 != id);
                s.history.insert(0, (id, season, video));
                json_response(json!({"status": 200}))
            }
            "/v1/watching/toggle" => {
                let (id, video, season) =
                    (num("id").unwrap_or(0), num("video").unwrap_or(1) as u32, num("season").unwrap_or(0) as u32);
                let entry = s.progress.entry((id, season, video)).or_insert((0, -1));
                *entry = if entry.1 == 1 { (0, -1) } else { (entry.0, 1) };
                s.toggles += 1;
                json_response(json!({"status": 200}))
            }
            "/v1/genres" if self.showcase.as_ref().is_some_and(|s| s.data["genres"].is_array()) => {
                let own = self.showcase.as_ref().and_then(|s| s.data["genres"].as_array()).cloned().unwrap_or_default();
                let items: Vec<Value> =
                    own.iter().enumerate().map(|(i, g)| json!({"id": i + 1, "title": g, "type": "movie"})).collect();
                json_response(json!({"items": items}))
            }
            "/v1/genres" => json_response(json!({"items": [
                {"id": 2, "title": "Драма", "type": "movie"}, {"id": 4, "title": "Фантастика", "type": "movie"},
                {"id": 3, "title": "Комедия", "type": "movie"},
            ]})),
            "/v1/countries" => {
                json_response(json!({"items": [{"id": 1, "title": "США"}, {"id": 2, "title": "Франция"}]}))
            }
            "/v1/user" => {
                let (active, _) = *self.account.lock().unwrap_or_else(|e| e.into_inner());
                let name = if self.showcase.is_some() { "kpuppy" } else { "fake" };
                let subscription =
                    json!({"active": active, "end_time": 1798761600, "days": if active { 99 } else { 0 }});
                json_response(json!({"user": {"username": name, "avatar": "", "subscription": subscription}}))
            }
            "/v1/device" => {
                let (_, devices) = *self.account.lock().unwrap_or_else(|e| e.into_inner());
                let devices: Vec<Value> = (1..=devices).map(|id| json!({"id": id, "is_browser": false})).collect();
                json_response(json!({"status": 200, "devices": devices}))
            }
            "/v1/bookmarks" => {
                let items: Vec<Value> = s
                    .folder_names
                    .iter()
                    .map(|(id, title)| json!({"id": id, "title": title, "count": s.folders.get(id).map_or(0, BTreeSet::len)}))
                    .collect();
                json_response(json!({"items": items}))
            }
            p if p.starts_with("/v1/bookmarks/") && p[14..].parse::<u64>().is_ok() => {
                let folder = p[14..].parse::<u64>().unwrap_or(0);
                if !s.folder_names.contains_key(&folder) {
                    return response(404, b"{}".to_vec());
                }
                let ids = s.folders.get(&folder).cloned().unwrap_or_default();
                let items: Vec<Value> = ids.iter().filter_map(|id| self.title(*id)).map(|t| self.card(t)).collect();
                json_response(self.page(items, &q))
            }
            "/v1/history" => {
                // Noon of so many days ago.
                const AGO: [i64; 24] =
                    [0, 0, 1, 1, 1, 2, 2, 2, 2, 5, 5, 6, 9, 12, 12, 17, 23, 23, 45, 45, 60, 88, 120, 200];
                let now = crate::probe::unix_now() as i64;
                let offset = crate::kinopub::local_time(now).map_or(0, |t| t.5);
                let noon = crate::kinopub::local_day(now) * 86_400 - offset + 43_200;
                let seen = |i: usize| noon - (AGO[i.min(AGO.len() - 1)] + i as i64 / 24 * 40) * 86_400;
                let items: Vec<Value> = s
                    .history
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &(id, season, episode))| {
                        let t = self.title(id)?;
                        let own =
                            &t.info["seasons"][season.saturating_sub(1) as usize][episode.saturating_sub(1) as usize];
                        let media = if is_series(t.kind) {
                            let title = own["title"].as_str().map_or(format!("Серия номер {episode}"), str::to_owned);
                            let thumb = own["thumb"].as_str().map_or(t.poster.clone(), |n| format!("{BASE}/files/{n}"));
                            json!({"snumber": season, "number": episode, "title": title, "thumbnail": thumb})
                        } else {
                            // As KinoPub has it: a frame of the film.
                            let frame = self.titles.iter().rev().nth(t.id as usize % 5).map(|o| o.poster.clone());
                            json!({"snumber": 0, "number": 1, "title": "", "thumbnail": frame})
                        };
                        Some(json!({"item": self.card(t), "media": media, "last_seen": seen(i)}))
                    })
                    .collect();
                json_response(self.page(items, &q))
            }
            "/v1/types" => {
                let items: Vec<Value> =
                    TYPE_TITLES.iter().map(|(id, title)| json!({"id": id, "title": title})).collect();
                json_response(json!({"items": items}))
            }
            "/v1/items/search" => {
                s.searches += 1;
                let words = decode(q.get("q").map_or("", String::as_str)).to_lowercase();
                let field = q.get("field").map(String::as_str);
                let kind = q.get("type").map(String::as_str);
                let perpage = q.get("perpage").and_then(|p| p.parse().ok()).unwrap_or(20usize);
                if let Some(ids) = self.showcase.as_ref().and_then(|s| s.data["search"][&words].as_array()) {
                    let found = ids.iter().filter_map(Value::as_u64).filter_map(|id| self.title(id));
                    let items: Vec<Value> = found.map(|t| self.card(t)).collect();
                    return json_response(json!({"items": items}));
                }
                // A person plays in every third title; titles match their words.
                let items: Vec<Value> = self
                    .titles
                    .iter()
                    .filter(|t| kind.is_none_or(|k| t.kind == k))
                    .filter(|t| match field {
                        Some("actor") | Some("director") if !t.info.is_null() => {
                            let people = format!("{}, {}", t.info["cast"], t.info["director"]).to_lowercase();
                            people.contains(&words)
                        }
                        Some("actor") | Some("director") => t.id.is_multiple_of(3),
                        _ => t.title.to_lowercase().contains(&words),
                    })
                    .take(perpage)
                    .map(|t| self.card(t))
                    .collect();
                json_response(json!({"items": items}))
            }
            "/v1/collections" => {
                if let Some(own) = self.showcase.as_ref().and_then(|s| s.data["collections"].as_array()) {
                    let items = own.iter().enumerate();
                    let items =
                        items.map(|(i, c)| json!({"id": i + 1, "title": c["title"], "count": c["count"]})).collect();
                    return json_response(self.page(items, &q));
                }
                let names =
                    ["Космос", "Монстры", "Классика", "Чёрно-белое", "Приключения", "Ужасы", "Роботы", "Острова"];
                let items: Vec<Value> = (1..=46u64)
                    .map(|id| {
                        let name = names[(id as usize * 5) % names.len()];
                        json!({"id": id, "title": format!("{name} — подборка {id}"), "count": 6 + id % 9})
                    })
                    .collect();
                json_response(self.page(items, &q))
            }
            "/v1/collections/view" => {
                let id = num("id").unwrap_or(0);
                if let Some(s) = &self.showcase {
                    let own = &s.data["collections"][id.saturating_sub(1) as usize]["items"];
                    let ids = own.as_array().into_iter().flatten().filter_map(Value::as_u64);
                    let items: Vec<Value> = ids.filter_map(|i| self.title(i)).map(|t| self.card(t)).collect();
                    return json_response(json!({"items": items}));
                }
                let items: Vec<Value> = self
                    .titles
                    .iter()
                    .filter(|t| t.id % 46 == id % 46 || (t.id + id).is_multiple_of(9))
                    .take(16)
                    .map(|t| self.card(t))
                    .collect();
                json_response(json!({"items": items}))
            }
            "/v1/tv" => {
                if let Some(own) = self.showcase.as_ref().and_then(|s| s.data["channels"].as_array()) {
                    let items = own.iter().enumerate().map(|(i, c)| {
                        let logo = c["logo"].as_str().map(|l| format!("{BASE}/files/{l}")).unwrap_or_default();
                        json!({"id": i + 1, "title": c["title"], "stream": LIVE, "logos": {"s": logo}})
                    });
                    return json_response(json!({"channels": items.collect::<Vec<_>>()}));
                }
                let items: Vec<Value> = CHANNELS
                    .iter()
                    .enumerate()
                    .map(|(i, (title, url, logo))| {
                        let logo = logo.map(|l| format!("{BASE}/posters/{l}.jpg")).unwrap_or_default();
                        json!({"id": i + 1, "title": title, "stream": url, "logos": {"s": logo}})
                    })
                    .collect();
                json_response(json!({"channels": items}))
            }
            "/v1/bookmarks/get-item-folders" => {
                let item = num("item").unwrap_or(0);
                let folders: Vec<Value> = s
                    .folders
                    .iter()
                    .filter(|(_, ids)| ids.contains(&item))
                    .map(|(id, _)| json!({"id": id, "title": ""}))
                    .collect();
                json_response(json!({"folders": folders}))
            }
            "/v1/device/info" => {
                let st = s.streaming_type;
                let server = s.server;
                let t = s.device_toggles;
                json_response(json!({"device": {"id": 42, "settings": {
                    "streamingType": {"value": [
                        {"id": 1, "label": "HLS", "selected": u8::from(st == 1)},
                        {"id": 2, "label": "HLS2", "selected": u8::from(st == 2)},
                        {"id": 4, "label": "HLS4", "selected": u8::from(st == 4)},
                    ]},
                    "serverLocation": {"value": [
                        {"id": 7, "label": "Германия", "selected": u8::from(server == 7)},
                        {"id": 8, "label": "Нидерланды", "selected": u8::from(server == 8)},
                        {"id": 9, "label": "Россия", "selected": u8::from(server == 9)},
                    ]},
                    "support4k": {"value": t[0]}, "supportHevc": {"value": t[1]}, "supportHdr": {"value": t[2]},
                    "supportSsl": {"value": t[3]}, "mixedPlaylist": {"value": t[4]},
                }}}))
            }
            p if p.starts_with("/v1/items/") => {
                let id = p.trim_start_matches("/v1/items/").parse::<u64>().unwrap_or(0);
                match self.title(id) {
                    Some(t) => json_response(json!({"item": self.details(t, &s)})),
                    None => response(404, b"{}".to_vec()),
                }
            }
            p if p.starts_with("/posters/") => {
                let name = p.trim_start_matches("/posters/").trim_end_matches(".jpg");
                match POSTERS.iter().find(|(n, _)| *n == name) {
                    Some((_, bytes)) => response(200, bytes.to_vec()),
                    None => response(404, Vec::new()),
                }
            }
            p if p.starts_with("/files/") => match self.showcase.as_ref().and_then(|s| s.file(&p[7..])) {
                Some(bytes) => response(200, bytes),
                None => response(404, Vec::new()),
            },
            p if p.starts_with("/subs/") => response(200, Self::subtitles(p)),
            _ => response(404, b"{}".to_vec()),
        }
    }

    fn post(&self, path: &str, url: &str, body: Option<&Body>) -> Result<Response, NetError> {
        let q = query(url);
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let json_body: Value = match body {
            Some(Body::Json(j)) => serde_json::from_str(j).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        let field = |k: &str| json_body[k].as_u64().unwrap_or(0);
        match path {
            "/v1/device/notify" => json_response(json!({"status": 200})),
            "/v1/watching/togglewatchlist" => {
                let id = q.get("id").and_then(|v| v.parse().ok()).unwrap_or(0);
                if !s.watchlist.remove(&id) {
                    s.watchlist.insert(id);
                }
                json_response(json!({"status": 200}))
            }
            "/v1/bookmarks/add" => {
                s.folders.entry(field("folder")).or_default().insert(field("item"));
                json_response(json!({"status": 200}))
            }
            "/v1/bookmarks/remove-item" => {
                if let Some(ids) = s.folders.get_mut(&field("folder")) {
                    ids.remove(&field("item"));
                }
                json_response(json!({"status": 200}))
            }
            p if p.starts_with("/v1/device/") && p.ends_with("/settings") => {
                if let Some(t) = json_body["streamingType"].as_u64() {
                    s.streaming_type = t;
                }
                if let Some(id) = json_body["serverLocation"].as_u64() {
                    s.server = id;
                }
                for (i, key) in crate::details::TOGGLES.iter().enumerate() {
                    if let Some(v) = json_body[*key].as_u64() {
                        s.device_toggles[i] = u8::from(v != 0);
                    }
                }
                s.settings_applied += 1;
                json_response(json!({"status": 200}))
            }
            "/v1/history/clear-for-item" => {
                let id = field("id");
                s.history.retain(|h| h.0 != id);
                s.history_cleared += 1;
                json_response(json!({"status": 200}))
            }
            "/v1/bookmarks/create" => {
                let title = json_body["title"].as_str().unwrap_or("").to_owned();
                let id = s.folder_names.keys().max().copied().unwrap_or(0) + 1;
                s.folder_names.insert(id, title.clone());
                json_response(json!({"status": 200, "folder": {"id": id, "title": title}}))
            }
            "/v1/bookmarks/remove-folder" => {
                let folder = field("folder");
                s.folder_names.remove(&folder);
                s.folders.remove(&folder);
                json_response(json!({"status": 200}))
            }
            // Signing in: a code that is approved at once.
            "/oauth2/device" => json_response(json!({
                "code": "fake-code", "user_code": "FAKE00", "verification_uri": "https://kino.pub/device",
                "expires_in": 300, "interval": 1, "access_token": "fake", "refresh_token": "fake", "expires_in_token": 3600,
            })),
            "/oauth2/token" => {
                json_response(json!({"access_token": "fake", "refresh_token": "fake", "expires_in": 315360000}))
            }
            _ => response(404, b"{}".to_vec()),
        }
    }
}

/// In place of a status: the server takes the connection and says nothing;
/// there is no server.
pub const SILENT: u32 = 0;
pub const NOBODY: u32 = 1;

/// The address of a server on this device that has nothing: to anything
/// under `/refused-<status>/` it answers with that status and a page.
fn refusing() -> &'static str {
    static AT: OnceLock<String> = OnceLock::new();
    AT.get_or_init(|| {
        use std::io::{BufRead, BufReader, Write};
        let Ok(listener) = std::net::TcpListener::bind("127.0.0.1:0") else { return String::new() };
        let port = listener.local_addr().map_or(0, |a| a.port());
        let serve = move || {
            let mut kept = Vec::new();
            for mut c in listener.incoming().flatten() {
                let mut head = BufReader::new(&c).lines().map_while(Result::ok).take_while(|l| !l.is_empty());
                let asked = head.next().unwrap_or_default();
                head.for_each(drop);
                let status = asked.split_once("/refused-").and_then(|(_, rest)| rest.split('/').next());
                let status = status.unwrap_or("404");
                if status == SILENT.to_string() {
                    kept.push(c);
                    continue;
                }
                let page = "<html>Not here</html>";
                let _ = write!(
                    c,
                    "HTTP/1.1 {status} Made up\r\nServer: made-up\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                    page.len()
                );
            }
        };
        let _ = std::thread::Builder::new().name("kpuppy-refusing".into()).spawn(serve);
        format!("http://127.0.0.1:{port}")
    })
}

impl Fake {
    /// The network, for a server that is real: on the TV those of the public
    /// streams, which the TV's media server plays; anywhere the one that
    /// refuses.
    fn real(&self, url: &str) -> Option<&Http> {
        let real = !url.starts_with(BASE) && (cfg!(target_arch = "arm") || url.starts_with("http://127.0.0.1"));
        real.then(|| self.net.get_or_init(|| Http::new("KPuppy test".into())))
    }

    /// What nobody is asked for: a public stream is there.
    fn made_up(&self, url: &str) -> Result<Response, NetError> {
        if url.starts_with(BASE) {
            return self.send(&Request::get(url.to_owned()));
        }
        response(200, b"#EXTM3U\n#EXTINF:6,\nsegment.ts\n".to_vec())
    }
}

impl Transport for Fake {
    fn send(&self, request: &Request) -> Result<Response, NetError> {
        // As long as the app waits for an answer (Http::new).
        self.send_anew(request, Duration::from_secs(20))
    }

    fn send_anew(&self, request: &Request, limit: Duration) -> Result<Response, NetError> {
        use std::sync::atomic::Ordering::Relaxed;
        let may_hang = ["/v1/items/media-links?", "/v1/watching?"].iter().any(|path| request.url.contains(path));
        if may_hang && self.hang.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok() {
            std::thread::sleep(limit);
            return Err(NetError::Timeout);
        }
        let delay = self.delay_ms.load(Relaxed);
        if delay > 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
        let Some(rest) = request.url.strip_prefix(BASE) else {
            return Err(NetError::Connection("the made-up KinoPub answers only its own addresses".into()));
        };
        let path = rest.split('?').next().unwrap_or("");
        if self.blocked.load(std::sync::atomic::Ordering::Relaxed) && !path.starts_with("/posters/") {
            return Err(NetError::Cut("made up: no handshake".into()));
        }
        match request.method {
            "POST" => self.post(path, rest, request.body.as_ref()),
            _ => self.get(path, rest),
        }
    }

    fn ask(&self, url: &str, limit: std::time::Duration) -> Result<(Response, Giver), NetError> {
        match self.real(url) {
            Some(net) => net.ask(url, limit),
            None => Ok((self.made_up(url)?, Giver { host: crate::net::host(url).to_owned(), said: String::new() })),
        }
    }

    fn open(&self, url: &str) -> Result<Open, NetError> {
        if let Some(net) = self.real(url) {
            return net.open(url);
        }
        let r = self.made_up(url)?;
        Ok((r.status, Some(r.body.len() as u64), Box::new(std::io::Cursor::new(r.body))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::details;

    #[test]
    fn answers_what_the_card_and_the_player_ask() {
        let fake = Fake::new();
        let movie = fake.of_kind("movie")[0].id;
        let get = |url: String| fake.send(&Request::get(url)).unwrap();
        let r = get(format!("{BASE}/v1/items/{movie}?nolinks=1"));
        let d = details::parse_details(&r.body).unwrap();
        assert_eq!(d.item.id, movie);
        assert!(!d.videos.is_empty() && d.seasons.is_empty());
        let series = fake.of_kind("serial")[0].id;
        let d = details::parse_details(&get(format!("{BASE}/v1/items/{series}?nolinks=1")).body).unwrap();
        assert!(d.seasons.len() >= 2);
        let mid = &d.seasons[0].episodes[0].media_id;
        let links = details::parse_media_links(&get(format!("{BASE}/v1/items/media-links?mid={mid}")).body).unwrap();
        assert!(!links.files.is_empty() && links.subtitles.len() == 2);
        // A position goes in and comes back as progress.
        get(format!("{BASE}/v1/watching/marktime?id={series}&time=120&video=1&season=1"));
        let p = details::parse_progress(
            &get(format!("{BASE}/v1/watching?id={series}&video=1&season=1")).body,
            Some(1),
            Some(1),
        );
        assert_eq!(p.and_then(|w| w.time), Some(120.0));
        assert!(fake.state().contains("\"marks\":1"));
        let subs = crate::subtitles::parse(&get(links.subtitles[0].url.clone()).body);
        assert!(subs.len() > 100);
        assert!(fake.send(&Request::get("https://example.com/x".into())).is_err());
    }
}
