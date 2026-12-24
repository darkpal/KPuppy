//! The KinoPub API as the web app uses it (src/api/kinopub.ts): requests and
//! parsing, with no I/O of its own. Values the server sometimes sends as
//! strings or nulls are read leniently, as the web app's `Number(x) || 0`.

use serde_json::Value;

use crate::net::{Body, Request, encode};

pub const BASE_URL: &str = "https://api.service-kp.com";
const CLIENT_ID: &str = "xbmc";

/// The client secret the web app uses (src/api/kinopub.ts), overridable at
/// build time like its VITE_CLIENT_SECRET.
fn client_secret() -> &'static str {
    option_env!("KPUPPY_CLIENT_SECRET").unwrap_or("cgg3gtifu46urtfp2zp1nqtba0k2ezxh")
}

/// The API root; test builds may point it at a fake server.
pub fn base_url() -> String {
    #[cfg(feature = "test-channel")]
    if let Ok(base) = std::env::var("KPUPPY_API_BASE")
        && !base.is_empty()
    {
        return base.trim_end_matches('/').to_owned();
    }
    BASE_URL.to_owned()
}

// ---------- Values ----------

pub(crate) fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        Value::Bool(b) => f64::from(u8::from(*b)),
        _ => 0.0,
    }
}

pub(crate) fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Long text: its paragraphs, a line each; other marks that steer a printer
/// go (the fonts have a box for them).
pub(crate) fn prose(v: &Value) -> String {
    let whole = text(v).replace(['\r', '\u{2028}', '\u{2029}'], "\n").replace('\t', " ");
    let clean: String = whole.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    clean.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

pub(crate) fn parse(body: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(body).map_err(|e| format!("JSON: {e}"))
}

// ---------- Items ----------

/// A title as the cards show it (mapToMovieItem). Serialized only into the
/// app's own data folder (the home screen of the last run).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: u64,
    /// "Local / Original".
    pub title: String,
    pub kind: String,
    pub year: u16,
    /// Poster URL: medium, else big, else small (MovieCard); empty if none.
    pub poster: String,
    /// Vertical resolution of the best stream (2160, 1080, 720); 0 unknown.
    pub quality: u16,
    pub imdb: f32,
    pub kinopoisk: f32,
    /// Share of likes, 0 when there are none.
    pub percent: u8,
    /// Series in "I'm watching": episodes in all, watched and new.
    pub episodes: Option<Episodes>,
    /// Share of a film watched, 0 to 1, from its details ("Continue
    /// watching" cards; proposal 6).
    pub watched: f32,
    /// Where a film was left, seconds.
    pub position: u32,
    /// The season and episode a series goes on with, from its details.
    pub next: Option<(u32, u32)>,
    /// The wide frame's address; empty if KinoPub has none.
    pub wide: String,
    pub plot: String,
    /// Length of a film or of an episode; 0 unknown.
    pub minutes: u16,
    /// "Ужасы, Детектив".
    pub genres: String,
    /// "США, Франция".
    pub countries: String,
    /// Which of these the list did not say, a bit for each: they came from
    /// the title's details, and newer details replace them.
    #[serde(skip)]
    pub filled: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Episodes {
    pub total: u32,
    pub watched: u32,
    pub new: u32,
}

impl Item {
    pub(crate) fn from_json(v: &Value) -> Item {
        let posters = &v["posters"];
        let poster =
            ["medium", "big", "small"].iter().map(|k| text(&posters[*k])).find(|s| !s.is_empty()).unwrap_or_default();
        let episodes = if v.get("total").is_some() || v.get("new").is_some() {
            Some(Episodes {
                total: num(&v["total"]) as u32,
                watched: num(&v["watched"]) as u32,
                new: num(&v["new"]) as u32,
            })
        } else {
            None
        };
        Item {
            id: num(&v["id"]) as u64,
            title: text(&v["title"]),
            kind: text(&v["type"]),
            year: num(&v["year"]) as u16,
            poster,
            quality: num(&v["quality"]) as u16,
            imdb: num(&v["imdb_rating"]) as f32,
            kinopoisk: num(&v["kinopoisk_rating"]) as f32,
            percent: num(&v["rating_percentage"]).clamp(0.0, 100.0) as u8,
            episodes,
            watched: 0.0,
            position: 0,
            next: None,
            wide: text(&posters["wide"]).trim().to_owned(),
            plot: prose(&v["plot"]).replace('\n', " "),
            minutes: match num(&v["duration"]["average"]) {
                // Seconds above 300, else minutes (as KinoPub sends them).
                d if d > 300.0 => (d / 60.0) as u16,
                d => d.max(0.0) as u16,
            },
            genres: names(&v["genres"]),
            countries: names(&v["countries"]),
            filled: 0,
        }
    }

    /// Cards of "Continue watching" come without ratings or quality; the
    /// web app fetches the title for them (enrichMovieItemsMeta).
    pub fn lacks_meta(&self) -> bool {
        self.quality == 0 || self.year == 0 || (self.imdb <= 0.0 && self.kinopoisk <= 0.0 && self.percent == 0)
    }

    /// Fills what the list did not say about this title from its details,
    /// and replaces what older details said. True if the card changed.
    pub fn fill_meta(&mut self, meta: &Meta) -> bool {
        let before = self.clone();
        let mut bit = 1;
        let mut filled = self.filled;
        let mut takes = |lacks: bool, told: bool| {
            let takes = told && (lacks || filled & bit != 0);
            if takes {
                filled |= bit;
            }
            bit <<= 1;
            takes
        };
        for (mine, theirs) in [(&mut self.imdb, meta.imdb), (&mut self.kinopoisk, meta.kinopoisk)] {
            if takes(*mine <= 0.0, theirs > 0.0) {
                *mine = theirs;
            }
        }
        if takes(self.percent == 0, meta.percent > 0) {
            self.percent = meta.percent;
        }
        for (mine, theirs) in
            [(&mut self.quality, meta.quality), (&mut self.year, meta.year), (&mut self.minutes, meta.minutes)]
        {
            if takes(*mine == 0, theirs > 0) {
                *mine = theirs;
            }
        }
        for (mine, theirs) in [
            (&mut self.wide, &meta.wide),
            (&mut self.plot, &meta.plot),
            (&mut self.genres, &meta.genres),
            (&mut self.countries, &meta.countries),
        ] {
            if takes(mine.is_empty(), !theirs.is_empty()) {
                mine.clone_from(theirs);
            }
        }
        self.filled = filled;
        self.watched = meta.watched;
        self.position = meta.position;
        self.next = meta.next;
        *self != before
    }

    /// What this card tells, for another answer about the title that says
    /// less.
    pub fn meta(&self) -> Meta {
        Meta {
            imdb: self.imdb,
            kinopoisk: self.kinopoisk,
            percent: self.percent,
            quality: self.quality,
            year: self.year,
            watched: self.watched,
            position: self.position,
            next: self.next,
            wide: self.wide.clone(),
            plot: self.plot.clone(),
            minutes: self.minutes,
            genres: self.genres.clone(),
            countries: self.countries.clone(),
        }
    }

    /// The home screen tells about the focused title; the lists of some rows
    /// come without the texts.
    pub fn lacks_story(&self) -> bool {
        self.plot.is_empty()
    }
}

/// The titles of a list of objects, "A, B".
pub fn names(v: &Value) -> String {
    let titles = v.as_array().into_iter().flatten().filter_map(|g| g["title"].as_str());
    titles.map(str::trim).filter(|t| !t.is_empty()).take(3).collect::<Vec<_>>().join(", ")
}

/// The card fields of a title's details (ItemCardMeta).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub imdb: f32,
    pub kinopoisk: f32,
    pub percent: u8,
    pub quality: u16,
    pub year: u16,
    /// Share of a film watched, 0 to 1.
    pub watched: f32,
    pub position: u32,
    /// The season and episode a series goes on with.
    pub next: Option<(u32, u32)>,
    pub wide: String,
    pub plot: String,
    pub minutes: u16,
    pub genres: String,
    pub countries: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pagination {
    pub current: u32,
    pub total: u32,
    pub total_items: u32,
    pub perpage: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub items: Vec<Item>,
    pub pagination: Pagination,
}

pub fn parse_page(body: &[u8], page: u32, perpage: u32) -> Result<Page, String> {
    let v = parse(body)?;
    let items = v["items"].as_array().ok_or("no items")?.iter().map(Item::from_json).collect();
    let p = &v["pagination"];
    let pagination = Pagination {
        current: if p.is_null() { page } else { num(&p["current"]) as u32 },
        total: if p.is_null() { 1 } else { num(&p["total"]) as u32 },
        total_items: num(&p["total_items"]) as u32,
        perpage: if p.is_null() { perpage } else { num(&p["perpage"]) as u32 },
    };
    Ok(Page { items, pagination })
}

/// Items of /v1/watching/movies or /v1/watching/serials; an error page
/// counts as empty, as in getWatching.
pub fn parse_watching(body: &[u8]) -> Vec<Item> {
    parse(body)
        .ok()
        .and_then(|v| v["items"].as_array().map(|a| a.iter().map(Item::from_json).collect()))
        .unwrap_or_default()
}

/// The field names of a list's first item, sorted ("id, posters, title, …").
pub fn first_item_fields(body: &[u8]) -> Option<String> {
    let v = parse(body).ok()?;
    let first = v["items"].as_array()?.first()?.as_object()?;
    let mut names: Vec<&str> = first.keys().map(String::as_str).collect();
    names.sort_unstable();
    Some(names.join(", "))
}

// ---------- Catalog queries ----------

/// Parameters of /v1/items (ItemsParams).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Query {
    pub kind: Option<&'static str>,
    pub sort: Option<&'static str>,
    pub page: Option<u32>,
    pub perpage: Option<u32>,
    pub genre: Option<u64>,
    pub country: Option<u64>,
    pub year: Option<u16>,
    pub only_4k: bool,
    pub finished: bool,
    pub conditions: Vec<String>,
}

