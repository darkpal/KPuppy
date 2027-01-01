//! The player (src/screens/PlayerScreen.tsx and handlePlay in src/app.tsx):
//! the stream plays in the TV's media server under the app's window, and
//! the player draws its controls over it (src/player_ui.rs).
//!
//! As the web app: the stream type order hls4, hls2, hls, http with the
//! classic HLS address when there is one (its voices are chosen by
//! address); quality, voice (remembered per title) and subtitles from
//! KinoPub, SRT included; ±10 s seek, pause, the colour buttons, the
//! episode list, the next episode at the end; the position goes to the
//! server every 10 s and on leaving, and resumes from the later of the
//! server's and the app's own.
//!
//! The owner's approved additions (the player document): end time and
//! clock (1), season and episode under the title (2), the current choice in
//! the colour hints (3), side panels (4), the pause screen (5), seeking
//! that speeds up while held and jumps on release (6), "Continue" or "From
//! the start" (7), the countdown to the next episode (8), subtitles and
//! quality remembered per title (9), subtitle size and background (10),
//! CH± for the next and previous episode and Stop to leave (11), stream
//! details on the "0" key (12), the stream prepared while "Play" has the
//! focus (13), errors without the stream's address (15).

use std::time::Duration;

use crate::api::{Answer, Call, Data, Failure, Ticket};
use crate::details::{self, Audio, Details, File, Subtitle, Video, Watching};
use crate::input::Button;
use crate::item::{From, PlayRequest};
use crate::kinopub::Standing;
use crate::live::Way;
use crate::media::Event;
use crate::store::{Store, SubtitleChoice};
use crate::subtitles::{self, Cue};

/// Progress goes to the server this often while playing (PROGRESS_SAVE_INTERVAL_MS).
pub const MARK_EVERY: f64 = 10.0;
/// The controls hide after this long without a key.
pub const CONTROLS_HIDE: f64 = 5.0;
/// "Continue from …" stays this long (proposal 7).
pub const RESUME_PROMPT: f64 = 5.0;
/// Back in front, the app waits this long before it asks for the decoder:
/// the app that has it lets it go first.
const TAKE_BACK: f64 = 0.6;
/// Refused, it asks again after this long, so many times in a row.
const TAKE_AGAIN: f64 = 1.0;
const TAKE_TRIES: u8 = 5;
/// The server's times are of the old place for so long after a seek, if it
/// never says that the seek is done.
const SEEK_WAIT: f64 = 3.0;
/// A film that has gone on for so long works on this TV.
const WORKS_AFTER: f64 = 30.0;
/// A request can hang for long on a poor network (a TV in Russia, 23 Dec
/// 2026: every tenth connection, for 20 s each). Once the links are there,
/// the place on the server is waited for this long: the TV keeps its own;
const PLACE_PATIENCE: f64 = 3.0;
/// and the device's settings, which decide little for this player.
const DEVICE_PATIENCE: f64 = 1.5;
/// New addresses are asked for by itself no more often than this.
const ANEW_AFTER: f64 = 120.0;
/// Each answer to the app's own look at a stream has so long, and once more
/// as long; at one of another server the shorter time, as a good one plays
/// within it.
const ASKING: (Duration, Duration) = (Duration::from_secs(6), Duration::from_secs(4));
/// The list of the servers, or the change to another one, is waited for this
/// long: on a poor network the change alone took 10.8 s (26 Dec 2026).
const SERVER_PATIENCE: f64 = 25.0;
/// The change may take a moment to come through: while the addresses are of
/// the old place, they are asked for so often more, at this distance.
const STILL_THERE: (u8, f64) = (3, 1.5);
/// The app's own look at a stream that did not play is waited for this long,
/// at one of another server the shorter time: it takes half a second, but on
/// a poor network connections hang. A server that has not answered by then is
/// a silent one.
const LOOK_FOR: (f64, f64) = (10.0, 8.0);
/// Seconds after which a stream that has not started is explained in the
/// journal.
const SLOW_START: f64 = 8.0;
/// After this long the app looks whether its server is there at all: films
/// start within 1–2.5 s, the slowest seen on a TV took 7.7 s. The media
/// server may get what the app does not: it has as long in any case.
const LOOK_AFTER: f64 = 4.0;
/// A voice or a quality that is still on its way after this long is told of.
const COMING_AFTER: f64 = 0.8;
/// Taps on an arrow that follow one another within this are one jump: the
/// first goes at once, the stream is asked for the place of the last. Each
/// of them asks a poor network for new pieces of the film.
const TAPS: f64 = 0.45;
/// Then no more of them come.
const TAPS_OVER: f64 = 0.3;
/// Subtitles that did not come are asked for again after this long, so many
/// times in all.
const CUES_AGAIN: f64 = 2.0;
const CUES_TRIES: u8 = 4;
/// A live channel the media server gave up is loaded again after this long;
const CHANNEL_AGAIN: f64 = 1.0;
/// so is one that has been there this long and shows nothing;
const CHANNEL_STUCK: f64 = 12.0;
/// so many times in all, and no longer than this.
const CHANNEL_LOADS: u8 = 5;
const CHANNEL_PATIENCE: f64 = 60.0;
/// After this long the page tells that the channel is being started.
const CHANNEL_SLOW: f64 = 4.0;
/// The next episode card shows this long before the end … (proposal 8)
pub const NEXT_CARD_BEFORE: f64 = 20.0;
/// … and counts down this long.
pub const NEXT_COUNTDOWN: f64 = 10.0;
/// The pause screen comes after this long paused (proposal 5).
pub const PAUSE_SCREEN_AFTER: f64 = 5.0;
/// Held seeking (proposal 6): after the first 10 s the target glides every
/// frame, 50 s a second; from 0.9 s held the speed doubles every 0.3 s, up
/// to a third of the film a second — the middle of a two-hour film in about
/// 3.5 s. Steps every 0.1 s looked jerky (the owner, 21 Dec 2026).
const HOLD_DELAY: f64 = 0.4;
/// The time stays on screen this long after the key goes up.
pub const SEEK_NOTE: f64 = 0.9;
/// A line about another server, or about a voice that did not come, stays
/// this long.
const NOTE: f64 = 7.0;
const HOLD_FINE_UNTIL: f64 = 0.9;
const HOLD_DOUBLING: f64 = 0.3;
const HOLD_BASE_SPEED: f64 = 50.0;

/// A stream in the media server, or a simulated one off the TV.
pub trait Stream {
    fn play(&mut self);
    fn pause(&mut self);
    fn seek(&mut self, ms: i64);
    fn select_audio(&mut self, index: usize);
    fn poll(&mut self) -> Vec<Event>;
    /// Starts unloading; the window stays until `released`.
    fn unload(&mut self);
    fn released(&mut self) -> bool;
    /// Whether it may stay, paused, while another app is in front.
    fn keeps(&self) -> bool {
        true
    }
    /// The media server's first answers and events, addresses taken out
    /// (the control channel's PLAYER, for finding why a stream stalls).
    fn raw(&self) -> Vec<String> {
        Vec::new()
    }
}

impl Stream for crate::media::Media {
    fn play(&mut self) {
        crate::media::Media::play(self)
    }
    fn pause(&mut self) {
        crate::media::Media::pause(self)
    }
    fn seek(&mut self, ms: i64) {
        crate::media::Media::seek(self, ms)
    }
    fn select_audio(&mut self, index: usize) {
        crate::media::Media::select_audio(self, index)
    }
    fn poll(&mut self) -> Vec<Event> {
        crate::media::Media::poll(self)
    }
    fn unload(&mut self) {
        crate::media::Media::unload(self)
    }
    fn released(&mut self) -> bool {
        crate::media::Media::released(self)
    }
    fn keeps(&self) -> bool {
        crate::media::Media::keeps(self)
    }
    fn raw(&self) -> Vec<String> {
        self.raw.clone()
    }
}

/// A stream that plays nothing: time runs while "playing" (the desktop
/// build and tests). Its length is 634 s unless the address ends in
/// `#<seconds>`.
pub struct SimStream {
    /// Its address is of the kind that its server does not give (`FAKE
    /// refuse`): the status it answers.
    refused: Option<u16>,
    duration_ms: i64,
    time_ms: i64,
    playing: bool,
    started: bool,
    last: std::time::Instant,
    events: Vec<Event>,
    ended: bool,
}

impl SimStream {
    pub fn new(uri: &str) -> SimStream {
        let duration = uri.rsplit_once('#').and_then(|(_, s)| s.parse::<i64>().ok()).unwrap_or(634);
        SimStream {
            refused: uri.split_once("/refused-").and_then(|(_, rest)| rest.split('/').next()?.parse().ok()),
            duration_ms: duration * 1000,
            time_ms: 0,
            playing: false,
            started: false,
            last: sim_clock(),
            events: vec![Event::Loaded],
            ended: false,
        }
    }
}

/// `LOSE` of a test build: so many streams, the present one first, lose
/// their decoder to another app.
#[cfg(feature = "test-channel")]
pub static TAKEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl Stream for SimStream {
    fn play(&mut self) {
        if let Some(status) = self.refused {
            // As TVs told of it on 23 Dec 2026: an LG C6 with webOS 11.2 of a
            // 403, the owner's GX with 5.4 of a 404, and of a page in place
            // of the playlist.
            let error = |text: &str| Event::Error(text.to_owned());
            self.events = match status {
                0 => vec![],
                403 => vec![Event::Refused(Some(403)), error("Playing error"), error("AV Type Not Founded")],
                404 => vec![Event::Refused(None), error("Playing error"), error("AV Type Not Founded")],
                _ => vec![error("Playing error")],
            };
            return;
        }
        self.playing = true;
        self.last = sim_clock();
        self.events.push(Event::Playing);
        if !self.started {
            self.started = true;
            self.events.push(Event::Duration(self.duration_ms));
            self.events.push(Event::AudioTracks(vec![crate::media::Track::default(), crate::media::Track::default()]));
            self.events.push(Event::Video {
                width: 1920,
                height: 1080,
                codec: "sim".into(),
                hdr: "none".into(),
                fps: 25.0,
            });
        }
    }
    fn pause(&mut self) {
        self.playing = false;
        self.events.push(Event::Paused);
    }
    fn seek(&mut self, ms: i64) {
        self.time_ms = ms.clamp(0, self.duration_ms);
        self.ended = false;
        self.events.push(Event::SeekDone);
        self.events.push(Event::Time(self.time_ms));
    }
    fn select_audio(&mut self, _index: usize) {}
    fn poll(&mut self) -> Vec<Event> {
        let now = sim_clock();
        if self.playing && !self.ended {
            self.time_ms = (self.time_ms + now.duration_since(self.last).as_millis() as i64).min(self.duration_ms);
            self.events.push(Event::Time(self.time_ms));
            self.events.push(Event::BufferedAhead(30_000));
            if self.time_ms >= self.duration_ms {
                self.ended = true;
                self.playing = false;
                self.events.push(Event::Ended);
            }
        }
        self.last = now;
        #[cfg(feature = "test-channel")]
        {
            use std::sync::atomic::Ordering::Relaxed;
            if TAKEN.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok() {
                self.playing = false;
                return vec![Event::Error("VDEC resource is released by policy action".into())];
            }
        }
        std::mem::take(&mut self.events)
    }
    fn unload(&mut self) {}
    fn released(&mut self) -> bool {
        true
    }
}

/// The simulated stream's clock: a film of the interface has its own time.
fn sim_clock() -> std::time::Instant {
    #[cfg(feature = "test-channel")]
    return crate::film::instant();
    #[cfg(not(feature = "test-channel"))]
    std::time::Instant::now()
}

/// Opens a stream in a window: the media server on the TV, a simulated
/// stream elsewhere.
pub type Opener = dyn Fn(&str, &str) -> Result<Box<dyn Stream>, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    None,
    Audio,
    Subtitles,
    Quality,
    Episodes,
}

/// How the lines of a panel stand: one under another, and in two columns
/// when there are many, so that all of them are seen at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub count: usize,
    pub rows: usize,
}

/// So many rows fit on the screen.
pub const ROWS: usize = 14;
const ONE_COLUMN: usize = 10;

impl Lines {
    pub fn of(count: usize) -> Lines {
        Lines { count, rows: if count > ONE_COLUMN { count.div_ceil(2) } else { count } }
    }

    pub fn columns(self) -> usize {
        if self.rows < self.count { 2 } else { 1 }
    }

    /// Row and column of a line.
    pub fn place(self, i: usize) -> (usize, usize) {
        if i < self.rows { (i, 0) } else { (i - self.rows, 1) }
    }

    /// Where a key leads from the line `at`: up and down through all of
    /// them, left and right to the other column. `all`: with the lines that
    /// stand below the columns.
    fn step(self, at: usize, b: Button, all: usize) -> usize {
        let last = all.saturating_sub(1);
        match b {
            Button::Up => at.saturating_sub(1),
            Button::Down => (at + 1).min(last),
            Button::ChannelUp => at.saturating_sub(self.rows.min(ROWS)),
            Button::ChannelDown => (at + self.rows.min(ROWS)).min(last),
            Button::Left if at >= self.rows && at < self.count => at - self.rows,
            Button::Right if at < self.rows && self.columns() == 2 => (at + self.rows).min(self.count - 1),
            _ => at,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primary {
    Previous,
    Play,
    Next,
    /// Opens a panel; its colour key does the same.
    Tool(Panel),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Getting the title, its links, the position and the device.
    Preparing,
    /// The stream is asked for; waiting for the video window or the server.
    Loading,
    Playing,
    /// The stream failed: what happened and what can be done (proposal 15).
    Failed(Problem),
    /// Chosen for the TV's own player («Native (webOS)» in the settings):
    /// the app hands the stream over.
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The title or its stream could not be fetched (no network).
    NoConnection,
    /// The TV could not play the stream.
    Unplayable,
    /// KinoPub gave no stream for it.
    NoStream,
    /// The server that has the stream does not give it: its HTTP status, if
    /// known.
    Refused(Option<u16>),
    /// It does not, and the account's subscription is not active.
    Unpaid,
    /// The server that has the stream does not answer.
    Silent,
    /// The live channel does not answer, or its stream does not come.
    Channel,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    None,
    /// Leave the player (Back, Stop, or a failure before it started).
    Close,
    /// Play another episode or version of the same title.
    Episode {
        season: Option<u32>,
        episode: u32,
    },
}

/// What the episodes panel lists: seasons of episodes, or one list of a
/// film's versions (season 0).
#[derive(Clone, Debug, PartialEq)]
pub struct ListEntry {
    pub number: u32,
    pub title: String,
    pub duration: u32,
    pub watched: bool,
    pub time: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListSeason {
    pub number: u32,
    pub entries: Vec<ListEntry>,
}

/// The resolved stream and what goes with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playback {
    pub url: String,
    pub files: Vec<File>,
    pub audios: Vec<Audio>,
    /// Subtitles with an address, sorted (selectableSubs).
    pub subtitles: Vec<Subtitle>,
    pub qualities: Vec<&'static str>,
    pub quality: Option<String>,
    pub streaming_type: Option<String>,
    pub start: u32,
    pub audio: usize,
    pub subtitle: Option<usize>,
    /// The video's number for marktime: the episode, or the film's version.
    pub video: u32,
    pub season: Option<u32>,
    pub duration: u32,
}

/// What the viewer chooses of a stream whose address holds both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variant {
    pub audio: usize,
    pub quality: Option<String>,
}

/// A line over the film.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// Another server is kept, as the first does not give video here.
    Moved { from: String, to: String },
    /// A voice or a quality is on its way, the film goes on meanwhile with
    /// the second one.
    Coming(Variant, Variant),
    /// It did not come: the film goes on with the second one.
    Kept(Variant, Variant),
}

/// A voice or a quality that is looked for while the film goes on.
struct Wish {
    variant: Variant,
    url: String,
    /// The number of the look, since when it is out, what it found, and
    /// whether it is the second one.
    look: u32,
    since: f64,
    way: Option<Way>,
    again: bool,
    /// The film was playing when it was chosen.
    playing: bool,
}

/// Seeking with a held arrow (proposal 6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    pub button: Button,
    pub forward: bool,
    pub since: f64,
    /// The last frame that moved the target, and the speed it had.
    pub moved_at: f64,
    pub speed: f64,
    pub from: f64,
    pub target: f64,
}

/// How fast a held seek goes `held` seconds into the hold, seconds of the
/// film a second.
fn hold_speed(held: f64, duration: f64) -> f64 {
    if held < HOLD_DELAY {
        return 0.0;
    }
    let speed = if held < HOLD_FINE_UNTIL {
        HOLD_BASE_SPEED
    } else {
        HOLD_BASE_SPEED * 2f64.powf((held - HOLD_FINE_UNTIL) / HOLD_DOUBLING)
    };
    let cap = if duration > 0.0 { (duration / 3.0).max(HOLD_BASE_SPEED) } else { 300.0 };
    speed.min(cap)
}

/// The time shown while seeking: rounded so that it changes at most eight
/// times a second and stays readable at full speed.
pub fn readable_time(t: f64, speed: f64) -> f64 {
    let step = [1.0, 5.0, 10.0, 30.0, 60.0, 300.0].into_iter().find(|s| speed / s <= 8.0).unwrap_or(600.0);
    // To the second, as the clock under the bar has it.
    if step == 1.0 { t.floor() } else { (t / step).round() * step }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub codec: String,
    pub hdr: String,
    pub fps: f32,
}

/// A live channel on its way to the screen (src/live.rs).
#[derive(Clone, Debug, Default)]
struct Channel {
    /// Since when its picture has been waited for.
    since: f64,
    /// What it said of itself, and when; None: it has not answered yet.
    found: Option<(crate::live::Found, f64)>,
    /// How often its stream was loaded, when last, and when to load it
    /// again.
    loads: u8,
    loaded_at: f64,
    again_at: Option<f64>,
}

pub struct Player {
    pub request: PlayRequest,
    /// For the TV's own player: the device's stream type, no voice by
    /// address, and the stream handed over instead of played here.
    pub system: bool,
    /// A trailer: no position, voices or subtitles.
    pub trailer: Option<String>,
    /// A live channel.
    channel: Option<Channel>,
    pub phase: Phase,
    /// "Local / Original", or a channel's name.
    pub title: String,
    /// What of the title plays, if not all of it: a film's version, its
    /// trailer.
    pub version: Option<String>,
    /// Season, episode and its title (proposal 2).
    pub episode_line: Option<(u32, u32, String)>,
    pub plot: String,
    /// A picture until the video starts (the web player's poster).
    pub poster: String,
    pub details: Option<Details>,
    pub playback: Playback,
    /// Answers the preparation waits for: links, position, device.
    waiting: [bool; 3],
    /// Since when only the last two were missing.
    linked_at: Option<f64>,
    /// New addresses are on their way; when they were last asked for.
    anew: bool,
    anew_at: Option<f64>,
    /// What the app's own look at the stream found; the number of that look,
    /// and since when it is out.
    way: Option<Way>,
    look: u32,
    looked_at: f64,
    /// It took a look to get here, and the look got through: the network has
    /// its moments, and the app's looks tell of them.
    careful: bool,
    /// The server that has the stream gives video to this TV as a rule; it
    /// was seen to here.
    gives: bool,
    gives_told: bool,
    /// Where the video was to come from, for the page.
    domains: Vec<String>,
    /// How the account stands, once a server has refused.
    standing: Option<Standing>,
    standing_asked: bool,
    /// The stream did not play, or broke off, and the look is to tell why.
    doubt: Option<Doubt>,
    /// The app looks for a stream that does not come.
    slow: bool,
    /// It did not, and is asked for once more; and it had played before it
    /// broke off, which says nothing of the server.
    more: bool,
    broke: bool,
    /// A voice or a quality that is on its way.
    wish: Option<Wish>,
    /// What played before the viewer chose something else, until that plays;
    /// what was remembered for the title before, and that it is to be again.
    before: Option<Variant>,
    undo: Option<Remembered>,
    undone: Option<Remembered>,
    /// The line about it, due once the film is back.
    note_due: Option<Note>,
    /// The device's settings, with the list of the servers.
    device: Option<details::Device>,
    servers: Option<Servers>,
    /// The last line over the film, with when it shows: from, until.
    pub note: Option<(Note, f64, f64)>,
    links: Option<details::MediaLinks>,
    /// Why they did not come: that is not KinoPub's word that there are none.
    unheard: Option<Failure>,
    progress: Option<Watching>,
    streaming_type: Option<String>,
    stream: Option<Box<dyn Stream>>,
    /// Streams being unloaded; the window stays until they let go.
    pub releasing: Vec<Box<dyn Stream>>,
    pub window: Option<String>,
    // Time.
    pub position: f64,
    position_at: f64,
    /// When the stream was asked for.
    asked_at: f64,
    /// When a seek was asked for that the server has not reported done.
    sought: Option<f64>,
    /// When an arrow was last tapped, and when the stream is to be asked for
    /// the place where the taps have led.
    tapped: Option<f64>,
    jump_due: Option<f64>,
    /// How much has been shown here, by the film's own time.
    shown: f64,
    pub duration: f64,
    pub buffered: f64,
    pub playing: bool,
    pub buffering: bool,
    pub started: bool,
    /// The player has taken the screen: its picture was there, it goes on
    /// from another episode, or it tells that it looks for a server. A stream
    /// asked for anew does not give it back.
    pub on_screen: bool,
    /// The app is in the background.
    away: bool,
    /// Another app has the decoder: the film keeps its place and loads
    /// again once this app is in front, not before `again_at`.
    lost: bool,
    again_at: f64,
    /// Refused so many times in a row.
    again: u8,
    /// Loaded again after that: it waits at its place, paused.
    pause_at_start: bool,
    pub ended: bool,
    paused_since: Option<f64>,
    pub video_info: Option<VideoInfo>,
    pub tracks: usize,
    // Controls.
    pub controls: bool,
    controls_at: f64,
    pub panel: Panel,
    pub quality_focus: usize,
    /// Highlighted line of the subtitle panel: -1 off, then tracks, then
    /// the size and background lines.
    pub subtitle_cursor: i32,
    pub episodes_focus: (usize, usize),
    pub primary: Option<Primary>,
    /// The voice list's cursor: OK chooses it (the owner, 21 Dec 2026).
    pub audio_focus: usize,
    /// The pointer over the progress bar (base x): its time shows above it.
    pub bar_hover: Option<f32>,
    /// The button or hint under the pointer: it lights up.
    pub hover: Option<crate::player_ui::Hit>,
    /// A seek just done: from, to, when (its time stays up a moment).
    pub seek_note: Option<(f64, f64, f64)>,
    /// A key that led nowhere, for the frame's nudge; the panel shown last,
    /// while it goes out; and the first row of a list in sight.
    pub stuck: std::cell::Cell<(f32, f32)>,
    pub last_panel: std::cell::Cell<Panel>,
    pub first_row: std::cell::Cell<usize>,
    /// How far the row of episodes has been moved, and what moves it.
    pub strip: std::cell::Cell<f32>,
    pub follow: Follow,
    /// Whether the pointer leads in a panel: since the last key, the wheel or
    /// the panel's opening it has to move first, from where it was then.
    pointer_active: bool,
    pointer_anchor: Option<(f32, f32)>,
    pub cues: Vec<Cue>,
    pub cues_for: Option<String>,
    pub cues_loading: bool,
    /// They did not come: how often they were asked for, and when they are
    /// to be again (NaN: the next frame decides).
    cues_tries: u8,
    cues_again: Option<f64>,
    pub subtitle_size: usize,
    pub subtitle_background: bool,
    // Proposals.
    pub resume_prompt: Option<(f64, usize)>,
    /// The prompt is due once the picture starts (a prepared player may
    /// wait a while before it is played).
    resume_due: bool,
    pub next_card: Option<(f64, usize)>,
    next_card_done: bool,
    pub hold: Option<Hold>,
    pub info: bool,
    pub pause_screen_dismissed: bool,
    // Progress on the server.
    last_mark: f64,
    next_mark: f64,
    mark_inflight: bool,
    mark_pending: Option<u32>,
    ended_handled: bool,
    pub list: Vec<ListSeason>,
    pub previous: Option<(u32, u32)>,
    pub next: Option<(u32, u32)>,
    pub wanted: Vec<(Call, Ticket)>,
    /// Lines for the journal: decisions and errors, never addresses or titles.
    pub log: Vec<String>,
    /// Why nothing plays, if that may be the app's own fault: the owner is
    /// told (src/sentry.rs).
    pub trouble: Option<String>,
    /// Since when the error has been shown and which button is focused.
    pub error_focus: usize,
    pub opened_at: f64,
}

