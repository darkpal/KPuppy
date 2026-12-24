//! A title's details as the card, the seasons screen and the player use
//! them, and the web app's rules around them (native/SPEC.md sections 6
//! and 7):
//!
//! - parsing of /v1/items/<id>?nolinks=1, media-links, /v1/watching, the
//!   device's settings and bookmark folders (getItem, getMediaLinks,
//!   getWatchingProgress, getDeviceInfo, getBookmarkFolders in
//!   src/api/kinopub.ts);
//! - which episode "Continue" plays and the neighbours of an episode
//!   (src/utils/episodes.ts), film versions (src/utils/videoVersions.ts);
//! - qualities and the stream address (src/webos/player.ts);
//! - where playback resumes (src/utils/watching.ts);
//! - audio track names and the remembered voice (src/storage.ts);
//! - subtitle languages and their order (src/utils/subtitles.ts).
//!
//! Values the server sometimes sends as strings or nulls are read leniently,
//! as the web app does.

use serde_json::Value;

use crate::kinopub::{Genre, Item, num, parse, text, title_of};
use crate::net::{Body, Request};

// ---------- Values ----------

/// Progress on the server: status -1 not started, 0 watching, 1 watched.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Watching {
    pub status: Option<i64>,
    /// Seconds.
    pub time: Option<f64>,
}

pub const NOT_STARTED: i64 = -1;
pub const IN_PROGRESS: i64 = 0;
pub const WATCHED: i64 = 1;

impl Watching {
    /// Nested `watching: {time, status}` or flat `time` / `status`
    /// (normalizeWatchingProgress).
    fn from_json(v: &Value) -> Option<Watching> {
        let read = |o: &Value| {
            let time = o.get("time").and_then(Value::as_f64);
            let status = o.get("status").and_then(Value::as_i64);
            (time.is_some() || status.is_some()).then_some(Watching { status, time })
        };
        if let Some(nested) = v.get("watching").filter(|w| w.is_object())
            && let Some(w) = read(nested)
        {
            return Some(w);
        }
        read(v)
    }

    pub fn watched(&self) -> bool {
        self.status == Some(WATCHED)
    }
}

/// One stream file: a quality and its addresses by type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    /// "1080p", "720p", …
    pub quality: String,
    pub http: String,
    pub hls: String,
    pub hls2: String,
    pub hls4: String,
}

impl File {
    fn from_json(v: &Value) -> File {
        let urls = v.get("urls").filter(|u| u.is_object()).or_else(|| v.get("url")).unwrap_or(&Value::Null);
        File {
            quality: text(&v["quality"]),
            http: text(&urls["http"]),
            hls: text(&urls["hls"]),
            hls2: text(&urls["hls2"]),
            hls4: text(&urls["hls4"]),
        }
    }

