//! The player's link to the TV's media server (uMediaServer and its
//! Starfish pipeline) over the system bus: load an address into a webOS
//! exported window, play, pause, seek, choose an audio track, unload, and
//! the events the server sends back (native/SPEC.md section 7; the owner
//! chose this way in stage 3). Before webOS 5 there is no such window: what
//! the server says also goes to the TV's video plane (src/acb.rs).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::acb::{self, Plane, Said};
use crate::luna::{Luna, Reply};

const SERVICE: &str = "luna://com.webos.media";

/// The bus as streams use it: the TV's own, or a test's.
pub trait Bus: Sync {
    fn call(&self, uri: &str, payload: &str, subscribe: bool, tx: Sender<Reply>) -> Result<u64, String>;
    fn call_wait(&self, uri: &str, payload: &str, timeout: Duration) -> Result<String, String>;
    fn cancel(&self, call: u64);
}

impl Bus for Luna {
    fn call(&self, uri: &str, payload: &str, subscribe: bool, tx: Sender<Reply>) -> Result<u64, String> {
        Luna::call(self, uri, payload, subscribe, tx)
    }
    fn call_wait(&self, uri: &str, payload: &str, timeout: Duration) -> Result<String, String> {
        Luna::call_wait(self, uri, payload, timeout)
    }
    fn cancel(&self, call: u64) {
        Luna::cancel(self, call);
    }
}

/// The bus connection, opened once for the app's life.
static BUS: OnceLock<Result<Luna, String>> = OnceLock::new();

/// Connects as a media server client: the TV gives clients named
/// `com.webos.media.client.*` the media server's permissions (that is how
/// its own client library registers; an anonymous client's calls are
/// refused with "Message status unknown").
pub fn bus() -> Result<&'static Luna, String> {
    BUS.get_or_init(|| Luna::start(Some(&format!("com.webos.media.client.kpuppy-{}", std::process::id()))))
        .as_ref()
        .map_err(|e| e.clone())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub index: usize,
    pub language: String,
    pub codec: String,
    pub channels: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The server took the address: playing can start.
    Loaded,
    Playing,
    Paused,
    SeekDone,
    /// Position, milliseconds.
    Time(i64),
    /// Length, milliseconds (0 for live streams).
    Duration(i64),
    Buffering(bool),
    /// How much is buffered ahead, milliseconds.
    BufferedAhead(i64),
    Ended,
    AudioTracks(Vec<Track>),
    Video {
        width: u32,
        height: u32,
        codec: String,
        hdr: String,
        fps: f32,
    },
    Error(String),
    /// The server that has the stream does not give it: its HTTP status, if
    /// the media server tells that.
    Refused(Option<u16>),
    /// An event the player does not use yet, by name (for the journal).
    Other(String),
    /// A line for the journal.
    Note(String),
    /// Something went wrong that the player goes on with: for the owner.
    Trouble(String),
}

/// One stream in the media server.
pub struct Media {
    bus: &'static dyn Bus,
    asked: Asked,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
    load_call: Option<u64>,
    subscribe_call: Option<u64>,
    media_id: Option<String>,
    /// Commands given before the server named the stream.
    waiting: Vec<(String, Value)>,
    /// The server's messages as `describe` puts them, for the player
    /// research (the first 60, with the time since the load; repeats
    /// counted).
    pub raw: Vec<String>,
    raw_last: Option<String>,
    raw_repeats: usize,
    loaded_at: Instant,
    /// Unloading: its call, and when it was asked.
    unload: Option<(Option<u64>, Instant)>,
    /// The server answered the unload (or never had the stream).
    released: bool,
    /// How the picture comes to the screen before webOS 5.
    plane: Option<Plane>,
    /// The server has told something of the stream itself; it has played.
    heard: bool,
    begun: bool,
    /// It plays, and its picture is not on the plane yet: since when.
    unseen: Option<Instant>,
    seen: bool,
    /// The commands until then, for asking in another way.
    given: Vec<(String, Value)>,
    /// Asked for in a way this TV does not understand: its unload, and its
    /// load if that is not answered yet.
    dropped: Option<(Option<u64>, Instant)>,
    stray: Option<u64>,
    /// So long a silence means that.
    silence: Duration,
}

/// What a stream was asked for with.
struct Asked {
    uri: String,
    window: String,
    app_id: String,
    /// Whether the kind of transport is named, and in how many ways it has
    /// been asked for.
    typed: bool,
    ways: u8,
    at: Instant,
}

/// How long an unload may take before the stream counts as released.
const UNLOAD_WAIT: Duration = Duration::from_secs(3);

/// Before webOS 5 the media server's own way to say no may be to name the
/// stream and never fetch it (measured by others on webOS 4.10). Shorter
/// than a live channel is waited for (`CHANNEL_STUCK` in src/player.rs).
const SILENCE: Duration = Duration::from_secs(10);
/// The player hears that a stream plays once its picture is on the plane, a
/// second later than its sound, or after this long.
const UNSEEN: Duration = Duration::from_secs(4);

