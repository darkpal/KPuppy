//! Player research for stage 3 (test builds only, native/SPEC.md section 7).
//!
//! The control channel names a way of playing video and an open test stream
//! (`PLAY gst <uri>`); the probe plays it and reports what happened: which
//! elements the TV's GStreamer chose, whether the picture is decoded by the
//! TV's hardware, the position, errors and the app's own CPU load. While it
//! runs, the app's window turns transparent so the TV's video plane under
//! it shows; the owner confirms the picture on the screen.
//!
//! GStreamer is the TV's own (1.14 on webOS 5, with LG's `lx…` elements),
//! loaded with `dlopen`, so the app does not depend on it to start.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// What the probe saw, for the `PLAYER` command and the screen.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct State {
    pub method: String,
    /// starting, loading, paused, playing, ended, failed or stopped.
    pub stage: String,
    pub library: Option<String>,
    /// Element factories in the order the pipeline added them.
    pub elements: Vec<String>,
    pub video_decoder: Option<String>,
    pub audio_decoder: Option<String>,
    pub video_sink: Option<String>,
    /// Whether the video decoder is the TV's hardware one.
    pub hardware: Option<bool>,
    /// The webOS exported window the video sink draws into, if any.
    pub window: Option<String>,
    pub position_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    pub buffering: Option<i32>,
    pub error: Option<String>,
    pub warnings: Vec<String>,
    /// Facts found on the way, such as the video sink's properties.
    pub notes: Vec<String>,
    /// The app's CPU time over the last second, percent of one core.
    pub cpu_percent: Option<f32>,
    /// The system's available memory (MemAvailable), in MB.
    pub memory_mb: Option<u64>,
    pub seconds: f32,
}

/// The ways the probe knows. GStreamer: `gst` with an exported window and
/// native-video flags, `gst-native` and `gst-plain` without a window, with
/// native-video or playbin's default flags. `ums`: the TV's media server
/// (uMediaServer, the Starfish pipeline) loads the address itself, through
/// its C client; `luna`: the same through the system bus, with its events
/// (the way the player uses).
///
/// Not offered: the exported window with playbin's default flags. On the
/// owner's TV it crashed the app, and the memory it held stayed taken
/// until the TV restarted itself.
pub const WAYS: [&str; 6] = ["gst", "gst-native", "gst-plain", "ums", "luna", "luna-nowin"];

/// Whether a way shows its picture through a webOS exported window.
pub fn wants_window(method: &str) -> bool {
    matches!(method, "gst" | "ums" | "luna")
}

/// What can be done to a stream while it plays (the `luna` way only).
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Pause,
    Resume,
    Seek(f64),
    Audio(usize),
}

/// The probe does not start with less available memory than this.
pub const START_MIN_MB: u64 = 500;
/// And stops itself if the system's available memory falls below this.
pub const KEEP_MIN_MB: u64 = 300;