impl Query {
    /// The query string, in the web app's order and encoding
    /// (buildItemsQuery): `conditions[i]` keys are encoded as PHP expects.
    pub fn to_query_string(&self) -> String {
        let mut parts = Vec::new();
        if let Some(t) = self.kind {
            parts.push(format!("type={}", encode(t)));
        }
        if let Some(s) = self.sort {
            parts.push(format!("sort={}", encode(s)));
        }
        if let Some(p) = self.page {
            parts.push(format!("page={p}"));
        }
        if let Some(p) = self.perpage.filter(|&p| p > 0) {
            parts.push(format!("perpage={p}"));
        }
        if let Some(g) = self.genre.filter(|&g| g > 0) {
            parts.push(format!("genre={g}"));
        }
        if let Some(c) = self.country.filter(|&c| c > 0) {
            parts.push(format!("country={c}"));
        }
        if let Some(y) = self.year.filter(|&y| y > 0) {
            parts.push(format!("year={y}"));
        }
        if self.only_4k {
            parts.push("quality=4k".to_owned());
        }
        if self.finished {
            parts.push("finished=1".to_owned());
        }
        for (i, c) in self.conditions.iter().enumerate() {
            parts.push(format!("{}={}", encode(&format!("conditions[{i}]")), encode(c)));
        }
        parts.join("&")
    }