    fn url(&self, kind: &str) -> &str {
        match kind {
            "http" => &self.http,
            "hls" => &self.hls,
            "hls2" => &self.hls2,
            "hls4" => &self.hls4,
            _ => "",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub id: i64,
    pub index: i64,
    pub codec: String,
    pub channels: u32,
    pub lang: String,
    /// "Дубляж", "Многоголосый", …
    pub kind: String,
    /// The studio or author of the voice.
    pub author: String,
}

impl Audio {
    fn from_json(v: &Value) -> Audio {
        Audio {
            id: num(&v["id"]) as i64,
            index: num(&v["index"]) as i64,
            codec: text(&v["codec"]),
            channels: num(&v["channels"]) as u32,
            lang: text(&v["lang"]),
            kind: text(&v["type"]["title"]),
            author: text(&v["author"]["title"]),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Subtitle {
    pub lang: String,
    /// Seconds the cues are moved by.
    pub shift: f64,
    pub embed: bool,
    pub forced: bool,
    pub file: String,
    pub url: String,
}

impl Subtitle {
    fn from_json(v: &Value, index: usize) -> Subtitle {
        let lang = [&v["lang"], &v["language"], &v["title"]].iter().map(|l| text(l)).find(|l| !l.is_empty());
        Subtitle {
            lang: lang.unwrap_or_else(|| format!("sub{}", index + 1)),
            shift: num(&v["shift"]),
            embed: truthy(&v["embed"]),
            forced: truthy(&v["forced"]),
            file: text(&v["file"]),
            url: text(&v["url"]),
        }
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Null => false,
        _ => num(v) != 0.0,
    }
}

fn list<T>(v: &Value, f: impl Fn(&Value, usize) -> T) -> Vec<T> {
    v.as_array().map(|a| a.iter().enumerate().map(|(i, x)| f(x, i)).collect()).unwrap_or_default()
}

/// A film's version or a series' episode: the same fields in KinoPub.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Video {
    /// The media id for media-links (a number or a string).
    pub media_id: String,
    pub number: u32,
    pub title: String,
    /// Episodes only.
    pub thumbnail: String,
    /// Seconds; 0 unknown.
    pub duration: u32,
    pub files: Vec<File>,
    pub audios: Vec<Audio>,
    pub subtitles: Vec<Subtitle>,
    /// The server's "watched" flag (episodes also take a finished status).
    pub watched: bool,
    pub watching: Option<Watching>,
}

impl Video {
    fn from_json(v: &Value, episode: bool) -> Video {
        let watching = Watching::from_json(v);
        let watched = match v.get("watched") {
            Some(w) if w.is_number() || w.is_string() => num(w) == 1.0,
            _ => episode && watching.is_some_and(|w| w.watched()),
        };
        Video {
            media_id: text(&v["id"]),
            number: num(&v["number"]) as u32,
            title: text(&v["title"]),
            thumbnail: text(&v["thumbnail"]),
            duration: num(&v["duration"]).max(0.0) as u32,
            files: list(&v["files"], |f, _| File::from_json(f)),
            audios: list(&v["audios"], |a, _| Audio::from_json(a)),
            subtitles: list(&v["subtitles"], Subtitle::from_json),
            watched,
            watching,
        }
    }

    /// Finished: watched, or the server says so (isEpisodeFinished).
    pub fn finished(&self) -> bool {
        self.watched || self.watching.is_some_and(|w| w.watched())
    }

    /// Started at all (episodeHasProgress).
    fn has_progress(&self) -> bool {
        self.finished() || self.watching.is_some_and(|w| w.time.unwrap_or(0.0) > 0.0 || w.status == Some(IN_PROGRESS))
    }

    /// Seconds watched while not finished, for a progress bar.
    pub fn progress_time(&self) -> Option<f64> {
        let t = self.watching?.time?;
        (t > 0.0 && !self.finished()).then_some(t)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Season {
    pub number: u32,
    pub title: String,
    pub episodes: Vec<Video>,
    pub watching: Option<Watching>,
}

impl Season {
    fn from_json(v: &Value) -> Season {
        let mut episodes = list(&v["episodes"], |e, _| Video::from_json(e, true));
        episodes.sort_by_key(|e| e.number);
        Season {
            number: num(&v["number"]) as u32,
            title: text(&v["title"]),
            episodes,
            watching: Watching::from_json(v),
        }
    }

    fn watched(&self) -> bool {
        self.watching.is_some_and(|w| w.watched())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    /// The card fields, as the rows show them.
    pub item: Item,
    pub plot: String,
    /// Landscape banner; empty if KinoPub has none (the card shows no
    /// portrait poster full screen, as the web app).
    pub wide: String,
    pub big: String,
    pub medium: String,
    pub directors: Vec<String>,
    pub actors: Vec<String>,
    pub countries: Vec<String>,
    pub genres: Vec<Genre>,
    pub videos: Vec<Video>,
    /// In order of their numbers.
    pub seasons: Vec<Season>,
    pub finished: bool,
    /// Seconds or minutes, as KinoPub sends it (see `duration_minutes`).
    pub duration_average: f64,
    pub trailer: String,
    /// The title's number on IMDb, 0 if KinoPub does not say.
    pub imdb_id: u32,
}

/// People as a comma-separated string or a list of objects.
fn people(string: &Value, array: &Value) -> Vec<String> {
    match string.as_str() {
        Some(s) => s.split(',').map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).collect(),
        None => list(array, |p, _| title_of(p)).into_iter().filter(|n| !n.is_empty()).collect(),
    }
}

pub fn parse_details(body: &[u8]) -> Result<Details, String> {
    let v = parse(body)?;
    let item = &v["item"];
    if !item.is_object() {
        return Err("no item".into());
    }
    let posters = &item["posters"];
    let mut seasons = list(&item["seasons"], |s, _| Season::from_json(s));
    seasons.sort_by_key(|s| s.number);
    Ok(Details {
        item: Item::from_json(item),
        plot: crate::kinopub::prose(&item["plot"]),
        wide: text(&posters["wide"]).trim().to_owned(),
        big: text(&posters["big"]),
        medium: text(&posters["medium"]),
        imdb_id: num(&item["imdb"]).max(0.0) as u32,
        directors: people(&item["director"], &item["directors"]),
        actors: people(&item["cast"], &item["actors"]),
        countries: list(&item["countries"], |c, _| title_of(c)).into_iter().filter(|c| !c.is_empty()).collect(),
        genres: list(&item["genres"], |g, _| Genre {
            id: num(&g["id"]) as u64,
            title: title_of(g),
            kind: text(&g["type"]),
        })
        .into_iter()
        .filter(|g| !g.title.is_empty())
        .collect(),
        videos: list(&item["videos"], |x, _| Video::from_json(x, false)),
        seasons,
        finished: truthy(&item["finished"]),
        duration_average: num(&item["duration"]["average"]),
        trailer: text(&item["trailer"]["url"]),
    })
}

impl Details {
    pub fn is_series(&self) -> bool {
        !self.seasons.is_empty()
    }

    /// Minutes for the card's meta line: a version's own length, else the
    /// average (KinoPub gives it in seconds above 300, else in minutes).
    pub fn duration_minutes(&self, version: Option<&Video>) -> Option<u32> {
        if let Some(v) = version.filter(|v| v.duration > 0) {
            return Some(v.duration / 60);
        }
        let avg = self.duration_average;
        (avg > 0.0).then(|| if avg > 300.0 { (avg / 60.0) as u32 } else { avg as u32 })
    }

    /// The season and episode, if they exist.
    pub fn episode(&self, season: u32, episode: u32) -> Option<&Video> {
        self.seasons.iter().find(|s| s.number == season)?.episodes.iter().find(|e| e.number == episode)
    }

    pub fn episode_mut(&mut self, season: u32, episode: u32) -> Option<&mut Video> {
        self.seasons.iter_mut().find(|s| s.number == season)?.episodes.iter_mut().find(|e| e.number == episode)
    }

    /// The card fields, and how much of a film was watched (proposal 6).
    pub fn meta(&self) -> crate::kinopub::Meta {
        let i = &self.item;
        let (watched, position) = match default_video(&self.videos) {
            Some(v) if !self.is_series() && v.duration > 0 => v
                .progress_time()
                .map_or((0.0, 0), |t| ((t / v.duration as f64).clamp(0.0, 1.0) as f32, t.max(0.0) as u32)),
            _ => (0.0, 0),
        };
        let next = match continue_action(&self.seasons) {
            Some(ContinueAction::Start { season, episode } | ContinueAction::Continue { season, episode }) => {
                Some((season, episode))
            }
            _ => None,
        };
        crate::kinopub::Meta {
            imdb: i.imdb,
            kinopoisk: i.kinopoisk,
            percent: i.percent,
            quality: i.quality,
            year: i.year,
            watched,
            position,
            next,
            wide: self.wide.clone(),
            plot: self.plot.clone(),
            minutes: self.duration_minutes(default_video(&self.videos)).unwrap_or(0).min(u16::MAX as u32) as u16,
            genres: i.genres.clone(),
            countries: i.countries.clone(),
        }
    }

    /// The film's versions when it has more than one (hasVideoVersions).
    pub fn versions(&self) -> &[Video] {
        if self.videos.len() > 1 { &self.videos } else { &[] }
    }
}

// ---------- Media links, progress, device, folders ----------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaLinks {
    pub files: Vec<File>,
    pub subtitles: Vec<Subtitle>,
}

pub fn parse_media_links(body: &[u8]) -> Result<MediaLinks, String> {
    let v = parse(body)?;
    Ok(MediaLinks {
        files: list(&v["files"], |f, _| File::from_json(f)),
        subtitles: list(&v["subtitles"], Subtitle::from_json)
            .into_iter()
            .filter(|s| !s.url.is_empty() || !s.lang.is_empty())
            .collect(),
    })
}

/// The progress of one video or episode from /v1/watching
/// (getWatchingProgress).
pub fn parse_progress(body: &[u8], video: Option<u32>, season: Option<u32>) -> Option<Watching> {
    let v = parse(body).ok()?;
    let item = if v.get("item").is_some_and(Value::is_object) { &v["item"] } else { &v };
    if !item.is_object() {
        return None;
    }
    let number = |x: &Value| num(&x["number"]) as u32;
    if let (Some(season), Some(seasons)) = (season, item["seasons"].as_array()) {
        let matched = seasons.iter().find(|s| number(s) == season).or(seasons.first());
        if let Some(episodes) = matched.and_then(|s| s["episodes"].as_array()) {
            let episode = match video {
                Some(n) => episodes.iter().find(|e| number(e) == n),
                None => episodes.first(),
            };
            if let Some(w) = episode.and_then(Watching::from_json) {
                return Some(w);
            }
        }
    }
    if let Some(videos) = item["videos"].as_array() {
        let matched = video.and_then(|n| videos.iter().find(|x| number(x) == n)).or(videos.first());
        if let Some(w) = matched.and_then(Watching::from_json) {
            return Some(w);
        }
    }
    Watching::from_json(item)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub id: u64,
    pub label: String,
    pub selected: bool,
}

/// The device's on/off settings, in the order of the settings screen.
pub const TOGGLES: [&str; 5] = ["support4k", "supportHevc", "supportHdr", "supportSsl", "mixedPlaylist"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: u64,
    pub server_location: Vec<Choice>,
    pub streaming_type: Vec<Choice>,
    /// The values of TOGGLES.
    pub toggles: [bool; 5],
}

impl Device {
    /// The server its videos come from, by its name in the list.
    pub fn server(&self) -> &str {
        self.server_location.iter().find(|c| c.selected).map_or("unknown", |c| &c.label)
    }

    /// The streaming type chosen for the device, lower case ("hls4").
    pub fn streaming_type(&self) -> Option<String> {
        self.streaming_type.iter().find(|c| c.selected).map(|c| c.label.to_lowercase())
    }
}

pub fn parse_device(body: &[u8]) -> Result<Device, String> {
    let v = parse(body)?;
    let d = &v["device"];
    if !d.is_object() {
        return Err("no device".into());
    }
    let choices = |key: &str| {
        list(&d["settings"][key]["value"], |c, _| Choice {
            id: num(&c["id"]) as u64,
            label: text(&c["label"]),
            selected: num(&c["selected"]) == 1.0,
        })
    };
    Ok(Device {
        id: num(&d["id"]) as u64,
        server_location: choices("serverLocation"),
        streaming_type: choices("streamingType"),
        toggles: TOGGLES.map(|key| num(&d["settings"][key]["value"]) != 0.0),
    })
}

/// The settings the web app gives a new install once
/// (buildPreferredDeviceSettings in src/preferredDefaults.ts): 4K, HEVC,
/// HDR, SSL on, mixed playlists off, servers in the Netherlands and the
/// classic HLS streams (their voice is chosen by address). Not 4K and HDR on
/// a TV that is not `uhd`: it would play none of them, and they come first.
pub fn preferred_settings(device: &Device, uhd: bool) -> Value {
    let uhd = u8::from(uhd);
    let mut s = serde_json::json!({
        "support4k": uhd, "supportHevc": 1, "supportHdr": uhd, "supportSsl": 1, "mixedPlaylist": 0,
    });
    let find = |choices: &[Choice], test: &dyn Fn(&str) -> bool| {
        choices.iter().find(|c| test(c.label.trim().to_lowercase().as_str())).map(|c| c.id)
    };
    let netherlands = find(&device.server_location, &|l| l == "нидерланды" || l == "netherlands")
        .or_else(|| find(&device.server_location, &|l| l.contains("netherlands") || l.contains("нидерланд")));
    if let Some(id) = netherlands {
        s["serverLocation"] = id.into();
    }
    if let Some(id) = find(&device.streaming_type, &|l| l == "hls") {
        s["streamingType"] = id.into();
    }
    s
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    pub id: u64,
    pub title: String,
    pub count: u32,
}

fn folder(v: &Value) -> Folder {
    Folder { id: num(&v["id"]) as u64, title: text(&v["title"]), count: num(&v["count"]).max(0.0) as u32 }
}

/// /v1/bookmarks (`items`) or get-item-folders (`folders`).
pub fn parse_folders(body: &[u8]) -> Result<Vec<Folder>, String> {
    let v = parse(body)?;
    let key = if v.get("folders").is_some() { "folders" } else { "items" };
    Ok(list(&v[key], |f, _| folder(f)))
}

/// The titles of a list: /v1/items/similar, a search, a collection. They
/// are read one after another: a collection can be 3 MB, and the tree of
/// all of it would take many times that.
pub fn parse_items(body: &[u8]) -> Result<Vec<Item>, String> {
    #[derive(serde::Deserialize)]
    struct Answer {
        #[serde(default)]
        items: Titles,
    }
    serde_json::from_slice::<Answer>(body).map(|a| a.items.0).map_err(|e| format!("JSON: {e}"))
}

#[derive(Default)]
struct Titles(Vec<Item>);

impl<'de> serde::Deserialize<'de> for Titles {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Titles, D::Error> {
        struct Each;
        impl<'de> serde::de::Visitor<'de> for Each {
            type Value = Titles;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a list of titles")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Titles, A::Error> {
                let mut titles = Vec::new();
                while let Some(v) = seq.next_element::<Value>()? {
                    titles.push(Item::from_json(&v));
                }
                Ok(Titles(titles))
            }
            // Anything but a list is an empty one.
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Titles, A::Error> {
                while map.next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?.is_some() {}
                Ok(Titles::default())
            }
            fn visit_unit<E>(self) -> Result<Titles, E> {
                Ok(Titles::default())
            }
            fn visit_bool<E>(self, _: bool) -> Result<Titles, E> {
                Ok(Titles::default())
            }
            fn visit_u64<E>(self, _: u64) -> Result<Titles, E> {
                Ok(Titles::default())
            }
            fn visit_str<E>(self, _: &str) -> Result<Titles, E> {
                Ok(Titles::default())
            }
        }
        d.deserialize_any(Each)
    }
}

// ---------- Requests ----------

fn query(pairs: &[(&str, Option<String>)]) -> String {
    pairs.iter().filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}={v}"))).collect::<Vec<_>>().join("&")
}

pub fn media_links_request(base: &str, media_id: &str) -> Request {
    Request::get(format!("{base}/v1/items/media-links?mid={}", crate::net::encode(media_id)))
}

pub fn progress_request(base: &str, id: u64, video: Option<u32>, season: Option<u32>) -> Request {
    let q = query(&[
        ("id", Some(id.to_string())),
        ("video", video.map(|v| v.to_string())),
        ("season", season.map(|s| s.to_string())),
    ]);
    Request::get(format!("{base}/v1/watching?{q}"))
}

/// Where playback stopped (markTime): a GET, as the web app sends it.
pub fn marktime_request(base: &str, id: u64, time: u32, video: Option<u32>, season: Option<u32>) -> Request {
    let q = query(&[
        ("id", Some(id.to_string())),
        ("time", Some(time.to_string())),
        ("video", video.map(|v| v.to_string())),
        ("season", season.map(|s| s.to_string())),
    ]);
    Request::get(format!("{base}/v1/watching/marktime?{q}"))
}

pub fn toggle_watched_request(base: &str, id: u64, video: Option<u32>, season: Option<u32>) -> Request {
    let q = query(&[
        ("id", Some(id.to_string())),
        ("video", video.map(|v| v.to_string())),
        ("season", season.map(|s| s.to_string())),
    ]);
    Request::get(format!("{base}/v1/watching/toggle?{q}"))
}

pub fn toggle_watchlist_request(base: &str, id: u64) -> Request {
    Request::post(format!("{base}/v1/watching/togglewatchlist?id={id}"), Body::Form(String::new()))
}

pub fn similar_request(base: &str, id: u64) -> Request {
    Request::get(format!("{base}/v1/items/similar?id={id}"))
}

pub fn folders_request(base: &str) -> Request {
    Request::get(format!("{base}/v1/bookmarks"))
}

pub fn item_folders_request(base: &str, id: u64) -> Request {
    Request::get(format!("{base}/v1/bookmarks/get-item-folders?item={id}"))
}

pub fn bookmark_request(base: &str, item: u64, folder: u64, add: bool) -> Request {
    let path = if add { "add" } else { "remove-item" };
    let body = serde_json::json!({ "item": item, "folder": folder }).to_string();
    Request::post(format!("{base}/v1/bookmarks/{path}"), Body::Json(body))
}

pub fn device_request(base: &str) -> Request {
    Request::get(format!("{base}/v1/device/info"))
}

pub fn device_settings_request(base: &str, device: u64, settings: &Value) -> Request {
    Request::post(format!("{base}/v1/device/{device}/settings"), Body::Json(settings.to_string()))
}

// ---------- Episodes and versions ----------

/// What the card's main button does for a series (getContinueAction).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContinueAction {
    /// Nothing watched yet.
    Start { season: u32, episode: u32 },
    /// The first episode not finished.
    Continue { season: u32, episode: u32 },
    /// Every episode finished: the button opens the seasons.
    Completed,
}

pub fn continue_action(seasons: &[Season]) -> Option<ContinueAction> {
    if seasons.is_empty() {
        return None;
    }
    let mut progress = false;
    let mut first: Option<(u32, u32)> = None;
    for season in seasons {
        let season_watched = season.watched();
        progress |= season_watched;
        for episode in &season.episodes {
            progress |= episode.has_progress() || season_watched;
            if first.is_none() && !(season_watched || episode.finished()) {
                first = Some((season.number, episode.number));
            }
        }
    }
    Some(match first {
        None => ContinueAction::Completed,
        Some((season, episode)) if !progress => ContinueAction::Start { season, episode },
        Some((season, episode)) => ContinueAction::Continue { season, episode },
    })
}

/// A season and an episode.
pub type EpisodeRef = (u32, u32);

/// The episodes before and after one, across seasons (getEpisodeNeighbors).
pub fn neighbors(seasons: &[Season], season: u32, episode: u32) -> (Option<EpisodeRef>, Option<EpisodeRef>) {
    let all: Vec<(u32, u32)> =
        seasons.iter().flat_map(|s| s.episodes.iter().map(move |e| (s.number, e.number))).collect();
    match all.iter().position(|&t| t == (season, episode)) {
        Some(i) => (i.checked_sub(1).map(|p| all[p]), all.get(i + 1).copied()),
        None => (None, None),
    }
}

/// The version a film starts with: one in progress, else the first
/// (pickDefaultVideo).
pub fn default_video(videos: &[Video]) -> Option<&Video> {
    videos.iter().find(|v| !v.watching.is_some_and(|w| w.watched()) && v.progress_time().is_some()).or(videos.first())
}

/// A version by number, else the default one (findVideoByNumber).
pub fn find_video(videos: &[Video], number: Option<u32>) -> Option<&Video> {
    match number {
        Some(n) => videos.iter().find(|v| v.number == n).or_else(|| default_video(videos)),
        None => default_video(videos),
    }
}

/// A version's name, or "<unnamed> N" (videoVersionLabel).
pub fn version_label(video: &Video, unnamed: &str) -> String {
    let title = video.title.trim();
    if title.is_empty() { format!("{unnamed} {}", video.number) } else { title.to_owned() }
}

/// The same for a button without much room: without the word «version» and
/// what the quality beside it says, if the versions still differ then.
pub fn version_short(versions: &[Video], number: u32, unnamed: &str) -> String {
    const VERSION: [&str; 4] = ["версия", "версія", "version", "fassung"];
    const QUALITY: [&str; 13] =
        ["4k", "uhd", "2160p", "1080p", "720p", "480p", "fullhd", "fhd", "hd", "hdr", "hdr10", "hdr10+", "sdr"];
    let without = |v: &Video, drop: &[&[&str]]| {
        let whole = version_label(v, unnamed);
        let bare = |w: &str| w.trim_matches(|c: char| c != '+' && !c.is_alphanumeric()).to_lowercase();
        let kept: Vec<&str> =
            whole.split_whitespace().filter(|w| !drop.iter().any(|d| d.contains(&bare(w).as_str()))).collect();
        let kept = kept.join(" ");
        let kept = kept.trim_matches(|c: char| c.is_whitespace() || ",.-–—()".contains(c));
        if kept.chars().any(char::is_alphabetic) { kept.to_owned() } else { whole }
    };
    let Some(chosen) = versions.iter().find(|v| v.number == number) else { return String::new() };
    for drop in [&[&VERSION[..], &QUALITY[..]][..], &[&VERSION[..]]] {
        let name = without(chosen, drop);
        if versions.iter().all(|v| v.number == number || without(v, drop) != name) {
            return name;
        }
    }
    version_label(chosen, unnamed)
}

// ---------- Qualities and streams ----------

pub const QUALITY_ORDER: [&str; 4] = ["2160p", "1080p", "720p", "480p"];

/// The qualities a file list offers, best first (getAvailableQualities).
pub fn qualities(files: &[File]) -> Vec<&'static str> {
    QUALITY_ORDER.iter().copied().filter(|q| files.iter().any(|f| f.quality == *q)).collect()
}

/// The address to play (getStreamUrl): the preferred quality, else the
/// best; with `classic`, the classic HLS address when there is one (its
/// voices are chosen by address); else the device's streaming type, then
/// hls4, hls2, hls, http.
pub fn stream_url(
    files: &[File],
    quality: Option<&str>,
    streaming_type: Option<&str>,
    classic: bool,
) -> Option<String> {
    let file = of_quality(files, quality)?;
    if classic && !file.hls.is_empty() {
        return Some(file.hls.clone());
    }
    if let Some(kind) = streaming_type
        && !file.url(kind).is_empty()
    {
        return Some(file.url(kind).to_owned());
    }
    KINDS.iter().map(|k| file.url(k)).find(|u| !u.is_empty()).map(str::to_owned)
}

/// The file of this quality, else the best.
fn of_quality<'a>(files: &'a [File], quality: Option<&str>) -> Option<&'a File> {
    let named = quality.and_then(|q| files.iter().find(|f| f.quality == q));
    let best = || QUALITY_ORDER.iter().find_map(|q| files.iter().find(|f| f.quality == *q));
    named.or_else(best).or(files.first())
}