/// MemAvailable from /proc/meminfo, in MB.
pub fn available_mb() -> Option<u64> {
    parse_available_mb(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

fn parse_available_mb(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

/// Checked every half second while a stream plays: stops the probe when
/// memory runs low, before webOS starts closing apps.
fn memory_ok(state: &Mutex<State>) -> bool {
    let mb = available_mb();
    update(state, |s| s.memory_mb = mb);
    match mb {
        Some(mb) if mb < KEEP_MIN_MB => {
            update(state, |s| {
                s.stage = "failed".into();
                s.error = Some(format!("stopped: available memory fell to {mb} MB (the limit is {KEEP_MIN_MB} MB)"));
            });
            false
        }
        _ => true,
    }
}

/// A way of playing: address, exported window, shared state, actions, stop.
type Runner = fn(CString, Option<CString>, Arc<Mutex<State>>, std::sync::mpsc::Receiver<Action>, Arc<AtomicBool>);

pub struct Probe {
    state: Arc<Mutex<State>>,
    actions: std::sync::mpsc::Sender<Action>,
    stop: Arc<AtomicBool>,
    /// Set by the thread once the pipeline is torn down.
    done: Arc<AtomicBool>,
}

impl Probe {
    /// Starts playing `uri` with `method` in a thread of its own; with
    /// `window` (a webOS exported window) the picture goes there.
    pub fn start(method: &str, uri: &str, window: Option<String>) -> Result<Probe, String> {
        let uri = CString::new(uri).map_err(|_| "the address has a zero byte".to_owned())?;
        let state = Arc::new(Mutex::new(State {
            method: method.to_owned(),
            stage: "starting".to_owned(),
            window: window.clone(),
            ..State::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        if let Some(mb) = available_mb().filter(|mb| *mb < START_MIN_MB) {
            return Err(format!("too little available memory to start: {mb} MB, needs {START_MIN_MB} MB"));
        }
        let run: Runner = match method {
            "gst" | "gst-native" | "gst-plain" => run_gst,
            "ums" => run_ums,
            "luna" | "luna-nowin" => run_luna,
            other => return Err(format!("unknown way {other}: {}", WAYS.join(", "))),
        };
        let window = window.and_then(|w| CString::new(w).ok());
        let done = Arc::new(AtomicBool::new(false));
        let (actions, actions_rx) = std::sync::mpsc::channel();
        let (s, t, d) = (state.clone(), stop.clone(), done.clone());
        std::thread::Builder::new()
            .name(format!("probe-{method}"))
            .spawn(move || {
                run(uri, window, s, actions_rx, t);
                d.store(true, Ordering::Release);
            })
            .map_err(|e| e.to_string())?;
        Ok(Probe { state, actions, stop, done })
    }

    /// Pause, resume, seek or audio track; only the `luna` way acts on it.
    pub fn act(&self, action: Action) {
        let _ = self.actions.send(action);
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Lines for the panel over the video, in Russian like the other
    /// diagnostic screens.
    pub fn lines(&self) -> Vec<String> {
        screen_lines(&self.state())
    }
}

impl Drop for Probe {
    /// Stops the stream and waits (up to 3 s) until the pipeline is torn
    /// down, so the TV gets its decoder's memory back before the app goes
    /// on, or exits: memory an app took away with it stayed taken on the
    /// owner's TV until it restarted.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let started = Instant::now();
        while !self.done.load(Ordering::Acquire) && started.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub fn screen_lines(s: &State) -> Vec<String> {
    let way = match s.method.as_str() {
        "gst" => "GStreamer, окно webOS",
        "gst-native" => "GStreamer без окна",
        "gst-plain" => "GStreamer без окна, флаги по умолчанию",
        "ums" => "медиасервер webOS (Starfish)",
        "luna" => "медиасервер webOS через luna",
        other => other,
    };
    let mut lines =
        vec![format!("Проверка плеера · {way}{}", s.library.as_deref().map(|l| format!(" · {l}")).unwrap_or_default())];
    let stage = match s.stage.as_str() {
        "starting" => "запуск",
        "loading" => "загрузка",
        "paused" => "пауза",
        "playing" => "играет",
        "ended" => "поток закончился",
        "failed" => "ошибка",
        "stopped" => "остановлено",
        other => other,
    };
    let mut line = format!("Состояние: {stage}");
    if let Some(p) = s.position_ms {
        line.push_str(&format!(" · {}", clock(p)));
        if let Some(d) = s.duration_ms.filter(|d| *d > 0) {
            line.push_str(&format!(" из {}", clock(d)));
        }
    }
    if let Some(b) = s.buffering.filter(|b| *b < 100) {
        line.push_str(&format!(" · буфер {b} %"));
    }
    lines.push(line);
    if let Some(d) = &s.video_decoder {
        let kind = match s.hardware {
            Some(true) => "аппаратный",
            Some(false) => "программный",
            None => "неизвестно какой",
        };
        lines.push(format!("Декодер видео: {d} — {kind}"));
    }
    if let Some(sink) = &s.video_sink {
        let window = s.window.as_deref().map(|w| format!(" в окно {w}")).unwrap_or_default();
        lines.push(format!("Вывод видео: {sink}{window}"));
    }
    if let Some(a) = &s.audio_decoder {
        lines.push(format!("Декодер звука: {a}"));
    }
    if let Some(c) = s.cpu_percent {
        lines.push(format!("Загрузка процессора приложением: {c:.0} %"));
    }
    if let Some(m) = s.memory_mb {
        lines.push(format!("Свободная память телевизора: {m} МБ"));
    }
    if let Some(e) = &s.error {
        lines.push(format!("Ошибка: {e}"));
    }
    if !s.elements.is_empty() {
        lines.push(format!("Цепочка: {}", s.elements.join(" > ")));
    }
    lines
}

fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub use crate::media::without_urls;

/// Element factories that decode video, and whether one is the TV's
/// hardware decoder (LG's `lx…` elements, or OMX or V4L2 ones elsewhere).
fn classify(name: &str) -> Option<(&'static str, bool)> {
    let n = name.to_ascii_lowercase();
    if n.contains("parse") {
        return None;
    }
    if n.contains("videodec") || n.starts_with("avdec_h26") || n.starts_with("avdec_hevc") || n.contains("vp9dec") {
        let hardware = n.starts_with("lx") || n.starts_with("omx") || n.contains("v4l2");
        return Some(("video", hardware));
    }
    if n.contains("audiodec") || n.starts_with("avdec_aac") || n.starts_with("avdec_ac3") || n.contains("aacdec") {
        return Some(("audio", n.starts_with("lx")));
    }
    if n.contains("videosink") || n == "waylandsink" || n == "glimagesink" || n == "fakesink" {
        return Some(("sink", false));
    }
    None
}

/// CPU time of this process from /proc/self/stat, in clock ticks.
fn cpu_ticks() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    parse_cpu_ticks(&stat)
}

fn parse_cpu_ticks(stat: &str) -> Option<u64> {
    // Fields after the command name, which may hold spaces: state is the
    // first, utime the 12th and stime the 13th.
    let rest = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    Some(fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?)
}

// --- GStreamer -----------------------------------------------------------

const GST_STATE_NULL: c_int = 1;
const GST_STATE_PAUSED: c_int = 3;
const GST_STATE_PLAYING: c_int = 4;
const GST_STATE_CHANGE_FAILURE: c_int = 0;
const GST_FORMAT_TIME: c_int = 3;
const MSG_EOS: c_uint = 1 << 0;
const MSG_ERROR: c_uint = 1 << 1;
const MSG_WARNING: c_uint = 1 << 2;
const MSG_BUFFERING: c_uint = 1 << 5;
const MSG_STATE_CHANGED: c_uint = 1 << 6;

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}

/// The start of GstMessage (stable across GStreamer 1.x), to read its type
/// and source, which C reads with macros.
#[repr(C)]
struct GstMiniObject {
    type_: usize,
    refcount: c_int,
    lockstate: c_int,
    flags: c_uint,
    copy: *const c_void,
    dispose: *const c_void,
    free: *const c_void,
    priv_uint: c_uint,
    priv_pointer: *const c_void,
}

#[repr(C)]
struct GstMessageHead {
    mini_object: GstMiniObject,
    type_: c_uint,
    timestamp: u64,
    src: *mut c_void,
}

type ErrorParser = unsafe extern "C" fn(*mut c_void, *mut *mut GError, *mut *mut c_char);
type Query = unsafe extern "C" fn(*mut c_void, c_int, *mut i64) -> c_int;

struct Gst {
    version_string: unsafe extern "C" fn() -> *mut c_char,
    element_factory_make: unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_void,
    object_set: unsafe extern "C" fn(*mut c_void, *const c_char, ...),
    signal_connect_data:
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_void, *mut c_void, *const c_void, c_int) -> c_ulong,
    element_set_state: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    element_get_bus: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    bus_timed_pop_filtered: unsafe extern "C" fn(*mut c_void, u64, c_uint) -> *mut c_void,
    message_parse_error: ErrorParser,
    message_parse_warning: ErrorParser,
    message_parse_state_changed: unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int, *mut c_int),
    message_parse_buffering: unsafe extern "C" fn(*mut c_void, *mut c_int),
    mini_object_unref: unsafe extern "C" fn(*mut c_void),
    object_unref: unsafe extern "C" fn(*mut c_void),
    element_query_position: Query,
    element_query_duration: Query,
    element_get_factory: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    object_get_name: unsafe extern "C" fn(*mut c_void) -> *mut c_char,
    g_free: unsafe extern "C" fn(*mut c_void),
    g_error_free: unsafe extern "C" fn(*mut GError),
    class_list_properties: unsafe extern "C" fn(*mut c_void, *mut c_uint) -> *mut *mut c_void,
    param_spec_get_name: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    param_spec_get_blurb: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    type_name: unsafe extern "C" fn(usize) -> *const c_char,
}

/// The start of GParamSpec: instance, name, flags, value type.
#[repr(C)]
struct ParamSpecHead {
    g_class: *mut c_void,
    name: *const c_char,
    flags: c_uint,
    value_type: usize,
}

// Function pointers only.
unsafe impl Send for Gst {}
unsafe impl Sync for Gst {}

static GST: OnceLock<Result<Gst, String>> = OnceLock::new();

fn open(name: &str) -> Result<*mut c_void, String> {
    let c_name = CString::new(name).map_err(|e| e.to_string())?;
    let handle = unsafe { libc::dlopen(c_name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if handle.is_null() {
        let err = unsafe { libc::dlerror() };
        let text =
            if err.is_null() { "unknown error".into() } else { unsafe { CStr::from_ptr(err) }.to_string_lossy() };
        return Err(format!("{name}: {text}"));
    }
    Ok(handle)
}

/// Reinterprets a `dlsym` address as the function pointer type `T`.
///
/// Safety: `T` must be the C function pointer type of that symbol.
unsafe fn symbol<T: Copy>(handle: *mut c_void, name: &str) -> Result<T, String> {
    const { assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut c_void>()) };
    let c_name = CString::new(name).map_err(|e| e.to_string())?;
    let ptr = unsafe { libc::dlsym(handle, c_name.as_ptr()) };
    if ptr.is_null() {
        return Err(format!("{name} is missing"));
    }
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&ptr) })
}

impl Gst {
    fn get() -> Result<&'static Gst, String> {
        GST.get_or_init(Gst::load).as_ref().map_err(|e| e.clone())
    }

    fn load() -> Result<Gst, String> {
        let gst = open("libgstreamer-1.0.so.0")?;
        let gobject = open("libgobject-2.0.so.0")?;
        let glib = open("libglib-2.0.so.0")?;
        unsafe {
            let init: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) = symbol(gst, "gst_init")?;
            let loaded = Gst {
                version_string: symbol(gst, "gst_version_string")?,
                element_factory_make: symbol(gst, "gst_element_factory_make")?,
                object_set: symbol(gobject, "g_object_set")?,
                signal_connect_data: symbol(gobject, "g_signal_connect_data")?,
                element_set_state: symbol(gst, "gst_element_set_state")?,
                element_get_bus: symbol(gst, "gst_element_get_bus")?,
                bus_timed_pop_filtered: symbol(gst, "gst_bus_timed_pop_filtered")?,
                message_parse_error: symbol(gst, "gst_message_parse_error")?,
                message_parse_warning: symbol(gst, "gst_message_parse_warning")?,
                message_parse_state_changed: symbol(gst, "gst_message_parse_state_changed")?,
                message_parse_buffering: symbol(gst, "gst_message_parse_buffering")?,
                mini_object_unref: symbol(gst, "gst_mini_object_unref")?,
                object_unref: symbol(gst, "gst_object_unref")?,
                element_query_position: symbol(gst, "gst_element_query_position")?,
                element_query_duration: symbol(gst, "gst_element_query_duration")?,
                element_get_factory: symbol(gst, "gst_element_get_factory")?,
                object_get_name: symbol(gst, "gst_object_get_name")?,
                g_free: symbol(glib, "g_free")?,
                g_error_free: symbol(glib, "g_error_free")?,
                class_list_properties: symbol(gobject, "g_object_class_list_properties")?,
                param_spec_get_name: symbol(gobject, "g_param_spec_get_name")?,
                param_spec_get_blurb: symbol(gobject, "g_param_spec_get_blurb")?,
                type_name: symbol(gobject, "g_type_name")?,
            };
            init(std::ptr::null_mut(), std::ptr::null_mut());
            Ok(loaded)
        }
    }

    /// "name (type): description" of every property of an object.
    unsafe fn properties(&self, object: *mut c_void) -> Vec<String> {
        let text = |p: *const c_char| {
            if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
        };
        let class = unsafe { *(object as *const *mut c_void) };
        let mut n: c_uint = 0;
        let specs = unsafe { (self.class_list_properties)(class, &mut n) };
        if specs.is_null() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for i in 0..n as usize {
            let spec = unsafe { *specs.add(i) };
            let value_type = unsafe { (*(spec as *const ParamSpecHead)).value_type };
            let name = text(unsafe { (self.param_spec_get_name)(spec) });
            let kind = text(unsafe { (self.type_name)(value_type) });
            let blurb = text(unsafe { (self.param_spec_get_blurb)(spec) });
            out.push(format!("{name} ({kind}): {blurb}"));
        }
        unsafe { (self.g_free)(specs.cast()) };
        out
    }

    /// Takes a string GStreamer allocated.
    unsafe fn take_string(&self, ptr: *mut c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
        unsafe { (self.g_free)(ptr.cast()) };
        Some(s)
    }

    unsafe fn parse(&self, parser: ErrorParser, msg: *mut c_void) -> String {
        let mut err: *mut GError = std::ptr::null_mut();
        let mut debug: *mut c_char = std::ptr::null_mut();
        unsafe { parser(msg, &mut err, &mut debug) };
        let mut text = String::new();
        if !err.is_null() {
            let m = unsafe { (*err).message };
            if !m.is_null() {
                text = unsafe { CStr::from_ptr(m) }.to_string_lossy().into_owned();
            }
            unsafe { (self.g_error_free)(err) };
        }
        if let Some(d) = unsafe { self.take_string(debug) } {
            let d: String = d.chars().take(240).collect();
            text = format!("{text} ({d})");
        }
        let src = unsafe { (*(msg as *const GstMessageHead)).src };
        if let Some(name) = (!src.is_null()).then(|| unsafe { self.take_string((self.object_get_name)(src)) }).flatten()
        {
            text = format!("{name}: {text}");
        }
        without_urls(&text)
    }
}