    /// The web app's cache key for the same request (createCacheKey).
    pub fn cache_key(&self) -> String {
        let mut parts: Vec<String> = vec!["items".into()];
        let mut push = |v: Option<String>| {
            if let Some(v) = v {
                parts.push(v);
            }
        };
        push(self.kind.map(str::to_owned));
        push(self.sort.map(str::to_owned));
        push(self.page.map(|p| p.to_string()));
        push(self.perpage.map(|p| p.to_string()));
        push(self.genre.map(|g| g.to_string()));
        push(self.country.map(|c| c.to_string()));
        push(self.year.map(|y| y.to_string()));
        push(self.only_4k.then(|| "4k".to_owned()));
        push(self.finished.then(|| "1".to_owned()));
        parts.extend(self.conditions.iter().cloned());
        parts.join(":")
    }
}

pub fn items_request(base: &str, query: &Query) -> Request {
    Request::get(format!("{base}/v1/items?{}", query.to_query_string()))
}

/// /v1/items/fresh, /popular or /hot: the shortcuts of the KinoPub site.
pub fn shortcut_request(base: &str, path: &str, kind: Option<&str>, page: u32, perpage: u32) -> Request {
    let mut q = Vec::new();
    if let Some(k) = kind {
        q.push(format!("type={}", encode(k)));
    }
    q.push(format!("page={page}"));
    q.push(format!("perpage={perpage}"));
    Request::get(format!("{base}/v1/items/{path}?{}", q.join("&")))
}

