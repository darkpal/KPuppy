//! The picture before webOS 5.
//!
//! From webOS 5 on an app gives the media server a window of its own surface
//! (SDL's exported window) and the picture is in it. Before that the TV has
//! one video plane under the surfaces of all apps, and LG's libAcbAPI (the
//! "appswitching control block") ties a stream to it: the app names the
//! stream, tells its states by hand and describes its picture, and the
//! library passes each word on to the TV's own services, which answer some
//! time later.
//!
//! We have no such TV. The order of the calls and the pauses between them
//! are what others measured on theirs (README.md, "webOS 3 and 4"): without
//! the pauses the description comes before the stream is registered, and the
//! plane stays black while the sound plays. What an app has registered
//! outlives it if it does not take it back, and then its next run shows
//! nothing: every way out of the app goes through here, a crash too.

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicIsize, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::media::{find, outline};

/// Stands for the exported window's id where there are none.
pub const WINDOW: &str = "acb";
const LIBRARY: &CStr = c"libAcbAPI.so.1";

/// After naming the stream, telling that it is loaded, and connecting it.
const PAUSE: Duration = Duration::from_millis(200);
/// After describing its picture.
const SETTLE: Duration = Duration::from_millis(300);
/// The media server tells of the picture within this time after the load.
const PATIENCE: Duration = Duration::from_millis(1500);
/// Lines for the journal, for each stream.
const LINES: usize = 40;

// appswitching-control-block/AcbAPI.h of the webOS SDK.
const PLAYER_TYPE_VIDEO: c_int = 0;
const SINK_TYPE_MAIN: c_int = 0;
const APPSTATE_FOREGROUND: c_int = 1;

/// What the TV is told a stream does (AcbAPI_PlayState).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
enum State {
    Unloaded = 0,
    Loaded = 1,
    Playing = 2,
    Paused = 3,
}

type Answered = unsafe extern "C" fn(c_long, c_long, c_long, c_long, c_long, *const c_char);

/// The library's functions. `bool`s come back in one byte. The header leaves
/// out the last argument of `setMediaVideoData`, which the library has.
struct Lib {
    create: unsafe extern "C" fn() -> c_long,
    initialize: unsafe extern "C" fn(c_long, c_int, *const c_char, Answered) -> u8,
    set_sink_type: unsafe extern "C" fn(c_long, c_int) -> u8,
    set_media_id: unsafe extern "C" fn(c_long, *const c_char) -> u8,
    set_state: unsafe extern "C" fn(c_long, c_int, c_int, *mut c_long) -> c_int,
    set_display_window: unsafe extern "C" fn(c_long, c_long, c_long, c_long, c_long, c_int, *mut c_long) -> c_int,
    set_video_data: unsafe extern "C" fn(c_long, *const c_char, *mut c_long) -> c_int,
    finalize: unsafe extern "C" fn(c_long) -> c_int,
    destroy: unsafe extern "C" fn(c_long),
    /// Not on webOS 2.
    connect_dass: Option<unsafe extern "C" fn(c_long, c_int, *mut c_long) -> c_int>,
    /// Not before webOS 3.9.
    set_audio_data: Option<unsafe extern "C" fn(c_long, *const c_char, *mut c_long) -> c_int>,
}

/// Safety: `T` must be the C function pointer type of that symbol.
unsafe fn symbol<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
    const { assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut c_void>()) };
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr()) };
    (!ptr.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, T>(&ptr) })
}

impl Lib {
    fn load() -> Option<Lib> {
        let handle = unsafe { libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if handle.is_null() {
            return None;
        }
        unsafe {
            Some(Lib {
                create: symbol(handle, c"AcbAPI_create")?,
                initialize: symbol(handle, c"AcbAPI_initialize")?,
                set_sink_type: symbol(handle, c"AcbAPI_setSinkType")?,
                set_media_id: symbol(handle, c"AcbAPI_setMediaId")?,
                set_state: symbol(handle, c"AcbAPI_setState")?,
                set_display_window: symbol(handle, c"AcbAPI_setDisplayWindow")?,
                set_video_data: symbol(handle, c"AcbAPI_setMediaVideoData")?,
                finalize: symbol(handle, c"AcbAPI_finalize")?,
                destroy: symbol(handle, c"AcbAPI_destroy")?,
                connect_dass: symbol(handle, c"AcbAPI_connectDass"),
                set_audio_data: symbol(handle, c"AcbAPI_setMediaAudioData"),
            })
        }
    }
}

/// The library, where the TV has it: webOS 2 to 4.
fn library() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(Lib::load).as_ref()
}

/// Whether this TV shows a picture this way.
pub fn here() -> bool {
    library().is_some()
}

/// What is registered now, and how a crashing app takes it back.
static HANDLE: AtomicIsize = AtomicIsize::new(0);
static FINALIZE: AtomicUsize = AtomicUsize::new(0);

/// The size of the app's surface, which the picture fills.
static SIZE: (AtomicI32, AtomicI32) = (AtomicI32::new(1920), AtomicI32::new(1080));