fn update(state: &Mutex<State>, f: impl FnOnce(&mut State)) {
    if let Ok(mut s) = state.lock() {
        f(&mut s);
    }
}

/// `deep-element-added` handler: records the factory of every element the
/// pipeline adds, decoders and sinks included.
unsafe extern "C" fn element_added(_bin: *mut c_void, _sub: *mut c_void, element: *mut c_void, data: *mut c_void) {
    let Some(Ok(gst)) = GST.get() else { return };
    let state = unsafe { &*(data as *const Mutex<State>) };
    let factory = unsafe { (gst.element_get_factory)(element) };
    if factory.is_null() {
        return;
    }
    let Some(name) = (unsafe { gst.take_string((gst.object_get_name)(factory)) }) else { return };
    update(state, |s| {
        match classify(&name) {
            Some(("video", hardware)) => {
                s.video_decoder = Some(name.clone());
                s.hardware = Some(hardware);
            }
            Some(("audio", _)) => s.audio_decoder = Some(name.clone()),
            Some(("sink", _)) if s.video_sink.is_none() || name.contains("video") => s.video_sink = Some(name.clone()),
            _ => {}
        }
        if s.elements.len() < 40 {
            s.elements.push(name);
        }
    });
}

/// Releases the state the handler held once GStreamer drops it.
unsafe extern "C" fn release_state(data: *mut c_void, _closure: *mut c_void) {
    drop(unsafe { Arc::from_raw(data as *const Mutex<State>) });
}