pub fn watching_request(base: &str, serials: bool) -> Request {
    let what = if serials { "serials" } else { "movies" };
    Request::get(format!("{base}/v1/watching/{what}?subscribed=1"))
}

pub fn item_request(base: &str, id: u64) -> Request {
    Request::get(format!("{base}/v1/items/{id}?nolinks=1"))
}

// ---------- Genres and countries ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Genre {
    pub id: u64,
    pub title: String,
    /// movie, music, docu, tvshow
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Country {
    pub id: u64,
    pub title: String,
}

fn named_items(body: &[u8]) -> Result<Vec<Value>, String> {
    let v = parse(body)?;
    Ok(v["items"].as_array().cloned().unwrap_or_default())
}

pub(crate) fn title_of(v: &Value) -> String {
    let t = text(&v["title"]);
    if t.is_empty() { text(&v["name"]) } else { t }
}

pub fn parse_genres(body: &[u8]) -> Result<Vec<Genre>, String> {
    Ok(named_items(body)?
        .iter()
        .map(|g| Genre { id: num(&g["id"]) as u64, title: title_of(g), kind: text(&g["type"]) })
        .filter(|g| !g.title.is_empty())
        .collect())
}

pub fn parse_countries(body: &[u8]) -> Result<Vec<Country>, String> {
    Ok(named_items(body)?
        .iter()
        .map(|c| Country { id: num(&c["id"]) as u64, title: title_of(c) })
        .filter(|c| !c.title.is_empty())
        .collect())
}

// ---------- User ----------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct User {
    pub username: String,
    pub avatar: String,
    pub active: bool,
    /// Unix seconds.
    pub end_time: u64,
    pub days: u32,
}

pub fn parse_user(body: &[u8]) -> Result<User, String> {
    let v = parse(body)?;
    let u = &v["user"];
    if !u.is_object() {
        return Err("no user".into());
    }
    let s = &u["subscription"];
    Ok(User {
        username: text(&u["username"]),
        avatar: text(&u["avatar"]),
        active: s["active"].as_bool().unwrap_or(num(&s["active"]) > 0.0),
        end_time: num(&s["end_time"]) as u64,
        days: num(&s["days"]) as u32,
    })
}

/// How the account stands: what decides whether it gets any video.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Standing {
    /// The subscription; None if KinoPub does not say.
    pub active: Option<bool>,
    /// Devices bound to the account, this one with them, browsers apart.
    pub devices: Option<usize>,
}

/// KinoPub lets an account have so many devices, its users say (4PDA, the
/// Dune forum); browsers have as many of their own.
pub const DEVICES: usize = 5;

impl Standing {
    /// More devices than it may have, and how many.
    pub fn crowded(&self) -> Option<usize> {
        self.devices.filter(|n| *n > DEVICES)
    }
}

/// Whether the subscription is active, if the answer tells.
pub fn parse_active(body: &[u8]) -> Option<bool> {
    let v = parse(body).ok()?;
    let active = v["user"]["subscription"].get("active")?;
    active.as_bool().or_else(|| active.as_f64().map(|n| n > 0.0))
}

pub fn devices_request(base: &str) -> Request {
    Request::get(format!("{base}/v1/device"))
}

/// The devices of an account and, apart, its browsers.
pub fn parse_devices(body: &[u8]) -> Option<(usize, usize)> {
    let v = parse(body).ok()?;
    let all = v["devices"].as_array()?;
    let browser = |d: &&Value| d["is_browser"].as_bool().unwrap_or(num(&d["is_browser"]) > 0.0);
    let browsers = all.iter().filter(browser).count();
    Some((all.len() - browsers, browsers))
}

// ---------- Device login (OAuth device flow) ----------

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceCode {
    /// Sent back while polling; never shown or logged.
    pub code: String,
    /// What the person types on the site.
    pub user_code: String,
    pub verification_uri: String,
    /// The page with the code filled in (RFC 8628), if the server gives it.
    pub complete_uri: String,
    pub expires_in: u32,
    pub interval: u32,
}