/// The address of one kind only, of the same file as `stream_url`'s.
pub fn url_of_kind(files: &[File], quality: Option<&str>, kind: &str) -> Option<String> {
    of_quality(files, quality).map(|f| f.url(kind).to_owned()).filter(|u| !u.is_empty())
}

/// The kinds a video comes in, the preferred first.
const KINDS: [&str; 4] = ["hls4", "hls2", "hls", "http"];

/// The kind of this name, if there is one.
pub fn kind(name: &str) -> Option<&'static str> {
    KINDS.iter().find(|k| **k == name).copied()
}

/// The other kinds of the stream at `url`, one of these files', each with
/// its address.
pub fn other_kinds(files: &[File], url: &str) -> Vec<(&'static str, String)> {
    let first_voice = |url: &str| with_audio_index(url, 0);
    let own = first_voice(url);
    let is = |file: &File, kind: &str| !file.url(kind).is_empty() && first_voice(file.url(kind)) == own;
    let Some(file) = files.iter().find(|f| KINDS.iter().any(|k| is(f, k))) else { return Vec::new() };
    let others = KINDS.iter().filter(|k| !file.url(k).is_empty() && !is(file, k));
    others.map(|k| (*k, file.url(k).to_owned())).collect()
}

/// Classic KinoPub HLS chooses the voice by playlist: `master-v1aN`
/// (withHlsAudioIndex). Other addresses come back unchanged.
pub fn with_audio_index(url: &str, index: usize) -> String {
    let lower = url.to_ascii_lowercase();
    let Some(at) = lower.find("master-v1a") else { return url.to_owned() };
    let digits_from = at + "master-v1a".len();
    let digits = url[digits_from..].chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return url.to_owned();
    }
    format!("{}{}{}", &url[..digits_from], index + 1, &url[digits_from + digits..])
}