/// The servers of Kino.watch, tried one after another as the one that is set
/// does not give the film.
struct Servers {
    step: Step,
    since: f64,
    /// What the first one did: the page tells it if no other helps.
    problem: Problem,
    why: String,
    device: u64,
    first: details::Choice,
    now: details::Choice,
    /// Not tried yet, the next one last.
    left: Vec<details::Choice>,
    /// How often its addresses were still of the place before, and whether
    /// they are to be asked for again.
    still_there: (u8, bool),
    /// One of them gave the film.
    found: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// The list of them is awaited.
    List,
    /// The device is being set to the next one; true or false once it is.
    Set(Option<bool>),
    /// Its addresses are awaited, or its stream.
    Try,
    /// One was found, or none.
    Over,
}

fn set_server(device: u64, server: u64) -> (Call, Ticket) {
    (Call::DeviceSettings(device, serde_json::json!({ "serverLocation": server }).to_string()), Ticket::Server)
}

/// A stream that did not play, or broke off, until the app's own look at it
/// tells why.
struct Doubt {
    /// What the media server said.
    why: String,
    had_begun: bool,
    /// It said so after a long wait: a connection hung.
    late: bool,
}

/// The voice and the quality that are remembered for a title.
type Remembered = (Option<details::SavedAudio>, Option<String>);

/// Looks have numbers of their own, whoever asks: the one of an episode may
/// come back in the next.
static LOOKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A refusal of the stream's server, for the journal and the owner.
pub fn refusal(status: Option<u16>) -> String {
    match status {
        Some(status) => format!("the stream's server refused: HTTP {status}"),
        None => "the stream's server refused".into(),
    }
}

impl Player {
    pub fn new(request: PlayRequest, now: f64, store: &Store) -> Player {
        let mut p = Player {
            request,
            system: false,
            trailer: None,
            channel: None,
            phase: Phase::Preparing,
            title: String::new(),
            version: None,
            episode_line: None,
            plot: String::new(),
            poster: String::new(),
            details: None,
            playback: Playback::default(),
            waiting: [false; 3],
            linked_at: None,
            anew: false,
            anew_at: None,
            way: None,
            look: 0,
            looked_at: now,
            careful: false,
            gives: false,
            gives_told: false,
            domains: Vec::new(),
            standing: None,
            standing_asked: false,
            doubt: None,
            slow: false,
            more: false,
            broke: false,
            wish: None,
            before: None,
            undo: None,
            undone: None,
            note_due: None,
            device: None,
            servers: None,
            note: None,
            links: None,
            unheard: None,
            progress: None,
            streaming_type: None,
            stream: None,
            releasing: Vec::new(),
            window: None,
            position: 0.0,
            position_at: now,
            asked_at: now,
            sought: None,
            tapped: None,
            jump_due: None,
            shown: 0.0,
            duration: 0.0,
            buffered: 0.0,
            playing: false,
            buffering: false,
            on_screen: false,
            away: false,
            lost: false,
            again_at: 0.0,
            again: 0,
            pause_at_start: false,
            started: false,
            ended: false,
            paused_since: None,
            video_info: None,
            tracks: 0,
            controls: true,
            controls_at: now,
            panel: Panel::None,
            quality_focus: 0,
            subtitle_cursor: -1,
            episodes_focus: (0, 0),
            primary: None,
            audio_focus: 0,
            bar_hover: None,
            hover: None,
            seek_note: None,
            stuck: std::cell::Cell::default(),
            last_panel: std::cell::Cell::new(Panel::None),
            first_row: std::cell::Cell::default(),
            strip: std::cell::Cell::default(),
            follow: Follow::default(),
            pointer_active: false,
            pointer_anchor: None,
            cues: Vec::new(),
            cues_for: None,
            cues_loading: false,
            cues_tries: 0,
            cues_again: None,
            subtitle_size: store.subtitle_size(),
            subtitle_background: store.subtitle_background(),
            resume_prompt: None,
            resume_due: false,
            next_card: None,
            next_card_done: false,
            hold: None,
            info: false,
            pause_screen_dismissed: false,
            last_mark: 0.0,
            next_mark: now + MARK_EVERY,
            mark_inflight: false,
            mark_pending: None,
            ended_handled: false,
            list: Vec::new(),
            previous: None,
            next: None,
            wanted: Vec::new(),
            log: Vec::new(),
            trouble: None,
            error_focus: 0,
            opened_at: now,
        };
        p.begin();
        p
    }

    /// Asks for the title; the rest follows its answer (got_details).
    fn begin(&mut self) {
        self.phase = Phase::Preparing;
        let id = self.request.id;
        self.wanted.push((Call::Details(id), Ticket::Details { id }));
    }

    /// Goes on from another episode or version of the same title: what is
    /// known of it shows at once, and what was on the screen stays until
    /// its own answers come.
    pub fn follow(&mut self, old: &Player) {
        self.on_screen = true;
        self.careful = old.careful;
        self.title = old.title.clone();
        self.plot = old.plot.clone();
        self.poster = old.poster.clone();
        self.list = old.list.clone();
        // Until its own come: the pictures of the episodes are in them.
        self.details = old.details.clone();
        (self.previous, self.next) = (old.previous, old.next);
        (self.position, self.duration) = (old.position, old.duration);
        self.playback = Playback { url: String::new(), ..old.playback.clone() };
        // Its open list of episodes goes out as it was.
        self.last_panel.set(old.last_panel.get());
        self.episodes_focus = old.episodes_focus;
        let (season, number) = (self.request.season, self.request.episode.unwrap_or(0));
        let entry = |l: &ListSeason| l.entries.iter().find(|x| x.number == number).map(|x| x.title.clone());
        let title = self.list.iter().find(|l| l.number == season.unwrap_or(0)).and_then(entry).unwrap_or_default();
        match season {
            Some(s) => self.episode_line = Some((s, number, title)),
            None => self.version = Some(title).filter(|t| !t.trim().is_empty()),
        }
    }

    /// A trailer plays its address as it is (handlePlayTrailer).
    pub fn trailer(url: String, title: String, now: f64, store: &Store) -> Player {
        let request =
            PlayRequest { id: 0, season: None, episode: None, quality: None, video: None, from: From::default() };
        let mut p = Player::new(request, now, store);
        p.wanted.clear();
        p.trailer = Some(url.clone());
        p.title = title;
        p.playback = Playback { url, video: 1, ..Playback::default() };
        p.phase = Phase::Loading;
        p.log.push("trailer".into());
        p
    }

    /// A live channel plays its address as it is, too (handlePlayTrailer);
    /// at the same time it is asked what it is.
    pub fn live(url: String, title: String, now: f64, store: &Store) -> Player {
        let mut p = Player::trailer(url.clone(), title, now, store);
        p.log.clear();
        p.channel = Some(Channel { since: now, ..Channel::default() });
        p.wanted.push((Call::Live(url), Ticket::Live));
        p
    }

    /// The title in one line, for the TV's own player.
    pub fn whole_title(&self) -> String {
        match &self.version {
            Some(v) => format!("{} — {v}", self.title),
            None => self.title.clone(),
        }
    }

    pub fn is_series(&self) -> bool {
        self.details.as_ref().is_some_and(Details::is_series)
    }