/// Whether the kind of transport is named before webOS 5: not at first (that
/// webOS 4.10 does not fetch a stream it is named for), then as it was asked
/// for last.
static TYPED: AtomicUsize = AtomicUsize::new(0);

/// The user agent the media server's requests for a stream carry: the
/// web app's (kinopub::web_identity), set once at the start.
static USER_AGENT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
const DEFAULT_AGENT: &str =
    "Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.36 (KHTML, like Gecko) Safari/537.36 WebAppManager";

pub fn set_user_agent(agent: String) {
    let _ = USER_AGENT.set(agent);
}

/// What media/load is sent: what the web app's <video> asks for on this
/// TV (seen on the system bus, 21 Dec 2026) — the transport type beside the
/// options, the browser's user agent in the stream's HTTP headers, the
/// pipeline's own buffering. Without the headers some KinoPub streams took
/// 25–50 s to start where the web app needs 2–3 s. The transport type: HLS
/// for playlists, URI for plain files (KinoPub's `http` streams); without
/// it the TV loads the stream and fails with "Playing error". Before webOS 5
/// it may have to be left out (`typed`), and the window that is not there
/// needs a name all the same: with none the stream is never fetched.
pub fn load_payload(uri: &str, window: &str, app_id: &str, agent: &str, typed: bool) -> Value {
    let transport = if uri.split('?').next().unwrap_or(uri).ends_with(".m3u8") { "HLS" } else { "URI" };
    let mut option = serde_json::json!({
        "useSeekableRanges": true,
        "appId": app_id,
        "transmission": { "httpHeader": { "referer": "", "userAgent": agent, "cookies": "" } },
        "bufferControl": { "userBufferCtrl": false },
    });
    if window == acb::WINDOW {
        option["windowId"] = "window_id_dummy".into();
    } else if !window.is_empty() {
        option["windowId"] = Value::String(window.to_owned());
    }
    let mut payload = serde_json::json!({ "option": option });
    if typed {
        payload["mediaTransportType"] = transport.into();
    }
    serde_json::json!({ "uri": uri, "type": "media", "payload": payload })
}

impl Media {
    /// Asks the media server to load `uri`, its picture in the exported
    /// window `window` or on the video plane ([`acb::WINDOW`]). Events
    /// follow through [`Media::poll`].
    pub fn load(uri: &str, window: &str, app_id: &str) -> Result<Media, String> {
        let bus = bus()?;
        let plane = if window == acb::WINDOW {
            Some(Plane::open(app_id).ok_or("this TV has no way to show a picture")?)
        } else {
            None
        };
        Media::through(bus, plane, uri, window, app_id)
    }

    fn through(
        bus: &'static dyn Bus,
        plane: Option<Plane>,
        uri: &str,
        window: &str,
        app_id: &str,
    ) -> Result<Media, String> {
        let (tx, rx) = channel();
        let mut media = Media {
            bus,
            asked: Asked {
                uri: uri.to_owned(),
                window: window.to_owned(),
                app_id: app_id.to_owned(),
                typed: plane.is_none() || TYPED.load(Ordering::Relaxed) == 1,
                ways: 0,
                at: Instant::now(),
            },
            tx,
            rx,
            load_call: None,
            subscribe_call: None,
            media_id: None,
            waiting: Vec::new(),
            raw: Vec::new(),
            raw_last: None,
            raw_repeats: 0,
            loaded_at: Instant::now(),
            unload: None,
            released: false,
            plane,
            heard: false,
            begun: false,
            unseen: None,
            seen: false,
            given: Vec::new(),
            dropped: None,
            stray: None,
            silence: SILENCE,
        };
        media.ask()?;
        Ok(media)
    }

    fn ask(&mut self) -> Result<(), String> {
        let agent = USER_AGENT.get().map_or(DEFAULT_AGENT, String::as_str);
        let Asked { uri, window, app_id, typed, .. } = &self.asked;
        let payload = load_payload(uri, window, app_id, agent, *typed).to_string();
        self.load_call = Some(self.bus.call(&format!("{SERVICE}/load"), &payload, false, self.tx.clone())?);
        self.asked.at = Instant::now();
        self.asked.ways += 1;
        Ok(())
    }

    /// Before webOS 5: the stream has not begun, so it is asked for once
    /// more with the kind of transport named, or without. False if both ways
    /// have been tried.
    fn another_way(&mut self) -> bool {
        if self.plane.is_none() || self.begun || self.asked.ways >= 2 || self.unload.is_some() {
            return false;
        }
        self.asked.typed = !self.asked.typed;
        TYPED.store(usize::from(self.asked.typed), Ordering::Relaxed);
        if let Some(call) = self.subscribe_call.take() {
            self.bus.cancel(call);
        }
        let call = self.media_id.take().and_then(|id| self.ask_to_unload(&id));
        self.dropped = Some((call, Instant::now()));
        self.stray = self.load_call.take();
        self.heard = false;
        true
    }

    fn ask_to_unload(&self, id: &str) -> Option<u64> {
        let args = serde_json::json!({ "mediaId": id }).to_string();
        self.bus.call(&format!("{SERVICE}/unload"), &args, false, self.tx.clone()).ok()
    }