/// Where the server of an address is: "nl" of `…?loc=nl`, as KinoPub writes
/// it. Empty if the address does not tell.
pub fn place(url: &str) -> &str {
    let query = url.split_once('?').map_or("", |(_, q)| q);
    let place = query.split('&').find_map(|p| p.strip_prefix("loc=")).unwrap_or("");
    if place.len() <= 3 && place.chars().all(|c| c.is_ascii_alphanumeric()) { place } else { "" }
}

/// Classic HLS with the voice in its address.
pub fn audio_by_address(url: &str) -> bool {
    with_audio_index(url, 1) != url || with_audio_index(url, 0) != url
}

// ---------- Resume ----------

/// Where an episode resumes (getResumeTime): from the start if finished or
/// within 30 s of the end.
pub fn resume_time(watching: Option<Watching>, duration: u32) -> u32 {
    let Some(w) = watching else { return 0 };
    let time = w.time.unwrap_or(0.0).floor().max(0.0) as u32;
    if time == 0 || w.watched() || (duration > 0 && time + 30 >= duration) {
        return 0;
    }
    time
}

/// The later of the server's progress and the app's own snapshot, which
/// survives the TV being switched off mid-request (mergeResumeTime).
pub fn merge_resume(server: Option<Watching>, local: u32, duration: u32) -> u32 {
    if server.is_some_and(|w| w.watched()) {
        return 0;
    }
    let server_time = resume_time(server, duration);
    if local <= server_time {
        return server_time;
    }
    resume_time(Some(Watching { status: Some(IN_PROGRESS), time: Some(local as f64) }), duration)
}