    /// Hands an answer to the player; true if it was its.
    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, store: &mut Store) -> bool {
        match ticket {
            Ticket::Details { id } if *id == self.request.id && self.phase == Phase::Preparing => {
                match answer.as_deref() {
                    Ok(Data::Details(d)) => self.got_details((**d).clone()),
                    _ => self.fail(Problem::NoConnection, "the title's details did not come"),
                }
                true
            }
            Ticket::MediaLinks { media_id } if self.anew => {
                if self.media_id() == Some(media_id.as_str()) {
                    self.anew = false;
                    match answer.as_deref() {
                        Ok(Data::MediaLinks(l)) => self.go_on_at(l.files.clone()),
                        _ => self.fail(Problem::NoConnection, "the new addresses did not come"),
                    }
                }
                false
            }
            Ticket::Look(n) => {
                if let Ok(Data::Look(seen)) = answer.as_deref() {
                    for domain in &seen.domains {
                        if !self.domains.contains(domain) {
                            self.domains.push(domain.clone());
                        }
                    }
                    self.careful |= seen.way == Way::Open;
                    if let Some(w) = self.wish.as_mut().filter(|w| w.look == *n) {
                        w.way = Some(seen.way);
                    }
                    // One that comes back late is of another stream.
                    if self.look == *n {
                        self.way = Some(seen.way);
                        if let Phase::Failed(Problem::Refused(told @ None)) = &mut self.phase
                            && let Way::Refused(status) = seen.way
                        {
                            *told = status;
                        }
                    }
                }
                true
            }
            // The journal has it, and the error that waits for it.
            Ticket::Inside => true,
            Ticket::Standing => {
                if let Ok(Data::Standing(standing)) = answer.as_deref() {
                    self.standing = Some(*standing);
                    if self.unpaid() && matches!(self.phase, Phase::Failed(Problem::Refused(_))) {
                        self.phase = Phase::Failed(Problem::Unpaid);
                        self.trouble = None;
                    }
                }
                true
            }
            Ticket::MediaLinks { media_id } if self.phase == Phase::Preparing && self.waiting[0] => {
                if self.media_id() != Some(media_id.as_str()) {
                    return false;
                }
                self.waiting[0] = false;
                match answer.as_deref() {
                    Ok(Data::MediaLinks(l)) => self.links = Some(l.clone()),
                    // KinoPub says that there is no such video.
                    Ok(_) | Err(Failure::Http(404)) => {}
                    Err(e) => self.unheard = Some(e.clone()),
                }
                self.resolve(store);
                false
            }
            Ticket::Progress { id } if *id == self.request.id && self.waiting[1] => {
                self.waiting[1] = false;
                if let Ok(Data::Progress(p)) = answer.as_deref() {
                    self.progress = *p;
                }
                self.resolve(store);
                true
            }
            Ticket::Device => {
                if let Ok(Data::Device(d)) = answer.as_deref() {
                    self.device = Some(d.clone());
                }
                if self.waiting[2] {
                    self.waiting[2] = false;
                    self.streaming_type = self.device.as_ref().and_then(details::Device::streaming_type);
                    self.resolve(store);
                }
                false
            }
            Ticket::Server => {
                if let Some(Servers { step: Step::Set(done), .. }) = &mut self.servers {
                    *done = Some(answer.is_ok());
                }
                true
            }
            Ticket::Live => {
                if let (Some(c), Ok(Data::Live(found))) = (&mut self.channel, answer.as_deref()) {
                    // When: the next frame puts that in.
                    c.found = Some((found.clone(), f64::NAN));
                }
                true
            }
            Ticket::MarkTime => {
                self.mark_inflight = false;
                if let Some(t) = self.mark_pending.take() {
                    self.send_mark(t);
                }
                true
            }
            Ticket::Subtitles { url } if self.cues_for.as_deref() == Some(url.as_str()) => {
                self.cues_loading = false;
                match answer.as_deref() {
                    Ok(Data::Cues(c)) => {
                        self.cues = c.clone();
                        self.log.push(format!("subtitles: {} cues", c.len()));
                    }
                    e => {
                        self.log.push("subtitles did not load".into());
                        // Not there is not there; a lost connection is.
                        let lost = matches!(e, Err(Failure::Offline(_)));
                        self.cues_again = (lost && self.cues_tries < CUES_TRIES).then_some(f64::NAN);
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// The video the request names: an episode, or a version of a film.
    fn chosen(&self) -> Option<&Video> {
        let d = self.details.as_ref()?;
        match (self.request.season, self.request.episode) {
            (Some(s), Some(e)) if d.is_series() => d.episode(s, e),
            _ if d.is_series() => None,
            _ => details::find_video(&d.videos, self.request.video.or(self.request.episode)),
        }
    }

    fn media_id(&self) -> Option<&str> {
        self.chosen().map(|v| v.media_id.as_str()).filter(|m| !m.is_empty())
    }

    fn got_details(&mut self, d: Details) {
        let series = d.is_series();
        self.title = d.item.title.clone();
        self.plot = d.plot.clone();
        self.poster =
            [&d.wide, &d.big, &d.medium].iter().find(|p| !p.is_empty()).map_or(String::new(), |p| (*p).clone());
        self.list = if series {
            d.seasons
                .iter()
                .map(|s| ListSeason { number: s.number, entries: s.episodes.iter().map(entry).collect() })
                .collect()
        } else if d.versions().len() > 1 {
            vec![ListSeason { number: 0, entries: d.videos.iter().map(entry).collect() }]
        } else {
            Vec::new()
        };
        let (season, episode) = (self.request.season, self.request.episode);
        if series && let (Some(s), Some(e)) = (season, episode) {
            (self.previous, self.next) = details::neighbors(&d.seasons, s, e);
        }
        self.details = Some(d);
        let Some(video) = self.chosen().cloned() else {
            self.fail(Problem::NoStream, "no such episode or video");
            return;
        };
        if series {
            self.episode_line = Some((season.unwrap_or(0), video.number, video.title.clone()));
        } else if !video.title.trim().is_empty() && self.list.len() == 1 {
            self.version = Some(video.title.trim().to_owned());
        }
        self.episodes_focus = self.list_position(season.unwrap_or(0), video.number);
        let id = self.request.id;
        let (number, season) = (video.number.max(1), if series { season } else { None });
        self.waiting = [!video.media_id.is_empty(), true, true];
        (self.links, self.unheard, self.linked_at) = (None, None, None);
        if !video.media_id.is_empty() {
            let mid = video.media_id.clone();
            self.wanted.push((Call::MediaLinks(mid.clone()), Ticket::MediaLinks { media_id: mid }));
        }
        self.wanted.push((Call::Progress { id, video: Some(number), season }, Ticket::Progress { id }));
        self.wanted.push((Call::Device, Ticket::Device));
    }

    fn list_position(&self, season: u32, number: u32) -> (usize, usize) {
        let s = self.list.iter().position(|l| l.number == season).unwrap_or(0);
        let e = self.list.get(s).and_then(|l| l.entries.iter().position(|x| x.number == number)).unwrap_or(0);
        (s, e)
    }

    /// What does not come in time is done without.
    fn hurry(&mut self, store: &mut Store, now: f64) {
        if self.phase != Phase::Preparing || self.details.is_none() || self.waiting[0] || self.system {
            return;
        }
        let waited = now - *self.linked_at.get_or_insert(now);
        let late = [(1, PLACE_PATIENCE, "the place on the server"), (2, DEVICE_PATIENCE, "the device's settings")]
            .into_iter()
            .filter(|(i, patience, _)| self.waiting[*i] && waited >= *patience);
        let late: Vec<_> = late.collect();
        for (i, _, what) in &late {
            self.waiting[*i] = false;
            self.log.push(format!("not waited for any longer: {what}"));
        }
        if !late.is_empty() {
            self.resolve(store);
        }
    }

    /// Asks for new addresses of the same video, to go on at its place: an
    /// address holds for some time only. False if there is nothing to ask.
    fn ask_anew(&mut self, now: f64) -> bool {
        if self.trailer.is_some() || self.system {
            return false;
        }
        let Some(media_id) = self.media_id().map(str::to_owned) else { return false };
        self.wait_for_the_decoder(now);
        // Not for the decoder: for the answer.
        self.lost = false;
        self.anew = true;
        self.anew_at = Some(now);
        self.log.push("new addresses are asked for".into());
        self.wanted.push((Call::FreshLinks(media_id.clone()), Ticket::MediaLinks { media_id }));
        true
    }

    /// The new addresses: the same quality and voice, at the same place.
    fn go_on_at(&mut self, files: Vec<File>) {
        let Some(url) = self.address(&files, self.playback.quality.as_deref()) else {
            self.fail(Problem::NoStream, "no stream address among the new ones");
            return;
        };
        let url = details::with_audio_index(&url, self.playback.audio);
        if let Some(s) = self.servers.as_mut().filter(|s| s.step == Step::Try) {
            // Has the change had an effect?
            let place = details::place(&url);
            let same = crate::net::host(&url) == crate::net::host(&self.playback.url);
            let host = if same { "the same" } else { "another" };
            self.log.push(format!("its addresses: {host} host, place {}", if place.is_empty() { "—" } else { place }));
            if !place.is_empty() && place == details::place(&self.playback.url) && s.still_there.0 < STILL_THERE.0 {
                s.still_there = (s.still_there.0 + 1, true);
                return;
            }
        }
        self.playback.url = url;
        self.playback.files = files;
        // The next frame opens it, if this app is in front.
        self.lost = true;
        self.again_at = 0.0;
    }

    /// The address to play. The built-in player prefers classic HLS, whose
    /// voice is in the address; the TV's player gets the device's stream type.
    fn address(&self, files: &[File], quality: Option<&str>) -> Option<String> {
        details::stream_url(files, quality, self.streaming_type.as_deref(), !self.system)
    }

    /// The app goes the stream's way itself, on a thread of the API's.
    fn look(&mut self, url: String, now: f64) {
        let limit = if self.trying_a_server() { ASKING.1 } else { ASKING.0 };
        self.way = None;
        self.look = self.ask_the_way(url, limit);
        self.looked_at = now;
    }

    /// The number of the look.
    fn ask_the_way(&mut self, url: String, limit: Duration) -> u32 {
        let n = LOOKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        self.wanted.push((Call::Look(url, limit), Ticket::Look(n)));
        n
    }

    /// Nobody has answered it, and nobody will.
    fn look_is_late(&self, now: f64) -> bool {
        let patience = if self.trying_a_server() { LOOK_FOR.1 } else { LOOK_FOR.0 };
        self.way.is_none() && now - self.looked_at > patience
    }

    /// How the account stands decides whether it gets any video at all.
    fn ask_standing(&mut self) {
        if !self.standing_asked && self.media_id().is_some() {
            self.standing_asked = true;
            self.wanted.push((Call::Standing, Ticket::Standing));
        }
    }

    fn unpaid(&self) -> bool {
        self.standing.is_some_and(|s| s.active == Some(false))
    }

    /// More devices are bound to the account than it may have.
    pub fn crowded(&self) -> Option<usize> {
        self.standing.and_then(|s| s.crowded())
    }

    /// The domains that the video comes from, for the page: KinoPub's own is
    /// known to answer.
    pub fn video_domains(&self) -> Vec<&str> {
        let own = crate::net::domain(crate::net::host(crate::kinopub::BASE_URL));
        self.domains.iter().map(String::as_str).filter(|d| *d != own).take(4).collect()
    }

    /// The stream is of a server that is only tried.
    fn trying_a_server(&self) -> bool {
        self.servers.as_ref().is_some_and(|s| s.step == Step::Try)
    }

    /// New addresses did not help, or not for long.
    fn lately(&self, now: f64) -> bool {
        self.anew_at.is_some_and(|at| now - at < ANEW_AFTER)
    }

    /// The media server lets the stream go, for whatever it said: the place
    /// is kept. Its address.
    fn stop_at_place(&mut self, store: &mut Store, now: f64) -> String {
        self.position = self.time(now);
        self.mark(self.position, store);
        self.explain();
        self.release_stream();
        self.playback.url.clone()
    }

    /// The server that has the stream does not give it, says the media
    /// server.
    fn refused(&mut self, status: Option<u16>, store: &mut Store, now: f64) {
        let had_begun = self.started;
        let url = self.stop_at_place(store, now);
        let why = refusal(status);
        if self.away {
            self.lose(now);
        } else if self.channel_again(now) {
        } else if self.channel.is_some() {
            self.fail(Problem::Channel, &why);
        } else {
            self.log.push(why.clone());
            self.ask_standing();
            // For the journal, and for the page if nobody else tells the
            // status. One that is only tried is looked at from its start.
            if !self.trying_a_server() {
                self.look(url, now);
            }
            if self.lately(now) || !self.ask_anew(now) {
                self.or_another_server(Problem::Refused(status), &why, had_begun, now);
            }
        }
    }

    /// The page, unless another server may give the film. At its start only:
    /// one that began to play and broke off says nothing of the server.
    fn or_another_server(&mut self, problem: Problem, why: &str, had_begun: bool, now: f64) {
        if matches!(problem, Problem::Refused(_)) && self.unpaid() {
            // No server would.
            self.fail(Problem::Unpaid, &format!("{why}; the subscription is not active"));
            return;
        }
        // Where a film has just played, the server is not the trouble.
        let played = had_begun || self.broke || self.before.is_some();
        if !played && self.another_server(problem, why, now) {
            return;
        }
        match &self.servers {
            Some(s) if self.tried_all_servers() => {
                let (problem, why) = (s.problem, format!("{}; no other server gives it", s.why));
                self.fail(problem, &why);
            }
            _ => self.fail(problem, why),
        }
    }

    /// Which servers give video differs with the country: to two TVs in
    /// Russia (23 December 2026) the Netherlands, which a new device is set
    /// to, said 403. False if there is none to try.
    fn another_server(&mut self, problem: Problem, why: &str, now: f64) -> bool {
        if self.trailer.is_some() || self.system || self.media_id().is_none() {
            return false;
        }
        match &self.servers {
            Some(s) if s.step != Step::Try => false,
            Some(_) => self.next_server(now),
            None => {
                self.servers = Some(Servers {
                    step: Step::List,
                    since: now,
                    problem,
                    why: why.to_owned(),
                    device: 0,
                    first: details::Choice::default(),
                    now: details::Choice::default(),
                    left: Vec::new(),
                    still_there: (0, false),
                    found: false,
                });
                if self.device.is_some() {
                    return self.next_server(now);
                }
                // It was done without, or got lost.
                self.wanted.push((Call::Device, Ticket::Device));
                self.wait_for_the_decoder(now);
                self.lost = false;
                true
            }
        }
    }

    fn next_server(&mut self, now: f64) -> bool {
        let (Some(s), Some(device)) = (&mut self.servers, &self.device) else { return false };
        if s.step == Step::List {
            let list = &device.server_location;
            let at = list.iter().position(|c| c.selected).unwrap_or(0);
            s.device = device.id;
            s.first = list.get(at).cloned().unwrap_or_default();
            s.now = s.first.clone();
            // Those after it in the list, then those before it.
            s.left = list.iter().cycle().skip(at + 1).take(list.len().saturating_sub(1)).cloned().collect();
            s.left.reverse();
        }
        let Some(next) = s.left.pop() else {
            self.put_the_server_back();
            return false;
        };
        self.log.push(format!("another server is tried: {} after {}", next.label, s.now.label));
        self.wanted.push(set_server(s.device, next.id));
        s.now = next;
        s.step = Step::Set(None);
        s.since = now;
        s.still_there = (0, false);
        self.wait_for_the_decoder(now);
        // Not for the decoder: for the server.
        self.lost = false;
        self.on_screen = true;
        true
    }

    /// The device keeps the server it had, unless a better one was found.
    pub fn put_the_server_back(&mut self) {
        let Some(s) = &mut self.servers else { return };
        if s.step != Step::Over && s.now.id != s.first.id {
            self.wanted.push(set_server(s.device, s.first.id));
            self.log.push(format!("back to the server {}", s.first.label));
        }
        s.step = Step::Over;
    }

    /// The server that is being tried, for a line on the screen: the search
    /// takes longer than a start does.
    pub fn trying(&self) -> Option<&details::Choice> {
        let s = self.servers.as_ref()?;
        (matches!(s.step, Step::Set(_) | Step::Try) && !self.started).then_some(&s.now)
    }

    /// All the servers there are were tried, and none gave the film.
    pub fn tried_all_servers(&self) -> bool {
        let none = |s: &Servers| s.step == Step::Over && !s.found && s.left.is_empty() && s.now.id != s.first.id;
        self.servers.as_ref().is_some_and(none)
    }

    /// The stream did not come, and is asked for once more: for a line on
    /// the screen.
    pub fn once_more(&self) -> bool {
        self.more && !self.started && self.trying().is_none()
    }

    /// The search for a server goes on from frame to frame.
    fn mind_the_servers(&mut self, now: f64) {
        let Some(s) = &mut self.servers else { return };
        let late = now - s.since > SERVER_PATIENCE;
        let (problem, why) = (s.problem, s.why.clone());
        let searching = s.step != Step::Over && !self.started;
        if searching && matches!(problem, Problem::Refused(_)) && self.unpaid() {
            if self.stream.is_some() {
                self.release_stream();
            }
            self.or_another_server(problem, &why, false, now);
            return;
        }
        let Some(s) = &mut self.servers else { return };
        match s.step {
            Step::List if self.device.is_some() => {
                if !self.next_server(now) {
                    self.fail(problem, &why);
                }
            }
            Step::Set(Some(true)) => {
                s.step = Step::Try;
                self.ask_anew(now);
            }
            // The server cannot be set, or the list does not come.
            Step::Set(Some(false)) => self.fail(problem, &why),
            Step::List | Step::Set(None) if late => self.fail(problem, &why),
            Step::Try if s.still_there.1 => {
                if self.anew_at.is_none_or(|at| now - at > STILL_THERE.1) {
                    s.still_there.1 = false;
                    self.ask_anew(now);
                }
            }
            Step::Try if self.started => {
                s.found = true;
                self.trouble = Some(format!("{why}; another server gives it: {}", s.now.label));
                // A film that one server does not have says nothing of the
                // server: the device keeps it.
                if matches!(problem, Problem::Refused(Some(403) | None) | Problem::Silent) {
                    s.step = Step::Over;
                    let moved = Note::Moved { from: s.first.label.clone(), to: s.now.label.clone() };
                    self.note = Some((moved, now, now + NOTE));
                    self.log.push(format!("the server {} is kept", s.now.label));
                }
                self.put_the_server_back();
                // The list shows the one that was set.
                self.device = None;
            }
            _ => {}
        }
    }

    /// The stream does not play, or not on. The media server's words for a
    /// refusal, a lost network and a film it cannot play are often the same
    /// ("Playing error"), so the app looks for itself before it tells.
    fn broken(&mut self, text: &str, store: &mut Store, now: f64) {
        let had_begun = self.started;
        // A media server that waited this long had a connection that hung.
        // Before webOS 5 it has been asked twice by then (src/media.rs).
        let asked_once = self.stream.as_ref().is_some_and(|s| s.keeps());
        let late = asked_once && now - self.asked_at > LOOK_AFTER;
        // The look that is out already will tell.
        let looking = self.slow && !had_begun && self.way.is_none();
        let url = self.stop_at_place(store, now);
        let why = format!("the media server refused: {text}");
        // Another app has the decoder: nothing to find on the net.
        let taken = text.contains("policy action");
        if self.away || (taken && self.again < TAKE_TRIES) {
            self.lose(now);
        } else if self.channel_again(now) {
        } else if self.channel.is_some() {
            self.fail(Problem::Channel, &why);
        } else if taken {
            self.fail(Problem::Unplayable, &why);
            if had_begun {
                self.trouble = None;
            }
        } else {
            if !looking {
                self.look(url, now);
            }
            self.wait_for_the_decoder(now);
            // Not for the decoder: for the look.
            self.lost = false;
            self.doubt = Some(Doubt { why, had_begun, late });
        }
    }

    /// The media server may wait long for a server that is not there, or for
    /// ever: the app looks whether it is.
    fn mind_a_slow_start(&mut self, store: &mut Store, now: f64) {
        if self.stream.is_none() || self.started || self.away || self.channel.is_some() {
            self.slow = false;
            return;
        }
        let its_time = now - self.asked_at <= LOOK_AFTER;
        if !self.slow {
            if !its_time {
                self.slow = true;
                self.log.push("the stream takes long to come".into());
                self.look(self.playback.url.clone(), now);
            }
            return;
        }
        let lost = matches!(self.way, Some(Way::Refused(_) | Way::Cut)) || self.look_is_late(now);
        if lost && (!its_time || self.trying_a_server()) {
            self.stop_at_place(store, now);
            self.wait_for_the_decoder(now);
            self.lost = false;
            self.settle(Doubt { why: "it did not come".into(), had_begun: false, late: true }, now);
        }
    }

    /// What the look found decides: new addresses, or what the page says.
    fn settle(&mut self, Doubt { why, had_begun, late }: Doubt, now: f64) {
        let way = self.way;
        let refused = matches!(way, Some(Way::Refused(_)));
        if refused {
            self.ask_standing();
        }
        let worth_it = match way {
            // This address may hold no more.
            Some(Way::Refused(_)) => true,
            // It is there, but broke off, or a connection hung.
            Some(Way::Open) => had_begun || late,
            // A server that is silent for once: the network had a bad moment
            // (a viewer's TV, 26 Dec 2026). What played before the viewer's
            // choice is surer than a second try.
            Some(Way::Cut) | None => had_begun || self.gives && self.before.is_none(),
        };
        if worth_it && !self.lately(now) && self.ask_anew(now) {
            if !refused {
                (self.more, self.broke, self.on_screen) = (true, had_begun, true);
            }
            return;
        }
        // That the network fails in the middle of a film is nothing for the
        // owner to mend.
        let had_played = had_begun || self.broke;
        match way {
            Some(Way::Refused(status)) => {
                let why = format!("{}; {why}", refusal(status));
                self.or_another_server(Problem::Refused(status), &why, had_begun, now);
            }
            Some(Way::Cut) | None => {
                let why = format!("the stream's server does not answer; {why}");
                self.or_another_server(Problem::Silent, &why, had_begun, now);
                if had_played {
                    self.trouble = None;
                }
            }
            Some(Way::Open) => {
                let url = self.playback.url.clone();
                self.fail(Problem::Unplayable, &why);
                if had_played {
                    self.trouble = None;
                } else if self.trouble.is_some() {
                    // It is the TV that does not play it: the error says what.
                    self.wanted.push((Call::Inside(url), Ticket::Inside));
                }
            }
        }
    }

    /// Everything is here: picks the stream, the voice, the quality and
    /// where to start (handlePlay).
    fn resolve(&mut self, store: &mut Store) {
        if self.waiting[0] || self.phase != Phase::Preparing {
            return;
        }
        let Some(video) = self.chosen().cloned() else { return };
        let id = self.request.id;
        let series = self.is_series();
        let mut files = video.files.clone();
        let mut subs = video.subtitles.clone();
        if let Some(l) = &self.links {
            if !l.files.is_empty() {
                files = l.files.clone();
            }
            if !l.subtitles.is_empty() {
                subs = l.subtitles.clone();
            }
        }
        let number = video.number.max(1);
        let season = if series { self.request.season } else { None };
        let start = match self.request.from {
            From::Start => 0,
            From::Left | From::Ask => details::merge_resume(
                self.progress.or(video.watching),
                store.position(id, Some(number), season),
                video.duration,
            ),
        };
        // The card's choice, else the one remembered for the title.
        let preferred = self.request.quality.clone().or_else(|| store.quality(id).map(str::to_owned));
        let qualities = details::qualities(&files);
        let Some(mut url) = self.address(&files, preferred.as_deref()) else {
            // Then the rest is not worth waiting for.
            self.without_an_address();
            return;
        };
        if self.waiting.iter().any(|w| *w) {
            return;
        }
        let audio = details::find_audio(&video.audios, store.audio(id));
        if audio > 0 && !self.system {
            url = details::with_audio_index(&url, audio);
            // The remembered voice sticks across episodes.
            if let Some(a) = video.audios.get(audio) {
                store.set_audio(id, details::SavedAudio::of(a));
            }
        }
        let quality =
            preferred.filter(|q| qualities.contains(&q.as_str())).or(qualities.first().map(|q| (*q).to_owned()));
        let subtitles = details::selectable_subtitles(&subs);
        let subtitle = match store.subtitles(id) {
            Some(SubtitleChoice::Lang { lang, forced }) => {
                let label = details::subtitle_label(lang, *forced);
                subtitles.iter().position(|s| details::subtitle_name(s) == label)
            }
            _ => None,
        };
        self.log.push(format!(
            "stream: {}{} · server {}, place {} · {} qualities, {} · voice {} of {} ({}) · subtitles {} of {} · start {} s",
            stream_kind(&url),
            if url.starts_with("https:") { " over https" } else { "" },
            self.device.as_ref().map_or("unknown", details::Device::server),
            if details::place(&url).is_empty() { "—" } else { details::place(&url) },
            qualities.len(),
            quality.as_deref().unwrap_or("—"),
            audio + 1,
            video.audios.len().max(1),
            if details::audio_by_address(&url) { "by address" } else { "by the media server" },
            subtitle.map_or("off".to_owned(), |i| (i + 1).to_string()),
            subtitles.len(),
            start
        ));
        self.playback = Playback {
            url,
            files,
            audios: video.audios.clone(),
            subtitles,
            qualities,
            quality,
            streaming_type: self.streaming_type.clone(),
            start,
            audio,
            subtitle,
            video: number,
            season,
            duration: video.duration,
        };
        self.duration = video.duration as f64;
        self.position = start as f64;
        self.gives = store.gives(details::place(&self.playback.url));
        if self.system {
            self.log.push("handed to the TV's player".into());
            self.phase = Phase::System;
            return;
        }
        if let Some(i) = subtitle {
            self.load_cues(i);
        }
        self.resume_due = start > 0 && self.request.from == From::Ask;
        self.phase = Phase::Loading;
    }

    /// KinoPub has no stream for the video, or did not get to tell. To a TV on
    /// 30 Dec 2026 a lost request was as good as no stream.
    fn without_an_address(&mut self) {
        let Some(e) = self.unheard.take() else {
            self.fail(Problem::NoStream, "no stream address");
            return;
        };
        let why = format!("the video's addresses did not come: {e}");
        self.fail(Problem::NoConnection, &why);
        // A poor network is nothing for the owner to mend; an answer that the
        // app cannot use may be.
        if matches!(e, Failure::Http(_) | Failure::Bad(_)) {
            self.trouble = Some(why);
        }
    }

    /// A voice or a quality that did not come: what played before it goes on
    /// at its place, and a line tells of it. On 26 Dec 2026 a film that had
    /// played ended on the page of a server that does not answer.
    fn go_back(&mut self, why: &str) -> bool {
        let wanted = self.variant();
        let Some(before) = self.before.take().filter(|b| *b != wanted) else { return false };
        let Some(url) = self.address_of(&before) else { return false };
        self.log.push(format!("{why}: back to what played"));
        self.trouble = Some(format!("{why}; what played before goes on"));
        (self.playback.audio, self.playback.quality) = (before.audio, before.quality.clone());
        self.playback.url = url;
        self.note_due = Some(Note::Kept(wanted, before));
        self.undone = self.undo.take();
        self.phase = Phase::Loading;
        (self.started, self.playing, self.buffering) = (false, false, false);
        // The next frame opens it, if this app is in front.
        self.lost = true;
        self.again_at = 0.0;
        true
    }

    fn fail(&mut self, problem: Problem, why: &str) {
        (self.more, self.broke) = (false, false);
        if self.go_back(why) {
            return;
        }
        self.put_the_server_back();
        self.log.push(format!("cannot play: {why}"));
        if matches!(problem, Problem::NoStream | Problem::Unplayable | Problem::Refused(_) | Problem::Silent) {
            self.trouble = Some(why.to_owned());
        }
        self.phase = Phase::Failed(problem);
        self.error_focus = 0;
        self.controls = true;
    }

    /// The video window is ready: the stream is asked for.
    pub fn attach(&mut self, window: &str, open: &Opener, now: f64) {
        self.window = Some(window.to_owned());
        if self.phase == Phase::Loading && self.stream.is_none() {
            self.open_stream(open, now);
        }
    }

    fn open_stream(&mut self, open: &Opener, now: f64) {
        let Some(window) = self.window.clone() else { return };
        match open(&self.playback.url, &window) {
            Ok(mut s) => {
                s.play();
                self.stream = Some(s);
                self.started = false;
                self.sought = None;
                self.position = self.playback.start as f64;
                (self.position_at, self.asked_at) = (now, now);
                // What a look finds from now on is of this one.
                (self.way, self.look, self.slow) = (None, 0, false);
                self.log.push("stream asked for".into());
                let new_here = self.trailer.is_none() && !self.gives;
                if self.trying_a_server() || self.more || new_here {
                    // Is anybody there? At once, not after a while: there
                    // may be more of them to try.
                    self.look(self.playback.url.clone(), now);
                    self.slow = true;
                }
                if let Some(c) = &mut self.channel {
                    c.loads += 1;
                    c.loaded_at = now;
                    c.again_at = None;
                }
            }
            Err(e) => self.fail(Problem::Unplayable, &crate::media::without_urls(&e)),
        }
    }

    /// A live channel that is not there yet: through the app if the media
    /// server would wait for ever, once more if it gave up, or the message
    /// that the channel does not come.
    fn tune(&mut self, open: &Opener, now: f64) {
        let Some(c) = &mut self.channel else { return };
        let mut relay = None;
        if let Some((found, at)) = &mut c.found {
            if at.is_nan() {
                *at = now;
            }
            relay = found.relay.take();
        }
        let ready = c.found.as_ref().map(|(f, at)| (f.ready, now - at));
        let (waited, asked) = (now - c.since, now - c.loaded_at);
        let stuck = ready.is_some_and(|(ready, known)| ready && known.min(asked) >= CHANNEL_STUCK);
        if relay.is_some() || (self.stream.is_some() && stuck && c.loads < CHANNEL_LOADS) {
            c.again_at = Some(now);
            c.loads *= u8::from(relay.is_none());
            if let Some(url) = relay {
                self.log.push("the channel goes through the app".into());
                self.playback.url = url;
            } else {
                self.log.push("nothing of the channel shows: once more".into());
                self.explain();
            }
            self.release_stream();
            return;
        }
        let (loads, again_at) = (c.loads, c.again_at);
        if self.stream.is_some() {
            if waited >= CHANNEL_PATIENCE {
                self.explain();
                self.release_stream();
                self.fail(Problem::Channel, "the channel does not come");
            }
        } else if self.window.is_some() {
            // Not before the channel itself has answered.
            let due = ready.is_some() && again_at.is_some_and(|at| now >= at) && self.releasing.is_empty();
            if ready.is_some_and(|(ready, _)| !ready) || loads >= CHANNEL_LOADS || waited >= CHANNEL_PATIENCE {
                self.fail(Problem::Channel, "the channel does not come");
            } else if due {
                self.open_stream(open, now);
            }
        }
    }

    /// The media server gave a live channel up: true if it is to be loaded
    /// once more.
    fn channel_again(&mut self, now: f64) -> bool {
        let Some(c) = &mut self.channel else { return false };
        if self.started {
            // It played, then broke off: a new wait.
            (c.since, c.loads) = (now, 0);
        }
        if c.loads >= CHANNEL_LOADS || now - c.since >= CHANNEL_PATIENCE {
            return false;
        }
        c.again_at = Some(now + CHANNEL_AGAIN);
        self.log.push("the channel is loaded again".into());
        self.phase = Phase::Loading;
        (self.started, self.playing, self.buffering) = (false, false, false);
        true
    }

    /// A live channel that takes long to come.
    pub fn slow_channel(&self, now: f64) -> bool {
        self.phase == Phase::Loading && self.channel.as_ref().is_some_and(|c| now - c.since >= CHANNEL_SLOW)
    }

    fn release_stream(&mut self) {
        self.jump_due = None;
        if let Some(mut s) = self.stream.take() {
            s.unload();
            self.releasing.push(s);
        }
    }

    /// The position now, moved on by the time since the server last told.
    pub fn time(&self, now: f64) -> f64 {
        let t = if self.playing && self.started && !self.buffering {
            self.position + (now - self.position_at).clamp(0.0, 1.5)
        } else {
            self.position
        };
        if self.duration > 0.0 { t.min(self.duration) } else { t }
    }

    /// A film or an episode, not a trailer or a channel, has played here for
    /// a while.
    pub fn works(&self) -> bool {
        self.trailer.is_none() && self.shown >= WORKS_AFTER
    }

    pub fn wants_window(&self) -> bool {
        matches!(self.phase, Phase::Loading | Phase::Playing) || self.window.is_some()
    }

    /// Whether the server that has the stream gives video here as a rule:
    /// after half a minute of a film it does.
    fn know_the_server(&mut self, store: &mut Store) {
        if self.phase == Phase::Loading {
            self.gives = store.gives(details::place(&self.playback.url));
        } else if !self.gives_told && self.works() {
            self.gives_told = true;
            store.set_gives(details::place(&self.playback.url));
        }
    }

    /// Subtitles that did not come are asked for again, a little later.
    fn mind_the_subtitles(&mut self, now: f64) {
        match self.cues_again {
            Some(at) if at.is_nan() => self.cues_again = Some(now + CUES_AGAIN),
            Some(at) if now >= at => {
                self.cues_again = None;
                if let Some(url) = self.cues_for.clone() {
                    self.ask_for_cues(url);
                }
            }
            _ => {}
        }
    }

    /// Once a frame: the stream's events, timers and progress.
    pub fn update(&mut self, store: &mut Store, open: &Opener, now: f64) -> Outcome {
        self.releasing.retain_mut(|s| !s.released());
        let events = self.stream.as_mut().map(|s| s.poll()).unwrap_or_default();
        for e in events {
            if let Some(o) = self.event(e, store, now) {
                return o;
            }
            if self.stream.is_none() {
                // It was let go: whatever else it said is of the same.
                break;
            }
        }
        self.hurry(store, now);
        self.know_the_server(store);
        let told = self.way.is_some() || self.look_is_late(now);
        if let Some(doubt) = self.doubt.take_if(|_| told) {
            self.settle(doubt, now);
        }
        self.mind_a_slow_start(store, now);
        self.mind_the_servers(now);
        self.mind_the_wish(open, store, now);
        self.mind_the_subtitles(now);
        if let Some(chosen) = self.undone.take() {
            store.choose_again(self.request.id, chosen);
        }
        if self.jump_due.is_some_and(|at| now >= at) && self.hold.is_none() {
            self.jump(store, now);
        }
        let free = self.stream.is_none() && self.releasing.is_empty();
        if self.lost && !self.away && free && now >= self.again_at {
            self.lost = false;
            self.open_stream(open, now);
        }
        if self.phase == Phase::Loading && !self.started && !self.lost && !self.away {
            self.tune(open, now);
        }
        if self.phase != Phase::Playing {
            return Outcome::None;
        }
        let t = self.time(now);
        // Controls hide after 5 s without keys, unless a panel is open or
        // the video is paused or seeking.
        if self.controls
            && self.panel == Panel::None
            && self.playing
            && self.hold.is_none()
            && now - self.controls_at >= CONTROLS_HIDE
        {
            self.controls = false;
            self.primary = None;
        }
        if let Some((at, _)) = self.resume_prompt
            && now - at >= RESUME_PROMPT
        {
            self.resume_prompt = None;
        }
        // Held seeking moves with every frame, by the time that passed.
        if let Some(h) = &mut self.hold {
            h.speed = hold_speed(now - h.since, self.duration);
            let step = h.speed * (now - h.moved_at).clamp(0.0, 0.1);
            let max = if self.duration > 0.0 { self.duration } else { f64::MAX };
            h.target = (h.target + if h.forward { step } else { -step }).clamp(0.0, max);
            h.moved_at = now;
        }
        // Progress every 10 s while playing.
        if self.playing && now >= self.next_mark {
            self.next_mark = now + MARK_EVERY;
            if (t - self.last_mark).abs() >= 1.0 {
                self.mark(t, store);
            }
        }
        // The next episode card (proposal 8).
        if let Some(_next) = self.next
            && !self.next_card_done
            && self.next_card.is_none()
            && self.playing
            && self.duration > NEXT_CARD_BEFORE * 2.0
            && self.duration - t <= NEXT_CARD_BEFORE
        {
            self.next_card = Some((now, 0));
            self.next_card_done = true;
        }
        if let Some((at, _)) = self.next_card
            && now - at >= NEXT_COUNTDOWN
        {
            self.next_card = None;
            return self.finish_and_next(store, now);
        }
        Outcome::None
    }

    fn event(&mut self, e: Event, store: &mut Store, now: f64) -> Option<Outcome> {
        match e {
            Event::Loaded => self.log.push("media server: loaded".into()),
            Event::Playing => {
                if !self.started {
                    self.started = true;
                    self.on_screen = true;
                    self.phase = Phase::Playing;
                    self.controls_at = now;
                    (self.more, self.broke) = (false, false);
                    (self.before, self.undo) = (None, None);
                    if let Some(note) = self.note_due.take() {
                        self.note = Some((note, now, now + NOTE));
                    }
                    if std::mem::take(&mut self.resume_due) {
                        self.resume_prompt = Some((now, 0));
                    }
                    if self.playback.start > 0 {
                        self.seek_to(self.playback.start as f64, now);
                    }
                    self.log.push("playing".into());
                }
                self.playing = true;
                self.paused_since = None;
                self.position_at = now;
                self.again = 0;
                if std::mem::take(&mut self.pause_at_start) || self.away {
                    self.stand(now);
                    self.show_controls(now);
                }
            }
            Event::Paused => {
                self.position = self.time(now);
                self.playing = false;
                self.paused_since = Some(now);
                self.pause_screen_dismissed = false;
                // A pause sends the position (handlePause's flushTime).
                if self.started {
                    self.mark(self.position, store);
                }
            }
            Event::SeekDone => {
                self.sought = None;
                self.position_at = now;
            }
            Event::Time(ms) => {
                // The server goes on telling the old place until it has gone
                // to the new one: the time would jump back for a moment (to
                // 0:00 where a film starts from the middle).
                let t = ms as f64 / 1000.0;
                let old = self.sought.is_some_and(|at| now - at < SEEK_WAIT) && (t - self.position).abs() > 3.0;
                // It has not even heard of the last taps yet.
                let old = old || self.jump_due.is_some();
                if self.hold.is_none() && !old {
                    self.sought = None;
                    // Its time goes with the clock: it is being shown.
                    let step = t - self.position;
                    if self.playing && (0.0..now - self.position_at + 1.0).contains(&step) {
                        self.shown += step;
                    }
                    self.position = t;
                    self.position_at = now;
                }
            }
            Event::Duration(ms) if ms > 0 => self.duration = ms as f64 / 1000.0,
            Event::Duration(_) => {}
            Event::Buffering(b) => {
                self.buffering = b;
                if !b {
                    self.position_at = now;
                }
            }
            Event::BufferedAhead(ms) => self.buffered = ms as f64 / 1000.0,
            Event::Ended if self.jump_due.is_some() => {}
            Event::Ended => {
                self.playing = false;
                self.ended = true;
                self.position = self.duration.max(self.position);
                let t = if self.duration > 0.0 { self.duration } else { self.position };
                self.mark(t, store);
                self.controls = true;
                self.controls_at = now;
                if self.next.is_some() && !self.ended_handled {
                    self.ended_handled = true;
                    return Some(self.go_next(store, now));
                }
            }
            Event::AudioTracks(t) => self.tracks = t.len(),
            Event::Video { width, height, codec, hdr, fps } => {
                self.video_info = Some(VideoInfo { width, height, codec, hdr, fps })
            }
            Event::Error(text) => {
                let text = crate::media::without_urls(&text);
                self.log.push(format!("media server error: {text}"));
                self.broken(&text, store, now);
            }
            // Once more, and the page is to tell more than that.
            Event::Refused(None) if self.lately(now) => self.broken("Media Not Found", store, now),
            Event::Refused(status) => self.refused(status, store, now),
            Event::Note(line) => self.log.push(line),
            Event::Trouble(text) => {
                self.log.push(text.clone());
                self.trouble.get_or_insert(text);
            }
            Event::Other(_) => {}
        }
        None
    }

    /// Sends the position (markTime), one request at a time: the latest
    /// waits for the one under way.
    fn mark(&mut self, t: f64, store: &mut Store) {
        if self.trailer.is_some() || self.request.id == 0 {
            return;
        }
        let s = t.floor();
        if s <= 0.0 {
            return;
        }
        self.last_mark = t;
        let s = s as u32;
        store.set_position(self.request.id, s, Some(self.playback.video), self.playback.season);
        if self.mark_inflight {
            self.mark_pending = Some(s);
        } else {
            self.send_mark(s);
        }
    }

    fn send_mark(&mut self, time: u32) {
        self.mark_inflight = true;
        let (id, video, season) = (self.request.id, Some(self.playback.video), self.playback.season);
        self.wanted.push((Call::MarkTime { id, time, video, season }, Ticket::MarkTime));
    }

    fn seek_to(&mut self, t: f64, now: f64) {
        self.stand_at(t, now);
        self.go_there(now);
    }

    /// The stream is asked for the place that shows.
    fn go_there(&mut self, now: f64) {
        self.jump_due = None;
        if let Some(s) = &mut self.stream {
            s.seek((self.position * 1000.0) as i64);
            self.sought = Some(now);
        }
        self.position_at = now;
    }

    /// The taps have led here.
    fn jump(&mut self, store: &mut Store, now: f64) {
        self.go_there(now);
        self.mark(self.position, store);
    }

    /// The place that shows, for the time being without the stream.
    fn stand_at(&mut self, t: f64, now: f64) {
        let t = if self.duration > 0.0 { t.clamp(0.0, self.duration) } else { t.max(0.0) };
        self.position = t;
        self.position_at = now;
        self.ended = false;
        self.ended_handled = false;
        // A seek back before the card brings it again.
        if self.duration - t > NEXT_CARD_BEFORE {
            self.next_card_done = false;
            self.next_card = None;
        }
    }

    fn show_controls(&mut self, now: f64) {
        self.controls = true;
        self.controls_at = now;
    }

    fn toggle_pause(&mut self, now: f64) {
        let Some(s) = &mut self.stream else { return };
        if self.playing {
            s.pause();
            self.playing = false;
            self.position = self.time(now);
            self.paused_since = Some(now);
            self.pause_screen_dismissed = false;
        } else {
            if self.ended {
                // Play after the end starts again from the beginning.
                s.seek(0);
                self.position = 0.0;
                self.ended = false;
            }
            self.pause_at_start = false;
            s.play();
        }
    }

    /// What plays, or is about to.
    fn variant(&self) -> Variant {
        Variant { audio: self.playback.audio, quality: self.playback.quality.clone() }
    }

    /// What is on its way, or else what plays.
    fn wanted_variant(&self) -> Variant {
        self.wish.as_ref().map_or_else(|| self.variant(), |w| w.variant.clone())
    }

    fn address_of(&self, variant: &Variant) -> Option<String> {
        let url = self.address(&self.playback.files, variant.quality.as_deref())?;
        Some(details::with_audio_index(&url, variant.audio))
    }

    /// Another voice or quality, both of which are in the stream's address.
    /// Where the network has its moments, the film goes on until the way to
    /// the new stream is seen to be open.
    fn change(&mut self, variant: Variant, open: &Opener, store: &mut Store, now: f64) {
        // One that was on its way already is told of: its line stays up.
        let told = matches!(self.shown_note(now), Some(Note::Coming(..)));
        self.drop_the_wish(now);
        if variant == self.variant() {
            self.undo = None;
            return;
        }
        let Some(url) = self.address_of(&variant) else { return };
        if self.careful && self.started && !self.buffering && !self.ended {
            self.log.push("the way to the new stream is looked at first".into());
            let look = self.ask_the_way(url.clone(), ASKING.0);
            let from = if told { now } else { now + COMING_AFTER };
            self.note = Some((Note::Coming(variant.clone(), self.variant()), from, f64::INFINITY));
            let playing = self.playing;
            self.wish = Some(Wish { variant, url, look, since: now, way: None, again: false, playing });
        } else {
            self.swap(variant, url, open, store, now);
        }
    }

    fn swap(&mut self, variant: Variant, url: String, open: &Opener, store: &mut Store, now: f64) {
        if self.started {
            self.before = Some(self.variant());
        }
        (self.playback.audio, self.playback.quality) = (variant.audio, variant.quality);
        if self.stream.is_none() {
            // About to be opened as it is: with this, then.
            self.playback.url = url;
            return;
        }
        // The viewer's doing: new addresses may be asked for if it is refused.
        self.anew_at = None;
        self.reload(url, open, store, now);
    }

    fn drop_the_wish(&mut self, now: f64) {
        if self.wish.take().is_some()
            && let Some((Note::Coming(..), _, until)) = &mut self.note
        {
            *until = now;
        }
    }

    /// The voice or the quality that is on its way, from frame to frame.
    fn mind_the_wish(&mut self, open: &Opener, store: &mut Store, now: f64) {
        if self.wish.is_none() || self.away || self.hold.is_some() || self.jump_due.is_some() {
            return;
        }
        if self.phase != Phase::Playing || self.ended {
            // The film itself has stopped: it comes back as it was.
            self.drop_the_wish(now);
            return;
        }
        let Some(w) = &mut self.wish else { return };
        let late = now - w.since > LOOK_FOR.0;
        match w.way.or(late.then_some(Way::Cut)) {
            None => {}
            Some(Way::Cut) if !w.again => {
                (w.way, w.since, w.again) = (None, now, true);
                let url = w.url.clone();
                let look = self.ask_the_way(url, ASKING.0);
                if let Some(w) = &mut self.wish {
                    w.look = look;
                }
            }
            Some(Way::Cut) => {
                let Some(w) = self.wish.take() else { return };
                self.log.push("the new stream does not come: the film goes on as it was".into());
                self.trouble = Some("the server does not answer for another voice or quality; the film goes on".into());
                self.note = Some((Note::Kept(w.variant, self.variant()), now, now + NOTE));
                if let Some(chosen) = self.undo.take() {
                    store.choose_again(self.request.id, chosen);
                }
            }
            // One that is refused gets a new address on its way.
            Some(Way::Open | Way::Refused(_)) => {
                let Some(Wish { variant, url, playing, .. }) = self.wish.take() else { return };
                if let Some((Note::Coming(..), _, until)) = &mut self.note {
                    *until = now;
                }
                let paused = playing && !self.playing;
                self.swap(variant, url, open, store, now);
                self.pause_at_start = paused;
            }
        }
    }

    fn reload(&mut self, url: String, open: &Opener, store: &mut Store, now: f64) {
        let at = self.time(now);
        self.mark(at, store);
        self.release_stream();
        self.playback.url = url;
        self.playback.start = at as u32;
        self.phase = Phase::Loading;
        self.started = false;
        self.playing = false;
        self.open_stream(open, now);
    }

    fn apply_audio(&mut self, index: usize, store: &mut Store, open: &Opener, now: f64) {
        let Some(audio) = self.playback.audios.get(index) else { return };
        let remembered = store.chosen(self.request.id);
        store.set_audio(self.request.id, details::SavedAudio::of(audio));
        if details::audio_by_address(&self.playback.url) {
            self.log.push(format!("voice {} by address", index + 1));
            self.undo.get_or_insert(remembered);
            self.change(Variant { audio: index, ..self.wanted_variant() }, open, store, now);
        } else {
            if let Some(s) = &mut self.stream {
                self.log.push(format!("voice {} by the media server ({} tracks)", index + 1, self.tracks));
                s.select_audio(index.min(self.tracks.max(1) - 1));
            }
            self.playback.audio = index;
        }
    }

    fn apply_subtitle(&mut self, index: Option<usize>, store: &mut Store) {
        self.playback.subtitle = index;
        self.cues.clear();
        let choice = match index.and_then(|i| self.playback.subtitles.get(i)) {
            Some(s) => SubtitleChoice::Lang { lang: s.lang.clone(), forced: s.forced },
            None => SubtitleChoice::Off,
        };
        if self.trailer.is_none() {
            store.set_subtitles(self.request.id, choice);
        }
        match index {
            Some(i) => self.load_cues(i),
            None => {
                self.cues_for = None;
                self.cues_loading = false;
            }
        }
    }

    fn load_cues(&mut self, index: usize) {
        let Some(sub) = self.playback.subtitles.get(index) else { return };
        let url = sub.url.clone();
        self.cues_for = Some(url.clone());
        self.cues_tries = 0;
        self.ask_for_cues(url);
    }

    fn ask_for_cues(&mut self, url: String) {
        self.cues_loading = true;
        self.cues_tries += 1;
        self.cues_again = None;
        self.wanted.push((Call::Subtitles(url.clone()), Ticket::Subtitles { url }));
    }

    fn select_quality(&mut self, quality: &str, open: &Opener, store: &mut Store, now: f64) {
        self.panel = Panel::None;
        let remembered = store.chosen(self.request.id);
        store.set_quality(self.request.id, quality);
        self.log.push(format!("quality {quality}"));
        self.undo.get_or_insert(remembered);
        self.change(Variant { quality: Some(quality.to_owned()), ..self.wanted_variant() }, open, store, now);
    }

    /// The next episode card's way on, in its last 20 seconds: the episode
    /// counts as seen to its end, as the web app marks it when it ends
    /// (time = length), so KinoPub ticks it off.
    fn finish_and_next(&mut self, store: &mut Store, now: f64) -> Outcome {
        if self.started && !self.ended && self.duration > 0.0 {
            self.ended = true;
            self.mark(self.duration, store);
        }
        self.go_next(store, now)
    }

    fn go_next(&mut self, store: &mut Store, now: f64) -> Outcome {
        match self.next {
            Some((s, e)) => self.go_to(Some(s), e, store, now),
            None => Outcome::None,
        }
    }

    fn go_to(&mut self, season: Option<u32>, episode: u32, store: &mut Store, now: f64) -> Outcome {
        let t = self.time(now);
        if self.started && !self.ended {
            self.mark(t, store);
        }
        Outcome::Episode { season, episode }
    }

    /// Leaving for the page the player was opened from: the position goes to
    /// the server, and the stream stands still and comes back, to unload
    /// when the page has come over its last picture. One that showed nothing
    /// yet unloads at once.
    pub fn leave(&mut self, store: &mut Store, now: f64) -> Option<Box<dyn Stream>> {
        if !self.started {
            self.close(store, now);
            return None;
        }
        self.position = self.time(now);
        self.position_at = now;
        self.mark(self.position, store);
        let mut stream = self.stream.take()?;
        stream.pause();
        Some(stream)
    }

    /// What the media server said of a stream that does not play, for the
    /// journal.
    fn explain(&mut self) {
        let raw = self.stream.as_ref().map(|s| s.raw()).unwrap_or_default();
        for line in &raw[raw.len().saturating_sub(8)..] {
            self.log.push(format!("  media server: {line}"));
        }
    }

    /// Leaving: the position goes to the server; the stream unloads.
    pub fn close(&mut self, store: &mut Store, now: f64) {
        if self.started {
            let t = self.time(now);
            self.mark(t, store);
        } else if self.stream.is_some() && now - self.asked_at > SLOW_START {
            self.explain();
        }
        self.release_stream();
    }

    /// The app went to the background: pause and save the position, as the
    /// web player does when its page is hidden.
    pub fn hidden(&mut self, store: &mut Store, now: f64) {
        self.away = true;
        if self.channel.is_some() && matches!(self.phase, Phase::Loading | Phase::Playing) {
            // A live channel has no place to keep: it goes, and is asked for
            // anew when the app is back.
            self.release_stream();
            self.lost = true;
            self.phase = Phase::Loading;
            (self.started, self.playing, self.buffering) = (false, false, false);
            return;
        }
        if self.playing {
            self.stand(now);
        }
        if self.started {
            let t = self.time(now);
            self.mark(t, store);
        }
        if self.stream.as_ref().is_some_and(|s| !s.keeps()) {
            // Before webOS 5 all apps share one video plane: it is let go at
            // once, and the film loads again at its place.
            self.release_stream();
            self.log.push("the video plane goes to the app in front; the place is kept".into());
            self.wait_for_the_decoder(now);
        }
    }

    /// The app is in front again.
    pub fn returned(&mut self, now: f64) {
        if std::mem::take(&mut self.away) {
            self.again_at = now + TAKE_BACK;
            self.again = 0;
            if let Some(c) = &mut self.channel {
                (c.since, c.loads) = (now, 0);
            }
        }
    }

    /// The decoder went to another app: the stream is gone, its place is
    /// not. It comes back as it was left, paused or playing.
    fn lose(&mut self, now: f64) {
        self.log.push("another app has the decoder; the place is kept".into());
        self.wait_for_the_decoder(now);
    }

    fn wait_for_the_decoder(&mut self, now: f64) {
        if self.started {
            self.pause_at_start = !self.playing;
            self.playback.start = self.position as u32;
            self.started = false;
        }
        self.lost = true;
        self.playing = false;
        self.buffering = false;
        self.phase = Phase::Loading;
        if !self.away {
            self.again += 1;
        }
        self.again_at = now + TAKE_AGAIN;
    }

    /// Stops at the present place.
    fn stand(&mut self, now: f64) {
        if let Some(s) = &mut self.stream {
            s.pause();
        }
        self.position = self.time(now);
        self.playing = false;
        self.paused_since.get_or_insert(now);
    }

    /// Whether the pause screen shows (proposal 5).
    pub fn pause_screen(&self, now: f64) -> bool {
        self.phase == Phase::Playing
            && !self.pause_screen_dismissed
            && self.panel == Panel::None
            && self.paused_since.is_some_and(|at| now - at >= PAUSE_SCREEN_AFTER)
    }

    /// The picture is there, or the message why it is not: until then the
    /// page the player was opened from stays.
    pub fn shows(&self) -> bool {
        self.on_screen || matches!(self.phase, Phase::Failed(_))
    }

    /// The panels there is something to choose in, in the order of their
    /// keys: red, green, yellow, blue.
    pub fn tools(&self) -> Vec<Panel> {
        let has = [
            (Panel::Quality, self.playback.qualities.len() > 1),
            (Panel::Audio, !self.playback.audios.is_empty()),
            (Panel::Subtitles, !self.playback.subtitles.is_empty()),
            (Panel::Episodes, !self.list.is_empty()),
        ];
        has.into_iter().filter(|h| h.1).map(|h| h.0).collect()
    }

    /// The buttons under the bar, from left to right.
    pub fn buttons(&self) -> Vec<Primary> {
        let mut out = Vec::new();
        out.extend(self.previous.map(|_| Primary::Previous));
        out.push(Primary::Play);
        out.extend(self.next.map(|_| Primary::Next));
        out.extend(self.tools().into_iter().map(Primary::Tool));
        out
    }

    fn panel_toggle(&mut self, panel: Panel, now: f64) {
        self.show_controls(now);
        if !self.tools().contains(&panel) {
            return;
        }
        if self.panel == panel {
            self.panel = Panel::None;
            return;
        }
        self.panel = panel;
        self.follow = Follow::Place;
        match panel {
            Panel::Quality => {
                let current = self.playback.quality.as_deref();
                self.quality_focus = self.playback.qualities.iter().position(|q| Some(*q) == current).unwrap_or(0);
            }
            Panel::Audio => self.audio_focus = self.playback.audio,
            Panel::Subtitles => self.subtitle_cursor = self.playback.subtitle.map_or(-1, |i| i as i32),
            Panel::Episodes => {
                let (s, e) = (self.playback.season.unwrap_or(0), self.playback.video);
                self.episodes_focus = self.list_position(s, e);
            }
            _ => {}
        }
        // The current choice comes in the middle.
        let row = Lines::of(self.lines(panel).0).place(self.cursor(panel)).0;
        self.first_row.set(row.saturating_sub(ROWS / 2));
    }

    /// A key went up: a held seek jumps (proposal 6).
    pub fn release(&mut self, b: Button, store: &mut Store, now: f64) {
        if let Some(h) = self.hold
            && h.button == b
        {
            self.hold = None;
            self.seek_note = Some((h.from, h.target, now));
            self.show_controls(now);
            self.stand_at(h.target, now);
            if self.tapped.replace(now).is_some_and(|at| now - at < TAPS) {
                self.jump_due = Some(now + TAPS_OVER);
            } else {
                self.jump(store, now);
            }
        }
    }

    /// A remote button.
    pub fn press(&mut self, b: Button, repeat: bool, store: &mut Store, open: &Opener, now: f64) -> Outcome {
        self.rest_pointer();
        // A held arrow repeats: the hold grows its step instead.
        if repeat && self.hold.is_some_and(|h| h.button == b) {
            return Outcome::None;
        }
        if repeat && matches!(b, Button::Ok | Button::Back) {
            return Outcome::None;
        }
        if b == Button::Stop {
            return Outcome::Close;
        }
        match &self.phase {
            Phase::Preparing | Phase::System => return if b == Button::Back { Outcome::Close } else { Outcome::None },
            Phase::Failed(problem) => return self.press_failed(*problem, b, open, now),
            Phase::Loading | Phase::Playing => {}
        }
        // The pause screen goes with the first key; OK and Play also play,
        // and Back leaves, as it does without the screen.
        if self.pause_screen(now) {
            if b == Button::Back {
                return Outcome::Close;
            }
            self.pause_screen_dismissed = true;
            self.show_controls(now);
            if matches!(b, Button::Ok | Button::Play) {
                self.toggle_pause(now);
            }
            return Outcome::None;
        }
        if b == Button::Info {
            self.info = !self.info;
            return Outcome::None;
        }
        if !(b == Button::Down && self.panel == Panel::None) {
            self.show_controls(now);
        }
        match b {
            Button::Play => {
                if !self.playing {
                    self.toggle_pause(now);
                }
                return Outcome::None;
            }
            Button::Pause => {
                if self.playing {
                    self.toggle_pause(now);
                }
                return Outcome::None;
            }
            // In a list they leaf through it, as everywhere.
            Button::ChannelUp | Button::ChannelDown if self.panel != Panel::None && !self.episodes_row() => {}
            Button::ChannelUp => {
                return match self.next {
                    Some((s, e)) => self.go_to(Some(s), e, store, now),
                    None => Outcome::None,
                };
            }
            Button::ChannelDown => {
                return match self.previous {
                    Some((s, e)) => self.go_to(Some(s), e, store, now),
                    None => Outcome::None,
                };
            }
            _ => {}
        }
        // The resume prompt (proposal 7) takes left, right and OK.
        if let Some((at, focus)) = self.resume_prompt {
            match b {
                Button::Left | Button::Right => {
                    self.resume_prompt = Some((at, 1 - focus));
                    return Outcome::None;
                }
                Button::Ok => {
                    self.resume_prompt = None;
                    if focus == 1 {
                        self.seek_to(0.0, now);
                        self.log.push("from the start".into());
                    }
                    return Outcome::None;
                }
                Button::Back => {
                    self.resume_prompt = None;
                    return Outcome::None;
                }
                _ => self.resume_prompt = None,
            }
        }
        // The next episode card (proposal 8).
        if let Some((at, focus)) = self.next_card
            && self.panel == Panel::None
        {
            match b {
                Button::Left | Button::Right => {
                    self.next_card = Some((at, 1 - focus));
                    return Outcome::None;
                }
                Button::Ok if focus == 0 => {
                    self.next_card = None;
                    return self.finish_and_next(store, now);
                }
                Button::Ok | Button::Back => {
                    self.next_card = None;
                    return Outcome::None;
                }
                _ => {}
            }
        }
        if self.panel != Panel::None {
            return self.press_panel(b, store, open, now);
        }
        if let Some(focus) = self.primary {
            let row = self.buttons();
            let i = row.iter().position(|c| *c == focus).unwrap_or(0);
            match b {
                Button::Left | Button::Right => {
                    let to = if b == Button::Left { i.saturating_sub(1) } else { (i + 1).min(row.len() - 1) };
                    if to == i {
                        self.stuck.set((if b == Button::Left { -1.0 } else { 1.0 }, 0.0));
                    }
                    self.primary = Some(row[to]);
                    return Outcome::None;
                }
                Button::Ok => {
                    return match focus {
                        Primary::Previous => {
                            self.previous.map_or(Outcome::None, |(s, e)| self.go_to(Some(s), e, store, now))
                        }
                        Primary::Next => self.go_next(store, now),
                        Primary::Play => {
                            self.toggle_pause(now);
                            Outcome::None
                        }
                        Primary::Tool(panel) => {
                            self.panel_toggle(panel, now);
                            Outcome::None
                        }
                    };
                }
                Button::Up => {
                    self.primary = None;
                    return Outcome::None;
                }
                Button::Down => {
                    self.primary = None;
                    self.controls = false;
                    return Outcome::None;
                }
                Button::Back => {
                    // Out of the buttons first; Back again leaves.
                    self.primary = None;
                    return Outcome::None;
                }
                _ => {}
            }
        }
        match b {
            Button::Ok => self.toggle_pause(now),
            Button::Left | Button::Right | Button::Rewind | Button::Forward => {
                let forward = matches!(b, Button::Right | Button::Forward);
                if self.started && self.hold.is_none() {
                    let max = if self.duration > 0.0 { self.duration } else { f64::MAX };
                    let from = self.time(now);
                    let target = (from + if forward { 10.0 } else { -10.0 }).clamp(0.0, max);
                    self.hold = Some(Hold { button: b, forward, since: now, moved_at: now, speed: 0.0, from, target });
                }
            }
            Button::Up => {}
            // From the bar to the buttons; they come out if they were away.
            Button::Down => {
                self.primary = Some(Primary::Play);
                self.show_controls(now);
            }
            Button::Back => return Outcome::Close,
            Button::Red => self.panel_toggle(Panel::Quality, now),
            Button::Green => self.panel_toggle(Panel::Audio, now),
            Button::Yellow => self.panel_toggle(Panel::Subtitles, now),
            Button::Blue => self.panel_toggle(Panel::Episodes, now),
            _ => {}
        }
        Outcome::None
    }

    fn press_failed(&mut self, problem: Problem, b: Button, open: &Opener, now: f64) -> Outcome {
        let actions = self.error_actions(problem);
        match b {
            Button::Left => self.error_focus = self.error_focus.saturating_sub(1),
            Button::Right => self.error_focus = (self.error_focus + 1).min(actions.len() - 1),
            Button::Ok => match actions[self.error_focus.min(actions.len() - 1)] {
                ErrorAction::Retry => {
                    self.log.push("retry".into());
                    if self.playback.url.is_empty() {
                        // It never got as far as an address.
                        self.begin();
                        return Outcome::None;
                    }
                    self.servers = None;
                    (self.standing, self.standing_asked) = (None, false);
                    self.phase = Phase::Loading;
                    self.started = false;
                    self.playback.start = self.position as u32;
                    if self.ask_anew(now) {
                        // The address may be what does not work any more.
                        return Outcome::None;
                    }
                    if let Some(c) = &mut self.channel {
                        // From the beginning, by its own address.
                        *c = Channel { since: now, ..Channel::default() };
                        self.playback.url = self.trailer.clone().unwrap_or_default();
                        self.wanted.push((Call::Live(self.playback.url.clone()), Ticket::Live));
                    }
                    let url = self.playback.url.clone();
                    self.playback.start = self.position as u32;
                    self.playback.url = url;
                    self.open_stream(open, now);
                }
                ErrorAction::Quality => {
                    self.phase = Phase::Loading;
                    self.playback.start = self.position as u32;
                    self.open_stream(open, now);
                    self.panel_toggle(Panel::Quality, now);
                }
                ErrorAction::Back => return Outcome::Close,
            },
            Button::Back | Button::Stop => return Outcome::Close,
            _ => {}
        }
        Outcome::None
    }

    /// Before webOS 5 the media server knows few of today's certificates,
    /// Let's Encrypt's only after an update of the TV (LG, «TLS and Root
    /// Certificates»): such a stream may open without encryption.
    pub fn encrypted_on_an_old_tv(&self, problem: Problem) -> bool {
        matches!(problem, Problem::Unplayable | Problem::Channel)
            && self.playback.url.starts_with("https:")
            && crate::acb::here()
    }

    /// What the error box offers (proposal 15).
    pub fn error_actions(&self, problem: Problem) -> Vec<ErrorAction> {
        let mut a = Vec::new();
        let again = match problem {
            Problem::NoStream => false,
            Problem::NoConnection => true,
            _ => !self.playback.url.is_empty(),
        };
        if again {
            a.push(ErrorAction::Retry);
        }
        // One quality may not be there; 403 is said to all of them.
        let of_the_stream = match problem {
            Problem::Unplayable => true,
            Problem::Refused(status) => status != Some(403),
            _ => false,
        };
        if of_the_stream && self.playback.qualities.len() > 1 {
            a.push(ErrorAction::Quality);
        }
        a.push(ErrorAction::Back);
        a
    }

    /// A panel is a list (the owner, 22 Dec 2026: a row of voices was hard
    /// to look through), the episodes a row of frames. OK chooses, Back or
    /// the panel's own key closes it; another colour key opens that key's
    /// panel.
    fn press_panel(&mut self, b: Button, store: &mut Store, open: &Opener, now: f64) -> Outcome {
        let own = match self.panel {
            Panel::Quality => Button::Red,
            Panel::Audio => Button::Green,
            Panel::Subtitles => Button::Yellow,
            _ => Button::Blue,
        };
        match b {
            _ if b == own || b == Button::Back => {
                self.panel = Panel::None;
                return Outcome::None;
            }
            Button::Red => {
                self.panel_toggle(Panel::Quality, now);
                return Outcome::None;
            }
            Button::Green => {
                self.panel_toggle(Panel::Audio, now);
                return Outcome::None;
            }
            Button::Yellow => {
                self.panel_toggle(Panel::Subtitles, now);
                return Outcome::None;
            }
            Button::Blue => {
                self.panel_toggle(Panel::Episodes, now);
                return Outcome::None;
            }
            _ => {}
        }
        let before = self.episodes_focus;
        let stuck = match self.panel {
            Panel::None => return Outcome::None,
            Panel::Episodes if self.episodes_row() => {
                // Along the season and on into the next one; up and down
                // change the season.
                let (s, e) = self.episodes_focus;
                let count = |s: usize| self.list.get(s).map_or(0, |l| l.entries.len());
                match b {
                    Button::Left if e > 0 => self.episodes_focus.1 = e - 1,
                    Button::Left if s > 0 => self.episodes_focus = (s - 1, count(s - 1).saturating_sub(1)),
                    Button::Right if e + 1 < count(s) => self.episodes_focus.1 = e + 1,
                    Button::Right if s + 1 < self.list.len() => self.episodes_focus = (s + 1, 0),
                    Button::Up if s > 0 => self.episodes_focus = (s - 1, 0),
                    Button::Up if self.list.len() < 2 => self.panel = Panel::None,
                    Button::Down if s + 1 < self.list.len() => self.episodes_focus = (s + 1, 0),
                    Button::Ok => return self.choose(store, open, now),
                    _ => {}
                }
                if self.episodes_focus.0 != before.0 {
                    self.follow = Follow::Place;
                }
                self.episodes_focus == before
            }
            _ => {
                let at = self.cursor(self.panel);
                let (lines, turns) = self.lines(self.panel);
                match b {
                    Button::Ok => return self.choose(store, open, now),
                    Button::Left | Button::Right if at >= lines => {
                        self.turn(at - lines, b == Button::Right, store);
                        false
                    }
                    _ => {
                        self.set_cursor(Lines::of(lines).step(at, b, lines + turns));
                        self.cursor(self.panel) == at
                    }
                }
            }
        };
        if stuck && self.panel != Panel::None {
            self.stuck.set(match b {
                Button::Left => (-1.0, 0.0),
                Button::Right => (1.0, 0.0),
                Button::Down => (0.0, 1.0),
                Button::Up => (0.0, -1.0),
                _ => (0.0, 0.0),
            });
        }
        Outcome::None
    }

    fn episodes_row(&self) -> bool {
        self.panel == Panel::Episodes && !self.versions()
    }

    /// A film's versions are listed like the voices; the episodes of a
    /// series stand in a row of frames.
    pub fn versions(&self) -> bool {
        self.list.len() == 1 && self.list[0].number == 0
    }

    /// How many lines a panel's list has, and how many below them turn
    /// their value (the subtitles' size and ground).
    pub fn lines(&self, panel: Panel) -> (usize, usize) {
        match panel {
            Panel::Quality => (self.playback.qualities.len(), 0),
            Panel::Audio => (self.playback.audios.len(), 0),
            // Off, then the tracks.
            Panel::Subtitles => (self.playback.subtitles.len() + 1, 2),
            Panel::Episodes => (self.list.get(self.episodes_focus.0).map_or(0, |l| l.entries.len()), 0),
            Panel::None => (0, 0),
        }
    }

    /// The line of a panel that has the cursor.
    pub fn cursor(&self, panel: Panel) -> usize {
        match panel {
            Panel::Quality => self.quality_focus,
            Panel::Audio => self.audio_focus,
            Panel::Subtitles => (self.subtitle_cursor + 1).max(0) as usize,
            Panel::Episodes => self.episodes_focus.1,
            Panel::None => 0,
        }
    }

    /// The cursor goes to a line of the open panel; nothing is chosen until
    /// OK or a click.
    pub fn set_cursor(&mut self, i: usize) {
        let (lines, turns) = self.lines(self.panel);
        let i = i.min((lines + turns).saturating_sub(1));
        match self.panel {
            Panel::Quality => self.quality_focus = i,
            Panel::Audio => self.audio_focus = i,
            Panel::Subtitles => self.subtitle_cursor = i as i32 - 1,
            Panel::Episodes => self.episodes_focus.1 = i,
            Panel::None => {}
        }
    }

    /// OK on the line with the cursor: the panel closes, and only then the
    /// choice is made (the owner, 21 Dec 2026).
    fn choose(&mut self, store: &mut Store, open: &Opener, now: f64) -> Outcome {
        let i = self.cursor(self.panel);
        match self.panel {
            Panel::Quality => {
                if let Some(q) = self.playback.qualities.get(i).copied() {
                    self.select_quality(q, open, store, now);
                }
            }
            Panel::Audio => {
                self.panel = Panel::None;
                if i != self.playback.audio || self.wish.is_some() {
                    self.apply_audio(i, store, open, now);
                }
            }
            Panel::Subtitles => {
                let lines = self.lines(Panel::Subtitles).0;
                if i >= lines {
                    self.turn(i - lines, true, store);
                    return Outcome::None;
                }
                self.panel = Panel::None;
                let index = i.checked_sub(1);
                if index != self.playback.subtitle {
                    self.apply_subtitle(index, store);
                }
            }
            Panel::Episodes => {
                let Some(season) = self.list.get(self.episodes_focus.0) else { return Outcome::None };
                let Some(entry) = season.entries.get(i) else { return Outcome::None };
                let target_season = (season.number > 0).then_some(season.number);
                if (target_season, entry.number) == (self.playback.season, self.playback.video) {
                    self.panel = Panel::None;
                    return Outcome::None;
                }
                return self.go_to(target_season, entry.number, store, now);
            }
            Panel::None => {}
        }
        Outcome::None
    }

    /// The next or the previous value of the subtitles' size (0) or ground.
    fn turn(&mut self, which: usize, forward: bool, store: &mut Store) {
        if which == 0 {
            let size = self.subtitle_size as i32 + if forward { 1 } else { -1 };
            self.subtitle_size = size.rem_euclid(crate::store::SUBTITLE_SIZES as i32) as usize;
        } else {
            self.subtitle_background = !self.subtitle_background;
        }
        store.set_subtitle_style(self.subtitle_size, self.subtitle_background);
    }

    /// The line over the film, while it is time for it.
    pub fn shown_note(&self, now: f64) -> Option<&Note> {
        self.note.as_ref().filter(|(_, from, until)| (*from..*until).contains(&now)).map(|(note, ..)| note)
    }

    /// The subtitle in use.
    pub fn shown_subtitle(&self) -> Option<usize> {
        self.playback.subtitle
    }

    /// The voice in use.
    pub fn shown_audio(&self) -> usize {
        self.playback.audio
    }

    /// The wheel goes through an open panel.
    pub fn wheel(&mut self, notches: i32, now: f64) {
        if self.panel != Panel::None {
            self.rest_pointer();
            let to = self.cursor(self.panel) as i64 - notches as i64;
            self.set_cursor(to.max(0) as usize);
            self.show_controls(now);
        }
    }

    /// The pointer pressed on the progress bar at a share of its length.
    pub fn seek_share(&mut self, share: f64, store: &mut Store, now: f64) {
        if self.duration > 0.0 && self.started {
            let t = share.clamp(0.0, 1.0) * self.duration;
            self.seek_to(t, now);
            self.mark(t, store);
            self.show_controls(now);
        }
    }

    /// The pointer over a button: it lights up; in the small dialogs the
    /// choice goes there, as under the arrows.
    pub fn point_at(&mut self, hit: Option<crate::player_ui::Hit>) {
        use crate::player_ui::Hit;
        self.hover = hit;
        match hit {
            Some(Hit::Resume(i)) => self.resume_prompt = self.resume_prompt.map(|(at, _)| (at, i)),
            Some(Hit::Next(i)) => self.next_card = self.next_card.map(|(at, _)| (at, i)),
            Some(Hit::Error(i)) => self.error_focus = i,
            _ => {}
        }
    }

    /// The pointer moved: the controls show.
    pub fn pointer_moved(&mut self, x: f32, y: f32, now: f64) {
        if self.phase == Phase::Playing {
            self.show_controls(now);
        }
        let (ax, ay) = *self.pointer_anchor.get_or_insert((x, y));
        self.pointer_active |= (x - ax).hypot(y - ay) >= crate::browse::POINTER_WAKE;
    }

    /// A key or the wheel leads: the pointer has to move to lead again.
    fn rest_pointer(&mut self) {
        self.pointer_active = false;
        self.pointer_anchor = None;
        if self.follow == Follow::Pointer {
            self.follow = Follow::Sight;
        }
    }

    /// The pointer is over a line of the open panel. A panel that opened
    /// under it keeps its own cursor until the pointer moves, and never runs
    /// under it (the owner, 22 Dec 2026).
    pub fn point_line(&mut self, i: usize) {
        if self.pointer_active {
            self.set_cursor(i);
            self.follow = Follow::Pointer;
        }
    }

    /// For the test channel: the state without titles or addresses.
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn state_json(&self, now: f64) -> String {
        let phase = match &self.phase {
            Phase::Preparing => "preparing".to_owned(),
            Phase::Loading => "loading".to_owned(),
            Phase::Playing if self.ended => "ended".to_owned(),
            Phase::Playing if self.playing => "playing".to_owned(),
            Phase::Playing => "paused".to_owned(),
            Phase::Failed(Problem::Refused(None)) => "failed-refused".into(),
            Phase::Failed(Problem::Refused(Some(status))) => format!("failed-refused-{status}"),
            Phase::Failed(p) => format!("failed-{p:?}").to_lowercase(),
            Phase::System => "system".to_owned(),
        };
        let panel = format!("{:?}", self.panel).to_lowercase();
        let opt = |v: Option<usize>| v.map_or("null".to_owned(), |v| v.to_string());
        format!(
            "{{\"phase\":\"{phase}\",\"position\":{:.1},\"duration\":{:.1},\"buffered\":{:.1},\"buffering\":{},\"controls\":{},\"panel\":\"{panel}\",\
             \"stream\":\"{}\",\"qualities\":{},\"quality\":{},\"audios\":{},\"audio\":{},\"tracks\":{},\"subtitles\":{},\"subtitle\":{},\"cues\":{},\
             \"series\":{},\"season\":{},\"video\":{},\"has_previous\":{},\"has_next\":{},\"resume_prompt\":{},\"next_card\":{},\"pause_screen\":{},\
             \"hold\":{},\"info\":{},\"start\":{},\"marks_waiting\":{},\"video_width\":{},\"video_height\":{},\"trailer\":{},\"windowed\":{},\
             \"trying\":{},\"once_more\":{},\"moved\":{},\"note\":\"{}\",\"events\":{}}}",
            self.time(now),
            self.duration,
            self.buffered,
            self.buffering,
            self.controls,
            stream_kind(&self.playback.url),
            self.playback.qualities.len(),
            self.playback.quality.as_ref().map_or("null".to_owned(), |q| format!("\"{q}\"")),
            self.playback.audios.len(),
            self.shown_audio(),
            self.tracks,
            self.playback.subtitles.len(),
            opt(self.shown_subtitle()),
            self.cues.len(),
            self.is_series(),
            self.playback.season.map_or("null".to_owned(), |s| s.to_string()),
            self.playback.video,
            self.previous.is_some(),
            self.next.is_some(),
            self.resume_prompt.is_some(),
            self.next_card
                .map_or("null".to_owned(), |(at, _)| format!("{:.1}", (NEXT_COUNTDOWN - (now - at)).max(0.0))),
            self.pause_screen(now),
            self.hold.map_or("null".to_owned(), |h| format!("{:.1}", h.target)),
            self.info,
            self.playback.start,
            self.mark_inflight as u8 + self.mark_pending.is_some() as u8,
            self.video_info.as_ref().map_or(0, |v| v.width),
            self.video_info.as_ref().map_or(0, |v| v.height),
            self.trailer.is_some(),
            self.window.is_some(),
            self.trying().map_or(0, |c| c.id),
            self.once_more(),
            matches!(self.shown_note(now), Some(Note::Moved { .. })),
            match self.shown_note(now) {
                Some(Note::Moved { .. }) => "moved",
                Some(Note::Coming(..)) => "coming",
                Some(Note::Kept(..)) => "kept",
                None => "",
            },
            serde_json::to_string(&self.stream.as_ref().map(|s| s.raw()).unwrap_or_default()).unwrap_or_default()
        )
    }
}

/// How a panel's lines move with the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Follow {
    /// The cursor keeps its place, the lines run under it.
    #[default]
    Place,
    /// The pointer leads: they stand.
    Pointer,
    /// Keys after the pointer: only as far as it takes to see the cursor.
    Sight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorAction {
    Retry,
    Quality,
    Back,
}

fn entry(v: &Video) -> ListEntry {
    ListEntry {
        number: v.number,
        title: v.title.clone(),
        duration: v.duration,
        watched: v.finished(),
        time: v.progress_time().unwrap_or(0.0),
    }
}

/// The kind of a stream address for the journal: "hls (classic, voice by
/// address)", "hls", "http".
pub fn stream_kind(url: &str) -> &'static str {
    let path = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if url.is_empty() {
        "none"
    } else if details::audio_by_address(url) {
        "classic hls"
    } else if path.ends_with(".m3u8") {
        "hls"
    } else {
        "file"
    }
}

/// The subtitle cue lines to show now.
pub fn cue_lines(p: &Player, now: f64) -> Vec<&str> {
    let shift = p.playback.subtitle.and_then(|i| p.playback.subtitles.get(i)).map_or(0.0, |s| s.shift);
    subtitles::active(&p.cues, p.time(now), shift)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A stream that says it plays and then stays quiet: the tests set the
    /// position themselves.
    struct Quiet {
        events: Vec<Event>,
        duration: i64,
    }

    impl Stream for Quiet {
        fn play(&mut self) {
            self.events.push(Event::Playing);
            self.events.push(Event::Duration(self.duration));
        }
        fn pause(&mut self) {
            self.events.push(Event::Paused);
        }
        fn seek(&mut self, _ms: i64) {}
        fn select_audio(&mut self, _index: usize) {}
        fn poll(&mut self) -> Vec<Event> {
            std::mem::take(&mut self.events)
        }
        fn unload(&mut self) {}
        fn released(&mut self) -> bool {
            true
        }
    }

    fn opener() -> Box<Opener> {
        Box::new(|uri: &str, _w: &str| {
            let duration = uri.rsplit_once('#').and_then(|(_, s)| s.parse::<i64>().ok()).unwrap_or(2400) * 1000;
            Ok(Box::new(Quiet { events: Vec::new(), duration }) as Box<dyn Stream>)
        })
    }

    fn ready(json: &str, request: PlayRequest, store: &mut Store) -> Player {
        let mut p = Player::new(request, 0.0, store);
        let d = details::parse_details(json.as_bytes()).unwrap();
        let id = d.item.id;
        p.answer(&Ticket::Details { id }, &Ok(Arc::new(Data::Details(Box::new(d)))), store);
        p
    }

    fn finish_preparing(p: &mut Player, store: &mut Store, links: details::MediaLinks, progress: Option<Watching>) {
        let mid = p.media_id().unwrap().to_owned();
        p.answer(&Ticket::MediaLinks { media_id: mid }, &Ok(Arc::new(Data::MediaLinks(links))), store);
        p.answer(&Ticket::Progress { id: p.request.id }, &Ok(Arc::new(Data::Progress(progress))), store);
        let device = details::Device::default();
        p.answer(&Ticket::Device, &Ok(Arc::new(Data::Device(device))), store);
    }

    fn series_request() -> PlayRequest {
        PlayRequest { id: 77, season: Some(1), episode: Some(2), quality: None, video: None, from: From::Ask }
    }

    /// Episode 1 was watched to the end: it starts from 0, with no prompt.
    fn fresh_request() -> PlayRequest {
        PlayRequest { episode: Some(1), ..series_request() }
    }

    #[test]
    fn the_tv_s_player_gets_the_device_s_stream_type() {
        let mut store = Store::open(None);
        let mut p = Player::new(series_request(), 0.0, &store);
        p.system = true;
        let d = details::parse_details(details::tests::SERIES.as_bytes()).unwrap();
        p.answer(&Ticket::Details { id: d.item.id }, &Ok(Arc::new(Data::Details(Box::new(d)))), &mut store);
        let links = details::MediaLinks {
            files: vec![File {
                quality: "720p".into(),
                hls: "https://c/master-v1a1.m3u8".into(),
                hls4: "https://c/h4.m3u8".into(),
                ..Default::default()
            }],
            subtitles: Vec::new(),
        };
        finish_preparing(&mut p, &mut store, links, None);
        // No classic HLS first (preferClassicHls is the built-in player's).
        assert_eq!(p.phase, Phase::System);
        assert_eq!(p.playback.url, "https://c/h4.m3u8");
        assert!(!p.wants_window(), "nothing plays in the app");
    }

    #[test]
    fn prepares_a_series_episode_like_the_web_app() {
        let mut store = Store::open(None);
        store.set_position(77, 900, Some(2), Some(1));
        let mut p = ready(details::tests::SERIES, series_request(), &mut store);
        assert_eq!(p.phase, Phase::Preparing);
        assert_eq!((p.previous, p.next), (Some((1, 1)), Some((2, 1))));
        assert_eq!(p.episode_line, Some((1, 2, "B".into())));
        let links = details::MediaLinks {
            files: vec![File {
                quality: "720p".into(),
                hls: "https://c/master-v1a1.m3u8".into(),
                ..Default::default()
            }],
            subtitles: vec![Subtitle { lang: "eng".into(), url: "https://s/e.srt".into(), ..Default::default() }],
        };
        finish_preparing(&mut p, &mut store, links, Some(Watching { status: Some(0), time: Some(600.0) }));
        // The later of the server's 600 s and the app's own 900 s.
        assert_eq!(p.phase, Phase::Loading);
        assert_eq!(p.playback.start, 900);
        assert_eq!(p.playback.url, "https://c/master-v1a1.m3u8");
        assert_eq!(p.playback.subtitles.len(), 1);
        assert!(p.wants_window());
        let open = opener();
        p.attach("w", &open, 0.0);
        // The prompt comes with the picture, however long it was prepared.
        assert!(p.resume_prompt.is_none());
        p.update(&mut store, &open, 0.1);
        assert_eq!(p.phase, Phase::Playing);
        assert!(p.playing);
        assert!(p.resume_prompt.is_some());
        // OK on "From the start" (proposal 7).
        p.press(Button::Right, false, &mut store, &open, 0.2);
        p.press(Button::Ok, false, &mut store, &open, 0.3);
        assert!(p.resume_prompt.is_none());
        assert!(p.time(0.3) < 1.0);
    }

    #[test]
    fn leaving_keeps_the_last_picture_for_the_page_to_come_over() {
        let mut store = Store::open(None);
        let links = || details::MediaLinks {
            files: vec![File {
                quality: "720p".into(),
                hls: "https://c/master-v1a1.m3u8".into(),
                ..Default::default()
            }],
            subtitles: Vec::new(),
        };
        let open = opener();
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(&mut p, &mut store, links(), None);
        p.attach("w", &open, 0.0);
        // Nothing was seen yet: it unloads at once.
        assert!(p.leave(&mut store, 0.05).is_none());
        assert_eq!(p.releasing.len(), 1);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(&mut p, &mut store, links(), None);
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.1);
        p.position = 300.0;
        p.position_at = 5.0;
        p.wanted.clear();
        // Also from the screen of a long pause, wherever the focus was.
        p.press(Button::Down, false, &mut store, &open, 5.0);
        p.press(Button::Ok, false, &mut store, &open, 5.0);
        p.update(&mut store, &open, 5.1);
        assert!(p.pause_screen(12.0) && p.primary.is_some());
        assert_eq!(p.press(Button::Back, false, &mut store, &open, 12.0), Outcome::Close);
        assert!(p.leave(&mut store, 5.0).is_some() && p.releasing.is_empty());
        assert!(p.wanted.iter().any(|(call, _)| matches!(call, Call::MarkTime { .. })), "the place is saved");
    }

    #[test]
    fn from_the_start_and_from_the_place_left_ask_nothing() {
        for (from, start) in [(From::Start, 0), (From::Left, 900)] {
            let mut store = Store::open(None);
            store.set_position(77, 900, Some(2), Some(1));
            let mut p = ready(details::tests::SERIES, PlayRequest { from, ..series_request() }, &mut store);
            let links = details::MediaLinks {
                files: vec![File {
                    quality: "720p".into(),
                    hls: "https://c/master-v1a1.m3u8".into(),
                    ..Default::default()
                }],
                subtitles: Vec::new(),
            };
            finish_preparing(&mut p, &mut store, links, None);
            assert_eq!(p.playback.start, start);
            let open = opener();
            p.attach("w", &open, 0.0);
            p.update(&mut store, &open, 0.1);
            assert!(p.playing && p.resume_prompt.is_none());
        }
    }

    #[test]
    fn another_episode_keeps_the_screen_and_has_its_name_at_once() {
        let mut store = Store::open(None);
        let mut old = ready(details::tests::SERIES, series_request(), &mut store);
        let links = |address: &str| details::MediaLinks {
            files: vec![File { quality: "720p".into(), hls: address.into(), ..Default::default() }],
            subtitles: Vec::new(),
        };
        finish_preparing(&mut old, &mut store, links("https://c/master-v1a1.m3u8"), None);
        assert!(!old.shows(), "the page it was opened from stays until there is a picture");
        let open = opener();
        old.attach("w", &open, 0.0);
        old.update(&mut store, &open, 0.1);
        assert!(old.shows());
        old.position = 300.0;
        let mut next = Player::new(fresh_request(), 1.0, &store);
        next.follow(&old);
        assert!(next.shows());
        assert_eq!(next.title, old.title);
        assert_eq!(next.episode_line.as_ref().map(|(s, e, _)| (*s, *e)), Some((1, 1)));
        assert!(next.playback.url.is_empty(), "the old address is never asked for again");
        let d = details::parse_details(details::tests::SERIES.as_bytes()).unwrap();
        next.answer(&Ticket::Details { id: 77 }, &Ok(Arc::new(Data::Details(Box::new(d)))), &mut store);
        finish_preparing(&mut next, &mut store, links("https://c/other-v1a1.m3u8"), None);
        // Its own place, not the old one's.
        assert_eq!((next.phase.clone(), next.position), (Phase::Loading, 0.0));
    }

    #[test]
    fn progress_goes_out_every_10_s_one_request_at_a_time() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(
            &mut p,
            &mut store,
            details::MediaLinks {
                files: vec![File { quality: "720p".into(), hls4: "x.m3u8".into(), ..Default::default() }],
                subtitles: vec![],
            },
            None,
        );
        let open = opener();
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        p.wanted.clear();
        // Pretend 25 s passed.
        p.position = 25.0;
        p.position_at = 10.5;
        p.update(&mut store, &open, 10.5);
        let marks: Vec<&Call> =
            p.wanted.iter().map(|(c, _)| c).filter(|c| matches!(c, Call::MarkTime { .. })).collect();
        assert_eq!(marks, [&Call::MarkTime { id: 77, time: 25, video: Some(1), season: Some(1) }]);
        // Another mark waits for the first answer, then the latest goes.
        p.wanted.clear();
        p.position = 40.0;
        p.position_at = 21.0;
        p.update(&mut store, &open, 21.0);
        p.position = 41.0;
        p.position_at = 21.1;
        p.press(Button::Ok, false, &mut store, &open, 21.1);
        p.update(&mut store, &open, 21.1);
        assert!(p.wanted.is_empty(), "the first is under way");
        p.answer(&Ticket::MarkTime, &Ok(Arc::new(Data::Done)), &mut store);
        assert_eq!(p.wanted.len(), 1);
        assert_eq!(store.position(77, Some(1), Some(1)), 41);
    }

    #[test]
    fn held_seek_grows_and_jumps_on_release() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(
            &mut p,
            &mut store,
            details::MediaLinks {
                files: vec![File { quality: "720p".into(), hls4: "x.m3u8#2500".into(), ..Default::default() }],
                subtitles: vec![],
            },
            None,
        );
        let open = opener();
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        p.update(&mut store, &open, 0.0);
        assert!(p.duration > 2000.0);
        p.position = 100.0;
        p.position_at = 0.0;
        p.playing = false;
        p.press(Button::Right, false, &mut store, &open, 0.0);
        assert_eq!(p.hold.map(|h| h.target), Some(110.0));
        // 0.4 s delay, 50 s a second to 0.9 s, then faster and faster, and
        // every frame moves.
        let mut t = 0.0;
        while t < 2.0 {
            t += 1.0 / 60.0;
            let before = p.hold.unwrap().target;
            p.update(&mut store, &open, t);
            let step = p.hold.unwrap().target - before;
            assert!(if t < 0.4 { step == 0.0 } else { step > 0.0 && step < 15.0 }, "{t}: {step}");
        }
        // At full speed the time shown changes by five minutes at a time.
        assert_eq!(readable_time(3725.4, 2400.0), 3600.0);
        assert_eq!(readable_time(3725.4, 0.0), 3725.0);
        let target = p.hold.unwrap().target;
        assert!(target > 300.0 && target < 480.0, "{target}");
        p.release(Button::Right, &mut store, t);
        assert!(p.hold.is_none());
        assert_eq!(p.position, target);
        // A tap: 10 s back.
        p.press(Button::Left, false, &mut store, &open, t);
        p.release(Button::Left, &mut store, t);
        assert_eq!(p.position, target - 10.0);
    }

    #[test]
    fn the_end_goes_to_the_next_episode() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, series_request(), &mut store);
        p.resume_prompt = None;
        finish_preparing(
            &mut p,
            &mut store,
            details::MediaLinks {
                files: vec![File { quality: "720p".into(), hls4: "x.m3u8#100".into(), ..Default::default() }],
                subtitles: vec![],
            },
            None,
        );
        let open = opener();
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        p.update(&mut store, &open, 0.0);
        p.resume_prompt = None;
        // The countdown card 20 s before the end (proposal 8).
        p.position = 85.0;
        p.position_at = 1.0;
        p.update(&mut store, &open, 1.0);
        assert!(p.next_card.is_some());
        // "Watch now": the episode counts as seen to its end.
        assert_eq!(
            p.press(Button::Ok, false, &mut store, &open, 2.0),
            Outcome::Episode { season: Some(2), episode: 1 }
        );
        let end = p.duration as u32;
        assert!(end > 85 && p.wanted.iter().any(|(c, _)| matches!(c, Call::MarkTime { time, .. } if *time == end)));
        // CH+ also plays the next one, CH− the previous (proposal 11).
        assert_eq!(
            p.press(Button::ChannelDown, false, &mut store, &open, 3.0),
            Outcome::Episode { season: Some(1), episode: 1 }
        );
        // Cancel, then the end itself.
        p.next_card = Some((3.0, 1));
        assert_eq!(p.press(Button::Ok, false, &mut store, &open, 3.0), Outcome::None);
        p.event(Event::Ended, &mut store, 4.0);
        assert!(p.ended);
        let mut q = ready(details::tests::SERIES, series_request(), &mut store);
        q.next = Some((2, 1));
        assert_eq!(q.event(Event::Ended, &mut store, 1.0), Some(Outcome::Episode { season: Some(2), episode: 1 }));
    }

    #[test]
    fn a_panel_that_opens_under_the_pointer_keeps_its_cursor_until_the_pointer_moves() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, series_request(), &mut store);
        let open = opener();
        let links = details::MediaLinks {
            files: vec![File {
                quality: "1080p".into(),
                hls: "https://c/1/master-v1a1.m3u8".into(),
                ..Default::default()
            }],
            subtitles: Vec::new(),
        };
        finish_preparing(&mut p, &mut store, links, None);
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        // The pointer has been all over the screen; a click opens the row.
        p.pointer_moved(200.0, 300.0, 1.0);
        p.pointer_moved(1700.0, 1000.0, 1.1);
        p.press(Button::Blue, false, &mut store, &open, 1.2);
        let current = p.episodes_focus;
        assert_eq!((p.panel, p.follow), (Panel::Episodes, Follow::Place));
        // The hand's tremor over the first tile changes nothing, and a click
        // there would choose the line with the cursor.
        p.pointer_moved(1702.0, 1001.0, 1.3);
        p.pointer_moved(1710.0, 990.0, 1.4);
        p.point_line(0);
        assert_eq!((p.episodes_focus, p.follow), (current, Follow::Place));
        // Moved for good: the cursor goes there, and the row stands.
        p.pointer_moved(1760.0, 990.0, 1.5);
        p.point_line(0);
        assert_eq!((p.episodes_focus.1, p.follow), (0, Follow::Pointer));
        // A key goes on from there; the row runs only as far as it must.
        p.press(Button::Right, false, &mut store, &open, 2.0);
        assert_eq!((p.episodes_focus.1, p.follow), (1, Follow::Sight));
        p.point_line(0);
        assert_eq!(p.episodes_focus.1, 1, "the pointer has to move again");
        // The wheel leads too.
        p.wheel(1, 3.0);
        p.pointer_moved(1760.0, 992.0, 3.1);
        p.point_line(2);
        assert_eq!(p.episodes_focus.1, 0);
    }

    #[test]
    fn panels_choose_quality_voice_and_subtitles() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, PlayRequest { episode: Some(1), ..series_request() }, &mut store);
        let links = details::MediaLinks {
            files: vec![
                File { quality: "1080p".into(), hls: "https://c/1080/master-v1a1.m3u8".into(), ..Default::default() },
                File { quality: "720p".into(), hls: "https://c/720/master-v1a1.m3u8".into(), ..Default::default() },
            ],
            subtitles: vec![
                Subtitle { lang: "eng".into(), url: "https://s/e.srt".into(), ..Default::default() },
                Subtitle { lang: "rus".into(), url: "https://s/r.srt".into(), ..Default::default() },
            ],
        };
        finish_preparing(&mut p, &mut store, links, None);
        let open = opener();
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        // Red: a list of qualities; Down, OK: 720p from the same place.
        p.press(Button::Red, false, &mut store, &open, 1.0);
        assert_eq!((p.panel, p.quality_focus), (Panel::Quality, 0));
        p.press(Button::Up, false, &mut store, &open, 1.1);
        p.press(Button::Down, false, &mut store, &open, 1.1);
        p.press(Button::Ok, false, &mut store, &open, 1.2);
        assert_eq!(p.panel, Panel::None);
        assert_eq!(p.playback.url, "https://c/720/master-v1a1.m3u8");
        assert_eq!(store.quality(77), Some("720p"), "remembered (proposal 9)");
        // Green: the cursor moves to voice 2, which waits for OK; then by
        // address.
        p.update(&mut store, &open, 1.3);
        p.press(Button::Green, false, &mut store, &open, 2.0);
        p.press(Button::Down, false, &mut store, &open, 2.0);
        p.update(&mut store, &open, 2.6);
        assert_eq!((p.playback.audio, p.audio_focus, p.shown_audio()), (0, 1, 0), "not before OK");
        p.press(Button::Ok, false, &mut store, &open, 2.7);
        assert_eq!(p.panel, Panel::None);
        assert_eq!(p.playback.url, "https://c/720/master-v1a2.m3u8");
        assert_eq!(store.audio(77).map(|a| a.id), Some(10));
        // Yellow: Russian first in the list, then English; OK closes.
        p.press(Button::Yellow, false, &mut store, &open, 3.0);
        p.press(Button::Down, false, &mut store, &open, 3.0);
        p.press(Button::Ok, false, &mut store, &open, 3.1);
        p.update(&mut store, &open, 3.2);
        assert_eq!(p.playback.subtitle, Some(0));
        assert_eq!(details::subtitle_name(&p.playback.subtitles[0]), "Русский");
        assert!(p.wanted.iter().any(|(_, t)| *t == Ticket::Subtitles { url: "https://s/r.srt".into() }));
        assert_eq!(store.subtitles(77), Some(&SubtitleChoice::Lang { lang: "rus".into(), forced: false }));
        // The size and background lines (proposal 10): passing English on
        // the way does not choose it.
        p.press(Button::Yellow, false, &mut store, &open, 4.0);
        p.press(Button::Down, false, &mut store, &open, 4.0);
        p.press(Button::Down, false, &mut store, &open, 4.0);
        p.press(Button::Right, false, &mut store, &open, 4.0);
        assert_eq!((p.subtitle_size, p.panel), (2, Panel::Subtitles));
        for (b, size) in [(Button::Right, 0), (Button::Left, 2), (Button::Ok, 0), (Button::Left, 2)] {
            p.press(b, false, &mut store, &open, 4.0);
            assert_eq!(p.subtitle_size, size, "{b:?}");
        }
        p.press(Button::Down, false, &mut store, &open, 4.0);
        p.press(Button::Ok, false, &mut store, &open, 4.0);
        assert!(!p.subtitle_background);
        p.press(Button::Down, false, &mut store, &open, 4.0);
        assert_eq!((p.cursor(Panel::Subtitles), p.panel), (4, Panel::Subtitles), "the last line");
        p.update(&mut store, &open, 5.0);
        assert_eq!(p.playback.subtitle, Some(0), "the track stays");
        // The next playback remembers the subtitles (proposal 9).
        let mut q = ready(details::tests::SERIES, PlayRequest { episode: Some(1), ..series_request() }, &mut store);
        finish_preparing(
            &mut q,
            &mut store,
            details::MediaLinks {
                files: vec![File {
                    quality: "720p".into(),
                    hls: "https://c/720/master-v1a1.m3u8".into(),
                    ..Default::default()
                }],
                subtitles: vec![
                    Subtitle { lang: "eng".into(), url: "u1".into(), ..Default::default() },
                    Subtitle { lang: "rus".into(), url: "u2".into(), ..Default::default() },
                ],
            },
            None,
        );
        assert_eq!(q.playback.subtitle, Some(0));
        assert_eq!(q.playback.url, "https://c/720/master-v1a2.m3u8", "the voice too");
        assert_eq!((q.subtitle_size, q.subtitle_background), (2, false));
    }

    #[test]
    fn many_voices_stand_in_two_columns() {
        let few = Lines::of(10);
        assert_eq!((few.rows, few.columns(), few.place(9)), (10, 1, (9, 0)));
        let many = Lines::of(27);
        assert_eq!((many.rows, many.columns()), (14, 2));
        assert_eq!((many.place(13), many.place(14), many.place(26)), ((13, 0), (0, 1), (12, 1)));
        let go = |at, b| many.step(at, b, 27);
        // Up and down through both columns, left and right between them.
        assert_eq!(
            (go(13, Button::Down), go(14, Button::Up), go(26, Button::Down), go(0, Button::Up)),
            (14, 13, 26, 0)
        );
        assert_eq!((go(3, Button::Right), go(17, Button::Left), go(13, Button::Right)), (17, 3, 26));
        assert_eq!((go(3, Button::Left), go(17, Button::Right)), (3, 17));
        assert_eq!((go(3, Button::ChannelDown), go(20, Button::ChannelDown), go(3, Button::ChannelUp)), (17, 26, 0));
        // One column has no other; lines below the columns are reached down.
        assert_eq!((few.step(3, Button::Right, 12), few.step(9, Button::Down, 12)), (3, 10));
        assert_eq!((few.step(11, Button::Down, 12), few.step(10, Button::Left, 12)), (11, 10));
        assert_eq!(Lines::of(0).step(0, Button::Down, 0), 0);
    }

    #[test]
    fn errors_offer_what_can_be_done() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, series_request(), &mut store);
        finish_preparing(
            &mut p,
            &mut store,
            details::MediaLinks {
                files: vec![
                    File { quality: "1080p".into(), hls4: "a.m3u8".into(), ..Default::default() },
                    File { quality: "720p".into(), hls4: "b.m3u8".into(), ..Default::default() },
                ],
                subtitles: vec![],
            },
            None,
        );
        let open = opener();
        p.attach("w", &open, 0.0);
        p.event(Event::Error("100: Playing error at https://cdn/x".into()), &mut store, 1.0);
        looked(&mut p, &mut store, Way::Open, 1.1);
        assert_eq!(p.phase, Phase::Failed(Problem::Unplayable));
        assert!(p.log.iter().all(|l| !l.contains("://")), "{:?}", p.log);
        assert_eq!(p.error_actions(Problem::Unplayable), [ErrorAction::Retry, ErrorAction::Quality, ErrorAction::Back]);
        p.press(Button::Ok, false, &mut store, &open, 2.0);
        assert_eq!(p.phase, Phase::Loading);
        // No stream at all: only Back.
        let mut q = ready(details::tests::SERIES, series_request(), &mut store);
        finish_preparing(&mut q, &mut store, details::MediaLinks::default(), None);
        assert_eq!(q.phase, Phase::Failed(Problem::NoStream));
        assert_eq!(q.press(Button::Ok, false, &mut store, &open, 1.0), Outcome::Close);
    }

    #[test]
    fn times_of_the_old_place_do_not_count_after_a_seek() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        let file = File { quality: "720p".into(), hls4: "b.m3u8".into(), ..Default::default() };
        finish_preparing(&mut p, &mut store, details::MediaLinks { files: vec![file], subtitles: vec![] }, None);
        p.playback.start = 600;
        let open = opener();
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        assert!(p.started);
        // It starts at its beginning and goes to the place asked for.
        p.event(Event::Time(40), &mut store, 0.1);
        assert_eq!(p.time(0.1).round(), 600.0, "no 0:00 for a moment");
        p.event(Event::SeekDone, &mut store, 0.4);
        p.event(Event::Time(599_800), &mut store, 0.5);
        assert_eq!(p.time(0.5).round(), 600.0);
        p.event(Event::Time(20_000), &mut store, 1.0);
        assert_eq!(p.time(1.0).round(), 20.0, "then the server is right");
        // A server that does not say that it is there.
        p.seek_to(900.0, 2.0);
        p.event(Event::Time(21_000), &mut store, 2.5);
        assert_eq!(p.position, 900.0);
        p.event(Event::Time(22_000), &mut store, 5.5);
        assert_eq!(p.position, 22.0);
    }

    #[test]
    fn a_film_works_once_half_a_minute_of_it_was_shown() {
        let mut store = Store::open(None);
        let open = opener();
        let mut film = ready(details::tests::SERIES, fresh_request(), &mut store);
        let file = File { quality: "720p".into(), hls4: "b.m3u8".into(), ..Default::default() };
        finish_preparing(&mut film, &mut store, details::MediaLinks { files: vec![file], subtitles: vec![] }, None);
        let trailer = Player::trailer("https://t/x.mp4".into(), "T".into(), 0.0, &store);
        for (mut p, a_film) in [(film, true), (trailer, false)] {
            p.attach("w", &open, 0.0);
            p.update(&mut store, &open, 0.0);
            assert!(p.playing);
            // The time told twice a second for `long` seconds, from `at` on.
            let mut told = |p: &mut Player, now: f64, at: f64, long: f64, pace: f64| {
                for i in 0..=(long * 2.0) as i64 {
                    let gone = i as f64 / 2.0;
                    p.event(Event::Time(((at + gone * pace) * 1000.0) as i64), &mut store, now + gone);
                }
            };
            told(&mut p, 0.0, 0.0, 20.0, 1.0);
            // A jump ahead is not shown, nor is a time that stands still.
            told(&mut p, 21.0, 500.0, 5.0, 1.0);
            told(&mut p, 27.0, 505.0, 60.0, 0.0);
            assert!(!p.works(), "25 s: {}", p.shown);
            told(&mut p, 88.0, 505.0, 6.0, 1.0);
            assert_eq!(p.works(), a_film, "31 s: {}", p.shown);
        }
    }

    /// Another app may get the decoder while this one is in the background.
    #[test]
    fn a_film_waits_for_the_app_to_come_back() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        let file = File { quality: "720p".into(), hls4: "b.m3u8".into(), ..Default::default() };
        finish_preparing(&mut p, &mut store, details::MediaLinks { files: vec![file], subtitles: vec![] }, None);
        let open = opener();
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        p.event(Event::Time(600_000), &mut store, 10.0);
        assert!(p.playing);
        p.hidden(&mut store, 10.0);
        assert!(!p.playing);
        p.update(&mut store, &open, 11.0);
        p.event(Event::Error("VDEC resource is released by policy action".into()), &mut store, 23.0);
        assert_eq!(p.phase, Phase::Loading, "no error to read");
        p.update(&mut store, &open, 25.0);
        assert!(p.stream.is_none(), "not while it is away");
        p.returned(60.0);
        p.update(&mut store, &open, 60.1);
        assert!(p.stream.is_none(), "the other app lets it go first");
        p.update(&mut store, &open, 61.0);
        assert!(p.stream.is_some() && p.phase == Phase::Loading);
        p.update(&mut store, &open, 62.0);
        p.update(&mut store, &open, 62.1);
        assert_eq!((&p.phase, p.playing, p.time(62.1)), (&Phase::Playing, false, 600.0));
        p.press(Button::Play, false, &mut store, &open, 63.0);
        p.update(&mut store, &open, 63.1);
        assert!(p.playing);
        // A key while it loads again: it plays on.
        p.hidden(&mut store, 70.0);
        p.event(Event::Error("released by policy action".into()), &mut store, 71.0);
        p.returned(72.0);
        p.update(&mut store, &open, 73.0);
        assert_eq!(p.phase, Phase::Loading);
        p.press(Button::Play, false, &mut store, &open, 73.5);
        p.update(&mut store, &open, 74.0);
        assert!(p.playing);
    }

    /// The TV may give the decoder back only after a while: the app asks
    /// again, but not for ever.
    #[test]
    fn a_decoder_that_is_refused_is_asked_for_again() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        let file = File { quality: "720p".into(), hls4: "b.m3u8".into(), ..Default::default() };
        finish_preparing(&mut p, &mut store, details::MediaLinks { files: vec![file], subtitles: vec![] }, None);
        let open = opener();
        let refused = || Event::Error("VDEC resource is released by policy action".into());
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        p.event(Event::Time(600_000), &mut store, 10.0);
        // Taken in front: it goes on by itself where it was.
        p.event(refused(), &mut store, 10.0);
        let mut now = 10.0;
        for time in 1..TAKE_TRIES {
            assert_eq!(p.phase, Phase::Loading, "time {time}");
            p.update(&mut store, &open, now + 0.5);
            assert!(p.stream.is_none(), "not at once");
            now += TAKE_AGAIN + 0.3;
            p.update(&mut store, &open, now);
            assert!(p.stream.is_some());
            if time == 2 {
                p.update(&mut store, &open, now + 0.1);
                assert!(p.playing && p.playback.start == 600, "it plays on");
                p.event(Event::SeekDone, &mut store, now + 0.2);
                p.event(Event::Time(610_000), &mut store, now + 0.2);
            }
            p.event(refused(), &mut store, now + 0.2);
        }
        for _ in 0..TAKE_TRIES {
            now += TAKE_AGAIN + 0.3;
            p.update(&mut store, &open, now);
            if p.stream.is_some() {
                p.event(refused(), &mut store, now);
            }
        }
        assert_eq!(p.phase, Phase::Failed(Problem::Unplayable));
        assert_eq!(p.playback.start, 610, "«Retry» goes on from there");
    }

    /// Left while the film was still loading, it does not start talking over
    /// another app.
    #[test]
    fn a_film_that_loads_in_the_background_stands() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        let file = File { quality: "720p".into(), hls4: "b.m3u8".into(), ..Default::default() };
        finish_preparing(&mut p, &mut store, details::MediaLinks { files: vec![file], subtitles: vec![] }, None);
        let open = opener();
        p.attach("w", &open, 0.0);
        p.hidden(&mut store, 0.5);
        p.update(&mut store, &open, 2.0);
        assert!(!p.playing && p.controls);
    }

    #[test]
    fn a_trailer_plays_its_address_without_progress() {
        let store_dir = None;
        let mut store = Store::open(store_dir);
        let mut p = Player::trailer("https://t/x.mp4".into(), "T".into(), 0.0, &store);
        assert!(p.wanted.is_empty());
        let open = opener();
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        assert_eq!(p.phase, Phase::Playing);
        p.press(Button::Back, false, &mut store, &open, 1.0);
        assert!(p.wanted.is_empty(), "no marktime for a trailer");
        assert_eq!(stream_kind("https://t/x.mp4"), "file");
    }

    /// Streams that say what the test tells them, and what they were asked
    /// for: the addresses and the places.
    #[derive(Clone, Default)]
    struct Told(std::rc::Rc<std::cell::RefCell<Heard>>);
    type Heard = (Vec<String>, Vec<Event>, Vec<i64>);

    impl Stream for Told {
        fn play(&mut self) {}
        fn pause(&mut self) {}
        fn seek(&mut self, ms: i64) {
            self.0.borrow_mut().2.push(ms / 1000);
        }
        fn select_audio(&mut self, _index: usize) {}
        fn poll(&mut self) -> Vec<Event> {
            std::mem::take(&mut self.0.borrow_mut().1)
        }
        fn unload(&mut self) {}
        fn released(&mut self) -> bool {
            true
        }
    }

    impl Told {
        fn opener(&self) -> Box<Opener> {
            let told = self.clone();
            Box::new(move |uri: &str, _w: &str| {
                told.0.borrow_mut().0.push(uri.to_owned());
                Ok(Box::new(told.clone()) as Box<dyn Stream>)
            })
        }
        fn says(&self, e: Event) {
            self.0.borrow_mut().1.push(e);
        }
        fn asked(&self) -> Vec<String> {
            self.0.borrow().0.clone()
        }
        fn sought(&self) -> Vec<i64> {
            std::mem::take(&mut self.0.borrow_mut().2)
        }
    }

    /// The two qualities of an episode, with classic HLS on server `at`.
    fn links_at(at: &str) -> details::MediaLinks {
        let file =
            |q: &str| File { quality: q.into(), hls: format!("https://{at}/{q}/master-v1a1.m3u8"), ..File::default() };
        details::MediaLinks { files: vec![file("1080p"), file("720p")], subtitles: vec![] }
    }

    fn new_links(p: &mut Player, store: &mut Store, links: Result<details::MediaLinks, crate::api::Failure>) {
        let ticket = Ticket::MediaLinks { media_id: p.media_id().unwrap().to_owned() };
        p.answer(&ticket, &links.map(|l| Arc::new(Data::MediaLinks(l))), store);
    }

    /// An LG C6 with webOS 11.2 in Russia, 23 Dec 2026: the stream's server
    /// answered 403.
    #[test]
    fn a_refused_address_is_asked_for_anew() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(&mut p, &mut store, links_at("old"), None);
        let told = Told::default();
        let open = told.opener();
        p.attach("w", &open, 0.0);
        p.wanted.clear();
        let refusal = || {
            told.says(Event::Refused(Some(403)));
            told.says(Event::Error("Playing error".into()));
            told.says(Event::Error("AV Type Not Founded".into()));
        };
        refusal();
        p.update(&mut store, &open, 0.8);
        let media_id = p.media_id().unwrap().to_owned();
        assert_eq!(p.phase, Phase::Loading, "{:?}", p.log);
        let old = "https://old/1080p/master-v1a1.m3u8";
        assert_eq!(
            p.wanted,
            [
                (Call::Standing, Ticket::Standing),
                (Call::Look(old.into(), ASKING.0), Ticket::Look(p.look)),
                (Call::FreshLinks(media_id.clone()), Ticket::MediaLinks { media_id }),
            ]
        );
        p.update(&mut store, &open, 0.9);
        assert_eq!(told.asked(), [old], "the old address is left alone");
        new_links(&mut p, &mut store, Ok(links_at("new")));
        p.update(&mut store, &open, 1.0);
        assert_eq!(told.asked()[1..], ["https://new/1080p/master-v1a1.m3u8"]);
        told.says(Event::Playing);
        p.update(&mut store, &open, 2.0);
        assert!(p.phase == Phase::Playing && p.playing && p.trouble.is_none());
        // A long pause later the address holds no more: the film goes on
        // where it stood, as it was, with the same quality.
        p.playback.quality = Some("720p".into());
        p.event(Event::Duration(2_400_000), &mut store, 2.0);
        p.event(Event::Time(700_000), &mut store, 2.0);
        refusal();
        p.update(&mut store, &open, 9000.0);
        new_links(&mut p, &mut store, Ok(links_at("newer")));
        p.update(&mut store, &open, 9000.2);
        assert_eq!(told.asked()[2..], ["https://newer/720p/master-v1a1.m3u8"]);
        assert_eq!(p.playback.start, 701);
        // Refused again at once: it is told, to the owner as well.
        p.trouble = None;
        refusal();
        p.update(&mut store, &open, 9001.0);
        assert_eq!(p.phase, Phase::Failed(Problem::Refused(Some(403))));
        assert_eq!(p.trouble.as_deref(), Some("the stream's server refused: HTTP 403"));
        assert_eq!(p.error_actions(Problem::Refused(Some(403))), [ErrorAction::Retry, ErrorAction::Back]);
        assert!(p.log.iter().all(|l| !l.contains("://")), "{:?}", p.log);
    }

    /// The app's own look at the stream is back, and the next frame comes.
    fn looked(p: &mut Player, store: &mut Store, way: Way, now: f64) {
        look_back(p, store, way);
        p.update(store, &|_, _| Err("nothing to open yet".into()), now);
    }

    /// The last look is back.
    fn look_back(p: &mut Player, store: &mut Store, way: Way) {
        let is_look = |t: &Ticket| matches!(t, Ticket::Look(_));
        let ticket = p.wanted.iter().rev().map(|(_, t)| t).find(|t| is_look(t)).cloned();
        let ticket = ticket.unwrap_or_else(|| panic!("no look: {:?}", p.wanted));
        p.wanted.retain(|(_, t)| !is_look(t));
        let seen = crate::live::Seen { way, domains: vec!["cdn.net".into(), "service-kp.com".into()] };
        p.answer(&ticket, &Ok(Arc::new(Data::Look(seen))), store);
    }

    /// The streams whose insides are asked for.
    fn looked_into(p: &Player) -> Vec<&str> {
        let inside = p.wanted.iter().filter(|(_, t)| *t == Ticket::Inside);
        inside.map(|(call, _)| if let Call::Inside(url) = call { url.as_str() } else { panic!("{call:?}") }).collect()
    }

    /// webOS 5 says "Media Not Found" to a 404 and "Playing error" to much
    /// else: why, is the app's to find.
    #[test]
    fn why_a_stream_does_not_play_is_found_by_the_app_itself() {
        let refused = |status| Problem::Refused(status);
        for (said, way, problem) in [
            (Event::Refused(None), Way::Refused(Some(404)), refused(Some(404))),
            (Event::Refused(None), Way::Open, Problem::Unplayable),
            (Event::Error("Playing error".into()), Way::Refused(Some(403)), refused(Some(403))),
            (Event::Error("Playing error".into()), Way::Refused(None), refused(None)),
        ] {
            let mut store = Store::open(None);
            let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
            finish_preparing(&mut p, &mut store, links_at("old"), None);
            let told = Told::default();
            let open = told.opener();
            p.attach("w", &open, 0.0);
            told.says(said.clone());
            told.says(Event::Error("AV Type Not Founded".into()));
            p.update(&mut store, &open, 0.6);
            assert_eq!(p.phase, Phase::Loading);
            looked(&mut p, &mut store, Way::Refused(Some(500)), 0.8);
            assert!(p.anew && p.phase == Phase::Loading, "new addresses first");
            new_links(&mut p, &mut store, Ok(links_at("new")));
            p.update(&mut store, &open, 1.0);
            assert_eq!(told.asked().len(), 2);
            // Refused again: the page tells what the app found this time.
            told.says(said);
            p.update(&mut store, &open, 1.6);
            assert_eq!(p.phase, Phase::Loading);
            looked(&mut p, &mut store, way, 1.9);
            assert_eq!(p.phase, Phase::Failed(problem), "{:?}", p.log);
            assert_eq!(p.video_domains(), ["cdn.net"], "KinoPub's own is not told");
            assert!(p.trouble.take().is_some());
            // What the TV does not play is looked into for that error; what
            // a server refuses is not there to look into.
            let new = "https://new/1080p/master-v1a1.m3u8";
            let inside: &[&str] = if problem == Problem::Unplayable { &[new] } else { &[] };
            assert_eq!(looked_into(&p), inside);
            let actions = p.error_actions(problem);
            assert_eq!(actions.contains(&ErrorAction::Quality), problem != refused(Some(403)));
        }
    }

    #[test]
    fn a_film_that_cannot_play_is_told_soon_and_one_that_broke_off_goes_on() {
        let mut store = Store::open(None);
        let told = Told::default();
        let open = told.opener();
        let error = || told.says(Event::Error("Playing error".into()));
        // Everything is there: the TV cannot play it. Nobody answers: another
        // server may.
        for (way, problem) in [(Way::Open, Problem::Unplayable), (Way::Cut, Problem::Silent)] {
            let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
            finish_preparing(&mut p, &mut store, links_at("c"), None);
            p.attach("w", &open, 0.0);
            error();
            p.update(&mut store, &open, 1.0);
            looked(&mut p, &mut store, way, 1.3);
            assert_eq!(p.phase, Phase::Failed(problem));
            assert!(p.trouble.is_some());
        }
        // The look does not come back.
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(&mut p, &mut store, links_at("c"), None);
        // On a TV that is new to this server it began with the stream.
        p.attach("w", &open, 0.0);
        error();
        p.update(&mut store, &open, 1.0);
        p.update(&mut store, &open, LOOK_FOR.0 - 0.1);
        assert_eq!(p.phase, Phase::Loading);
        p.update(&mut store, &open, LOOK_FOR.0 + 0.1);
        assert_eq!(p.phase, Phase::Failed(Problem::Silent));

        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(&mut p, &mut store, links_at("c"), None);
        let begun = told.asked().len();
        p.attach("w", &open, 0.0);
        told.says(Event::Playing);
        p.update(&mut store, &open, 1.0);
        p.event(Event::Duration(2_400_000), &mut store, 1.0);
        p.event(Event::Time(700_000), &mut store, 1.0);
        error();
        p.update(&mut store, &open, 1.0);
        looked(&mut p, &mut store, Way::Open, 1.2);
        new_links(&mut p, &mut store, Ok(links_at("d")));
        p.update(&mut store, &open, 1.3);
        assert_eq!(told.asked()[begun + 1..], ["https://d/1080p/master-v1a1.m3u8"]);
        assert_eq!((p.playback.start, p.pause_at_start), (700, false), "it plays on");
        told.says(Event::Playing);
        p.update(&mut store, &open, 2.0);
        // Again so soon: that is for the viewer to decide, and nobody else hears of it.
        error();
        p.update(&mut store, &open, 9.0);
        looked(&mut p, &mut store, Way::Open, 9.2);
        assert_eq!(p.phase, Phase::Failed(Problem::Unplayable));
        assert!(p.trouble.is_none());
    }

    #[test]
    fn a_stream_that_does_not_come_is_looked_for() {
        // A TV that is new to this server.
        let mut store = Store::open(None);
        let told = Told::default();
        let open = told.opener();
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(&mut p, &mut store, links_at("c"), None);
        p.wanted.clear();
        p.attach("w", &open, 0.0);
        assert!(matches!(p.wanted[..], [(Call::Look(..), _)]), "at once: {:?}", p.wanted);
        // The media server has its time, whatever the app finds.
        look_back(&mut p, &mut store, Way::Cut);
        p.update(&mut store, &open, LOOK_AFTER - 0.1);
        assert!(p.phase == Phase::Loading && p.stream.is_some());
        // Nobody answers: the page says so, and the owner hears of it.
        p.update(&mut store, &open, LOOK_AFTER + 0.1);
        assert_eq!(p.phase, Phase::Failed(Problem::Silent));
        assert!(p.stream.is_none() && p.trouble.is_some());
        assert_eq!(p.error_actions(Problem::Silent), [ErrorAction::Retry, ErrorAction::Back]);
        // One that the server has given films to.
        store.set_gives("");
        let started = |store: &mut Store| {
            let mut p = begun(store, &open, LOOK_AFTER - 0.1);
            assert!(p.wanted.is_empty(), "not yet");
            p.update(store, &open, LOOK_AFTER + 0.1);
            assert_eq!(p.phase, Phase::Loading);
            p
        };
        // Refused, new addresses are asked for.
        let mut p = started(&mut store);
        looked(&mut p, &mut store, Way::Refused(Some(403)), 9.0);
        assert!(p.anew && p.phase == Phase::Loading);
        // It is there, only slow: it is waited for, and plays.
        let mut p = started(&mut store);
        looked(&mut p, &mut store, Way::Open, 9.0);
        p.update(&mut store, &open, 30.0);
        assert!(p.phase == Phase::Loading && p.stream.is_some() && p.wanted.is_empty());
        told.says(Event::Playing);
        p.update(&mut store, &open, 31.0);
        assert_eq!(p.phase, Phase::Playing);
    }

    /// An episode whose stream was asked for at 0, and nothing came until
    /// `now`.
    fn begun(store: &mut Store, open: &Opener, now: f64) -> Player {
        let mut p = ready(details::tests::SERIES, fresh_request(), store);
        finish_preparing(&mut p, store, links_at("nl"), None);
        p.attach("w", open, 0.0);
        p.wanted.clear();
        p.update(store, open, now);
        p
    }

    /// A viewer's LG 75UN81006LB, 26 Dec 2026: the server that has given
    /// films to the TV does not answer for a moment, and is there half a
    /// minute later.
    #[test]
    fn a_server_that_gives_video_as_a_rule_is_asked_once_more() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        store.set_gives("");
        for late in [false, true] {
            let mut p = begun(&mut store, &open, LOOK_AFTER + 0.1);
            p.device = Some(servers());
            let first = p.look;
            // No answer to the look is one, too.
            let t = if late { LOOK_AFTER + 0.2 + LOOK_FOR.0 } else { 7.0 };
            if late {
                p.update(&mut store, &open, t);
            } else {
                look_back(&mut p, &mut store, Way::Cut);
                p.update(&mut store, &open, t);
            }
            assert!(p.phase == Phase::Loading && p.anew && p.once_more() && p.shows(), "{:?}", p.log);
            assert!(p.trying().is_none() && !p.wanted.iter().any(|(_, t)| *t == Ticket::Server));
            new_links(&mut p, &mut store, Ok(links_at("nl2")));
            p.update(&mut store, &open, t + 1.0);
            assert_eq!(told.asked().last().unwrap(), "https://nl2/1080p/master-v1a1.m3u8");
            assert!(p.once_more() && p.look != first && p.look != 0, "looked at from its start");
            // The first look comes back only now: it was of the old stream.
            let seen = crate::live::Seen { way: Way::Cut, domains: vec![] };
            p.answer(&Ticket::Look(first), &Ok(Arc::new(Data::Look(seen))), &mut store);
            assert_eq!(p.way, None);
            if late {
                // Again nothing: now the others are asked.
                p.update(&mut store, &open, t + 1.1 + LOOK_FOR.0);
                assert_eq!(p.trying().unwrap().label, "Россия", "{:?}", p.log);
                assert!(!p.once_more());
            } else {
                told.says(Event::Playing);
                p.update(&mut store, &open, t + 3.0);
                assert!(p.phase == Phase::Playing && !p.once_more() && p.trouble.is_none());
            }
        }
    }

    /// The server goes silent in the middle of a film: it is asked once more,
    /// and the device is not moved to another one for that.
    #[test]
    fn a_film_that_breaks_off_is_asked_for_once_more_where_it_was() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        for back in [true, false] {
            let mut p = playing(&mut store, &told, false);
            p.device = Some(servers());
            told.says(Event::Error("Network Error".into()));
            p.update(&mut store, &open, 101.0);
            looked(&mut p, &mut store, Way::Cut, 107.0);
            assert!(p.phase == Phase::Loading && p.once_more(), "{:?}", p.log);
            new_links(&mut p, &mut store, Ok(links_at("nl")));
            p.update(&mut store, &open, 108.0);
            assert_eq!(
                (p.playback.start, told.asked().last().unwrap().as_str()),
                (101, "https://nl/1080p/master-v1a1.m3u8")
            );
            if back {
                told.says(Event::Playing);
                p.update(&mut store, &open, 110.0);
                assert!(p.phase == Phase::Playing && p.playing && p.trouble.is_none());
            } else {
                p.update(&mut store, &open, 108.1 + LOOK_FOR.0);
                assert_eq!(p.phase, Phase::Failed(Problem::Silent), "{:?}", p.log);
                assert!(p.trouble.is_none() && !p.wanted.iter().any(|(_, t)| *t == Ticket::Server));
                // «Retry» is a new start: then others are tried.
                p.press(Button::Ok, false, &mut store, &open, 130.0);
                new_links(&mut p, &mut store, Ok(links_at("nl")));
                p.update(&mut store, &open, 130.5);
                p.update(&mut store, &open, 131.0 + LOOK_AFTER);
                looked(&mut p, &mut store, Way::Cut, 131.5 + LOOK_AFTER);
                assert!(p.trying().is_some(), "{:?}", p.log);
            }
        }
    }

    /// The TV has shown that it can play the film: that it broke off says
    /// nothing of how it is packed.
    #[test]
    fn what_has_played_is_not_looked_into() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = playing(&mut store, &told, false);
        told.says(Event::Error("Playing error".into()));
        p.update(&mut store, &open, 101.0);
        looked(&mut p, &mut store, Way::Open, 101.3);
        new_links(&mut p, &mut store, Ok(links_at("nl2")));
        p.update(&mut store, &open, 101.5);
        told.says(Event::Error("Playing error".into()));
        p.update(&mut store, &open, 103.0);
        looked(&mut p, &mut store, Way::Open, 103.3);
        assert_eq!(p.phase, Phase::Failed(Problem::Unplayable), "{:?}", p.log);
        assert!(p.trouble.is_none() && looked_into(&p).is_empty());
    }

    /// The media server waited long, and all is there: its connection hung.
    #[test]
    fn a_connection_that_hung_is_made_once_more() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        store.set_gives("");
        let mut p = begun(&mut store, &open, LOOK_AFTER + 0.1);
        looked(&mut p, &mut store, Way::Open, 5.0);
        told.says(Event::Error("Network Error".into()));
        p.update(&mut store, &open, 20.2);
        looked(&mut p, &mut store, Way::Open, 20.6);
        assert!(p.anew && p.once_more(), "{:?}", p.log);
        new_links(&mut p, &mut store, Ok(links_at("nl2")));
        p.update(&mut store, &open, 21.0);
        told.says(Event::Playing);
        p.update(&mut store, &open, 22.0);
        assert_eq!(p.phase, Phase::Playing);
        // That of another voice as well: it is what the viewer wants.
        let mut p = playing(&mut store, &told, false);
        p.apply_audio(1, &mut store, &open, 100.0);
        told.says(Event::Error("Network Error".into()));
        p.update(&mut store, &open, 120.2);
        looked(&mut p, &mut store, Way::Open, 120.6);
        assert!(p.anew && p.once_more(), "{:?}", p.log);
        new_links(&mut p, &mut store, Ok(links_at("nl2")));
        p.update(&mut store, &open, 121.0);
        assert_eq!(told.asked().last().unwrap(), "https://nl2/1080p/master-v1a2.m3u8");
        told.says(Event::Playing);
        p.update(&mut store, &open, 122.0);
        assert!(p.phase == Phase::Playing && p.playback.audio == 1 && p.note.is_none());
        // One that the media server takes at once and cannot play is none.
        let mut p = begun(&mut store, &open, 0.1);
        told.says(Event::Error("Playing error".into()));
        p.update(&mut store, &open, 0.8);
        looked(&mut p, &mut store, Way::Open, 1.1);
        assert_eq!(p.phase, Phase::Failed(Problem::Unplayable));
    }

    /// The episode plays from its start, and it has gone on to 100 s.
    fn playing(store: &mut Store, told: &Told, careful: bool) -> Player {
        let open = told.opener();
        store.set_gives("");
        let mut p = begun(store, &open, 0.1);
        told.says(Event::Playing);
        told.says(Event::Duration(2_400_000));
        p.update(store, &open, 1.0);
        told.says(Event::Time(100_000));
        p.update(store, &open, 100.0);
        assert!(p.phase == Phase::Playing && p.playing);
        p.answer(&Ticket::MarkTime, &Ok(Arc::new(Data::Done)), store);
        p.careful = careful;
        p.wanted.clear();
        told.sought();
        p
    }

    /// The same TV a minute later: the film played, another voice was
    /// chosen, its stream did not come, and the film ended on the page.
    #[test]
    fn a_voice_that_does_not_come_gives_way_to_what_played() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let old = "https://nl/1080p/master-v1a1.m3u8";
        for what in ["silent", "refused", "not for this TV"] {
            let mut p = playing(&mut store, &told, false);
            let quality = what != "silent";
            if quality {
                p.select_quality("720p", &open, &mut store, 100.0);
                assert_eq!(store.quality(77), Some("720p"));
                assert_eq!(told.asked().last().unwrap(), "https://nl/720p/master-v1a1.m3u8");
            } else {
                p.apply_audio(1, &mut store, &open, 100.0);
                assert_eq!(store.audio(77).map(|a| a.id), Some(10));
                assert_eq!(told.asked().last().unwrap(), "https://nl/1080p/master-v1a2.m3u8");
            }
            assert!(p.wish.is_none() && p.phase == Phase::Loading, "at once where the network is good");
            let mut t = 101.0;
            match what {
                "silent" => {
                    p.update(&mut store, &open, 100.1 + LOOK_AFTER);
                    t = 100.2 + LOOK_AFTER + LOOK_FOR.0;
                    p.update(&mut store, &open, t);
                }
                "refused" => {
                    // Its address may hold no more: once more with a new one.
                    told.says(Event::Refused(Some(404)));
                    p.update(&mut store, &open, t);
                    new_links(&mut p, &mut store, Ok(links_at("nl")));
                    p.update(&mut store, &open, t + 0.1);
                    assert_eq!(told.asked().last().unwrap(), "https://nl/720p/master-v1a1.m3u8");
                    told.says(Event::Refused(Some(404)));
                    p.update(&mut store, &open, t + 0.5);
                }
                _ => {
                    told.says(Event::Error("Playing error".into()));
                    p.update(&mut store, &open, t);
                    look_back(&mut p, &mut store, Way::Open);
                    p.update(&mut store, &open, t + 0.3);
                }
            }
            assert_eq!(p.phase, Phase::Loading, "{what}: {:?}", p.log);
            assert!(p.trouble.take().is_some_and(|t| t.ends_with("what played before goes on")));
            let new = "https://nl/720p/master-v1a1.m3u8";
            let inside: &[&str] = if what == "not for this TV" { &[new] } else { &[] };
            assert_eq!(looked_into(&p), inside, "the one that does not play, not the one that did");
            p.update(&mut store, &open, t + 1.0);
            assert_eq!(told.asked().last().unwrap(), old, "{what}");
            assert_eq!((p.playback.start, p.playback.audio, p.playback.quality.as_deref()), (100, 0, Some("1080p")));
            // Nor is it remembered for the title.
            assert_eq!((store.audio(77), store.quality(77)), (None, None), "{what}");
            told.says(Event::Playing);
            p.update(&mut store, &open, t + 2.0);
            assert!(p.phase == Phase::Playing && told.sought() == [100]);
            let (Some(Note::Kept(wanted, kept)), None) = (p.shown_note(t + 2.0), p.shown_note(t + 2.1 + NOTE)) else {
                panic!("{what}: {:?}", p.note)
            };
            assert_eq!((wanted.audio, kept.audio), (usize::from(!quality), 0));
            assert_eq!(kept.quality.as_deref(), Some("1080p"));
            assert_eq!(wanted.quality.as_deref(), Some(if quality { "720p" } else { "1080p" }));
            // If that breaks off as well, the page tells of it: at once
            // where new addresses were asked for just now.
            p.wanted.clear();
            told.says(Event::Error("Playing error".into()));
            p.update(&mut store, &open, t + 3.0);
            looked(&mut p, &mut store, Way::Cut, t + 3.2);
            let problem = if what == "refused" {
                Problem::Silent
            } else {
                assert!(p.once_more(), "{what}: {:?}", p.log);
                new_links(&mut p, &mut store, Err(crate::api::Failure::Offline("no".into())));
                Problem::NoConnection
            };
            assert_eq!(p.phase, Phase::Failed(problem), "{what}");
        }
    }

    /// Where the network has its moments, the film goes on until the new
    /// stream is there to be had.
    #[test]
    fn on_a_poor_network_the_film_goes_on_until_the_new_voice_is_there() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        // A look that got through tells of such a network.
        store.set_gives("");
        let mut p = begun(&mut store, &open, LOOK_AFTER + 0.1);
        assert!(!p.careful);
        looked(&mut p, &mut store, Way::Open, 5.0);
        assert!(p.careful);
        let mut p = playing(&mut store, &told, true);
        let asked = told.asked().len();
        p.apply_audio(1, &mut store, &open, 100.0);
        p.update(&mut store, &open, 100.5);
        assert!(p.phase == Phase::Playing && p.shown_note(100.5).is_none());
        p.update(&mut store, &open, 101.0);
        assert!(matches!(p.shown_note(101.0), Some(Note::Coming(new, old)) if (new.audio, old.audio) == (1, 0)));
        // The first connection hung; the quality is chosen meanwhile.
        look_back(&mut p, &mut store, Way::Cut);
        p.update(&mut store, &open, 106.0);
        assert!(p.wanted.iter().any(|(_, t)| matches!(t, Ticket::Look(_))), "once more");
        p.select_quality("720p", &open, &mut store, 107.0);
        assert!(p.shown_note(107.0).is_some(), "the line stays up");
        assert_eq!((told.asked().len(), &p.phase), (asked, &Phase::Playing));
        // Paused, it stays so.
        p.press(Button::Ok, false, &mut store, &open, 107.5);
        look_back(&mut p, &mut store, Way::Open);
        p.update(&mut store, &open, 108.0);
        assert_eq!(told.asked()[asked..], ["https://nl/720p/master-v1a2.m3u8"]);
        told.says(Event::Playing);
        p.update(&mut store, &open, 109.0);
        assert!(p.phase == Phase::Playing && !p.playing && p.shown_note(109.0).is_none());
        assert_eq!((p.playback.audio, p.playback.quality.as_deref()), (1, Some("720p")));
        assert_eq!((store.audio(77).map(|a| a.id), store.quality(77)), (Some(10), Some("720p")));

        // It does not come: a line says so, and nothing else happens.
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = playing(&mut store, &told, true);
        let asked = told.asked().len();
        p.apply_audio(1, &mut store, &open, 100.0);
        look_back(&mut p, &mut store, Way::Cut);
        p.update(&mut store, &open, 106.0);
        p.update(&mut store, &open, 106.1 + LOOK_FOR.0);
        assert!(matches!(p.shown_note(120.0), Some(Note::Kept(..))), "{:?}", p.log);
        assert!(p.trouble.is_some() && p.wish.is_none() && store.audio(77).is_none());
        assert_eq!((told.asked().len(), &p.phase, p.playback.audio), (asked, &Phase::Playing, 0));
        // Chosen and taken back: nothing is waited for.
        p.apply_audio(1, &mut store, &open, 130.0);
        p.apply_audio(0, &mut store, &open, 131.0);
        assert!(p.wish.is_none() && p.shown_note(131.0).is_none());
        // The film stands: what is chosen is wanted now.
        p.buffering = true;
        p.select_quality("720p", &open, &mut store, 132.0);
        assert_eq!(told.asked()[asked..], ["https://nl/720p/master-v1a1.m3u8"]);
    }

    /// On that TV «right» was tapped 15 times in three seconds: each tap asked
    /// the media server for another place and KinoPub to remember it.
    #[test]
    fn quick_taps_are_one_jump() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = playing(&mut store, &told, false);
        let marks = |p: &Player| p.wanted.iter().filter(|(c, _)| matches!(c, Call::MarkTime { .. })).count();
        let mut t = 100.0;
        for n in 1..=17 {
            p.press(Button::Right, false, &mut store, &open, t);
            p.update(&mut store, &open, t + 0.05);
            p.release(Button::Right, &mut store, t + 0.1);
            // The old place is still told of.
            told.says(Event::Time(100_500));
            p.update(&mut store, &open, t + 0.15);
            assert!((p.time(t + 0.15) - 100.0 - 10.0 * n as f64).abs() < 3.0, "{n}: {}", p.time(t + 0.15));
            t += 0.215;
        }
        assert_eq!(told.sought(), [110], "the first goes at once");
        assert_eq!(marks(&p), 1);
        p.answer(&Ticket::MarkTime, &Ok(Arc::new(Data::Done)), &mut store);
        p.wanted.clear();
        p.update(&mut store, &open, t + TAPS_OVER);
        let place = told.sought();
        assert!(place.len() == 1 && (270..=273).contains(&place[0]), "{place:?}");
        assert_eq!(marks(&p), 1);
        assert_eq!(store.position(77, Some(1), Some(1)) as i64, place[0]);
        // Tapped at leisure, each goes at once.
        for at in [t + 2.0, t + 3.0] {
            p.press(Button::Left, false, &mut store, &open, at);
            p.release(Button::Left, &mut store, at + 0.1);
            assert_eq!(told.sought().len(), 1);
        }
    }

    #[test]
    fn subtitles_that_did_not_come_are_asked_for_again() {
        use crate::api::Failure;
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = playing(&mut store, &told, false);
        p.apply_subtitle(Some(0), &mut store);
        let asked = |p: &mut Player| {
            let calls = std::mem::take(&mut p.wanted);
            calls.into_iter().map(|(_, t)| t).find(|t| matches!(t, Ticket::Subtitles { .. }))
        };
        let ticket = asked(&mut p).unwrap();
        for n in 1..CUES_TRIES {
            let t = 100.0 + 10.0 * n as f64;
            p.answer(&ticket, &Err(Failure::Offline("timeout".into())), &mut store);
            p.update(&mut store, &open, t);
            assert!(asked(&mut p).is_none(), "not at once");
            p.update(&mut store, &open, t + CUES_AGAIN + 0.1);
            assert_eq!(asked(&mut p).as_ref(), Some(&ticket), "{n}");
        }
        p.answer(&ticket, &Err(Failure::Offline("timeout".into())), &mut store);
        p.update(&mut store, &open, 200.0);
        p.update(&mut store, &open, 210.0);
        assert!(asked(&mut p).is_none(), "enough is enough");
        // Chosen anew, or not there at all.
        p.apply_subtitle(None, &mut store);
        p.apply_subtitle(Some(0), &mut store);
        assert!(asked(&mut p).is_some());
        p.answer(&ticket, &Err(Failure::Http(404)), &mut store);
        p.update(&mut store, &open, 220.0);
        p.update(&mut store, &open, 230.0);
        assert!(asked(&mut p).is_none());
    }

    const NL: u64 = 8;

    /// A film that one server refuses, with new addresses as well; the
    /// device knows three servers and is set to the middle one.
    fn refused_by_one(told: &Told, store: &mut Store, status: u16, listed: bool) -> Player {
        let mut p = ready(details::tests::SERIES, fresh_request(), store);
        finish_preparing(&mut p, store, links_at("nl"), None);
        p.device = listed.then(servers);
        let open = told.opener();
        p.attach("w", &open, 0.0);
        p.wanted.clear();
        for at in [0.5, 1.0] {
            told.says(Event::Refused(Some(status)));
            p.update(store, &open, at);
            if at < 1.0 {
                new_links(&mut p, store, Ok(links_at("nl2")));
                p.update(store, &open, at + 0.2);
            }
        }
        p
    }

    fn servers() -> details::Device {
        let server = |id, label: &str| details::Choice { id, label: label.into(), selected: id == NL };
        let list = vec![server(7, "Германия"), server(NL, "Нидерланды"), server(9, "Россия")];
        details::Device { id: 42, server_location: list, ..Default::default() }
    }

    /// The server the device is being set to; its answer comes, and the next
    /// frame.
    fn set_to(p: &mut Player, store: &mut Store, open: &Opener, now: f64) -> u64 {
        let at = p.wanted.iter().position(|(_, t)| *t == Ticket::Server).expect("a server is being set");
        let (Call::DeviceSettings(42, json), _) = p.wanted.remove(at) else { panic!() };
        p.answer(&Ticket::Server, &Ok(Arc::new(Data::Done)), store);
        p.update(store, open, now);
        serde_json::from_str::<serde_json::Value>(&json).unwrap()["serverLocation"].as_u64().unwrap()
    }

    #[test]
    fn another_server_gives_the_film_and_is_kept() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = refused_by_one(&told, &mut store, 403, true);
        assert_eq!(p.phase, Phase::Loading);
        assert_eq!(p.trying().unwrap().label, "Россия", "the screen tells it");
        // The next one in the list, with addresses of its own.
        assert_eq!(set_to(&mut p, &mut store, &open, 1.2), 9);
        new_links(&mut p, &mut store, Ok(links_at("ru")));
        p.update(&mut store, &open, 1.5);
        assert_eq!(told.asked().last().unwrap(), "https://ru/1080p/master-v1a1.m3u8");
        told.says(Event::Playing);
        p.update(&mut store, &open, 2.0);
        p.update(&mut store, &open, 2.1);
        assert!(p.phase == Phase::Playing && p.trying().is_none());
        let moved = Note::Moved { from: "Нидерланды".into(), to: "Россия".into() };
        assert_eq!((p.shown_note(2.2), p.shown_note(2.2 + NOTE)), (Some(&moved), None));
        assert_eq!(
            p.trouble.as_deref(),
            Some("the stream's server refused: HTTP 403; another server gives it: Россия")
        );
        assert!(!p.wanted.iter().any(|(_, t)| *t == Ticket::Server), "it stays");
        p.put_the_server_back();
        assert!(!p.wanted.iter().any(|(_, t)| *t == Ticket::Server), "at the end as well");
    }

    #[test]
    fn where_no_server_gives_the_film_the_first_is_set_again() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = refused_by_one(&told, &mut store, 403, true);
        for (server, now) in [(9, 2.0), (7, 4.0)] {
            assert_eq!(set_to(&mut p, &mut store, &open, now), server);
            new_links(&mut p, &mut store, Ok(links_at("other")));
            p.update(&mut store, &open, now + 0.2);
            // The second one says something else: the page tells of the first.
            told.says(Event::Refused(Some(if server == 9 { 403 } else { 410 })));
            p.update(&mut store, &open, now + 0.5);
        }
        assert_eq!(p.phase, Phase::Failed(Problem::Refused(Some(403))));
        assert!(p.tried_all_servers() && p.note.is_none());
        let (call, ticket) = p.wanted.iter().find(|(_, t)| *t == Ticket::Server).unwrap();
        assert_eq!((call, ticket), (&set_server(42, NL).0, &Ticket::Server));
        assert!(p.log.iter().all(|l| !l.contains("://")), "{:?}", p.log);
    }

    /// The change of the server may take a moment to come through.
    #[test]
    fn addresses_of_the_old_place_are_asked_for_again() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let at = |place: &str| {
            let mut links = links_at("cdn");
            links.files.iter_mut().for_each(|f| f.hls += &format!("?loc={place}"));
            links
        };
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(&mut p, &mut store, at("nl"), None);
        assert!(p.log.iter().any(|l| l.contains("server unknown, place nl")), "{:?}", p.log);
        p.device = Some(servers());
        p.attach("w", &open, 0.0);
        for at_time in [0.5, 1.0] {
            told.says(Event::Refused(Some(403)));
            p.update(&mut store, &open, at_time);
            new_links(&mut p, &mut store, Ok(at("nl")));
            p.update(&mut store, &open, at_time + 0.2);
        }
        assert_eq!(set_to(&mut p, &mut store, &open, 1.4), 9);
        let opened = told.asked().len();
        p.wanted.clear();
        new_links(&mut p, &mut store, Ok(at("nl")));
        p.update(&mut store, &open, 1.6);
        assert!(p.wanted.is_empty() && told.asked().len() == opened, "not at once: {:?}", p.wanted);
        p.update(&mut store, &open, 3.0);
        assert!(matches!(p.wanted[..], [(Call::FreshLinks(_), _)]), "{:?}", p.wanted);
        new_links(&mut p, &mut store, Ok(at("ru")));
        p.update(&mut store, &open, 3.1);
        assert!(told.asked().last().unwrap().ends_with("loc=ru"));
        // Where it never does, what comes is tried after a while.
        told.says(Event::Refused(Some(403)));
        p.update(&mut store, &open, 3.2);
        assert_eq!(set_to(&mut p, &mut store, &open, 3.4), 7);
        let opened = told.asked().len();
        for n in 0..4 {
            assert_eq!(told.asked().len(), opened, "{n}");
            new_links(&mut p, &mut store, Ok(at("ru")));
            p.update(&mut store, &open, 3.5 + 2.0 * n as f64);
            p.update(&mut store, &open, 5.3 + 2.0 * n as f64);
        }
        assert_eq!(told.asked().len(), opened + 1);
    }

    #[test]
    fn a_film_that_one_server_lacks_does_not_move_the_device() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = refused_by_one(&told, &mut store, 404, true);
        assert_eq!(set_to(&mut p, &mut store, &open, 1.2), 9);
        new_links(&mut p, &mut store, Ok(links_at("ru")));
        p.update(&mut store, &open, 1.5);
        told.says(Event::Playing);
        p.update(&mut store, &open, 2.0);
        p.update(&mut store, &open, 2.1);
        assert!(p.phase == Phase::Playing && p.note.is_none());
        assert_eq!(set_to(&mut p, &mut store, &open, 2.2), NL);
        assert_eq!(p.phase, Phase::Playing);
    }

    #[test]
    fn the_search_for_a_server_ends_well_whatever_comes() {
        let told = Told::default();
        let open = told.opener();
        // Closed in the middle: the device is set back.
        let mut store = Store::open(None);
        let mut p = refused_by_one(&told, &mut store, 403, true);
        assert_eq!(set_to(&mut p, &mut store, &open, 1.2), 9);
        p.put_the_server_back();
        assert_eq!(set_to(&mut p, &mut store, &open, 1.3), NL);
        // The list was done without at the start: it is asked for now.
        let mut p = refused_by_one(&told, &mut store, 403, false);
        assert!(p.phase == Phase::Loading && p.wanted.iter().any(|(_, t)| *t == Ticket::Device));
        p.answer(&Ticket::Device, &Ok(Arc::new(Data::Device(servers()))), &mut store);
        p.update(&mut store, &open, 1.4);
        assert_eq!(set_to(&mut p, &mut store, &open, 1.5), 9);
        // The new addresses do not come: the device is set back here too.
        let mut p = refused_by_one(&told, &mut store, 403, true);
        assert_eq!(set_to(&mut p, &mut store, &open, 1.2), 9);
        new_links(&mut p, &mut store, Err(crate::api::Failure::Http(500)));
        assert_eq!(p.phase, Phase::Failed(Problem::NoConnection));
        assert_eq!(set_to(&mut p, &mut store, &open, 1.4), NL);
        // It does not come, the server cannot be set, there is only one.
        let mut p = refused_by_one(&told, &mut store, 403, false);
        p.update(&mut store, &open, 1.1 + SERVER_PATIENCE);
        assert_eq!(p.phase, Phase::Failed(Problem::Refused(Some(403))));
        let mut p = refused_by_one(&told, &mut store, 403, true);
        p.answer(&Ticket::Server, &Err(crate::api::Failure::Http(500)), &mut store);
        p.update(&mut store, &open, 1.4);
        assert_eq!(p.phase, Phase::Failed(Problem::Refused(Some(403))));
        assert!(!p.tried_all_servers());
        let mut p = refused_by_one(&told, &mut store, 403, false);
        p.answer(&Ticket::Device, &Ok(Arc::new(Data::Device(details::Device::default()))), &mut store);
        p.update(&mut store, &open, 1.4);
        assert_eq!(p.phase, Phase::Failed(Problem::Refused(Some(403))));
        assert!(!p.tried_all_servers());
        assert!(!p.wanted.iter().any(|(_, t)| *t == Ticket::Server));
    }

    fn refused(told: &Told, p: &mut Player, store: &mut Store, now: f64) {
        told.says(Event::Refused(Some(403)));
        p.update(store, &told.opener(), now);
    }

    #[test]
    fn without_a_subscription_no_server_is_looked_for() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let stands = |p: &mut Player, store: &mut Store, active, devices| {
            let standing = Standing { active, devices: Some(devices) };
            p.answer(&Ticket::Standing, &Ok(Arc::new(Data::Standing(standing))), store);
        };
        let unpaid = Phase::Failed(Problem::Unpaid);
        // It is known by the second refusal.
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(&mut p, &mut store, links_at("old"), None);
        p.device = Some(servers());
        p.attach("w", &open, 0.0);
        refused(&told, &mut p, &mut store, 0.9);
        assert!(p.wanted.iter().any(|(_, t)| *t == Ticket::Standing));
        stands(&mut p, &mut store, Some(false), 1);
        new_links(&mut p, &mut store, Ok(links_at("new")));
        p.update(&mut store, &open, 1.0);
        refused(&told, &mut p, &mut store, 1.9);
        assert_eq!(p.phase, unpaid);
        assert!(p.trouble.is_none(), "nothing for the owner to mend");
        assert!(!p.wanted.iter().any(|(_, t)| *t == Ticket::Server));
        assert_eq!(p.error_actions(Problem::Unpaid), [ErrorAction::Retry, ErrorAction::Back]);
        // «Retry» asks again: it may have been renewed.
        p.wanted.clear();
        p.press(Button::Ok, false, &mut store, &open, 9.0);
        new_links(&mut p, &mut store, Ok(links_at("new")));
        p.update(&mut store, &open, 9.1);
        refused(&told, &mut p, &mut store, 10.0);
        assert!(p.phase == Phase::Loading && p.wanted.iter().any(|(_, t)| *t == Ticket::Standing));
        // It is told in the middle of the search, or after it.
        let mut p = refused_by_one(&told, &mut store, 403, true);
        assert_eq!(set_to(&mut p, &mut store, &open, 1.2), 9);
        stands(&mut p, &mut store, Some(false), 1);
        p.update(&mut store, &open, 1.3);
        assert_eq!(p.phase, unpaid);
        assert_eq!(set_to(&mut p, &mut store, &open, 1.4), NL);
        let mut p = refused_by_one(&told, &mut store, 403, true);
        p.answer(&Ticket::Server, &Err(crate::api::Failure::Http(500)), &mut store);
        p.update(&mut store, &open, 1.4);
        assert_eq!(p.phase, Phase::Failed(Problem::Refused(Some(403))));
        stands(&mut p, &mut store, None, 6);
        assert_eq!(p.phase, Phase::Failed(Problem::Refused(Some(403))));
        assert_eq!((p.crowded(), p.video_domains()), (Some(6), vec![]));
        stands(&mut p, &mut store, Some(false), 5);
        assert_eq!((&p.phase, p.crowded()), (&unpaid, None));
    }

    #[test]
    fn retry_asks_for_new_addresses() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        finish_preparing(&mut p, &mut store, links_at("old"), None);
        let told = Told::default();
        let open = told.opener();
        p.attach("w", &open, 0.0);
        told.says(Event::Error("100: Playing error".into()));
        p.update(&mut store, &open, 1.0);
        looked(&mut p, &mut store, Way::Open, 1.1);
        assert_eq!(p.phase, Phase::Failed(Problem::Unplayable));
        p.press(Button::Ok, false, &mut store, &open, 2.0);
        assert!(p.phase == Phase::Loading && p.anew);
        // They do not come: that is told, and may be tried again.
        new_links(&mut p, &mut store, Err(crate::api::Failure::Offline("no".into())));
        assert_eq!(p.phase, Phase::Failed(Problem::NoConnection));
        p.press(Button::Ok, false, &mut store, &open, 3.0);
        new_links(&mut p, &mut store, Ok(links_at("new")));
        // Not while another app is in front.
        p.hidden(&mut store, 3.1);
        p.update(&mut store, &open, 3.2);
        assert_eq!(told.asked().len(), 1);
        p.returned(4.0);
        p.update(&mut store, &open, 5.0);
        assert_eq!(told.asked()[1..], ["https://new/1080p/master-v1a1.m3u8"]);
    }

    /// A viewer's TV, 30 Dec 2026: the request for the addresses was lost,
    /// and the page said that KinoPub has no stream, with «Back» alone.
    #[test]
    fn addresses_that_did_not_come_are_not_a_missing_stream() {
        let mut store = Store::open(None);
        let without = |failure: Failure, store: &mut Store| {
            // An episode whose addresses are not in the title's details. The
            // place and the device's settings are not waited for.
            let mut p = ready(details::tests::SERIES, series_request(), store);
            new_links(&mut p, store, Err(failure));
            p
        };
        let p = without(Failure::Http(404), &mut store);
        assert_eq!(p.phase, Phase::Failed(Problem::NoStream), "KinoPub's own word");
        let lost = Phase::Failed(Problem::NoConnection);
        let p = without(Failure::Http(502), &mut store);
        let told = Some("the video's addresses did not come: HTTP 502");
        assert_eq!((&p.phase, p.trouble.as_deref()), (&lost, told));
        let mut p = without(Failure::Offline("timeout".into()), &mut store);
        assert_eq!((&p.phase, &p.trouble), (&lost, &None), "nothing for the owner to mend");
        assert_eq!(p.error_actions(Problem::NoConnection), [ErrorAction::Retry, ErrorAction::Back]);
        // «Retry» begins anew.
        p.wanted.clear();
        let open = opener();
        assert_eq!(p.press(Button::Ok, false, &mut store, &open, 30.0), Outcome::None);
        assert_eq!(p.wanted, [(Call::Details(77), Ticket::Details { id: 77 })]);
        p.update(&mut store, &open, 30.1);
        let d = details::parse_details(details::tests::SERIES.as_bytes()).unwrap();
        p.answer(&Ticket::Details { id: 77 }, &Ok(Arc::new(Data::Details(Box::new(d)))), &mut store);
        new_links(&mut p, &mut store, Ok(links_at("c")));
        p.update(&mut store, &open, 40.0);
        assert_eq!(p.phase, Phase::Preparing, "the place on the server has its time");
        p.update(&mut store, &open, 40.0 + PLACE_PATIENCE);
        assert_eq!((&p.phase, p.playback.url.as_str()), (&Phase::Loading, "https://c/1080p/master-v1a1.m3u8"));
    }

    /// The settings of the device kept that TV waiting for 11 s.
    #[test]
    fn a_film_does_not_wait_for_what_hangs() {
        let mut store = Store::open(None);
        let mut p = ready(details::tests::SERIES, fresh_request(), &mut store);
        let told = Told::default();
        let open = told.opener();
        p.update(&mut store, &open, 5.0);
        assert_eq!(p.phase, Phase::Preparing, "without its addresses it waits");
        new_links(&mut p, &mut store, Ok(links_at("c")));
        p.update(&mut store, &open, 6.0);
        p.update(&mut store, &open, 6.0 + DEVICE_PATIENCE);
        assert_eq!((&p.phase, p.waiting), (&Phase::Preparing, [false, true, false]));
        p.update(&mut store, &open, 6.0 + PLACE_PATIENCE);
        assert_eq!(p.phase, Phase::Loading);
        // The late answers change nothing.
        p.answer(&Ticket::Device, &Ok(Arc::new(Data::Device(details::Device::default()))), &mut store);
        p.answer(&Ticket::Progress { id: 77 }, &Ok(Arc::new(Data::Progress(None))), &mut store);
        assert_eq!(p.phase, Phase::Loading);
    }

    const CHANNEL: &str = "https://t/live.m3u8";

    fn channel(store: &Store, open: &Opener) -> Player {
        let mut p = Player::live(CHANNEL.into(), "T".into(), 0.0, store);
        assert_eq!(p.wanted, [(Call::Live(CHANNEL.into()), Ticket::Live)]);
        p.wanted.clear();
        p.attach("w", open, 0.0);
        p
    }

    fn found(p: &mut Player, store: &mut Store, ready: bool, relay: Option<&str>) {
        let found = crate::live::Found { ready, relay: relay.map(str::to_owned) };
        p.answer(&Ticket::Live, &Ok(Arc::new(Data::Live(found))), store);
    }

    /// KinoPub starts some channels only when they are asked for: the media
    /// server gives up, the channel comes later.
    #[test]
    fn a_channel_that_comes_late_is_loaded_again() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = channel(&store, &open);
        assert!(!p.slow_channel(3.0) && p.slow_channel(4.5));
        told.says(Event::Error("Network Error".into()));
        p.update(&mut store, &open, 10.0);
        p.update(&mut store, &open, 15.0);
        assert_eq!((&p.phase, told.asked().len()), (&Phase::Loading, 1), "not before the channel answers");
        found(&mut p, &mut store, true, None);
        p.update(&mut store, &open, 16.0);
        assert_eq!(told.asked(), [CHANNEL, CHANNEL]);
        told.says(Event::Playing);
        p.update(&mut store, &open, 18.0);
        assert!(p.playing && !p.slow_channel(30.0));
        // It breaks off: once more, and soon.
        told.says(Event::Error("Network Error".into()));
        p.update(&mut store, &open, 500.0);
        assert_eq!(p.phase, Phase::Loading);
        p.update(&mut store, &open, 500.5);
        assert_eq!(told.asked().len(), 2);
        p.update(&mut store, &open, 501.1);
        assert_eq!(told.asked().len(), 3);
        // But not for ever.
        for n in 0..40 {
            told.says(Event::Error("Network Error".into()));
            p.update(&mut store, &open, 502.0 + n as f64);
        }
        assert_eq!(p.phase, Phase::Failed(Problem::Channel));
        assert_eq!(told.asked().len(), 2 + CHANNEL_LOADS as usize);
        // «Retry» starts from the beginning.
        p.press(Button::Ok, false, &mut store, &open, 600.0);
        assert_eq!(p.phase, Phase::Loading);
        assert_eq!(p.wanted, [(Call::Live(CHANNEL.into()), Ticket::Live)]);
        p.update(&mut store, &open, 600.1);
        assert_eq!(p.phase, Phase::Loading);
    }

    /// Another app in front and back: a channel plays on, as it is now.
    #[test]
    fn a_channel_is_asked_for_anew_when_the_app_is_back() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = channel(&store, &open);
        found(&mut p, &mut store, true, None);
        told.says(Event::Playing);
        p.update(&mut store, &open, 2.0);
        assert!(p.playing);
        p.hidden(&mut store, 10.0);
        p.update(&mut store, &open, 200.0);
        assert!(p.stream.is_none() && !p.playing && p.phase == Phase::Loading, "the decoder is free");
        p.returned(300.0);
        p.update(&mut store, &open, 300.1);
        assert!(p.stream.is_none());
        p.update(&mut store, &open, 300.7);
        assert_eq!(told.asked().len(), 2);
        told.says(Event::Playing);
        p.update(&mut store, &open, 302.0);
        assert!(p.playing && !p.slow_channel(302.0));
    }

    #[test]
    fn a_channel_the_media_server_cannot_start_goes_through_the_app() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = channel(&store, &open);
        let relay = "http://127.0.0.1:1/x/1/live.m3u8";
        found(&mut p, &mut store, true, Some(relay));
        p.update(&mut store, &open, 1.0);
        p.update(&mut store, &open, 1.02);
        p.update(&mut store, &open, 1.04);
        assert_eq!(told.asked(), [CHANNEL, relay]);
        told.says(Event::Playing);
        p.update(&mut store, &open, 3.0);
        assert!(p.playing);
        // «Retry» asks the channel itself again.
        for n in 0..20 {
            told.says(Event::Error("Network Error".into()));
            p.update(&mut store, &open, 10.0 + 2.0 * n as f64);
        }
        assert_eq!(p.phase, Phase::Failed(Problem::Channel));
        p.press(Button::Ok, false, &mut store, &open, 100.0);
        assert_eq!(told.asked().last().unwrap(), CHANNEL);
    }

    #[test]
    fn a_channel_that_shows_nothing_is_loaded_again_and_then_given_up() {
        let (mut store, told) = (Store::open(None), Told::default());
        let open = told.opener();
        let mut p = channel(&store, &open);
        found(&mut p, &mut store, true, None);
        let mut now = 0.0;
        while now < CHANNEL_PATIENCE {
            assert_eq!(p.phase, Phase::Loading, "{now}");
            now += 0.5;
            p.update(&mut store, &open, now);
        }
        assert_eq!(p.phase, Phase::Failed(Problem::Channel));
        assert_eq!(told.asked().len(), 5);
        // One that is not there: as soon as the media server says so.
        let told = Told::default();
        let open = told.opener();
        let mut p = channel(&store, &open);
        found(&mut p, &mut store, false, None);
        p.update(&mut store, &open, 2.0);
        assert_eq!(p.phase, Phase::Loading, "the media server may still get it");
        told.says(Event::Error("Network Error".into()));
        p.update(&mut store, &open, 3.0);
        p.update(&mut store, &open, 3.1);
        assert_eq!(p.phase, Phase::Failed(Problem::Channel));
    }

    #[test]
    fn the_control_channel_s_state_is_json_with_the_server_s_events() {
        let mut store = Store::open(None);
        let mut p = Player::trailer("https://t/live.m3u8".into(), "T".into(), 0.0, &store);
        let open = opener();
        p.attach("w", &open, 0.0);
        p.update(&mut store, &open, 0.0);
        let state: serde_json::Value = serde_json::from_str(&p.state_json(0.5)).unwrap();
        assert_eq!(state["phase"], "playing");
        assert_eq!(state["events"], serde_json::json!([]), "the simulated stream has none");
    }
}