    /// The stream asked for in vain is gone: the other way.
    fn ask_again(&mut self) -> Option<Event> {
        self.dropped = None;
        self.waiting = std::mem::take(&mut self.given);
        self.ask().err().map(Event::Error)
    }

    /// Whether the stream may stay while another app is in front: not on the
    /// one video plane there is before webOS 5.
    pub fn keeps(&self) -> bool {
        self.plane.is_none()
    }

    /// Asks the server to unload the stream without waiting for it: the
    /// player keeps the video window until [`Media::released`] says so.
    pub fn unload(&mut self) {
        if self.unload.is_some() {
            return;
        }
        if let Some(call) = self.subscribe_call.take() {
            self.bus.cancel(call);
        }
        // Between two ways of asking its unload is under way already.
        let call = match self.dropped.take() {
            Some((call, _)) => call,
            None => self.media_id.as_ref().and_then(|id| self.ask_to_unload(id)),
        };
        if call.is_none() && self.load_call.is_none() {
            self.let_go();
        }
        self.unload = Some((call, Instant::now()));
    }

    /// The server has let the stream go: so does the video plane.
    fn let_go(&mut self) {
        self.released = true;
        self.plane = None;
    }

    /// Whether an unloaded stream let its decoder go: the server answered,
    /// or it never had the stream, or it took too long.
    pub fn released(&mut self) -> bool {
        if self.released {
            return true;
        }
        let Some((call, since)) = self.unload else { return false };
        while let Ok(reply) = self.rx.try_recv() {
            if Some(reply.call) == call {
                self.let_go();
            } else if Some(reply.call) == self.load_call {
                // The load answered after all: unload what it made.
                self.load_call = None;
                let id = serde_json::from_str::<Value>(&reply.payload)
                    .ok()
                    .and_then(|v| v.get("mediaId").and_then(Value::as_str).map(str::to_owned));
                match id {
                    Some(id) => {
                        let call = self.ask_to_unload(&id);
                        self.media_id = Some(id);
                        self.unload = Some((call, Instant::now()));
                        return false;
                    }
                    _ => self.let_go(),
                }
            }
        }
        if since.elapsed() > UNLOAD_WAIT {
            self.let_go();
        }
        self.released
    }

    fn command(&mut self, method: &str, mut args: Value) {
        if self.plane.is_some() && !self.begun {
            self.given.push((method.to_owned(), args.clone()));
        }
        let Some(id) = &self.media_id else {
            self.waiting.push((method.to_owned(), args));
            return;
        };
        args["mediaId"] = Value::String(id.clone());
        let _ = self.bus.call(&format!("{SERVICE}/{method}"), &args.to_string(), false, self.tx.clone());
    }

    pub fn play(&mut self) {
        self.command("play", serde_json::json!({}));
    }

    pub fn pause(&mut self) {
        self.command("pause", serde_json::json!({}));
    }

    /// Seeks to `ms` milliseconds.
    pub fn seek(&mut self, ms: i64) {
        self.command("seek", serde_json::json!({ "position": ms.max(0) }));
    }

    pub fn select_audio(&mut self, index: usize) {
        self.command("selectTrack", serde_json::json!({ "type": "audio", "index": index }));
    }