#[derive(Clone, PartialEq)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    /// Seconds the access token lives.
    pub expires_in: u64,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tokens(expires in {} s)", self.expires_in)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Poll {
    Pending,
    Tokens(Tokens),
    /// The server refused: the code expired or was declined; the text is
    /// the OAuth error code.
    Refused(String),
}

fn oauth_form(grant: &str, extra: &str) -> Body {
    Body::Form(format!("grant_type={grant}&client_id={CLIENT_ID}&client_secret={}{extra}", client_secret()))
}

pub fn device_code_request(base: &str) -> Request {
    Request::post(format!("{base}/oauth2/device"), oauth_form("device_code", ""))
}

pub fn parse_device_code(body: &[u8]) -> Result<DeviceCode, String> {
    let v = parse(body)?;
    let code = DeviceCode {
        code: text(&v["code"]),
        user_code: text(&v["user_code"]),
        verification_uri: text(&v["verification_uri"]),
        complete_uri: text(&v["verification_uri_complete"]),
        expires_in: num(&v["expires_in"]) as u32,
        interval: (num(&v["interval"]) as u32).max(1),
    };
    if code.code.is_empty() || code.user_code.is_empty() {
        return Err("no code".into());
    }
    Ok(code)
}

pub fn poll_request(base: &str, code: &str) -> Request {
    Request::post(format!("{base}/oauth2/device"), oauth_form("device_token", &format!("&code={}", encode(code))))
}

pub fn parse_poll(status: u16, body: &[u8]) -> Result<Poll, String> {
    let v = parse(body)?;
    let error = text(&v["error"]);
    if error == "authorization_pending" || error == "slow_down" {
        return Ok(Poll::Pending);
    }
    if !(200..300).contains(&status) || !error.is_empty() {
        return Ok(Poll::Refused(if error.is_empty() { format!("HTTP {status}") } else { error }));
    }
    parse_tokens(&v).map(Poll::Tokens)
}

fn parse_tokens(v: &Value) -> Result<Tokens, String> {
    let tokens = Tokens {
        access: text(&v["access_token"]),
        refresh: text(&v["refresh_token"]),
        expires_in: num(&v["expires_in"]) as u64,
    };
    if tokens.access.is_empty() || tokens.refresh.is_empty() {
        return Err("no tokens".into());
    }
    Ok(tokens)
}

pub fn refresh_request(base: &str, refresh: &str) -> Request {
    Request::post(
        format!("{base}/oauth2/token"),
        oauth_form("refresh_token", &format!("&refresh_token={}", encode(refresh))),
    )
}

pub fn parse_refresh(body: &[u8]) -> Result<Tokens, String> {
    parse_tokens(&parse(body)?)
}

/// Registers this TV in the account's device list (registerDevice).
/// Registers the device as the web app does (registerDevice): the same
/// title and software, and the TV's web engine as hardware, so KinoPub
/// lists it like the web app, without the app's name.
pub fn notify_request(base: &str, hardware: &str) -> Request {
    let body = serde_json::json!({
        "title": "Kinopub TV",
        "hardware": hardware,
        "software": "Web OS TV (Kinopub TV)",
    });
    Request::post(format!("{base}/v1/device/notify"), Body::Json(body.to_string()))
}

/// The Chromium build of the webOS web engine, by webOS version (the web
/// app's user agent on that TV): LG's list, «Web API and Web Engine» on
/// webostv.developer.lge.com. webOS 5 is the owner's TV, the web app's test
/// has its user agent.
fn web_engine_chrome(webos: Option<&str>) -> Option<&'static str> {
    let version = webos?.split_whitespace().nth(1)?;
    let major: u32 = version.split('.').next()?.parse().ok()?;
    Some(match major {
        3 => "38.0.2125.122",
        4 => "53.0.2785.34",
        5 => "68.0.3440.106",
        6 => "79.0.3945.79",
        7 => "87.0.4280.88",
        8 => "94.0.4606.128",
        9 => "108.0.5359.211",
        10 => "120.0.6099.270",
        11 => "132.0.6834.207",
        _ => return None,
    })
}