// ---------- Audio tracks ----------

/// AAC is the default and is not named (formatAudioCodec).
fn codec_label(codec: &str) -> String {
    let c = codec.trim().to_uppercase();
    if c == "AAC" { String::new() } else { c }
}

/// «Дубляж, Студия (RUS) AC3» (getAudioTrackName); `with_codec` false for
/// matching across episodes.
pub fn audio_name(audio: &Audio, with_codec: bool) -> String {
    let (kind, author) = (audio.kind.trim(), audio.author.trim());
    let lang = audio.lang.to_uppercase();
    let lang = if lang.is_empty() { String::new() } else { format!(" ({lang})") };
    let base = match (kind.is_empty(), author.is_empty()) {
        (false, false) => format!("{kind}, {author}{lang}"),
        (false, true) => format!("{kind}{lang}"),
        (true, false) => format!("{author}{lang}"),
        (true, true) => audio.lang.to_uppercase(),
    };
    let codec = if with_codec { codec_label(&audio.codec) } else { String::new() };
    match (base.is_empty(), codec.is_empty()) {
        (false, false) => format!("{base} {codec}"),
        (true, _) => codec,
        (false, true) => base,
    }
}

fn strip_codec(name: &str) -> String {
    const CODECS: [&str; 10] = ["AAC", "AC3", "EAC3", "E-AC3", "DTS", "DTS-HD", "DTSHD", "TRUEHD", "FLAC", "MP3"];
    let trimmed = name.trim_end();
    if let Some((head, last)) = trimmed.rsplit_once(' ')
        && (CODECS.iter().any(|c| c.eq_ignore_ascii_case(last)) || last.eq_ignore_ascii_case("OPUS"))
    {
        return head.trim().to_owned();
    }
    trimmed.to_owned()
}

/// A remembered voice: its id and name (SavedAudioPreference).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedAudio {
    pub id: i64,
    pub name: String,
}

impl SavedAudio {
    pub fn of(audio: &Audio) -> SavedAudio {
        SavedAudio { id: audio.id, name: audio_name(audio, true) }
    }
}

/// The track to start with: the remembered one by id, else by name with or
/// without its codec (findAudioIndex); 0 otherwise.
pub fn find_audio(audios: &[Audio], saved: Option<&SavedAudio>) -> usize {
    let Some(saved) = saved else { return 0 };
    if let Some(i) = audios.iter().position(|a| a.id == saved.id) {
        return i;
    }
    let saved_base = strip_codec(&saved.name);
    audios
        .iter()
        .position(|a| {
            let (name, base) = (audio_name(a, true), audio_name(a, false));
            name == saved.name || base == saved.name || base == saved_base || strip_codec(&name) == saved_base
        })
        .unwrap_or(0)
}

// ---------- Subtitle languages ----------

const LANG_NAMES: &[(&[&str], &str)] = &[
    (&["rus", "ru"], "Русский"),
    (&["eng", "en"], "English"),
    (&["ukr", "uk"], "Українська"),
    (&["bel", "be"], "Беларуская"),
    (&["tur", "tr"], "Türkçe"),
    (&["deu", "de", "ger"], "Deutsch"),
    (&["fra", "fr", "fre"], "Français"),
    (&["spa", "es"], "Español"),
    (&["por", "pt"], "Português"),
    (&["ita", "it"], "Italiano"),
    (&["pol", "pl"], "Polski"),
    (&["ces", "cs", "cze"], "Čeština"),
    (&["slk", "sk", "slo"], "Slovenčina"),
    (&["slv", "sl"], "Slovenščina"),
    (&["hun", "hu"], "Magyar"),
    (&["ron", "ro", "rum"], "Română"),
    (&["bul", "bg"], "Български"),
    (&["hrv", "hr"], "Hrvatski"),
    (&["srp", "sr"], "Srpski"),
    (&["bos", "bs"], "Bosanski"),
    (&["mkd", "mk", "mac"], "Македонски"),
    (&["dut", "nld", "nl"], "Nederlands"),
    (&["nor", "no", "nob", "nno"], "Norsk"),
    (&["swe", "sv"], "Svenska"),
    (&["dan", "da"], "Dansk"),
    (&["fin", "fi"], "Suomi"),
    (&["est", "et"], "Eesti"),
    (&["lav", "lv"], "Latviešu"),
    (&["lit", "lt"], "Lietuvių"),
    (&["ice", "isl", "is"], "Icelandic"),
    (&["ell", "el", "gre"], "Greek"),
    (&["cat", "ca"], "Català"),
    (&["tha", "th"], "Thai"),
    (&["chi", "zho", "zh", "cmn"], "Chinese"),
    (&["kor", "ko"], "Korean"),
    (&["jpn", "ja"], "Japanese"),
    (&["vie", "vi"], "Vietnamese"),
    (&["ind", "id"], "Indonesia"),
    (&["msa", "may", "ms"], "Melayu"),
    (&["fil", "tl", "tgl"], "Filipino"),
    (&["ara", "ar"], "Arabic"),
    (&["heb", "he"], "Hebrew"),
    (&["fas", "fa", "per"], "Persian"),
    (&["hin", "hi"], "Hindi"),
    (&["kaz", "kk"], "Қазақша"),
    (&["aze", "az"], "Azərbaycan"),
    (&["uzb", "uz"], "Oʻzbek"),
    (&["geo", "kat", "ka"], "Georgian"),
    (&["arm", "hye", "hy"], "Armenian"),
    (&["mon", "mn"], "Монгол"),
];