/// playbin flags: video, audio, subtitles, software volume and native video
/// only, so no software converter stands between the TV's decoder and its
/// sink (the default adds deinterlacing and colour balance, which cannot
/// read the hardware decoder's buffers).
const PLAY_FLAGS: c_uint = 0x01 | 0x02 | 0x04 | 0x10 | 0x40;

fn run_gst(
    uri: CString,
    window: Option<CString>,
    state: Arc<Mutex<State>>,
    _actions: std::sync::mpsc::Receiver<Action>,
    stop: Arc<AtomicBool>,
) {
    let gst = match Gst::get() {
        Ok(gst) => gst,
        Err(e) => {
            update(&state, |s| {
                s.stage = "failed".into();
                s.error = Some(format!("GStreamer did not load: {e}"));
            });
            return;
        }
    };
    let version = unsafe { gst.take_string((gst.version_string)()) };
    update(&state, |s| {
        s.library = version;
        s.stage = "loading".into();
    });
    unsafe {
        let playbin = (gst.element_factory_make)(c"playbin".as_ptr(), c"kpuppy-probe".as_ptr());
        if playbin.is_null() {
            update(&state, |s| {
                s.stage = "failed".into();
                s.error = Some("there is no playbin element".into());
            });
            return;
        }
        (gst.object_set)(playbin, c"uri".as_ptr(), uri.as_ptr(), std::ptr::null::<c_char>());
        let method = state.lock().map(|s| s.method.clone()).unwrap_or_default();
        if method == "gst" || method == "gst-native" {
            (gst.object_set)(playbin, c"flags".as_ptr(), PLAY_FLAGS, std::ptr::null::<c_char>());
        }
        if let Some(window) = &window {
            // The TV's sink, told which exported window shows the picture.
            let sink = (gst.element_factory_make)(c"omx_lxvideosink".as_ptr(), c"kpuppy-video".as_ptr());
            if sink.is_null() {
                update(&state, |s| s.warnings.push("there is no omx_lxvideosink element".into()));
            } else {
                let properties = gst.properties(sink);
                update(&state, |s| s.notes.extend(properties));
                (gst.object_set)(sink, c"window-id".as_ptr(), window.as_ptr(), std::ptr::null::<c_char>());
                (gst.object_set)(playbin, c"video-sink".as_ptr(), sink, std::ptr::null::<c_char>());
            }
        }
        let data = Arc::into_raw(state.clone()) as *mut c_void;
        (gst.signal_connect_data)(
            playbin,
            c"deep-element-added".as_ptr(),
            element_added as *const c_void,
            data,
            release_state as *const c_void,
            0,
        );
        let bus = (gst.element_get_bus)(playbin);
        if (gst.element_set_state)(playbin, GST_STATE_PLAYING) == GST_STATE_CHANGE_FAILURE {
            update(&state, |s| s.warnings.push("the pipeline refused to start playing".into()));
        }
        let started = Instant::now();
        let ticks_per_second = libc::sysconf(libc::_SC_CLK_TCK).max(1) as f32;
        let mut cpu_from = (Instant::now(), cpu_ticks());
        let mut polled = Instant::now() - Duration::from_secs(1);
        let mask = MSG_EOS | MSG_ERROR | MSG_WARNING | MSG_BUFFERING | MSG_STATE_CHANGED;
        while !stop.load(Ordering::Relaxed) {
            let msg = (gst.bus_timed_pop_filtered)(bus, 200_000_000, mask);
            if !msg.is_null() {
                let head = &*(msg as *const GstMessageHead);
                match head.type_ {
                    MSG_ERROR => {
                        let text = gst.parse(gst.message_parse_error, msg);
                        update(&state, |s| {
                            s.stage = "failed".into();
                            s.error.get_or_insert(text);
                        });
                    }
                    MSG_WARNING => {
                        let text = gst.parse(gst.message_parse_warning, msg);
                        update(&state, |s| {
                            if s.warnings.len() < 8 {
                                s.warnings.push(text);
                            }
                        });
                    }
                    MSG_EOS => update(&state, |s| s.stage = "ended".into()),
                    MSG_BUFFERING => {
                        let mut percent = 0;
                        (gst.message_parse_buffering)(msg, &mut percent);
                        update(&state, |s| s.buffering = Some(percent));
                    }
                    MSG_STATE_CHANGED if head.src == playbin => {
                        let (mut old, mut new, mut pending) = (0, 0, 0);
                        (gst.message_parse_state_changed)(msg, &mut old, &mut new, &mut pending);
                        update(&state, |s| {
                            if s.stage != "failed" && s.stage != "ended" {
                                match new {
                                    GST_STATE_PLAYING => s.stage = "playing".into(),
                                    GST_STATE_PAUSED if s.stage == "playing" => s.stage = "paused".into(),
                                    _ => {}
                                }
                            }
                        });
                    }
                    _ => {}
                }
                (gst.mini_object_unref)(msg);
            }
            if polled.elapsed() >= Duration::from_millis(500) {
                polled = Instant::now();
                if !memory_ok(&state) {
                    break;
                }
                let (mut pos, mut dur) = (-1i64, -1i64);
                let has_pos = (gst.element_query_position)(playbin, GST_FORMAT_TIME, &mut pos) != 0;
                let has_dur = (gst.element_query_duration)(playbin, GST_FORMAT_TIME, &mut dur) != 0;
                let now = Instant::now();
                let cpu = cpu_ticks();
                let percent = match (cpu_from.1, cpu) {
                    (Some(a), Some(b)) if now.duration_since(cpu_from.0) >= Duration::from_millis(900) => {
                        let seconds = now.duration_since(cpu_from.0).as_secs_f32();
                        let p = (b.saturating_sub(a)) as f32 / ticks_per_second / seconds * 100.0;
                        cpu_from = (now, cpu);
                        Some(p)
                    }
                    _ => None,
                };
                update(&state, |s| {
                    if has_pos && pos >= 0 {
                        s.position_ms = Some(pos / 1_000_000);
                    }
                    if has_dur && dur > 0 {
                        s.duration_ms = Some(dur / 1_000_000);
                    }
                    if percent.is_some() {
                        s.cpu_percent = percent;
                    }
                    s.seconds = started.elapsed().as_secs_f32();
                });
            }
        }
        (gst.element_set_state)(playbin, GST_STATE_NULL);
        (gst.object_unref)(bus);
        (gst.object_unref)(playbin);
    }
    update(&state, |s| {
        if s.stage != "failed" {
            s.stage = "stopped".into();
        }
    });
}