    /// The events that arrived since the last call.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok(reply) = self.rx.try_recv() {
            let Ok(value) = serde_json::from_str::<Value>(&reply.payload) else { continue };
            self.keep_raw(reply.call, &value);
            if self.dropped.is_some_and(|(call, _)| call == Some(reply.call)) {
                events.extend(self.ask_again());
            } else if Some(reply.call) == self.stray {
                // The load given up is answered after all.
                self.stray = None;
                if let Some(id) = value.get("mediaId").and_then(Value::as_str) {
                    self.ask_to_unload(id);
                }
            } else if Some(reply.call) == self.load_call {
                self.load_call = None;
                match value.get("mediaId").and_then(Value::as_str) {
                    Some(id) if value.get("returnValue") != Some(&Value::Bool(false)) => self.named(id),
                    _ => {
                        let text = error_text(&value, "the media server refused the stream");
                        events.push(self.no(text));
                    }
                }
            } else if Some(reply.call) == self.subscribe_call {
                self.tell_the_plane(&value, &mut events);
                for event in parse_events(&value) {
                    match event {
                        Event::Error(text) => events.push(self.no(text)),
                        // It may be the way it was asked for.
                        Event::Refused(None) => events.push(match self.no("Media Not Found".into()) {
                            Event::Error(_) => Event::Refused(None),
                            note => note,
                        }),
                        Event::Playing if self.plane.is_some() && !self.seen => {
                            self.unseen.get_or_insert_with(Instant::now);
                        }
                        event => events.push(event),
                    }
                }
            } else if value.get("returnValue") == Some(&Value::Bool(false)) {
                events.push(Event::Error(error_text(&value, "a command failed")));
            }
        }
        if self.plane.is_some() {
            self.mind_the_plane(&mut events);
        }
        events
    }

    /// The server gives the stream a name, by which it is spoken of.
    fn named(&mut self, id: &str) {
        self.media_id = Some(id.to_owned());
        let args = serde_json::json!({ "mediaId": id }).to_string();
        if self.plane.is_some() {
            let front = serde_json::json!({ "connectionId": id }).to_string();
            // Its answer goes nowhere: not every TV knows the call.
            let _ = self.bus.call(&format!("{SERVICE}/notifyForeground"), &front, false, channel().0);
        }
        self.subscribe_call = self.bus.call(&format!("{SERVICE}/subscribe"), &args, true, self.tx.clone()).ok();
        self.given.clear();
        for (method, args) in std::mem::take(&mut self.waiting) {
            self.command(&method, args);
        }
    }

    /// The stream does not play: an error, or a note if it is asked for in
    /// another way.
    fn no(&mut self, text: String) -> Event {
        if text.contains("policy action") || !self.another_way() {
            return Event::Error(text);
        }
        Event::Note(format!("the media server: {text}; asked for {}", self.way()))
    }

    fn way(&self) -> &'static str {
        if self.asked.typed { "with the kind of transport named" } else { "without the kind of transport" }
    }

    /// Before webOS 5: what the server says of the stream goes to the video
    /// plane, and to the journal, without a word that is the stream's own.
    fn tell_the_plane(&mut self, value: &Value, events: &mut Vec<Event>) {
        let (Some(plane), Some(map)) = (&self.plane, value.as_object()) else { return };
        let mut plays = false;
        for (key, v) in map {
            match key.as_str() {
                "videoInfo" => plane.picture(v),
                "loadCompleted" => plane.loaded(self.media_id.as_deref().unwrap_or_default()),
                "playing" => {
                    plane.playing(true);
                    plays = true;
                }
                "paused" => plane.playing(false),
                "sourceInfo" => {}
                "currentTime" if number(v, &["currentTime"]).unwrap_or(0) > 0 => plays = true,
                "bufferRange" if v.get("endTime").and_then(Value::as_f64).unwrap_or(0.0) > 0.0 => {}
                _ => continue,
            }
            self.heard = true;
            if !matches!(key.as_str(), "currentTime" | "bufferRange") {
                let what = if key == "videoInfo" { format!(" {}", outline(v)) } else { String::new() };
                let after = self.asked.at.elapsed().as_secs_f32();
                events.push(Event::Note(format!("media server: {key}{what}, {after:.1} s after it was asked")));
            }
        }
        if plays && !std::mem::replace(&mut self.begun, true) {
            self.given.clear();
            events.push(Event::Note(format!("the stream plays, asked for {}", self.way())));
        }
    }

    fn mind_the_plane(&mut self, events: &mut Vec<Event>) {
        for said in self.plane.as_ref().map(Plane::said).unwrap_or_default() {
            match said {
                Said::Note(line) => events.push(Event::Note(line)),
                Said::Shown => self.seen = true,
                Said::Refused(text) => events.push(Event::Trouble(format!("the TV's video plane refuses: {text}"))),
                Said::Failed(text) => events.push(Event::Error(text)),
            }
        }
        if self.unseen.is_some_and(|since| self.seen || since.elapsed() > UNSEEN) {
            self.unseen = None;
            self.seen = true;
            events.push(Event::Playing);
        }
        if let Some((call, since)) = self.dropped {
            if call.is_none() || since.elapsed() > UNLOAD_WAIT {
                events.extend(self.ask_again());
            }
        } else if !self.heard && self.unload.is_none() && self.asked.at.elapsed() > self.silence {
            // Not again before the next silence is as long.
            self.asked.at = Instant::now();
            events.push(self.no("it took the stream and says nothing of it".into()));
        }
    }

    fn keep_raw(&mut self, call: u64, value: &Value) {
        if self.raw.len() >= 60 {
            return;
        }
        let what = if Some(call) == self.load_call {
            "load"
        } else if Some(call) == self.subscribe_call {
            "event"
        } else {
            "reply"
        };
        let line = format!("{what} {}", describe(value));
        // Repeats (an empty buffer each second) once, with a count.
        if self.raw_last.as_deref() == Some(line.as_str()) {
            self.raw_repeats += 1;
            return;
        }
        if self.raw_repeats > 0 {
            self.raw.push(format!("  … ×{} more", self.raw_repeats));
            self.raw_repeats = 0;
        }
        self.raw.push(format!("{:.1} s {line}", self.loaded_at.elapsed().as_secs_f32()));
        self.raw_last = Some(line);
    }
}

impl Drop for Media {
    /// Unloads the stream, so the server frees the decoder at once; a
    /// stream already unloaded is not asked again.
    fn drop(&mut self) {
        if self.unload.is_some() {
            return;
        }
        if let Some(call) = self.subscribe_call.take() {
            self.bus.cancel(call);
        }
        if let Some(id) = &self.media_id {
            let args = serde_json::json!({ "mediaId": id }).to_string();
            let _ = self.bus.call_wait(&format!("{SERVICE}/unload"), &args, Duration::from_secs(3));
        }
    }
}

fn error_text(value: &Value, default: &str) -> String {
    value.get("errorText").and_then(Value::as_str).map(without_urls).unwrap_or_else(|| default.to_owned())
}