pub fn set_size(width: i32, height: i32) {
    if width > 0 && height > 0 {
        SIZE.0.store(width, Ordering::Relaxed);
        SIZE.1.store(height, Ordering::Relaxed);
    }
}

/// The crash handler's last act: what is registered is taken back, or the
/// next run would show nothing. The library may wait for a lock that the
/// crash left closed, so an alarm ends the process if it does.
pub fn let_go_in_a_crash() {
    let (handle, finalize) = (HANDLE.swap(0, Ordering::SeqCst), FINALIZE.load(Ordering::SeqCst));
    if handle != 0 && finalize != 0 {
        unsafe {
            libc::signal(libc::SIGALRM, libc::SIG_DFL);
            libc::alarm(2);
            let finalize: unsafe extern "C" fn(c_long) -> c_int = std::mem::transmute(finalize);
            finalize(handle as c_long);
        }
    }
}

/// The library's calls; a test stands in for them. Its no is 0.
trait Acb {
    fn open(&mut self, app: &CStr) -> bool;
    fn stream(&mut self, id: &CStr) -> bool;
    fn state(&mut self, state: State) -> c_int;
    /// Not on every TV.
    fn connect(&mut self) -> Option<c_int>;
    fn picture(&mut self, what: &CStr) -> c_int;
    fn sound(&mut self, what: &CStr) -> Option<c_int>;
    fn window(&mut self, width: i32, height: i32) -> c_int;
    fn close(&mut self);
}

struct Tv {
    lib: &'static Lib,
    handle: c_long,
    /// The library writes the number of each task here.
    task: Box<c_long>,
}

impl Acb for Tv {
    fn open(&mut self, app: &CStr) -> bool {
        self.close();
        unsafe {
            self.handle = (self.lib.create)();
            if self.handle == 0 {
                return false;
            }
            FINALIZE.store(self.lib.finalize as *const () as usize, Ordering::SeqCst);
            HANDLE.store(self.handle as isize, Ordering::SeqCst);
            if (self.lib.initialize)(self.handle, PLAYER_TYPE_VIDEO, app.as_ptr(), answered) == 0 {
                self.close();
                return false;
            }
            (self.lib.set_sink_type)(self.handle, SINK_TYPE_MAIN) != 0
        }
    }

    fn stream(&mut self, id: &CStr) -> bool {
        unsafe { (self.lib.set_media_id)(self.handle, id.as_ptr()) != 0 }
    }

    fn state(&mut self, state: State) -> c_int {
        unsafe { (self.lib.set_state)(self.handle, APPSTATE_FOREGROUND, state as c_int, &mut *self.task) }
    }

    fn connect(&mut self) -> Option<c_int> {
        self.lib.connect_dass.map(|f| unsafe { f(self.handle, SINK_TYPE_MAIN, &mut *self.task) })
    }

    fn picture(&mut self, what: &CStr) -> c_int {
        unsafe { (self.lib.set_video_data)(self.handle, what.as_ptr(), &mut *self.task) }
    }

    fn sound(&mut self, what: &CStr) -> Option<c_int> {
        self.lib.set_audio_data.map(|f| unsafe { f(self.handle, what.as_ptr(), &mut *self.task) })
    }

    fn window(&mut self, width: i32, height: i32) -> c_int {
        let (width, height) = (width as c_long, height as c_long);
        unsafe { (self.lib.set_display_window)(self.handle, 0, 0, width, height, 1, &mut *self.task) }
    }

    fn close(&mut self) {
        if self.handle != 0 {
            HANDLE.store(0, Ordering::SeqCst);
            unsafe {
                (self.lib.finalize)(self.handle);
                (self.lib.destroy)(self.handle);
            }
            self.handle = 0;
        }
    }
}

/// The library calls this on a thread of its own; without it the first
/// answer would jump to address 0.
unsafe extern "C" fn answered(
    _acb: c_long,
    _task: c_long,
    event: c_long,
    app: c_long,
    play: c_long,
    reply: *const c_char,
) {
    let reply =
        if reply.is_null() { String::new() } else { unsafe { CStr::from_ptr(reply) }.to_string_lossy().into_owned() };
    if let Some(Some(tx)) = WORKER.get() {
        let _ = tx.send(In::Answer { event, app, play, reply });
    }
}

enum Order {
    Open {
        app: CString,
        said: Sender<Said>,
    },
    /// The stream is loaded, and this is the media server's name for it.
    Loaded(String),
    /// What the media server says of its picture (videoInfo).
    Picture(Value),
    Playing(bool),
    Close,
}

enum In {
    /// To the plane of that number.
    Order(u32, Order),
    Answer {
        event: c_long,
        app: c_long,
        play: c_long,
        reply: String,
    },
    /// Everything is taken back: the app ends.
    Finish(Sender<()>),
}

/// What comes back to the stream.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// A line for the journal.
    Note(String),
    /// The picture is on the screen, as far as the app can know.
    Shown,
    /// The TV has refused a call; there may be no picture.
    Refused(String),
    /// There will be no picture.
    Failed(String),
}

/// The library's calls take up to seconds, so they have a thread of their
/// own, one for the app's life: the next stream waits until the last one is
/// taken back.
static WORKER: OnceLock<Option<Sender<In>>> = OnceLock::new();