/// What KinoPub sees of the device, as of the web app on the same TV: the
/// hardware line of the device list ("Chrome 68.0.3440.106", or "Chrome"
/// when unknown, as getChromeHardwareLabel) and the user agent of requests.
/// `webos` is `probe::webos_release()` ("webOS 5.4.1 (…)").
pub fn web_identity(webos: Option<&str>) -> (String, String) {
    match web_engine_chrome(webos) {
        Some(chrome) => {
            // webOS 3 names the engine's Qt as well.
            let qt = if chrome.starts_with("38.") { "QtWebEngine/5.2.1 " } else { "" };
            (
                format!("Chrome {chrome}"),
                format!(
                    "Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.36 (KHTML, like Gecko) {qt}Chrome/{chrome} Safari/537.36 WebAppManager"
                ),
            )
        }
        None => (
            "Chrome".to_owned(),
            "Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.36 (KHTML, like Gecko) Safari/537.36 WebAppManager"
                .to_owned(),
        ),
    }
}

pub fn user_request(base: &str) -> Request {
    Request::get(format!("{base}/v1/user"))
}

pub fn genres_request(base: &str) -> Request {
    Request::get(format!("{base}/v1/genres"))
}

pub fn countries_request(base: &str) -> Request {
    Request::get(format!("{base}/v1/countries"))
}

/// A calendar month ago, at local midnight, in unix seconds (monthAgoUnix):
/// stable within a day, so cache keys are too.
pub fn month_ago_unix(now: i64) -> i64 {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t: libc::time_t = now as libc::time_t;
        if libc::localtime_r(&t, &mut tm).is_null() {
            return now - 30 * 86_400;
        }
        tm.tm_mon -= 1;
        tm.tm_hour = 0;
        tm.tm_min = 0;
        tm.tm_sec = 0;
        tm.tm_isdst = -1;
        let back = libc::mktime(&mut tm);
        if back == -1 { now - 30 * 86_400 } else { back as i64 }
    }
}

/// Local time of a Unix time: year, month (1–12), day, hour, minute, and the
/// offset from UTC in seconds. None if the C library cannot tell.
pub fn local_time(unix: i64) -> Option<(i32, u32, u32, u32, u32, i64)> {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t: libc::time_t = unix as libc::time_t;
        if libc::localtime_r(&t, &mut tm).is_null() {
            return None;
        }
        Some((
            tm.tm_year + 1900,
            (tm.tm_mon + 1) as u32,
            tm.tm_mday as u32,
            tm.tm_hour as u32,
            tm.tm_min as u32,
            tm.tm_gmtoff as i64,
        ))
    }
}

/// The day of a Unix time where the TV is, counted from 1970.
pub fn local_day(unix: i64) -> i64 {
    let offset = local_time(unix).map_or(0, |t| t.5);
    (unix + offset).div_euclid(86_400)
}