/// A message in one line without addresses: scalars as `key=value`,
/// objects as `key{…}`, long strings cut.
pub fn describe(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(k, v)| match v {
                    Value::Object(_) | Value::Array(_) => format!("{k}{}", describe(v)),
                    _ => format!("{k}={}", describe(v)),
                })
                .collect();
            format!("{{{}}}", parts.join(" "))
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().take(4).map(describe).collect();
            format!("[{}{}]", parts.join(" "), if items.len() > 4 { " …" } else { "" })
        }
        Value::String(s) => {
            let s = without_urls(s);
            if s.chars().count() > 40 { format!("{}…", s.chars().take(40).collect::<String>()) } else { s }
        }
        other => other.to_string(),
    }
}

/// The first plain value of that name anywhere in a message: firmwares put
/// the same facts at different depths.
pub fn find<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => {
            map.get(key).filter(|v| !v.is_object() && !v.is_array()).or_else(|| map.values().find_map(|v| find(v, key)))
        }
        Value::Array(items) => items.iter().find_map(|v| find(v, key)),
        _ => None,
    }
}

/// A message for the journal: its numbers, and of its words only those of
/// the TV's own vocabulary. A name or a language of the stream is "…".
pub fn outline(value: &Value) -> String {
    const WORDS: [&str; 14] = [
        "codec",
        "container",
        "errorCode",
        "errorText",
        "hdrType",
        "scanType",
        "sinkType",
        "state",
        "playState",
        "appState",
        "type",
        "playerType",
        "vsmSinkType",
        "rotation",
    ];
    match value {
        Value::Object(map) => {
            let parts = map.iter().map(|(k, v)| match v {
                Value::Object(_) | Value::Array(_) => format!("{k}{}", outline(v)),
                Value::String(s) if WORDS.contains(&k.as_str()) => {
                    format!("{k}={}", without_urls(s).chars().take(120).collect::<String>())
                }
                Value::String(s) if s.is_empty() => format!("{k}=\"\""),
                Value::String(_) => format!("{k}=…"),
                _ => format!("{k}={v}"),
            });
            format!("{{{}}}", parts.collect::<Vec<_>>().join(" "))
        }
        Value::Array(items) => format!("[{}]", items.iter().take(4).map(outline).collect::<Vec<_>>().join(" ")),
        Value::String(_) => "…".into(),
        other => other.to_string(),
    }
}

/// Error texts can carry the stream's address; the journal and the screen
/// get them without it.
pub fn without_urls(text: &str) -> String {
    text.split_whitespace().map(|w| if w.contains("://") { "<address>" } else { w }).collect::<Vec<_>>().join(" ")
}

/// What the media server says where the stream's server answers 403:
/// "server error:40403" on webOS 11.2 (an LG C6), "Media Not Found" on 5.4
/// (both seen on 23 Dec 2026). 100 and 203 follow on both.
fn refusal(code: i64) -> Option<Event> {
    match code {
        202 => Some(Event::Refused(None)),
        40_400..40_600 => Some(Event::Refused(Some((code - 40_000) as u16))),
        _ => None,
    }
}

fn number(v: &Value, keys: &[&str]) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        return Some(n);
    }
    if let Some(n) = v.as_f64() {
        return Some(n as i64);
    }
    keys.iter().find_map(|k| v.get(*k).and_then(|n| n.as_i64().or_else(|| n.as_f64().map(|f| f as i64))))
}