fn worker() -> Option<&'static Sender<In>> {
    WORKER
        .get_or_init(|| {
            let lib = library()?;
            let (tx, rx) = channel();
            let tv = Tv { lib, handle: 0, task: Box::new(0) };
            let began = Instant::now();
            let worker = Worker { acb: tv, clock: Box::new(move || began.elapsed()), tied: None };
            std::thread::Builder::new().name("acb".into()).spawn(move || worker.run(rx)).ok()?;
            Some(tx)
        })
        .as_ref()
}

/// Takes back what is still registered and waits for it, at most `patience`.
pub fn finish(patience: Duration) -> bool {
    let Some(Some(orders)) = WORKER.get() else { return true };
    let (tx, rx) = channel();
    orders.send(In::Finish(tx)).is_ok() && rx.recv_timeout(patience).is_ok()
}

/// The video plane for one stream; it is let go when this is dropped.
pub struct Plane {
    number: u32,
    orders: Sender<In>,
    said: Receiver<Said>,
}

impl Plane {
    /// None where the TV shows its picture in another way.
    pub fn open(app_id: &str) -> Option<Plane> {
        Some(Plane::through(worker()?.clone(), app_id))
    }

    fn through(orders: Sender<In>, app_id: &str) -> Plane {
        let (says, said) = channel();
        Plane::with(orders, says, said, app_id)
    }

    fn with(orders: Sender<In>, says: Sender<Said>, said: Receiver<Said>, app_id: &str) -> Plane {
        static NUMBER: AtomicU32 = AtomicU32::new(1);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let plane = Plane { number, orders, said };
        plane.order(Order::Open { app: CString::new(app_id).unwrap_or_default(), said: says });
        plane
    }

    fn order(&self, order: Order) {
        let _ = self.orders.send(In::Order(self.number, order));
    }

    pub fn loaded(&self, media_id: &str) {
        self.order(Order::Loaded(media_id.to_owned()));
    }

    pub fn picture(&self, info: &Value) {
        self.order(Order::Picture(info.clone()));
    }

    pub fn playing(&self, playing: bool) {
        self.order(Order::Playing(playing));
    }

    pub fn said(&self) -> Vec<Said> {
        self.said.try_iter().collect()
    }
}

impl Drop for Plane {
    fn drop(&mut self) {
        self.order(Order::Close);
    }
}

#[cfg(test)]
impl Plane {
    /// A plane; what it has been told since the last look; what it says.
    pub fn pretend() -> (Plane, impl Fn() -> Vec<String>, Sender<Said>) {
        let (orders, rx) = channel();
        let (says, said) = channel();
        let told = move || {
            rx.try_iter()
                .map(|input| match input {
                    In::Order(_, Order::Open { .. }) => "open".to_owned(),
                    In::Order(_, Order::Loaded(id)) => format!("loaded {id}"),
                    In::Order(_, Order::Picture(_)) => "picture".into(),
                    In::Order(_, Order::Playing(p)) => format!("playing {p}"),
                    In::Order(_, Order::Close) => "close".into(),
                    In::Answer { .. } | In::Finish(_) => "?".into(),
                })
                .collect()
        };
        (Plane::with(orders, says.clone(), said, "app"), told, says)
    }
}

/// What is done next to bring a stream to the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Name,
    Loaded,
    Connect,
    Describe,
    Show,
}

/// A stream on its way to the plane, or on it.
struct Tied {
    number: u32,
    app: CString,
    said: Sender<Said>,
    lines: usize,
    stream: Option<String>,
    picture: Option<Value>,
    playing: bool,
    next: Option<(Step, Duration)>,
    loaded_at: Duration,
    /// The last state and description the TV was told.
    state: State,
    described: Option<Value>,
    shown: bool,
    /// It was registered once more, the TV having said that it was already.
    again: bool,
    /// A refusal has been told of.
    refused: bool,
    /// What the steps returned, for one line of the journal.
    results: Vec<String>,
}

impl Tied {
    fn note(&mut self, line: String) {
        self.lines += 1;
        if self.lines <= LINES {
            let _ = self.said.send(Said::Note(line));
        }
    }
}

struct Worker<A> {
    acb: A,
    clock: Box<dyn Fn() -> Duration + Send>,
    tied: Option<Tied>,
}