/// "en_US-forced" → "en" (normalizeSubtitleLang).
fn lang_code(lang: &str) -> String {
    let l = lang.trim().to_lowercase().replace(['_', '/'], "-");
    let l = l.strip_suffix("-forced").unwrap_or(&l).to_owned();
    l.split('-').next().unwrap_or("").to_owned()
}

fn is_forced(sub: &Subtitle) -> bool {
    sub.forced || sub.lang.to_lowercase().ends_with("-forced")
}

/// A language as its speakers call it; an unknown one by its code.
pub fn language_name(lang: &str) -> String {
    let code = lang_code(lang);
    let known = LANG_NAMES.iter().find(|(codes, _)| codes.contains(&code.as_str()));
    known.map_or_else(|| code.to_uppercase(), |(_, name)| (*name).to_owned())
}

/// A subtitle track's language as people read it (subtitleLanguageLabel).
pub fn subtitle_label(lang: &str, forced: bool) -> String {
    let code = lang_code(lang);
    let name = LANG_NAMES
        .iter()
        .find(|(codes, _)| codes.contains(&code.as_str()))
        .map(|(_, n)| (*n).to_owned())
        .unwrap_or_else(|| if code.is_empty() { "SUB".to_owned() } else { code.to_uppercase() });
    if forced || lang.to_lowercase().ends_with("-forced") { format!("{name} Forced") } else { name }
}

pub fn subtitle_name(sub: &Subtitle) -> String {
    subtitle_label(&sub.lang, sub.forced)
}

fn lang_priority(lang: &str) -> u8 {
    match lang_code(lang).as_str() {
        "ru" | "rus" => 0,
        "uk" | "ukr" => 1,
        "en" | "eng" => 2,
        _ => 100,
    }
}