/// The media server's subscription replies: one event per key (it sends
/// `{"currentTime": …}`, `{"loadCompleted": …}`, `{"endOfStream": …}` and
/// so on). Unknown keys come back by name only: their values can hold the
/// stream's address.
pub fn parse_events(value: &Value) -> Vec<Event> {
    let Some(map) = value.as_object() else { return Vec::new() };
    let mut events = Vec::new();
    // Errors also come as top-level fields: {"errorCode": 300, "errorText": "…"}.
    if let Some(code) = map.get("errorCode").and_then(Value::as_i64).filter(|c| *c != 0) {
        let text = error_text(value, "playback error");
        events.push(refusal(code).unwrap_or_else(|| Event::Error(format!("{code}: {text}"))));
    }
    for (key, v) in map {
        match key.as_str() {
            "returnValue" | "subscribed" | "subscription" | "mediaId" | "errorCode" | "errorText" => {}
            "loadCompleted" => events.push(Event::Loaded),
            "playing" => events.push(Event::Playing),
            "paused" => events.push(Event::Paused),
            "seekDone" => events.push(Event::SeekDone),
            "endOfStream" => events.push(Event::Ended),
            "bufferingStart" => events.push(Event::Buffering(true)),
            "bufferingEnd" => events.push(Event::Buffering(false)),
            "currentTime" => {
                if let Some(ms) = number(v, &["currentTime"]) {
                    events.push(Event::Time(ms));
                }
            }
            "bufferRange" => {
                // Seconds, unlike currentTime: {"beginTime": 0, "endTime": 18,
                // "remainingTime": 18, "percent": 180} 0.2 s into a film.
                if let Some(seconds) = v.get("remainingTime").and_then(Value::as_f64) {
                    events.push(Event::BufferedAhead((seconds * 1000.0) as i64));
                }
            }
            "sourceInfo" => {
                let program = v.get("programInfo").and_then(|p| p.get(0)).unwrap_or(v);
                if let Some(ms) = number(program, &["duration"]).or_else(|| number(v, &["duration"])) {
                    events.push(Event::Duration(ms));
                }
                let tracks = program
                    .get("audioTrackInfo")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .enumerate()
                            .map(|(index, t)| Track {
                                index,
                                language: t.get("language").and_then(Value::as_str).unwrap_or("").to_owned(),
                                codec: t.get("codec").and_then(Value::as_str).unwrap_or("").to_owned(),
                                channels: t.get("channels").and_then(Value::as_u64).map(|c| c as u32),
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if !tracks.is_empty() {
                    events.push(Event::AudioTracks(tracks));
                }
            }
            "videoInfo" => events.push(Event::Video {
                width: find(v, "width").and_then(Value::as_u64).unwrap_or(0) as u32,
                height: find(v, "height").and_then(Value::as_u64).unwrap_or(0) as u32,
                codec: find(v, "codec").and_then(Value::as_str).unwrap_or("").to_owned(),
                hdr: find(v, "hdrType").and_then(Value::as_str).unwrap_or("").to_owned(),
                fps: find(v, "frameRate").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            }),
            "error" => {
                let refused = v.get("errorCode").and_then(Value::as_i64).and_then(refusal);
                events.push(refused.unwrap_or_else(|| Event::Error(error_text(v, "playback error"))));
            }
            other => events.push(Event::Other(other.to_owned())),
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn a_refusal_of_the_stream_s_server_is_told_apart() {
        let of = |json: &str| parse_events(&serde_json::from_str(json).unwrap());
        // As an LG C6 with webOS 11.2 says it (23 Dec 2026).
        let c6 = r#"{"error":{"errorCode":40403,"errorText":"server error:40403","mediaId":"_x"}}"#;
        assert_eq!(of(c6), [Event::Refused(Some(403))]);
        assert_eq!(of(r#"{"errorCode":40410,"errorText":"server error"}"#), [Event::Refused(Some(410))]);
        // As the owner's GX with webOS 5.4 does.
        let gx = r#"{"error":{"errorCode":202,"errorText":"Media Not Found","mediaId":"_x"}}"#;
        assert_eq!(of(gx), [Event::Refused(None)]);
        assert_eq!(
            of(r#"{"error":{"errorCode":203,"errorText":"AV Type Not Founded"}}"#),
            [Event::Error("AV Type Not Founded".into())]
        );
    }

    #[test]
    fn reads_the_media_server_s_events() {
        let parse = |s: &str| parse_events(&serde_json::from_str(s).unwrap());
        assert_eq!(parse(r#"{"subscribed":true,"returnValue":true}"#), vec![]);
        assert_eq!(parse(r#"{"loadCompleted":{"mediaId":"_x"}}"#), vec![Event::Loaded]);
        // What media/load gets: the web app's shape, its user agent.
        let p = load_payload("https://cdn/a/index.m3u8?t=1", "_Window_Id_3", "com.kpuppy.native", "UA", true);
        assert_eq!(p["type"], "media");
        assert_eq!(p["payload"]["mediaTransportType"], "HLS");
        assert_eq!(p["payload"]["option"]["transmission"]["httpHeader"]["userAgent"], "UA");
        assert_eq!(p["payload"]["option"]["bufferControl"]["userBufferCtrl"], false);
        assert_eq!(p["payload"]["option"]["windowId"], "_Window_Id_3");
        assert_eq!(load_payload("https://cdn/a.mp4", "", "x", "UA", true)["payload"]["mediaTransportType"], "URI");
        // The buffer ahead comes in seconds (the TV, a film and a live
        // channel alike), the position in milliseconds.
        assert_eq!(
            parse(r#"{"bufferRange":{"beginTime":1,"endTime":24,"mediaId":"_x","percent":230,"remainingTime":23}}"#),
            vec![Event::BufferedAhead(23_000)]
        );
        assert_eq!(parse(r#"{"currentTime":{"currentTime":1564,"mediaId":"_x"}}"#), vec![Event::Time(1564)]);
        assert_eq!(parse(r#"{"currentTime":{"currentTime":12345,"mediaId":"_x"}}"#), vec![Event::Time(12345)]);
        assert_eq!(parse(r#"{"currentTime":678}"#), vec![Event::Time(678)]);
        assert_eq!(parse(r#"{"endOfStream":{"mediaId":"_x"}}"#), vec![Event::Ended]);
        assert_eq!(
            parse(r#"{"error":{"errorCode":3,"errorText":"cannot open https://cdn.example/a.m3u8"}}"#),
            vec![Event::Error("cannot open <address>".into())]
        );
        let info = parse(
            r#"{"sourceInfo":{"programInfo":[{"duration":634000,"audioTrackInfo":[{"language":"rus","codec":"AAC","channels":2},{"language":"eng","codec":"AC3","channels":6}]}]}}"#,
        );
        assert_eq!(info[0], Event::Duration(634000));
        let Event::AudioTracks(tracks) = &info[1] else { panic!("{info:?}") };
        assert_eq!((tracks.len(), tracks[1].language.as_str(), tracks[1].channels), (2, "eng", Some(6)));
        assert_eq!(parse(r#"{"someNewThing":{"uri":"https://secret"}}"#), vec![Event::Other("someNewThing".into())]);
        assert_eq!(
            parse(r#"{"errorCode":300,"errorText":"Playing error","mediaId":"_x"}"#),
            vec![Event::Error("300: Playing error".into())]
        );
        assert_eq!(parse(r#"{"errorCode":0,"errorText":"No Error","subscription":true}"#), vec![]);
        let v: Value = serde_json::from_str(r#"{"a":1,"b":{"uri":"https://x/y.m3u8","c":[1,2]}}"#).unwrap();
        assert_eq!(describe(&v), "{a=1 b{c[1 2] uri=<address>}}");
    }

    /// A call: its number, the method, what was sent, where answers go.
    type Call = (u64, String, Value, Sender<Reply>);

    /// A media server that answers when it is told to.
    #[derive(Default)]
    struct Server {
        calls: Mutex<Vec<Call>>,
        cancelled: Mutex<Vec<u64>>,
    }

    impl Bus for Server {
        fn call(&self, uri: &str, payload: &str, _subscribe: bool, tx: Sender<Reply>) -> Result<u64, String> {
            let mut calls = self.calls.lock().unwrap();
            let call = calls.len() as u64 + 1;
            let method = uri.rsplit('/').next().unwrap().to_owned();
            calls.push((call, method, serde_json::from_str(payload).unwrap(), tx));
            Ok(call)
        }
        fn call_wait(&self, uri: &str, payload: &str, _timeout: Duration) -> Result<String, String> {
            self.call(uri, payload, false, channel().0).map(|_| "{}".to_owned())
        }
        fn cancel(&self, call: u64) {
            self.cancelled.lock().unwrap().push(call);
        }
    }

    impl Server {
        fn new() -> &'static Server {
            Box::leak(Box::default())
        }
        /// The last call of that method gets an answer.
        fn says(&self, method: &str, answer: &str) {
            let calls = self.calls.lock().unwrap();
            let (call, _, _, tx) = calls.iter().rfind(|(_, m, _, _)| m == method).expect(method);
            let _ = tx.send(Reply { call: *call, payload: answer.to_owned() });
        }
        fn asked(&self) -> Vec<String> {
            self.calls.lock().unwrap().iter().map(|(_, m, _, _)| m.clone()).collect()
        }
        fn last(&self, method: &str) -> Value {
            self.calls.lock().unwrap().iter().rfind(|(_, m, _, _)| m == method).expect(method).2.clone()
        }
    }

    const FILM: &str = "https://cdn/a/index.m3u8?t=1";

    #[test]
    fn a_stream_with_a_window_of_its_own() {
        let server = Server::new();
        let mut m = Media::through(server, None, FILM, "_Window_Id_3", "app").unwrap();
        assert!(m.keeps());
        m.play();
        server.says("load", r#"{"returnValue":true,"mediaId":"_a"}"#);
        assert_eq!(m.poll(), []);
        assert_eq!(server.asked(), ["load", "subscribe", "play"]);
        assert_eq!(server.last("play")["mediaId"], "_a");
        server.says("subscribe", r#"{"playing":{"mediaId":"_a"}}"#);
        assert_eq!(m.poll(), [Event::Playing], "no lines for the journal");
        server.says("subscribe", r#"{"errorCode":300,"errorText":"Playing error"}"#);
        assert_eq!(m.poll(), [Event::Error("300: Playing error".into())]);
        m.unload();
        assert!(!m.released());
        server.says("unload", r#"{"returnValue":true}"#);
        assert!(m.released());
        drop(m);
        assert_eq!(server.asked(), ["load", "subscribe", "play", "unload"]);
    }

    /// Before webOS 5, one way after another; both in one test, as what
    /// worked is kept for the app's life.
    #[test]
    fn a_stream_on_the_video_plane() {
        let typed = |v: Value| v["payload"].get("mediaTransportType").is_some();
        let notes = |events: &[Event]| {
            events
                .iter()
                .filter_map(|e| if let Event::Note(n) = e { Some(n.clone()) } else { None })
                .collect::<Vec<_>>()
        };
        let server = Server::new();
        let (plane, told, said) = Plane::pretend();
        let mut m = Media::through(server, Some(plane), FILM, acb::WINDOW, "app").unwrap();
        assert!(!m.keeps());
        m.play();
        let load = server.last("load");
        assert_eq!(load["payload"]["option"]["windowId"], "window_id_dummy");
        assert!(!typed(load));
        server.says("load", r#"{"returnValue":true,"mediaId":"_a"}"#);
        m.poll();
        assert_eq!(server.asked(), ["load", "notifyForeground", "subscribe", "play"]);
        // It took the stream and never fetches it: asked for in the other way.
        m.silence = Duration::ZERO;
        let events = m.poll();
        assert!(notes(&events)[0].contains("says nothing of it; asked for with the kind of transport"), "{events:?}");
        m.silence = SILENCE;
        assert_eq!(server.asked().last().unwrap(), "unload");
        assert_eq!(m.poll(), [], "not before the first is gone");
        server.says("unload", r#"{"returnValue":true}"#);
        m.poll();
        assert!(typed(server.last("load")));
        server.says("load", r#"{"returnValue":true,"mediaId":"_b"}"#);
        m.poll();
        assert_eq!(server.last("play")["mediaId"], "_b", "what was asked of it is asked again");
        server.says(
            "subscribe",
            r#"{"videoInfo":{"width":1920,"height":1080,"frameRate":25,"hdrType":"none","title":"A film"}}"#,
        );
        server.says("subscribe", r#"{"loadCompleted":{"mediaId":"_b"}}"#);
        server.says("subscribe", r#"{"playing":{"mediaId":"_b"}}"#);
        let events = m.poll();
        assert!(events.contains(&Event::Loaded) && !events.contains(&Event::Playing), "not to be seen yet");
        assert!(matches!(&events[1], Event::Video { width: 1920, .. }));
        let lines = notes(&events).join("\n");
        assert!(lines.contains("hdrType=none") && lines.contains("the stream plays, asked for with"), "{lines}");
        assert!(!lines.contains("film"), "{lines}");
        assert_eq!(told(), ["open", "picture", "loaded _b", "playing true"]);
        said.send(Said::Shown).unwrap();
        assert_eq!(m.poll(), [Event::Playing]);
        server.says("subscribe", r#"{"playing":{"mediaId":"_b"}}"#);
        assert!(m.poll().contains(&Event::Playing), "at once from now on");
        assert_eq!(told(), ["playing true"]);
        // It has played: an error now is an error.
        server.says("subscribe", r#"{"paused":{}}"#);
        server.says("subscribe", r#"{"errorCode":300,"errorText":"Playing error"}"#);
        assert!(m.poll().contains(&Event::Error("300: Playing error".into())));
        m.unload();
        assert_eq!(told(), ["playing false"], "the plane is let go after the stream");
        server.says("unload", r#"{"returnValue":true}"#);
        assert!(m.released());
        assert_eq!(told(), ["close"]);

        // The next stream is asked for in the way that worked; refused, in
        // the other one; and refused again, that is told.
        let server = Server::new();
        let (plane, told, _said) = Plane::pretend();
        let mut m = Media::through(server, Some(plane), FILM, acb::WINDOW, "app").unwrap();
        assert!(typed(server.last("load")));
        server.says("load", r#"{"returnValue":false,"errorText":"no https://cdn/a here"}"#);
        let events = m.poll();
        assert!(notes(&events)[0].contains("no <address> here; asked for without"), "{events:?}");
        assert!(!typed(server.last("load")), "at once: there is nothing to unload");
        server.says("load", r#"{"returnValue":false,"errorText":"no"}"#);
        assert_eq!(m.poll(), [Event::Error("no".into())]);
        m.unload();
        assert!(m.released());
        assert_eq!(told(), ["open", "close"]);

        // Taken away by another app: not a reason to ask in another way.
        let server = Server::new();
        let (plane, _told, said) = Plane::pretend();
        let mut m = Media::through(server, Some(plane), FILM, acb::WINDOW, "app").unwrap();
        server.says("load", r#"{"returnValue":true,"mediaId":"_c"}"#);
        m.poll();
        let policy = r#"{"error":{"errorText":"VDEC resource is released by policy action"}}"#;
        server.says("subscribe", policy);
        assert_eq!(m.poll(), [Event::Error("VDEC resource is released by policy action".into())]);
        said.send(Said::Failed("no plane".into())).unwrap();
        assert_eq!(m.poll(), [Event::Error("no plane".into())]);
        // Left while the first way is being given up.
        m.silence = Duration::ZERO;
        m.poll();
        m.unload();
        assert!(!m.released());
        server.says("unload", r#"{"returnValue":true}"#);
        assert!(m.released());
    }

    #[test]
    fn the_journal_gets_a_message_without_the_stream_s_own_words() {
        let v: Value = serde_json::from_str(
            r#"{"mediaId":"_x","width":1920,"title":"Матрица","hdrType":"none","tracks":[{"language":"rus","codec":"AAC"}],
                "uri":"https://cdn/film.m3u8","errorText":"cannot open https://cdn/film.m3u8","empty":""}"#,
        )
        .unwrap();
        let line = outline(&v);
        assert!(line.contains("width=1920") && line.contains("hdrType=none") && line.contains("codec=AAC"), "{line}");
        assert!(line.contains("errorText=cannot open <address>") && line.contains("empty=\"\""), "{line}");
        for word in ["Матрица", "rus", "film", "_x"] {
            assert!(!line.contains(word), "{word} in {line}");
        }
        assert_eq!(find(&v, "codec").unwrap(), "AAC");
        assert_eq!(find(&v, "tracks"), None);
    }
}