impl<A: Acb> Worker<A> {
    fn run(mut self, rx: Receiver<In>) {
        loop {
            let got = match self.due() {
                Some(at) => rx.recv_timeout(at.saturating_sub((self.clock)())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match got {
                Ok(input) => self.take(input),
                Err(RecvTimeoutError::Timeout) => self.step(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.close();
    }

    fn due(&self) -> Option<Duration> {
        self.tied.as_ref().and_then(|t| t.next).map(|(_, at)| at)
    }

    fn take(&mut self, input: In) {
        match input {
            In::Order(number, Order::Open { app, said }) => {
                self.close();
                let opened = self.acb.open(&app);
                let mut tied = Tied {
                    number,
                    app,
                    said,
                    lines: 0,
                    stream: None,
                    picture: None,
                    playing: false,
                    next: None,
                    loaded_at: Duration::ZERO,
                    state: State::Unloaded,
                    described: None,
                    shown: false,
                    again: false,
                    refused: false,
                    results: Vec::new(),
                };
                if opened {
                    tied.note("video plane: opened".into());
                } else {
                    let _ = tied.said.send(Said::Failed("the TV's video plane does not open".into()));
                }
                self.tied = Some(tied);
            }
            In::Order(number, order) => {
                if self.tied.as_ref().is_some_and(|t| t.number == number) {
                    self.order(order);
                }
            }
            In::Answer { event, app, play, reply } => self.answer((event, app, play), &reply),
            In::Finish(done) => {
                self.close();
                let _ = done.send(());
            }
        }
    }

    fn order(&mut self, order: Order) {
        let now = (self.clock)();
        let Some(t) = &mut self.tied else { return };
        match order {
            Order::Open { .. } => {}
            Order::Loaded(stream) => {
                t.stream = Some(stream);
                t.loaded_at = now;
                t.next = Some((Step::Name, now));
            }
            Order::Picture(info) => {
                t.picture = Some(info);
                if t.shown {
                    self.describe_anew();
                }
            }
            Order::Playing(playing) => {
                t.playing = playing;
                if t.shown {
                    self.follow();
                }
            }
            Order::Close => self.close(),
        }
    }

    /// The step that is due.
    fn step(&mut self) {
        let now = (self.clock)();
        let Some(t) = &mut self.tied else { return };
        let Some((step, at)) = t.next else { return };
        if now < at {
            return;
        }
        let stream = t.stream.clone().unwrap_or_default();
        let (next, pause) = match step {
            Step::Name => {
                let ok = CString::new(stream).is_ok_and(|id| self.acb.stream(&id));
                t.results = vec![format!("stream {}", u8::from(ok))];
                (Step::Loaded, PAUSE)
            }
            Step::Loaded => {
                let r = self.acb.state(State::Loaded);
                t.state = State::Loaded;
                t.results.push(format!("loaded {r}"));
                (Step::Connect, PAUSE)
            }
            Step::Connect => {
                let r = self.acb.connect().map_or("—".to_owned(), |r| r.to_string());
                t.results.push(format!("connect {r}"));
                (Step::Describe, PAUSE)
            }
            Step::Describe => {
                if t.picture.is_none() && now < t.loaded_at + PATIENCE {
                    t.next = Some((Step::Describe, now + Duration::from_millis(50)));
                    return;
                }
                let r = self.describe(&stream);
                let Some(t) = &mut self.tied else { return };
                t.results.push(r);
                (Step::Show, SETTLE)
            }
            Step::Show => {
                self.show();
                return;
            }
        };
        // The pause counts from the call's return.
        let now = (self.clock)();
        if let Some(t) = &mut self.tied {
            t.next = Some((next, now + pause));
        }
    }

    /// Describes the picture and the sound; without HDR if that is refused.
    fn describe(&mut self, stream: &str) -> String {
        let Some(t) = &mut self.tied else { return String::new() };
        let info = t.picture.clone().unwrap_or(Value::Null);
        let mut what = description(stream, &info, true);
        let mut tell = |what: &Value| CString::new(what.to_string()).map_or(0, |c| self.acb.picture(&c));
        let mut r = tell(&what);
        if r == 0 && what["video"]["hdrType"] != "none" {
            what = description(stream, &info, false);
            r = tell(&what);
        }
        let sound = json!({ "context": stream, "audio": { "immersive": "none" } }).to_string();
        let sound = CString::new(sound).ok().and_then(|c| self.acb.sound(&c));
        let video = &what["video"];
        let line = format!(
            "picture {r} ({}×{}, {} fps, {}, {}{}), sound {}",
            video["width"],
            video["height"],
            video["frameRate"],
            video["hdrType"].as_str().unwrap_or("?"),
            if video["scanType"] == "VIDEO_INTERLACED" { "interlaced" } else { "progressive" },
            if info.is_null() { "; the media server told nothing" } else { "" },
            sound.map_or("—".to_owned(), |r| r.to_string()),
        );
        t.described = Some(what);
        line
    }

    fn show(&mut self) {
        let (w, h) = (SIZE.0.load(Ordering::Relaxed), SIZE.1.load(Ordering::Relaxed));
        let window = self.acb.window(w, h);
        let Some(t) = &mut self.tied else { return };
        let state = if t.playing { State::Playing } else { State::Paused };
        let r = self.acb.state(state);
        t.state = state;
        t.shown = true;
        t.next = None;
        t.results.push(format!("window {window} ({w}×{h}), {state:?} {r}"));
        let after = (self.clock)().saturating_sub(t.loaded_at).as_secs_f32();
        let line = format!("video plane: {}; {after:.1} s after the load", t.results.join(", "));
        t.note(line);
        let _ = t.said.send(Said::Shown);
    }

    /// The stream plays on or stands: the TV is told, and where its picture
    /// is once more, as the first word on it may have come too early.
    fn follow(&mut self) {
        let Some(t) = &mut self.tied else { return };
        let state = if t.playing { State::Playing } else { State::Paused };
        if t.state != state {
            t.state = state;
            self.acb.state(state);
        }
        if t.playing {
            self.acb.window(SIZE.0.load(Ordering::Relaxed), SIZE.1.load(Ordering::Relaxed));
        }
    }

    /// The picture has changed on the way: another size of the same film.
    fn describe_anew(&mut self) {
        let Some(t) = &mut self.tied else { return };
        let (Some(stream), Some(info)) = (t.stream.clone(), &t.picture) else { return };
        // The rate and the like come again and again with small changes.
        let what = description(&stream, info, true);
        let same = |key: &str| t.described.as_ref().is_some_and(|d| d["video"][key] == what["video"][key]);
        if ["width", "height", "hdrType", "scanType"].iter().all(|k| same(k)) {
            return;
        }
        let line = self.describe(&stream);
        let window = self.acb.window(SIZE.0.load(Ordering::Relaxed), SIZE.1.load(Ordering::Relaxed));
        if let Some(t) = &mut self.tied {
            t.note(format!("video plane: {line}, window {window}"));
        }
    }

    /// One of the TV's services has answered.
    fn answer(&mut self, (event, app, play): (c_long, c_long, c_long), reply: &str) {
        let Some(t) = &mut self.tied else { return };
        let reply_value = serde_json::from_str::<Value>(reply).unwrap_or(Value::Null);
        let what =
            if reply_value.is_null() { format!("{} characters", reply.chars().count()) } else { outline(&reply_value) };
        t.note(format!("video plane answers: event {event}, app {app}, play {play}: {what}"));
        let registered = reply.contains("already registered");
        if reply_value["returnValue"] == false && (t.again || !registered) && !std::mem::replace(&mut t.refused, true) {
            let _ = t.said.send(Said::Refused(format!("event {event}: {what}")));
        }
        if registered && !std::mem::replace(&mut t.again, true) {
            // Left by a run that did not end well.
            t.note("video plane: registered once more".into());
            let app = t.app.clone();
            (t.shown, t.described, t.state) = (false, None, State::Unloaded);
            t.next = t.stream.is_some().then(|| (Step::Name, (self.clock)() + PAUSE));
            self.acb.close();
            if !self.acb.open(&app)
                && let Some(t) = &self.tied
            {
                let _ = t.said.send(Said::Failed("the TV's video plane is taken".into()));
            }
        }
    }

    fn close(&mut self) {
        if let Some(t) = self.tied.take() {
            if t.state != State::Unloaded {
                self.acb.state(State::Unloaded);
            }
            self.acb.close();
        }
    }
}

/// What the TV is told of a stream's picture, from the media server's
/// `videoInfo`. The names are those LG's own player passes on. A stream
/// without HDR is described with zeros and "unspecified" (2), whatever its
/// file says; Dolby Vision without either block.
fn description(stream: &str, info: &Value, hdr: bool) -> Value {
    let number = |key: &str| {
        let v = find(info, key)?;
        v.as_f64().or_else(|| v.as_str()?.parse().ok())
    };
    let whole = |key: &str, default: i64| number(key).map_or(default, |n| n.round() as i64);
    let text = |key: &str| find(info, key).and_then(Value::as_str).unwrap_or_default();
    let kind = match text("hdrType").to_ascii_lowercase().replace('_', "").as_str() {
        _ if !hdr => "none".to_owned(),
        "" | "none" | "sdr" => "none".into(),
        "dolbyvision" => "DolbyVision".into(),
        "hdr10" => "HDR10".into(),
        _ => text("hdrType").to_owned(),
    };
    let interlaced = text("scanType").to_ascii_lowercase().contains("interlaced");
    let mut video = json!({
        "adaptive": find(info, "adaptive").and_then(Value::as_bool).unwrap_or(false),
        "bitRate": whole("bitRate", 0).max(0),
        "data3D": { "currentPattern": "2d", "originalPattern": "2d", "typeLR": "LR" },
        "frameRate": number("frameRate").filter(|r| *r > 0.0).unwrap_or(25.0),
        "hdrType": kind,
        "height": Some(whole("height", 0)).filter(|h| *h > 0).unwrap_or(1080),
        "width": Some(whole("width", 0)).filter(|w| *w > 0).unwrap_or(1920),
        "hfr": false,
        "path": "network",
        "pixelAspectRatio": { "height": 1, "width": 1 },
        "rotation": "0",
        "scanType": if interlaced { "VIDEO_INTERLACED" } else { "VIDEO_PROGRESSIVE" },
        "specificRendering": "none",
    });
    if kind != "DolbyVision" {
        let bright = kind != "none";
        let light: serde_json::Map<String, Value> = [
            "displayPrimariesX0",
            "displayPrimariesX1",
            "displayPrimariesX2",
            "displayPrimariesY0",
            "displayPrimariesY1",
            "displayPrimariesY2",
            "maxContentLightLevel",
            "maxDisplayMasteringLuminance",
            "maxPicAverageLightLevel",
            "minDisplayMasteringLuminance",
            "whitePointX",
            "whitePointY",
        ]
        .into_iter()
        .map(|key| (key.to_owned(), json!(if bright { whole(key, 0) } else { 0 })))
        .collect();
        // BT.2020 and PQ, unless the stream names others.
        let colour = |key: &str, default: i64| if bright { whole(key, default) } else { 2 };
        video["mediaSei"] = Value::Object(light);
        video["mediaVui"] = json!({
            "colorPrimaries": colour("colorPrimaries", 9),
            "matrixCoeffs": colour("matrixCoeffs", 9),
            "transferCharacteristics": colour("transferCharacteristics", 16),
            "videoFullRangeFlag": false,
        });
    }
    json!({ "content": "movie", "context": stream, "video": video })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A TV that keeps to the rules measured on webOS 4.10: a call that comes
    /// too soon after the one it depends on is lost, and then the plane stays
    /// black.
    #[derive(Default)]
    pub struct Book {
        pub calls: Vec<String>,
        now: Duration,
        last: Duration,
        lost: bool,
        pub picture: bool,
        refuses_hdr: bool,
        refuses_to_open: bool,
    }

    #[derive(Clone, Default)]
    pub struct Pretend(pub Arc<Mutex<Book>>);

    impl Pretend {
        fn write(&self, call: String, needs_a_pause: bool) {
            let mut b = self.0.lock().unwrap();
            if needs_a_pause && b.now < b.last + PAUSE {
                b.lost = true;
            }
            b.last = b.now;
            b.calls.push(call);
        }
        fn calls(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap().calls)
        }
        fn picture(&self) -> bool {
            self.0.lock().unwrap().picture
        }
        fn pass(&self, ms: u64) {
            self.0.lock().unwrap().now += Duration::from_millis(ms);
        }
    }

    impl Acb for Pretend {
        fn open(&mut self, app: &CStr) -> bool {
            self.write(format!("open {}", app.to_str().unwrap()), false);
            self.0.lock().unwrap().lost = false;
            !self.0.lock().unwrap().refuses_to_open
        }
        fn stream(&mut self, id: &CStr) -> bool {
            self.write(format!("stream {}", id.to_str().unwrap()), false);
            true
        }
        fn state(&mut self, state: State) -> c_int {
            self.write(format!("{state:?}"), state == State::Loaded);
            let mut b = self.0.lock().unwrap();
            b.picture = !b.lost && matches!(state, State::Playing | State::Paused);
            1
        }
        fn connect(&mut self) -> Option<c_int> {
            self.write("connect".into(), true);
            Some(1)
        }
        fn picture(&mut self, what: &CStr) -> c_int {
            let v: Value = serde_json::from_str(what.to_str().unwrap()).unwrap();
            let hdr = v["video"]["hdrType"].as_str().unwrap().to_owned();
            self.write(format!("picture {} {hdr}", v["video"]["width"]), false);
            c_int::from(hdr == "none" || !self.0.lock().unwrap().refuses_hdr)
        }
        fn sound(&mut self, _what: &CStr) -> Option<c_int> {
            None
        }
        fn window(&mut self, width: i32, height: i32) -> c_int {
            self.write(format!("window {width}x{height}"), false);
            1
        }
        fn close(&mut self) {
            self.write("close".into(), false);
            self.0.lock().unwrap().picture = false;
        }
    }

    fn pair() -> (Worker<Pretend>, Pretend) {
        let tv = Pretend::default();
        let clock = tv.clone();
        let worker = Worker { acb: tv.clone(), clock: Box::new(move || clock.0.lock().unwrap().now), tied: None };
        (worker, tv)
    }

    /// Lets the time pass in small steps, as the thread would.
    fn run(worker: &mut Worker<Pretend>, tv: &Pretend, ms: u64) {
        for _ in 0..ms / 10 {
            tv.pass(10);
            if worker.due().is_some_and(|at| tv.0.lock().unwrap().now >= at) {
                worker.step();
            }
        }
    }

    fn drain(worker: &mut Worker<Pretend>, rx: &Receiver<In>) {
        while let Ok(input) = rx.try_recv() {
            worker.take(input);
        }
    }

    fn info(width: u32) -> Value {
        json!({ "mediaId": "_x", "width": width, "height": 1080, "frameRate": 25, "hdrType": "none",
                "scanType": "progressive" })
    }

    #[test]
    fn a_stream_comes_to_the_screen_in_the_measured_order() {
        let (mut worker, tv) = pair();
        let (tx, rx) = channel();
        let plane = Plane::through(tx, "com.kpuppy.native");
        drain(&mut worker, &rx);
        assert_eq!(tv.calls(), ["open com.kpuppy.native"]);
        // The media server tells of the picture before the load is done.
        plane.picture(&info(1920));
        plane.playing(true);
        plane.loaded("_abc");
        drain(&mut worker, &rx);
        assert_eq!(tv.calls(), Vec::<String>::new(), "step by step");
        run(&mut worker, &tv, 1500);
        assert_eq!(
            tv.calls(),
            ["stream _abc", "Loaded", "connect", "picture 1920 none", "window 1920x1080", "Playing"]
        );
        assert!(tv.picture(), "no call came too soon");
        let said = plane.said();
        assert!(
            matches!(&said[1], Said::Note(l) if l.contains("stream 1, loaded 1, connect 1, picture 1 (1920×1080, 25")
            && l.contains("0.9 s after the load")),
            "{said:?}"
        );
        assert_eq!(said[2], Said::Shown);
        // Pause and play; the window is told again when it plays on.
        plane.playing(false);
        plane.playing(true);
        plane.playing(true);
        drain(&mut worker, &rx);
        assert_eq!(tv.calls(), ["Paused", "Playing", "window 1920x1080", "window 1920x1080"]);
        // The same picture again is no news, another size is.
        plane.picture(&info(1920));
        plane.picture(&info(1280));
        drain(&mut worker, &rx);
        assert_eq!(tv.calls(), ["picture 1280 none", "window 1920x1080"]);
        drop(plane);
        drain(&mut worker, &rx);
        assert_eq!(tv.calls(), ["Unloaded", "close"]);
        assert!(worker.tied.is_none() && worker.due().is_none());
    }

    #[test]
    fn the_description_waits_for_the_media_server() {
        let (mut worker, tv) = pair();
        let (tx, rx) = channel();
        let plane = Plane::through(tx.clone(), "app");
        plane.loaded("_abc");
        drain(&mut worker, &rx);
        run(&mut worker, &tv, 1000);
        assert_eq!(tv.calls().last().unwrap(), "connect");
        plane.picture(&info(1280));
        drain(&mut worker, &rx);
        run(&mut worker, &tv, 400);
        assert_eq!(tv.calls(), ["picture 1280 none", "window 1920x1080", "Paused"]);
        assert!(tv.picture());
        drop(plane);
        // It never tells: a common picture is described, better than none.
        let plane = Plane::through(tx, "app");
        plane.loaded("_def");
        drain(&mut worker, &rx);
        run(&mut worker, &tv, 2500);
        assert!(tv.calls().contains(&"picture 1920 none".to_owned()));
        assert!(plane.said().iter().any(|s| matches!(s, Said::Note(l) if l.contains("told nothing"))));
    }

    #[test]
    fn the_next_stream_waits_until_the_last_is_taken_back() {
        let (mut worker, tv) = pair();
        let (tx, rx) = channel();
        let first = Plane::through(tx.clone(), "app");
        first.loaded("_1");
        drain(&mut worker, &rx);
        run(&mut worker, &tv, 300);
        assert_eq!(tv.calls(), ["open app", "stream _1", "Loaded"]);
        // Left on the way: nothing of it goes on.
        let second = Plane::through(tx.clone(), "app");
        first.playing(true);
        second.loaded("_2");
        drop(first);
        drain(&mut worker, &rx);
        assert_eq!(tv.calls(), ["Unloaded", "close", "open app"]);
        run(&mut worker, &tv, 3000);
        assert_eq!(tv.calls()[0], "stream _2");
        assert!(tv.picture());
        // The app ends without a word to the stream.
        let (done, waits) = channel();
        tx.send(In::Finish(done)).unwrap();
        drain(&mut worker, &rx);
        assert!(waits.try_recv().is_ok());
        assert_eq!(tv.calls(), ["Unloaded", "close"]);
        drop(second);
        drain(&mut worker, &rx);
        assert_eq!(tv.calls(), Vec::<String>::new());
    }

    #[test]
    fn what_a_killed_run_left_is_registered_once_more() {
        let (mut worker, tv) = pair();
        let (tx, rx) = channel();
        let plane = Plane::through(tx.clone(), "app");
        plane.loaded("_1");
        drain(&mut worker, &rx);
        run(&mut worker, &tv, 300);
        tv.calls();
        let refusal = r#"{"returnValue":false,"errorText":"ACB object was already registered or sinkType(0) or purpose(1) is not valid"}"#;
        for _ in 0..2 {
            tx.send(In::Answer { event: 0, app: 1, play: 1, reply: refusal.into() }).unwrap();
        }
        drain(&mut worker, &rx);
        assert_eq!(tv.calls(), ["close", "open app"], "once");
        run(&mut worker, &tv, 3000);
        assert_eq!(tv.calls()[..2], ["stream _1", "Loaded"]);
        assert!(tv.picture());
        let said = plane.said();
        assert!(said.iter().any(|s| matches!(s, Said::Note(l) if l.contains("already registered"))), "{said:?}");
        assert!(!said.iter().any(|s| matches!(s, Said::Failed(_))));
        // Refused again, and other refusals: the owner hears of the first.
        assert_eq!(said.iter().filter(|s| matches!(s, Said::Refused(_))).count(), 1, "{said:?}");
        for _ in 0..2 {
            let reply = r#"{"returnValue":false,"errorText":"Invalid argument","context":"_1"}"#;
            tx.send(In::Answer { event: 4, app: 1, play: 2, reply: reply.into() }).unwrap();
        }
        drain(&mut worker, &rx);
        assert!(plane.said().iter().all(|s| matches!(s, Said::Note(_))));
        let other = Plane::through(tx.clone(), "app");
        tx.send(In::Answer { event: 4, app: 1, play: 2, reply: r#"{"returnValue":false,"errorText":"no"}"#.into() })
            .unwrap();
        drain(&mut worker, &rx);
        assert!(other.said().contains(&Said::Refused("event 4: {errorText=no returnValue=false}".into())));
    }

    #[test]
    fn a_plane_that_does_not_open_is_told_of() {
        let (mut worker, tv) = pair();
        tv.0.lock().unwrap().refuses_to_open = true;
        let (tx, rx) = channel();
        let plane = Plane::through(tx, "app");
        drain(&mut worker, &rx);
        assert_eq!(plane.said(), [Said::Failed("the TV's video plane does not open".into())]);
    }

    #[test]
    fn hdr_that_is_refused_is_described_without() {
        let (mut worker, tv) = pair();
        tv.0.lock().unwrap().refuses_hdr = true;
        let (tx, rx) = channel();
        let plane = Plane::through(tx, "app");
        plane.picture(&json!({ "video": { "width": 3840, "height": 2160, "hdrType": "HDR10" } }));
        plane.loaded("_1");
        drain(&mut worker, &rx);
        run(&mut worker, &tv, 1500);
        let calls = tv.calls();
        assert!(calls.ends_with(&[
            "picture 3840 HDR10".into(),
            "picture 3840 none".into(),
            "window 1920x1080".into(),
            "Paused".into()
        ]));
    }

    /// Through the library's own door: how each call is made, on ARM too
    /// (README.md, "webOS 3 and 4").
    #[test]
    #[ignore = "needs a libAcbAPI.so.1, scenarios/old_tv/acb.c for one, and OLD_TV_LOG"]
    fn a_stream_through_the_library() {
        let plane = Plane::open("com.kpuppy.native").expect("no library");
        plane.picture(&info(1920));
        plane.playing(true);
        plane.loaded("_abc");
        let (mut said, began) = (Vec::new(), Instant::now());
        while !said.contains(&Said::Shown) && began.elapsed() < Duration::from_secs(10) {
            said.extend(plane.said());
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        said.extend(plane.said());
        let lines: Vec<String> = said.iter().map(|s| format!("{s:?}")).collect();
        let has = |what: &str| lines.iter().any(|l| l.contains(what));
        assert!(has("stream 1, loaded 1, connect 1, picture 1 (1920×1080"), "{lines:#?}");
        assert!(has("answers: event 1, app 1, play 2: {context=… returnValue=true sinkType=main}"), "{lines:#?}");
        drop(plane);
        assert!(finish(Duration::from_secs(3)));
        let calls = std::fs::read_to_string(std::env::var("OLD_TV_LOG").unwrap()).unwrap();
        for call in ["type=0 app=com.kpuppy.native", "window 0,0 1920x1080 full=1", "PICTURE", "unloaded", "destroy 1"]
        {
            assert!(calls.contains(call), "{call} in {calls}");
        }
        assert!(!calls.contains("BLACK") && !calls.contains("too soon") && !calls.contains("ERROR"), "{calls}");
    }

    #[test]
    fn describes_the_picture_as_the_tv_s_own_player_does() {
        let v = description("_abc", &info(1920), true);
        assert_eq!((v["content"].as_str(), v["context"].as_str()), (Some("movie"), Some("_abc")));
        let video = &v["video"];
        assert_eq!((video["width"].as_i64(), video["height"].as_i64()), (Some(1920), Some(1080)));
        assert_eq!((video["frameRate"].as_f64(), video["scanType"].as_str()), (Some(25.0), Some("VIDEO_PROGRESSIVE")));
        assert_eq!(video["mediaSei"]["whitePointX"], 0);
        assert_eq!(video["mediaVui"]["colorPrimaries"], 2);
        // HDR10: the stream's own light and colours, wherever they stand.
        let hdr = json!({ "videoInfo": { "width": 3840, "height": 2160, "frameRate": "23.976", "hdrType": "HDR10",
            "scanType": "interlaced",
            "SEI": { "whitePointX": 15635, "maxDisplayMasteringLuminance": 10000000 },
            "VUI": { "transferCharacteristics": 16, "colorPrimaries": 9 } } });
        let video = description("_abc", &hdr, true)["video"].clone();
        assert_eq!((video["frameRate"].as_f64(), video["hdrType"].as_str()), (Some(23.976), Some("HDR10")));
        assert_eq!(video["mediaSei"]["whitePointX"], 15635);
        assert_eq!(video["mediaSei"]["maxDisplayMasteringLuminance"], 10000000);
        assert_eq!(
            (video["mediaVui"]["matrixCoeffs"].as_i64(), video["scanType"].as_str()),
            (Some(9), Some("VIDEO_INTERLACED"))
        );
        assert_eq!(description("_abc", &hdr, false)["video"]["hdrType"], "none");
        let dolby = description("_abc", &json!({ "hdrType": "DolbyVision" }), true);
        assert!(dolby["video"].get("mediaSei").is_none() && dolby["video"]["hdrType"] == "DolbyVision");
        // Nothing is known: a full HD picture.
        assert_eq!(description("_abc", &Value::Null, true)["video"]["height"], 1080);
    }
}