// --- uMediaServer --------------------------------------------------------

/// The C wrapper of the TV's uMediaServer client (`uMediaClient_wrapper.h`):
/// the media server builds the pipeline (Starfish) in its own process.
struct Ums {
    create: unsafe extern "C" fn() -> *mut c_void,
    destroy: unsafe extern "C" fn(*mut c_void) -> c_int,
    load: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *const c_char) -> c_int,
    unload: unsafe extern "C" fn(*mut c_void) -> c_int,
    play: unsafe extern "C" fn(*mut c_void) -> c_int,
}

/// `AudioStreamClass` kMedia.
const UMS_MEDIA: c_int = 1;

fn run_ums(
    uri: CString,
    window: Option<CString>,
    state: Arc<Mutex<State>>,
    _actions: std::sync::mpsc::Receiver<Action>,
    stop: Arc<AtomicBool>,
) {
    let fail = |e: String| {
        update(&state, |s| {
            s.stage = "failed".into();
            s.error = Some(e);
        })
    };
    let ums = match open("libumedia_api_c.so.1").and_then(|lib| unsafe {
        Ok(Ums {
            create: symbol(lib, "uMediaClientCreate")?,
            destroy: symbol(lib, "uMediaClientDestroy")?,
            load: symbol(lib, "uMediaClientLoad")?,
            unload: symbol(lib, "uMediaClientUnload")?,
            play: symbol(lib, "uMediaClientPlay")?,
        })
    }) {
        Ok(ums) => ums,
        Err(e) => return fail(format!("uMediaServer client did not load: {e}")),
    };
    let window = window.map(|w| w.to_string_lossy().into_owned()).unwrap_or_default();
    let payload = serde_json::json!({
        "option": {
            "appId": crate::APP_ID,
            "windowId": window,
            "mediaTransportType": "HLS",
            "needAudio": true,
        }
    })
    .to_string();
    let Ok(payload) = CString::new(payload) else { return fail("bad payload".into()) };
    update(&state, |s| {
        s.library = Some("uMediaServer".into());
        s.stage = "loading".into();
    });
    unsafe {
        let client = (ums.create)();
        if client.is_null() {
            return fail("uMediaClientCreate gave nothing".into());
        }
        let loaded = (ums.load)(client, uri.as_ptr(), UMS_MEDIA, payload.as_ptr());
        let played = if loaded != 0 { (ums.play)(client) } else { 0 };
        update(&state, |s| {
            s.notes.push(format!("load {}, play {}", loaded != 0, played != 0));
            if loaded == 0 {
                s.stage = "failed".into();
                s.error = Some("the media server refused to load the stream".into());
            } else {
                s.stage = "playing".into();
            }
        });
        let started = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(500));
            update(&state, |s| s.seconds = started.elapsed().as_secs_f32());
            if !memory_ok(&state) {
                break;
            }
        }
        (ums.unload)(client);
        (ums.destroy)(client);
    }
    update(&state, |s| {
        if s.stage != "failed" {
            s.stage = "stopped".into();
        }
    });
}