/// Year, month (1–12) and day of a day counted from 1970.
pub fn date_of(day: i64) -> (i32, u32, u32) {
    // Years begin in March here: a leap day is the last one of its year.
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let (d, month) = (doy - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    ((yoe + era * 400) as i32 + i32::from(month <= 2), month as u32, d as u32)
}

/// This year, for the year filter (YEAR_OPTIONS).
pub fn year_of(unix: i64) -> u16 {
    local_time(unix).map_or(2026, |t| t.0.clamp(1970, 9999) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_have_their_dates() {
        assert_eq!(date_of(0), (1970, 1, 1));
        assert_eq!(date_of(11_016), (2000, 2, 29));
        assert_eq!(date_of(11_017), (2000, 3, 1));
        assert_eq!(date_of(1_766_266_205 / 86_400), (2025, 12, 20));
        // As the C library has it, wherever the computer is.
        for unix in [1_766_266_205, 1_782_864_000, 1_798_761_599] {
            let (y, m, d, ..) = local_time(unix).unwrap();
            assert_eq!(date_of(local_day(unix)), (y, m, d));
        }
    }

    #[test]
    fn registers_like_the_web_app_without_the_app_s_name() {
        let (hardware, agent) = web_identity(Some("webOS 5.4.1 (goldilocks2-hawaiian) build 1234"));
        assert_eq!(hardware, "Chrome 68.0.3440.106");
        assert!(agent.contains("Chrome/68.0.3440.106") && agent.starts_with("Mozilla/5.0 (Web0S; Linux/SmartTV)"));
        let (hardware, agent) = web_identity(Some("webOS 3.9.3 (dreadlocks2-x)"));
        assert_eq!(hardware, "Chrome 38.0.2125.122");
        assert!(agent.contains("(KHTML, like Gecko) QtWebEngine/5.2.1 Chrome/38.0.2125.122 Safari/537.36"));
        assert_eq!(web_identity(None).0, "Chrome");
        assert_eq!(web_identity(Some("webOS ?")).0, "Chrome");
        let r = notify_request(BASE_URL, &hardware);
        let Body::Json(body) = r.body.unwrap() else { panic!() };
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["title"], "Kinopub TV");
        assert_eq!(v["software"], "Web OS TV (Kinopub TV)");
        assert!(!body.to_lowercase().contains("kpuppy"));
    }

    const PAGE: &str = r#"{"status":200,"items":[
        {"id":101,"title":"Чужой / Alien","type":"movie","year":1979,"posters":{"small":"https://p/s/101.jpg","medium":"https://p/m/101.jpg","big":"https://p/b/101.jpg"},"imdb_rating":8.5,"kinopoisk_rating":"8.1","rating_percentage":98,"quality":2160},
        {"id":"102","title":"Без постера","type":"serial","year":null,"posters":{"small":"","medium":"","big":"https://p/b/102.jpg"},"imdb_rating":null,"kinopoisk_rating":0,"rating_percentage":"","quality":"720"}
    ],"pagination":{"total":12,"current":1,"perpage":48,"total_items":560}}"#;

    #[test]
    fn reads_items_leniently() {
        let page = parse_page(PAGE.as_bytes(), 1, 48).unwrap();
        assert_eq!(page.pagination, Pagination { current: 1, total: 12, total_items: 560, perpage: 48 });
        let a = &page.items[0];
        assert_eq!((a.id, a.year, a.quality, a.percent), (101, 1979, 2160, 98));
        assert_eq!(a.poster, "https://p/m/101.jpg");
        assert!((a.kinopoisk - 8.1).abs() < 1e-6 && (a.imdb - 8.5).abs() < 1e-6);
        assert!(!a.lacks_meta());
        let b = &page.items[1];
        assert_eq!((b.id, b.year, b.quality, b.percent), (102, 0, 720, 0));
        assert_eq!(b.poster, "https://p/b/102.jpg");
        assert!(b.lacks_meta());
    }

    #[test]
    fn shortcut_pages_may_lack_pagination() {
        let page = parse_page(br#"{"items":[]}"#, 3, 20).unwrap();
        assert_eq!(page.pagination, Pagination { current: 3, total: 1, total_items: 0, perpage: 20 });
        assert!(parse_page(br#"{"error":"x"}"#, 0, 20).is_err());
    }

    #[test]
    fn watching_and_meta() {
        let items = parse_watching(
            r#"{"items":[{"id":7,"title":"Ряд","type":"serial","posters":{"medium":"m"},"total":10,"watched":4,"new":2}]}"#.as_bytes(),
        );
        assert_eq!(items[0].episodes, Some(Episodes { total: 10, watched: 4, new: 2 }));
        assert!(parse_watching(b"<html>").is_empty());
        let meta = Meta { year: 2021, quality: 1080, percent: 80, ..Meta::default() };
        let mut item = items[0].clone();
        item.fill_meta(&meta);
        assert_eq!((item.year, item.quality, item.percent), (2021, 1080, 80));
        // Newer details replace what older ones said, not what the list did.
        let mut listed = Item { year: 2020, ..items[0].clone() };
        listed.fill_meta(&Meta { imdb: 6.5, plot: "A".into(), ..meta.clone() });
        listed.fill_meta(&Meta { imdb: 6.7, percent: 0, ..meta.clone() });
        assert_eq!((listed.year, listed.imdb, listed.percent, listed.plot.as_str()), (2020, 6.7, 80, "A"));
    }

    #[test]
    fn items_query_matches_the_web_app() {
        let q = Query {
            kind: Some("movie"),
            sort: Some("views-"),
            page: Some(0),
            perpage: Some(20),
            conditions: vec!["created>=1700000000".into()],
            ..Query::default()
        };
        assert_eq!(
            q.to_query_string(),
            "type=movie&sort=views-&page=0&perpage=20&conditions%5B0%5D=created%3E%3D1700000000"
        );
        assert_eq!(q.cache_key(), "items:movie:views-:0:20:created>=1700000000");
        let f = Query {
            kind: Some("serial"),
            sort: Some("created-"),
            page: Some(2),
            perpage: Some(48),
            genre: Some(5),
            country: Some(3),
            year: Some(2020),
            only_4k: true,
            finished: true,
            conditions: vec!["kinopoisk_rating>=7".into(), "imdb_rating>=8".into()],
        };
        assert_eq!(
            f.to_query_string(),
            "type=serial&sort=created-&page=2&perpage=48&genre=5&country=3&year=2020&quality=4k&finished=1\
             &conditions%5B0%5D=kinopoisk_rating%3E%3D7&conditions%5B1%5D=imdb_rating%3E%3D8"
        );
    }

    #[test]
    fn device_flow() {
        let code = parse_device_code(
            br#"{"code":"dev-secret","user_code":"AB12CD","verification_uri":"https://kino.pub/device","expires_in":300,"interval":5}"#,
        )
        .unwrap();
        assert_eq!((code.user_code.as_str(), code.interval, code.expires_in), ("AB12CD", 5, 300));
        assert_eq!(parse_poll(400, br#"{"error":"authorization_pending"}"#).unwrap(), Poll::Pending);
        assert_eq!(parse_poll(400, br#"{"error":"code_expired"}"#).unwrap(), Poll::Refused("code_expired".into()));
        match parse_poll(200, br#"{"access_token":"a","refresh_token":"r","expires_in":86400}"#).unwrap() {
            Poll::Tokens(t) => assert_eq!((t.access.as_str(), t.refresh.as_str(), t.expires_in), ("a", "r", 86400)),
            other => panic!("{other:?}"),
        }
        let r = poll_request("https://h", "a b");
        assert!(
            matches!(&r.body, Some(Body::Form(f)) if f.starts_with("grant_type=device_token&client_id=xbmc&") && f.ends_with("&code=a%20b"))
        );
        // Tokens never print.
        let t = Tokens { access: "secret-a".into(), refresh: "secret-r".into(), expires_in: 5 };
        assert!(!format!("{t:?}").contains("secret"));
    }

    #[test]
    fn user_and_lists() {
        let u = parse_user(
            br#"{"user":{"username":"u","avatar":"","subscription":{"active":true,"end_time":1800000000,"days":30}}}"#,
        )
        .unwrap();
        assert!(u.active && u.days == 30 && u.end_time == 1_800_000_000);
        let g = parse_genres(
            r#"{"items":[{"id":1,"title":"Комедия","type":"movie"},{"id":2,"name":"Рок","type":"music"},{"id":3}]}"#
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(g[1], Genre { id: 2, title: "Рок".into(), kind: "music".into() });
        let c = parse_countries(r#"{"items":[{"id":1,"title":"США"}]}"#.as_bytes()).unwrap();
        assert_eq!(c, vec![Country { id: 1, title: "США".into() }]);
    }

    #[test]
    fn month_ago_is_a_local_midnight() {
        let now = 1_766_300_000; // 2025-12-21
        let back = month_ago_unix(now);
        assert!(now - back > 27 * 86_400 && now - back < 33 * 86_400, "{}", now - back);
        assert_eq!(month_ago_unix(now), back, "stable");
    }
}

#[cfg(test)]
mod field_tests {
    #[test]
    fn field_names_survive_the_journal() {
        let body = br#"{"items":[{"title":"x","id":1,"posters":{},"time":5,"duration":90}]}"#;
        let fields = super::first_item_fields(body).unwrap();
        assert_eq!(fields, "duration, id, posters, time, title");
        let line = crate::journal::sanitize(&format!("watching/movies item fields: {fields}"));
        assert_eq!(line, format!("watching/movies item fields: {fields}"));
    }
}