/// Russian, Ukrainian and English first, then A–Z; forced tracks next to
/// their language (sortSubtitleTracks).
pub fn sort_subtitles(subs: &[Subtitle]) -> Vec<Subtitle> {
    let mut indexed: Vec<(usize, &Subtitle)> = subs.iter().enumerate().collect();
    indexed.sort_by(|(ia, a), (ib, b)| {
        let (pa, pb) = (lang_priority(&a.lang), lang_priority(&b.lang));
        pa.cmp(&pb)
            .then_with(|| {
                if pa == 100 {
                    subtitle_label(&a.lang, false).to_lowercase().cmp(&subtitle_label(&b.lang, false).to_lowercase())
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| is_forced(a).cmp(&is_forced(b)))
            .then_with(|| ia.cmp(ib))
    });
    indexed.into_iter().map(|(_, s)| s.clone()).collect()
}

/// The subtitle tracks the player offers: those with an address, sorted.
pub fn selectable_subtitles(subs: &[Subtitle]) -> Vec<Subtitle> {
    let with_url: Vec<Subtitle> = subs.iter().filter(|s| !s.url.is_empty()).cloned().collect();
    sort_subtitles(&with_url)
}

/// "1:02:03" or "2:03" (formatTime).
pub fn clock(seconds: f64) -> String {
    let s = if seconds.is_finite() && seconds > 0.0 { seconds as u64 } else { 0 };
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A title as /v1/items/<id>?nolinks=1 sends it, with the shapes the web
    /// app reads (KinoPub's API documentation, src/api/kinopub.ts).
    pub const SERIES: &str = r#"{"item":{"id":77,"title":"Сериал / Series","type":"serial","year":2021,
        "plot":"Про жизнь.","posters":{"small":"s.jpg","medium":"m.jpg","big":"b.jpg","wide":" w.jpg "},
        "imdb_rating":7.5,"kinopoisk_rating":"8.1","rating_percentage":91,"quality":1080,
        "director":"Анна Иванова, Пётр Петров","cast":"А, Б,  , В",
        "countries":[{"id":1,"title":"США"}],"genres":[{"id":5,"title":"Драма","type":"movie"},{"id":6,"name":""}],
        "duration":{"average":2700,"total":27000},"finished":1,"trailer":{"id":3,"url":"https://t/x.mp4"},
        "seasons":[
          {"number":2,"episodes":[{"id":201,"number":1,"title":"Two","duration":2600}]},
          {"number":1,"watching":{"status":0},"episodes":[
            {"id":102,"number":2,"title":"B","duration":2500,"watching":{"status":0,"time":600}},
            {"id":101,"number":1,"title":"A","thumbnail":"t.jpg","duration":2400,"watched":1,"watching":{"status":1,"time":2400},
             "audios":[{"id":9,"index":1,"codec":"aac","channels":2,"lang":"rus","type":{"id":1,"title":"Дубляж"},"author":null},
                       {"id":10,"index":2,"codec":"ac3","channels":6,"lang":"eng","type":{"title":"Оригинал"},"author":{"title":"Studio"}}],
             "subtitles":[{"lang":"eng","url":"https://s/1.srt","forced":false},{"lang":"rus","url":"https://s/2.srt"}],
             "files":[{"quality":"720p","url":{"hls":"https://c/master-v1a1.m3u8","hls4":"https://c/4.m3u8"}},
                      {"quality":"1080p","urls":{"http":"https://c/1080.mp4"}}]}
          ]}
        ]}}"#;

    pub const MOVIE: &str = r#"{"item":{"id":5,"title":"Фильм","type":"movie","year":1999,
        "directors":[{"id":1,"name":"Режиссёр"}],"actors":[{"id":2,"title":"Актёр"}],
        "videos":[{"id":"501","number":1,"title":"","duration":5400,"watching":{"status":1,"time":5400}},
                  {"id":502,"number":2,"title":"Режиссёрская","duration":6000,"time":1200,"status":0}]}}"#;

    #[test]
    fn the_other_kinds_are_of_the_same_quality() {
        let file = |q: &str| File {
            quality: q.into(),
            hls: format!("https://c/{q}/master-v1a1.m3u8"),
            hls4: format!("https://api/{q}/4.m3u8"),
            http: format!("https://c/{q}/f.mp4"),
            ..File::default()
        };
        let files = [file("720p"), file("1080p")];
        let kinds = |url: &str| other_kinds(&files, url);
        let of = |kind: &'static str, url: &str| (kind, url.to_owned());
        // The third voice of the classic one.
        assert_eq!(
            kinds("https://c/1080p/master-v1a3.m3u8"),
            [of("hls4", "https://api/1080p/4.m3u8"), of("http", "https://c/1080p/f.mp4")]
        );
        assert_eq!(
            kinds("https://api/720p/4.m3u8"),
            [of("hls", "https://c/720p/master-v1a1.m3u8"), of("http", "https://c/720p/f.mp4")]
        );
        assert_eq!(kinds("https://trailers/1.mp4"), []);
        assert_eq!(other_kinds(&[File::default()], ""), []);
    }

    #[test]
    fn an_address_tells_where_its_server_is() {
        for (url, said) in [
            ("https://host/hls4/client/token/path/to/file.mp4?loc=de", "de"),
            ("https://host/a/master-v1a1.m3u8?x=loc&loc=nl&y=1", "nl"),
            ("https://host/loc=nl/a.m3u8", ""),
            ("https://host/a.m3u8?loc=a-secret-token", ""),
            ("https://host/a.m3u8?loc=%2F", ""),
            ("https://host/a.m3u8", ""),
        ] {
            assert_eq!(place(url), said, "{url}");
        }
    }

    #[test]
    fn a_version_s_name_is_shortened_while_it_tells_it_from_the_others() {
        let short = |names: &[&str], number: u32| {
            let videos: Vec<Video> = names
                .iter()
                .enumerate()
                .map(|(i, n)| Video { number: i as u32 + 1, title: (*n).to_owned(), ..Default::default() })
                .collect();
            version_short(&videos, number, "Версия")
        };
        let two = ["Театральная версия 4K", "Режиссёрская версия (4K, HDR)"];
        assert_eq!((short(&two, 1).as_str(), short(&two, 2).as_str()), ("Театральная", "Режиссёрская"));
        let same = ["Театральная версия 4K", "Театральная версия"];
        assert_eq!((short(&same, 1).as_str(), short(&same, 2).as_str()), ("Театральная 4K", "Театральная"));
        // Nothing would be left of these.
        assert_eq!((short(&["", "4K"], 1).as_str(), short(&["", "4K"], 2).as_str()), ("Версия 1", "4K"));
        assert_eq!(short(&["Extended Version", "Theatrical"], 1), "Extended");
        assert_eq!(short(&["A", "B"], 9), "");
    }

    #[test]
    fn reads_a_series_as_the_web_app() {
        let d = parse_details(SERIES.as_bytes()).unwrap();
        assert_eq!(d.item.id, 77);
        assert_eq!(d.item.kinopoisk, 8.1);
        assert_eq!(d.wide, "w.jpg");
        assert_eq!(d.directors, ["Анна Иванова", "Пётр Петров"]);
        assert_eq!(d.actors, ["А", "Б", "В"]);
        assert_eq!(d.countries, ["США"]);
        assert_eq!(d.genres.len(), 1);
        assert!(d.finished && d.is_series());
        assert_eq!(d.trailer, "https://t/x.mp4");
        assert_eq!(d.duration_minutes(None), Some(45));
        // Seasons and episodes come in order of their numbers.
        assert_eq!(d.seasons.iter().map(|s| s.number).collect::<Vec<_>>(), [1, 2]);
        let e = &d.seasons[0].episodes[0];
        assert_eq!((e.number, e.media_id.as_str(), e.watched), (1, "101", true));
        assert_eq!(e.audios[1].author, "Studio");
        assert_eq!(e.files[1].http, "https://c/1080.mp4");
        assert_eq!(d.seasons[0].episodes[1].progress_time(), Some(600.0));
        assert_eq!(d.episode(2, 1).map(|e| e.title.as_str()), Some("Two"));
    }

    #[test]
    fn reads_a_film_with_versions() {
        let d = parse_details(MOVIE.as_bytes()).unwrap();
        assert_eq!(d.directors, ["Режиссёр"]);
        assert_eq!(d.actors, ["Актёр"]);
        assert_eq!(d.versions().len(), 2);
        // The version in progress is the default; flat time/status count.
        assert_eq!(default_video(&d.videos).map(|v| v.number), Some(2));
        assert_eq!(find_video(&d.videos, Some(1)).map(|v| v.media_id.as_str()), Some("501"));
        assert_eq!(find_video(&d.videos, Some(9)).map(|v| v.number), Some(2));
        assert_eq!(version_label(&d.videos[0], "Версия"), "Версия 1");
        assert_eq!(version_label(&d.videos[1], "Версия"), "Режиссёрская");
        assert_eq!(d.duration_minutes(Some(&d.videos[1])), Some(100));
        // The version in progress: 1200 s of 6000.
        assert!((d.meta().watched - 0.2).abs() < 1e-6);
        assert_eq!(parse_details(SERIES.as_bytes()).unwrap().meta().watched, 0.0);
    }

    #[test]
    fn continue_action_matches_the_web_app() {
        let d = parse_details(SERIES.as_bytes()).unwrap();
        assert_eq!(continue_action(&d.seasons), Some(ContinueAction::Continue { season: 1, episode: 2 }));
        let mut fresh = d.clone();
        for s in &mut fresh.seasons {
            s.watching = None;
            for e in &mut s.episodes {
                e.watched = false;
                e.watching = None;
            }
        }
        assert_eq!(continue_action(&fresh.seasons), Some(ContinueAction::Start { season: 1, episode: 1 }));
        let mut done = d.clone();
        for s in &mut done.seasons {
            s.watching = Some(Watching { status: Some(WATCHED), time: None });
        }
        assert_eq!(continue_action(&done.seasons), Some(ContinueAction::Completed));
        assert_eq!(continue_action(&[]), None);
        assert_eq!(neighbors(&d.seasons, 1, 2), (Some((1, 1)), Some((2, 1))));
        assert_eq!(neighbors(&d.seasons, 1, 1), (None, Some((1, 2))));
        assert_eq!(neighbors(&d.seasons, 2, 1), (Some((1, 2)), None));
        assert_eq!(neighbors(&d.seasons, 5, 5), (None, None));
    }

    #[test]
    fn streams_and_qualities_match_the_web_player() {
        let d = parse_details(SERIES.as_bytes()).unwrap();
        let files = &d.seasons[0].episodes[0].files;
        assert_eq!(qualities(files), ["1080p", "720p"]);
        // The best quality, then the type order hls4, hls2, hls, http.
        assert_eq!(stream_url(files, None, None, false).as_deref(), Some("https://c/1080.mp4"));
        assert_eq!(stream_url(files, Some("720p"), None, false).as_deref(), Some("https://c/4.m3u8"));
        assert_eq!(stream_url(files, Some("720p"), None, true).as_deref(), Some("https://c/master-v1a1.m3u8"));
        assert_eq!(stream_url(files, Some("720p"), Some("hls"), false).as_deref(), Some("https://c/master-v1a1.m3u8"));
        assert_eq!(stream_url(&[], None, None, true), None);
        assert_eq!(with_audio_index("https://c/x/master-v1a1.m3u8?t=1", 2), "https://c/x/master-v1a3.m3u8?t=1");
        assert_eq!(with_audio_index("https://c/x/MASTER-V1A12.m3u8", 0), "https://c/x/MASTER-V1A1.m3u8");
        assert_eq!(with_audio_index("https://c/4.m3u8", 2), "https://c/4.m3u8");
        assert!(audio_by_address("https://c/master-v1a1.m3u8") && !audio_by_address("https://c/4.m3u8"));
    }

    #[test]
    fn resume_time_matches_the_web_app() {
        let w = |status: i64, time: f64| Some(Watching { status: Some(status), time: Some(time) });
        assert_eq!(resume_time(w(0, 600.4), 2400), 600);
        assert_eq!(resume_time(w(1, 600.0), 2400), 0);
        assert_eq!(resume_time(w(0, 2380.0), 2400), 0);
        assert_eq!(resume_time(None, 2400), 0);
        assert_eq!(merge_resume(w(0, 600.0), 900, 2400), 900);
        assert_eq!(merge_resume(w(0, 600.0), 300, 2400), 600);
        assert_eq!(merge_resume(w(1, 600.0), 900, 2400), 0);
        assert_eq!(merge_resume(None, 2390, 2400), 0);
        assert_eq!(clock(3723.9), "1:02:03");
        assert_eq!(clock(-1.0), "0:00");
        assert_eq!(clock(f64::NAN), "0:00");
    }

    #[test]
    fn audio_names_and_the_remembered_voice() {
        let d = parse_details(SERIES.as_bytes()).unwrap();
        let audios = &d.seasons[0].episodes[0].audios;
        assert_eq!(audio_name(&audios[0], true), "Дубляж (RUS)");
        assert_eq!(audio_name(&audios[1], true), "Оригинал, Studio (ENG) AC3");
        let saved = SavedAudio::of(&audios[1]);
        assert_eq!(find_audio(audios, Some(&saved)), 1);
        // Another episode: other ids, the same voice.
        let mut other = audios.clone();
        other[1].id = 99;
        assert_eq!(find_audio(&other, Some(&saved)), 1);
        other[1].codec = "eac3".into();
        assert_eq!(find_audio(&other, Some(&saved)), 1);
        assert_eq!(find_audio(&other, Some(&SavedAudio { id: 0, name: "Нет такой".into() })), 0);
        assert_eq!(find_audio(&other, None), 0);
    }

    #[test]
    fn subtitles_sort_and_summarize_as_the_web_app() {
        let sub =
            |lang: &str, forced: bool| Subtitle { lang: lang.into(), forced, url: "u".into(), ..Default::default() };
        let subs = [sub("fre", false), sub("eng", false), sub("rus", true), sub("rus", false), sub("ukr", false)];
        let sorted: Vec<String> = sort_subtitles(&subs).iter().map(subtitle_name).collect();
        assert_eq!(sorted, ["Русский", "Русский Forced", "Українська", "English", "Français"]);
        assert_eq!(subtitle_label("en_US-forced", false), "English Forced");
        assert_eq!(subtitle_label("xx", false), "XX");
        assert_eq!(subtitle_label("", false), "SUB");
        assert_eq!((language_name("en_US-forced"), language_name("xx")), ("English".into(), "XX".into()));
        let mut no_url = sub("deu", false);
        no_url.url.clear();
        assert_eq!(selectable_subtitles(&[no_url, sub("deu", false)]).len(), 1);
    }

    #[test]
    fn media_links_progress_device_and_folders() {
        let links = parse_media_links(
            br#"{"files":[{"quality":"480p","urls":{"hls4":"h4"}}],"subtitles":[{"language":"eng","url":"u"},{"url":"v"},{}]}"#,
        )
        .unwrap();
        assert_eq!(links.files[0].hls4, "h4");
        assert_eq!(links.subtitles.iter().map(|s| s.lang.as_str()).collect::<Vec<_>>(), ["eng", "sub2", "sub3"]);
        let p = parse_progress(SERIES.as_bytes(), Some(2), Some(1)).unwrap();
        assert_eq!(p.time, Some(600.0));
        let p = parse_progress(MOVIE.as_bytes(), Some(2), None).unwrap();
        assert_eq!((p.status, p.time), (Some(0), Some(1200.0)));
        assert_eq!(parse_progress(br#"{"item":{"time":5}}"#, None, None).unwrap().time, Some(5.0));
        assert_eq!(parse_progress(b"oops", None, None), None);
        let device = parse_device(
            r#"{"device":{"id":42,"settings":{"streamingType":{"value":[{"id":1,"label":"HLS","selected":0},{"id":4,"label":"HLS4","selected":1}]},
                "serverLocation":{"value":[{"id":7,"label":"Германия"},{"id":8,"label":"Нидерланды"}]},
                "support4k":{"value":1},"supportHdr":{"value":0},"supportSsl":{"value":"1"}}}}"#
                .as_bytes(),
        )
        .unwrap();
        assert_eq!((device.id, device.streaming_type().as_deref()), (42, Some("hls4")));
        assert_eq!(device.toggles, [true, false, false, true, false]);
        let full_hd = preferred_settings(&device, false);
        assert_eq!(
            (&full_hd["support4k"], &full_hd["supportHdr"], &full_hd["supportHevc"]),
            (&0.into(), &0.into(), &1.into())
        );
        let s = preferred_settings(&device, true);
        assert_eq!(
            (s["streamingType"].as_u64(), s["serverLocation"].as_u64(), s["support4k"].as_u64()),
            (Some(1), Some(8), Some(1))
        );
        assert_eq!(parse_folders(br#"{"items":[{"id":3,"title":"A","count":"2"}]}"#).unwrap()[0].count, 2);
        assert_eq!(parse_folders(br#"{"folders":[{"id":4,"title":"B"}]}"#).unwrap()[0].id, 4);
    }

    #[test]
    fn requests_match_the_web_app() {
        let base = "https://api";
        assert_eq!(
            marktime_request(base, 5, 61, Some(2), Some(1)).url,
            "https://api/v1/watching/marktime?id=5&time=61&video=2&season=1"
        );
        assert_eq!(
            marktime_request(base, 5, 61, Some(1), None).url,
            "https://api/v1/watching/marktime?id=5&time=61&video=1"
        );
        assert_eq!(
            toggle_watched_request(base, 5, Some(3), Some(2)).url,
            "https://api/v1/watching/toggle?id=5&video=3&season=2"
        );
        assert_eq!(progress_request(base, 5, None, None).url, "https://api/v1/watching?id=5");
        let r = toggle_watchlist_request(base, 5);
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://api/v1/watching/togglewatchlist?id=5"));
        let r = bookmark_request(base, 5, 9, false);
        assert_eq!(r.url, "https://api/v1/bookmarks/remove-item");
        assert_eq!(r.body, Some(Body::Json(r#"{"folder":9,"item":5}"#.into())));
        assert_eq!(media_links_request(base, "501").url, "https://api/v1/items/media-links?mid=501");
    }
}