// --- uMediaServer over the system bus (the player's way) -----------------

fn run_luna(
    uri: CString,
    window: Option<CString>,
    state: Arc<Mutex<State>>,
    actions: std::sync::mpsc::Receiver<Action>,
    stop: Arc<AtomicBool>,
) {
    use crate::media::{Event, Media};
    let fail = |e: String| {
        update(&state, |s| {
            s.stage = "failed".into();
            s.error = Some(e);
        })
    };
    // `luna-nowin` loads without a window (sound only), to tell a window
    // problem from a pipeline one.
    let window = window.unwrap_or_default();
    update(&state, |s| {
        s.library = Some("uMediaServer, luna".into());
        s.stage = "loading".into();
    });
    let mut media = match Media::load(&uri.to_string_lossy(), &window.to_string_lossy(), crate::APP_ID) {
        Ok(media) => media,
        Err(e) => return fail(e),
    };
    // Queued until the server names the stream, as its own client does.
    media.play();
    let started = Instant::now();
    let mut checked = Instant::now();
    let mut seen: Vec<String> = Vec::new();
    let note = |seen: &mut Vec<String>, state: &Mutex<State>, text: String| {
        if !seen.contains(&text) && seen.len() < 30 {
            seen.push(text.clone());
            update(state, |s| s.notes.push(text));
        }
    };
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
        while let Ok(action) = actions.try_recv() {
            match action {
                Action::Pause => media.pause(),
                Action::Resume => media.play(),
                Action::Seek(s) => media.seek((s * 1000.0) as i64),
                Action::Audio(i) => media.select_audio(i),
            }
            note(&mut seen, &state, format!("asked: {action:?}"));
        }
        let events = media.poll();
        for raw in media.raw.drain(..) {
            update(&state, |s| {
                if s.notes.len() < 60 {
                    s.notes.push(raw);
                }
            });
        }
        for event in events {
            match event {
                Event::Loaded => note(&mut seen, &state, "event loadCompleted".into()),
                Event::Playing => update(&state, |s| s.stage = "playing".into()),
                Event::Paused => update(&state, |s| s.stage = "paused".into()),
                Event::SeekDone => note(&mut seen, &state, "event seekDone".into()),
                Event::Time(ms) => update(&state, |s| s.position_ms = Some(ms)),
                Event::Duration(ms) => update(&state, |s| s.duration_ms = Some(ms)),
                Event::Buffering(on) => update(&state, |s| s.buffering = Some(if on { 0 } else { 100 })),
                Event::BufferedAhead(ms) => {
                    note(&mut seen, &state, format!("event bufferRange ({} s ahead)", ms / 1000));
                }
                Event::Ended => update(&state, |s| s.stage = "ended".into()),
                Event::AudioTracks(tracks) => {
                    let list: Vec<String> = tracks
                        .iter()
                        .map(|t| format!("{} {} {}ch", t.language, t.codec, t.channels.unwrap_or(0)))
                        .collect();
                    note(&mut seen, &state, format!("audio tracks: {}", list.join(", ")));
                }
                Event::Video { width, height, codec, hdr, fps } => {
                    note(&mut seen, &state, format!("video {width}x{height} {codec} {hdr} {fps:.2} fps"));
                }
                Event::Error(e) => update(&state, |s| {
                    s.stage = "failed".into();
                    s.error.get_or_insert(e);
                }),
                Event::Other(name) => note(&mut seen, &state, format!("event {name}")),
            }
        }
        if checked.elapsed() >= Duration::from_millis(500) {
            checked = Instant::now();
            update(&state, |s| s.seconds = started.elapsed().as_secs_f32());
            if !memory_ok(&state) {
                break;
            }
        }
    }
    drop(media);
    update(&state, |s| {
        if s.stage != "failed" {
            s.stage = "stopped".into();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cpu_ticks_even_with_spaces_in_the_name() {
        let stat = "1234 (kpuppy native) S 1 2 3 4 5 6 7 8 9 10 250 70 0 0 20 0 9 0 100 0";
        assert_eq!(parse_cpu_ticks(stat), Some(320));
        assert_eq!(parse_cpu_ticks("garbage"), None);
    }

    #[test]
    fn tells_hardware_decoders_from_software_ones() {
        assert_eq!(classify("lxvideodec"), Some(("video", true)));
        assert_eq!(classify("avdec_h264"), Some(("video", false)));
        assert_eq!(classify("h264parse"), None);
        assert_eq!(classify("lxaudiodec"), Some(("audio", true)));
        assert_eq!(classify("lxvideosink"), Some(("sink", false)));
        assert_eq!(classify("souphttpsrc"), None);
    }

    #[test]
    fn reads_available_memory() {
        let meminfo = "MemTotal:        2680920 kB\nMemFree:          195324 kB\nMemAvailable:     955728 kB\n";
        assert_eq!(parse_available_mb(meminfo), Some(933));
        assert_eq!(parse_available_mb("MemTotal: 1 kB"), None);
    }

    #[test]
    fn the_way_that_crashed_the_app_is_not_offered() {
        assert!(!WAYS.contains(&"gst-window"));
        assert!(wants_window("gst") && wants_window("ums") && !wants_window("gst-plain"));
    }

    #[test]
    fn errors_lose_stream_addresses() {
        assert_eq!(
            without_urls("souphttpsrc0: Not Found (https://cdn.example/x/master.m3u8)"),
            "souphttpsrc0: Not Found <address>"
        );
    }

    #[test]
    fn the_panel_says_what_decodes_the_picture() {
        let s = State {
            method: "gst".into(),
            stage: "playing".into(),
            library: Some("GStreamer 1.14.4".into()),
            video_decoder: Some("lxvideodec".into()),
            hardware: Some(true),
            position_ms: Some(75_000),
            duration_ms: Some(596_000),
            cpu_percent: Some(6.4),
            elements: vec!["souphttpsrc".into(), "hlsdemux".into()],
            ..State::default()
        };
        let lines = screen_lines(&s);
        assert_eq!(lines[0], "Проверка плеера · GStreamer, окно webOS · GStreamer 1.14.4");
        assert_eq!(lines[1], "Состояние: играет · 1:15 из 9:56");
        assert_eq!(lines[2], "Декодер видео: lxvideodec — аппаратный");
        assert!(lines.iter().any(|l| l == "Загрузка процессора приложением: 6 %"));
        assert!(lines.iter().any(|l| l == "Цепочка: souphttpsrc > hlsdemux"));
    }

    #[test]
    fn message_head_matches_the_c_layout() {
        // GstMiniObject is nine 4-byte fields on 32-bit ARM; the message
        // type follows, then an 8-byte aligned timestamp and the source.
        let word = std::mem::size_of::<usize>();
        let mini = std::mem::size_of::<GstMiniObject>();
        assert_eq!(mini, if word == 4 { 36 } else { 64 });
        assert_eq!(std::mem::offset_of!(GstMessageHead, type_), mini);
        assert_eq!(std::mem::offset_of!(GstMessageHead, src), if word == 4 { 48 } else { 80 });
    }
}
