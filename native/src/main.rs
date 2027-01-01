//! KPuppy Native (see native/SPEC.md). Stage 1: the interface engine — the
//! side menu, home rows and category grids on test data with real posters,
//! drawn with OpenGL ES 2 in the app's own frame loop. Stage 0's probe
//! (remote codes, platform facts) and the crash-proof journal that the
//! diagnostics screen turns into a report stay behind the diagnostics screen.

mod acb;
mod anim;
mod api;
mod app;
mod atlas;
mod auth;
mod bookmarks_page;
mod browse;
mod browse_ui;
mod bus;
mod cardgrid;
mod collections_page;
mod compat;
mod confirmation;
#[cfg(feature = "test-channel")]
mod control;
mod covers;
mod crash;
mod details;
mod faces;
#[cfg(feature = "test-channel")]
mod fake;
mod feed;
#[cfg(feature = "test-channel")]
mod film;
mod fonts;
mod gfx;
mod history_page;
mod i18n;
mod icons;
mod images;
mod input;
mod item;
mod item_ui;
mod journal;
mod keyboard;
mod kinopub;
mod light;
mod lists;
mod live;
mod livetv_page;
mod locale;
mod look;
mod luna;
mod media;
mod mirror;
mod motion;
mod names;
mod net;
mod newest;
mod pages;
mod people;
mod player;
mod player_ui;
mod probe;
mod report;
mod scene;
mod sdl;
mod search_page;
mod seasons;
mod sentry;
mod session;
mod settings;
mod settings_page;
#[cfg(feature = "test-channel")]
mod showcase;
mod spelling;
mod stage;
mod stats;
mod store;
mod subtitles;
mod sysplayer;
mod text;
mod theme;
mod ui;
#[cfg(feature = "test-channel")]
mod video_probe;
mod voice;
mod watching_page;

use std::ffi::{CStr, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use app::{App, ReportView, Screen};
use sdl::{Sdl, gl_attr};

/// So many frames without a change before the drawing rests, and how long
/// until the next look: in the player, whose subtitles keep time, and
/// elsewhere.
const STILL: u32 = 20;
const REST: (Duration, Duration) = (Duration::from_millis(40), Duration::from_millis(100));

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Downloaded posters kept on disk at most.
const POSTER_CACHE_BYTES: u64 = 150 << 20;
const APP_ID: &str = report::APP_ID;
/// The appinfo.json version; test builds get the patch number plus 9000
/// (webOS accepts only three numbers), see build.rs.
const PACKAGE_VERSION: &str = env!("KPUPPY_PACKAGE_VERSION");

/// The version shown and logged: test builds say so.
fn version_label() -> String {
    if cfg!(feature = "test-channel") { format!("{VERSION}-test") } else { VERSION.to_owned() }
}

static START: OnceLock<Instant> = OnceLock::new();
/// Where the journal file lives, for the panic hook and fatal errors.
static JOURNAL_DIR: OnceLock<PathBuf> = OnceLock::new();
/// Tells the owner of errors that keep the app from starting.
static TELLER: OnceLock<sentry::Teller> = OnceLock::new();

fn uptime_ms() -> u64 {
    START.get().map_or(0, |s| s.elapsed().as_millis() as u64)
}

struct Args {
    fullscreen: bool,
    size: Option<(i32, i32)>,
    /// Exit after this many frames (screenshots and smoke tests).
    frames: Option<u64>,
    /// webOS passes a launch JSON object as argv[1].
    launch_params: Option<String>,
    vsync: bool,
}

impl Args {
    fn parse(args: impl Iterator<Item = String>) -> Args {
        let mut out =
            Args { fullscreen: cfg!(target_arch = "arm"), size: None, frames: None, launch_params: None, vsync: true };
        let mut it = args;
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--windowed" => out.fullscreen = false,
                "--fullscreen" => out.fullscreen = true,
                "--no-vsync" => out.vsync = false,
                "--size" => out.size = it.next().and_then(|v| parse_size(&v)),
                "--frames" => out.frames = it.next().and_then(|v| v.parse().ok()),
                s if s.trim_start().starts_with('{') => out.launch_params = Some(s.to_owned()),
                _ => {}
            }
        }
        out
    }
}

fn parse_size(s: &str) -> Option<(i32, i32)> {
    let (w, h) = s.split_once('x')?;
    let (w, h) = (w.parse().ok()?, h.parse().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

impl app::KeyNames for Sdl {
    fn scancode_name(&self, scancode: i32) -> String {
        Sdl::scancode_name(self, scancode)
    }
    fn key_name(&self, keycode: i32) -> String {
        Sdl::key_name(self, keycode)
    }
}

/// Best effort: show a failure as a webOS toast, since the app may never get
/// a window. A missing tool or a refused call is ignored.
fn toast(message: &str) {
    let short: String = message.chars().take(200).collect();
    let payload = format!("{{\"sourceId\":\"{APP_ID}\",\"message\":\"{}\"}}", report::json_escape(&short));
    let _ = bus::ask("luna://com.webos.notification/createToast", &payload, Duration::from_secs(2));
}

/// Records the error in the journal (the session stays marked as running,
/// so the next launch reports it), shows a toast, tells the owner and exits.
fn fatal(message: &str) -> ! {
    eprintln!("kpuppy-native: {message}");
    let dir = JOURNAL_DIR.get();
    if let Some(dir) = dir {
        journal::append_line(dir, uptime_ms(), "fatal", message);
    }
    toast(&format!("KPuppy Native: {message}"));
    if let Some(teller) = TELLER.get() {
        let mut teller = teller.clone();
        if let Some(tv) = probe::tv_model() {
            (teller.about.model, teller.about.firmware) = tv;
        }
        let text = dir.and_then(|d| std::fs::read_to_string(d.join(journal::JOURNAL_FILE)).ok()).unwrap_or_default();
        let began = probe::unix_now() as f64 - uptime_ms() as f64 / 1000.0;
        let run = sentry::Run::end(text.lines().map(str::to_owned), began);
        let event = sentry::Event::end(message, &version_label(), run);
        if teller.tell(&event)
            && let Some(dir) = dir
        {
            journal::append_line(dir, uptime_ms(), "info", sentry::TOLD);
        }
    }
    std::process::exit(1);
}

/// Who tells the owner of crashes: this TV and the user's word on it.
fn teller(dsn: &str, settings: &settings::Local, dir: Option<PathBuf>, build: &str) -> sentry::Teller {
    let release = probe::webos_release().unwrap_or_default();
    let about = sentry::About {
        version: version_label(),
        build: build.split(' ').next().unwrap_or_default().to_owned(),
        test: cfg!(feature = "test-channel"),
        webos: release.split(' ').nth(1).unwrap_or_default().to_owned(),
        ..sentry::About::default()
    };
    sentry::Teller::new(dsn, about, settings.tell_crashes, dir)
}

/// The crash the last run ended with, unless it has told of that itself.
fn last_crash(journal: &journal::Journal) -> Option<sentry::Event> {
    let journal::PreviousRun::Abnormal { version, cause: Some(cause) } = &journal.previous else { return None };
    let lines = journal.previous_tail.clone();
    if lines.last().is_some_and(|l| l.ends_with(sentry::TOLD)) {
        return None;
    }
    let run = sentry::Run { lines, began: journal.previous_began as f64 };
    Some(sentry::Event::crash(cause, version, run))
}

fn install_crash_handlers() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(dir) = JOURNAL_DIR.get() {
            journal::record_panic(dir, uptime_ms(), info);
        }
        default_hook(info);
    }));
    journal::install_signal_handlers();
}

/// The TV has sent SIGTERM: the app leaves as it does by the user's word,
/// with the place in the film saved and the picture given back.
static ASKED_TO_END: AtomicBool = AtomicBool::new(false);

extern "C" fn on_term(_signal: libc::c_int) {
    ASKED_TO_END.store(true, Ordering::Relaxed);
    // Longer than the way out ever takes: a loop that hangs ends all the same.
    unsafe {
        libc::signal(libc::SIGALRM, libc::SIG_DFL);
        libc::alarm(10);
    }
}

/// What SDL looks for in the environment and a native app is not always
/// given (webosbrew's samples set the same).
fn complete_environment() {
    for (name, value) in [("EGL_PLATFORM", "wayland"), ("XDG_RUNTIME_DIR", "/tmp/xdg")] {
        if std::env::var_os(name).is_none() {
            // Safety: the app has one thread yet.
            unsafe { std::env::set_var(name, value) };
        }
    }
}

type Window = *mut c_void;
type GlContext = *mut c_void;

/// Creates the window and a GLES 2 context, trying less demanding EGL
/// configurations if needed. Returns the configuration that worked.
fn create_window(sdl: &Sdl, args: &Args) -> Result<(Window, GlContext, &'static str), String> {
    let (w, h, flags, pos) = if args.fullscreen {
        // As in webosbrew's native app template: the size of the first
        // display mode, and SDL_WINDOW_FULLSCREEN (FULLSCREEN_DESKTOP is not
        // supported on older webOS).
        let mode = sdl.display_mode(0, 0).filter(|m| m.w > 0 && m.h > 0);
        let (w, h) = args.size.or(mode.map(|m| (m.w, m.h))).unwrap_or((1920, 1080));
        let flags = sdl::WINDOW_FULLSCREEN | sdl::WINDOW_OPENGL | sdl::WINDOW_SHOWN | sdl::WINDOW_ALLOW_HIGHDPI;
        (w, h, flags, sdl::WINDOWPOS_UNDEFINED)
    } else {
        let (w, h) = args.size.unwrap_or((1280, 720));
        let flags = sdl::WINDOW_OPENGL | sdl::WINDOW_SHOWN | sdl::WINDOW_RESIZABLE | sdl::WINDOW_ALLOW_HIGHDPI;
        (w, h, flags, sdl::WINDOWPOS_CENTERED)
    };

    // The film shows through the window where it is transparent: with no
    // alpha there would be none of it.
    let attempts: [(&'static str, i32, i32, i32); 4] = [
        ("RGBA 8 bit + stencil 8", 8, 8, 8),
        ("RGB 8 bit + stencil 8", 8, 0, 8),
        ("RGB 8 bit, no stencil", 8, 0, 0),
        ("any configuration", 0, 0, 0),
    ];
    let mut errors = Vec::new();
    for (name, color_bits, alpha, stencil) in attempts {
        sdl.gl_reset_attributes();
        sdl.gl_set_attribute(gl_attr::CONTEXT_PROFILE_MASK, gl_attr::CONTEXT_PROFILE_ES);
        sdl.gl_set_attribute(gl_attr::CONTEXT_MAJOR_VERSION, 2);
        sdl.gl_set_attribute(gl_attr::CONTEXT_MINOR_VERSION, 0);
        sdl.gl_set_attribute(gl_attr::DOUBLEBUFFER, 1);
        sdl.gl_set_attribute(gl_attr::RED_SIZE, color_bits);
        sdl.gl_set_attribute(gl_attr::GREEN_SIZE, color_bits);
        sdl.gl_set_attribute(gl_attr::BLUE_SIZE, color_bits);
        sdl.gl_set_attribute(gl_attr::ALPHA_SIZE, alpha);
        sdl.gl_set_attribute(gl_attr::DEPTH_SIZE, 0);
        sdl.gl_set_attribute(gl_attr::STENCIL_SIZE, stencil);
        let window = match sdl.create_window("KPuppy Native", pos, pos, w, h, flags) {
            Ok(window) => window,
            Err(e) => {
                errors.push(format!("{name}: window: {e}"));
                continue;
            }
        };
        match sdl.gl_create_context(window) {
            Ok(ctx) => match sdl.gl_make_current(window, ctx) {
                Ok(()) => return Ok((window, ctx, name)),
                Err(e) => {
                    errors.push(format!("{name}: make current: {e}"));
                    sdl.gl_delete_context(ctx);
                    sdl.destroy_window(window);
                }
            },
            Err(e) => {
                errors.push(format!("{name}: context: {e}"));
                sdl.destroy_window(window);
            }
        }
    }
    Err(errors.join("; "))
}

/// Raw glGetString/glGetIntegerv, used before and beside glow: glow panics
/// on a NULL or non-UTF-8 string from the driver, and the app aborts on
/// panic.
struct RawGl {
    get_string: unsafe extern "C" fn(u32) -> *const u8,
    get_integerv: unsafe extern "C" fn(u32, *mut i32),
}

impl RawGl {
    fn load(sdl: &mut Sdl) -> Option<RawGl> {
        let get_string = sdl.gl_proc_address(c"glGetString");
        let get_integerv = sdl.gl_proc_address(c"glGetIntegerv");
        if get_string.is_null() || get_integerv.is_null() {
            return None;
        }
        Some(RawGl {
            get_string: unsafe {
                std::mem::transmute::<*const c_void, unsafe extern "C" fn(u32) -> *const u8>(get_string)
            },
            get_integerv: unsafe {
                std::mem::transmute::<*const c_void, unsafe extern "C" fn(u32, *mut i32)>(get_integerv)
            },
        })
    }

    fn string(&self, name: u32) -> Option<String> {
        let ptr = unsafe { (self.get_string)(name) };
        if ptr.is_null() {
            return None;
        }
        Some(unsafe { CStr::from_ptr(ptr.cast()) }.to_string_lossy().into_owned())
    }

    fn utf8_ok(&self, name: u32) -> bool {
        let ptr = unsafe { (self.get_string)(name) };
        !ptr.is_null() && unsafe { CStr::from_ptr(ptr.cast()) }.to_str().is_ok()
    }

    fn integer(&self, name: u32) -> i32 {
        let mut v = 0;
        unsafe { (self.get_integerv)(name, &mut v) };
        v
    }
}

/// Mirrors glow's GL_VERSION parsing so a string it cannot read is reported
/// instead of aborting.
fn glow_can_parse(version: &str) -> bool {
    let src = match version.rfind(" ES ") {
        Some(p) => &version[p + 4..],
        None => version,
    };
    let token = src.split(' ').next().unwrap_or("");
    let mut parts = token.split('.');
    let major = parts.next().is_some_and(|s| s.parse::<u32>().is_ok());
    let minor = parts.next().is_some_and(|s| {
        let s = if s.starts_with('0') { "0" } else { s.trim_end_matches('0') };
        s.parse::<u32>().is_ok()
    });
    major && minor
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn mb(kb: u64) -> u64 {
    (kb + 512) / 1024
}

/// The journal's folder: the first writable, persistent place among the
/// probed ones, or /tmp (lost on reboot) as the last resort.
fn choose_data_dir(storage: &[probe::StorageResult]) -> Option<(PathBuf, &'static str)> {
    let writable = |label: &str| {
        storage
            .iter()
            .find(|s| s.label == label && matches!(s.outcome, probe::StorageOutcome::Writable { .. }))
            .map(|s| s.path.clone())
    };
    let candidates = [
        (writable("SDL pref path"), "SDL pref path"),
        (writable("HOME").map(|h| h.join(".kpuppy-native")), "HOME"),
        (writable("app dir").map(|d| d.join("data")), "app dir"),
        (Some(std::env::temp_dir().join("kpuppy-native")), "/tmp, lost on reboot"),
    ];
    for (dir, label) in candidates {
        let Some(dir) = dir else { continue };
        if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(dir.join(".write-test"), b"").is_ok() {
            let _ = std::fs::remove_file(dir.join(".write-test"));
            return Some((dir, label));
        }
    }
    None
}

/// Posters in a few lines, for the diagnostics screen and the journal.
fn images_lines(images: &images::Images) -> Vec<String> {
    let st = &images.stats;
    let t = st.last_timing;
    let mut lines = vec![
        format!(
            "{} текстур, {:.1} МБ из {} МБ · вытеснено {} · отброшено {} · ошибок {}",
            st.textures,
            st.bytes as f64 / (1024.0 * 1024.0),
            images.budget >> 20,
            st.evicted,
            st.dropped,
            st.failed
        ),
        format!(
            "декодировано {}: {:.1} мс в среднем, худшее {:.0} мс ({} потока)",
            st.decoded,
            st.decode_ms.mean(),
            st.decode_ms.max,
            images.workers()
        ),
        format!(
            "последний: JPEG {}×{} (декодирован {}×{}), чтение {:.1}, JPEG {:.1}, масштаб {:.1} мс",
            t.source.0, t.source.1, t.decoded.0, t.decoded.1, t.read_ms, t.decode_ms, t.scale_ms
        ),
        format!(
            "загружено {} ({:.0} мс в среднем), с диска {}, ошибок загрузки {}",
            st.downloaded,
            st.download_ms.mean(),
            st.from_disk,
            st.download_failed
        ),
        format!(
            "в GPU {} (в текстуры вытесненных {}): {:.2} мс в среднем, худшее {:.1} мс · ждут {}",
            st.uploaded,
            st.reused,
            st.upload_ms.mean(),
            st.upload_ms.max,
            st.queued + st.busy + st.pending
        ),
    ];
    if let Some(e) = &st.last_error {
        lines.push(format!("последняя ошибка: {e}"));
    }
    lines
}

/// The parts of a frame that the slow-frame breakdown gives for the frame
/// before a slow one.
#[derive(Clone, Copy, Default)]
struct FrameParts {
    events: f32,
    /// Of `events`: answers from the network.
    answers: f32,
    draw: f32,
    build: f32,
    text: f32,
    /// Of `draw`: the driver taking the quads.
    driver: f32,
    swap: f32,
    layouts: usize,
    glyphs: usize,
    uploads: u32,
}

impl FrameParts {
    /// The app's own time: input, drawing and handing the frame over.
    fn own(&self) -> f32 {
        self.events + self.draw + self.swap
    }

    fn describe(&self) -> String {
        format!(
            "draw {:.0} (build {:.0} with text {:.1}, driver {:.1}) · swap {:.0} ms, {} layouts, {} glyphs, {} uploads",
            self.draw, self.build, self.text, self.driver, self.swap, self.layouts, self.glyphs, self.uploads
        )
    }
}

/// Builds the report and sends it if there is where to; shows it page by
/// page on the diagnostics screen, or its number in the settings.
#[allow(clippy::too_many_arguments)]
fn make_report(
    app: &mut App,
    by: app::AskedBy,
    view: &ui::View,
    text: &mut text::Text,
    build: &str,
    now: f64,
    scale: f32,
    draw_w: i32,
) {
    let now_unix = probe::unix_now();
    let seed = now_unix ^ (u64::from(std::process::id()) << 32) ^ (now * 1e6) as u64;
    let mut report = report::Report::new(report::short_id(seed), now_unix, &version_label(), build);
    let perf = match app.stats.frame_ms(now, 10.0) {
        Some((avg, max)) => format!(
            "{:.0} fps · frame {avg:.1} ms, worst in 10 s {max:.1} ms · slow frames {} in 10 s, {} in total ({} held by the TV){}",
            app.stats.fps(now),
            app.stats.long_recent(),
            app.stats.long_frames,
            app.stats.held_frames,
            app.stats.work_ms(now, 10.0).map_or(String::new(), |(a, m)| format!(" · work {a:.1} ms, worst {m:.1}"))
        ),
        None => "no frame timing yet".to_owned(),
    };
    report.section(
        "Summary",
        [
            format!(
                "TV {} · firmware {}",
                or_dash(&app.telling.teller.about.model),
                or_dash(&app.telling.teller.about.firmware)
            ),
            format!("uptime {:.0} s", now),
            format!("previous run: {}", app.journal.previous.describe()),
            format!("journal: {}", view.journal_place),
            format!("frames {} · {perf}", view.frames),
            format!("texture memory {:.1} MB", view.texture_bytes as f64 / (1024.0 * 1024.0)),
            format!("keys seen {} · pointer moves {} · wheel {}", app.seen.keys.len(), app.motion_events, app.wheel.1),
        ],
    );
    report.section(
        "Remote keys (scancode name · keycode name)",
        app.seen.keys.iter().map(|k| format!("{} · pressed ×{} · released ×{}", k.label, k.presses, k.releases)),
    );
    report.section("Posters", view.images.iter().cloned());
    report.section("System", view.system.iter().cloned());
    report.section("Journal, this run", app.journal.entries().map(|e| e.line()));
    if !app.journal.previous_tail.is_empty() {
        report.section("Journal, previous run (last lines)", app.journal.previous_tail.iter().cloned());
    }
    report.fit_size();
    let json = report.to_json();
    // The latest report also stays on disk.
    if let Some(dir) = app.journal.dir() {
        let _ = std::fs::write(dir.join("last-report.json"), &json);
    }
    let contents = report.text_lines().join("\n");
    let event = sentry::Event::report(&report.id, contents, &version_label(), app.run(now));
    let sending = app.telling.report(&report.id, &event);
    if by == app::AskedBy::Settings && sending != sentry::Sending::Nowhere {
        app.journal.log(uptime_ms(), "info", &format!("report {} built: {} bytes", report.id, json.len()));
        app.browse.pages.settings.report = Some((report.id, sending));
        return;
    }
    let style = text::Style { font: text::REGULAR, px: ui::REPORT_TEXT_PX * scale };
    let width = draw_w as f32 - 2.0 * ui::REPORT_MARGIN * scale;
    let mut lines = Vec::new();
    for line in report.text_lines() {
        lines.extend(text.wrap(style, &line, width));
    }
    let pages = report::paginate(lines, ui::report_lines_per_page());
    let summary = format!("report {} built: {} pages, {} bytes", report.id, pages.len(), json.len());
    app.journal.log(uptime_ms(), "info", &summary);
    app.push(Screen::Report(ReportView { id: report.id, sending, pages, page: 0 }), now);
}

fn or_dash(text: &str) -> &str {
    if text.is_empty() { "—" } else { text }
}

fn main() {
    let start = *START.get_or_init(Instant::now);
    crash::started();
    crash::no_core_files();
    let ms_since = |at: Instant| at.duration_since(start).as_secs_f64() * 1000.0;
    let args = Args::parse(std::env::args().skip(1));
    let commit = option_env!("KPUPPY_BUILD_COMMIT").unwrap_or("dev");
    let date = option_env!("KPUPPY_BUILD_DATE").unwrap_or("local build");
    let build = format!("{commit} {date}");
    let version = version_label();
    if cfg!(target_arch = "arm") {
        complete_environment();
    }
    unsafe { libc::signal(libc::SIGTERM, on_term as *const () as libc::sighandler_t) };

    let mut sdl = Sdl::load().unwrap_or_else(|e| {
        // The storage is not known yet: the settings of the app's own folder.
        let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
        let _ = TELLER.set(teller(sentry::DSN, &settings::Local::load(dir.as_ref()), None, &build));
        fatal(&e)
    });

    // Storage and the journal come before SDL_Init, so a failure from here
    // on is recorded and shows up in the next run's report.
    let now_unix = probe::unix_now();
    let exe = std::env::current_exe().ok();
    let mut storage_dirs: Vec<(String, PathBuf)> = Vec::new();
    if let Some(dir) = exe.as_ref().and_then(|e| e.parent()) {
        storage_dirs.push(("app dir".into(), dir.to_path_buf()));
    }
    if let Ok(home) = std::env::var("HOME") {
        storage_dirs.push(("HOME".into(), PathBuf::from(home)));
    }
    match sdl.pref_path("KPuppy", "native") {
        Some(p) => storage_dirs.push(("SDL pref path".into(), PathBuf::from(p))),
        None => storage_dirs.push(("SDL pref path".into(), PathBuf::from("(none)"))),
    }
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
        storage_dirs.push(("XDG_RUNTIME_DIR".into(), PathBuf::from(dir)));
    }
    storage_dirs.push(("/tmp".into(), PathBuf::from("/tmp")));
    let storage: Vec<probe::StorageResult> =
        storage_dirs.iter().map(|(label, path)| probe::probe_dir(label, path, &version, now_unix)).collect();
    let data_dir = choose_data_dir(&storage);
    let journal = journal::Journal::open(data_dir.as_ref().map(|(d, _)| d.as_path()), &version, now_unix);
    if let Some(dir) = journal.dir() {
        let _ = JOURNAL_DIR.set(dir.to_path_buf());
    }
    let journal_place = match &data_dir {
        Some((dir, label)) => format!("{} ({label})", dir.display()),
        None => "memory only: no writable folder".to_owned(),
    };
    install_crash_handlers();
    let mut app = App::new(journal);
    // On the TV the player's streams go to the media server; elsewhere a
    // simulated stream stands in (native/SPEC.md section 5).
    if cfg!(target_arch = "arm") || media_server_wanted() {
        app.opener = Box::new(|uri: &str, window: &str| {
            media::Media::load(uri, window, APP_ID).map(|m| Box::new(m) as Box<dyn player::Stream>)
        });
    }
    app.journal.log(
        uptime_ms(),
        "info",
        &format!("start {APP_ID} {version} (package {PACKAGE_VERSION}) build {build}"),
    );
    app.journal.log(uptime_ms(), "info", &format!("previous run: {}", app.journal.previous.describe()));
    if let Some(params) = &args.launch_params {
        app.journal.log(uptime_ms(), "info", &format!("launch params {params}"));
    }
    #[cfg(feature = "test-channel")]
    let mut control = test_build::start(&mut app);

    // KinoPub: the session and the last home screen from the data folder.
    #[cfg_attr(not(feature = "test-channel"), allow(unused_mut))]
    let mut net_dir = data_dir.as_ref().map(|(d, _)| d.clone());
    // Test builds: the made-up KinoPub for this launch, with its own folder.
    #[cfg(feature = "test-channel")]
    let fake = test_build::fake_kinopub(&mut app, &mut net_dir);
    #[cfg(feature = "test-channel")]
    if fake.is_some() {
        // Nobody speaks to a test: these words are heard.
        let words = std::env::var("KPUPPY_SAYS").unwrap_or_else(|_| "при".into());
        app.listener = Box::new(move |_| voice::Voice::pretend(&words, Duration::from_millis(220)));
    }
    // Pictures of the interface: no banner, no frame-rate line, a fixed clock.
    #[cfg(feature = "test-channel")]
    let showcase = fake.as_ref().and_then(|f| f.showcase.as_ref());
    #[cfg(feature = "test-channel")]
    if showcase.is_some() {
        app.hud = false;
    }
    let (lang, lang_source) = locale::initial(net_dir.as_deref());
    app.set_language(lang, 0.0);
    app.journal.log(uptime_ms(), "info", &format!("interface language {} ({lang_source})", lang.code()));
    let locale_answer = locale::ask_webos();
    let (model_known, model_answer) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new().name("kpuppy-model".into()).spawn(move || model_known.send(probe::tv_model()));
    // KinoPub sees the device as the web app on this TV: same user agent,
    // same entry in the account's device list (no app name).
    let (hardware, user_agent) = kinopub::web_identity(probe::webos_release().as_deref());
    // The media server asks for streams as the web app's player does.
    media::set_user_agent(user_agent.clone());
    #[cfg_attr(not(feature = "test-channel"), allow(unused_mut))]
    let mut transport: Arc<dyn net::Transport> = Arc::new(net::Http::new(user_agent));
    #[cfg_attr(not(feature = "test-channel"), allow(unused_mut))]
    let mut api_base = kinopub::base_url();
    #[cfg(feature = "test-channel")]
    if let Some(f) = &fake {
        transport = Arc::clone(f) as Arc<dyn net::Transport>;
        api_base = fake::BASE.to_owned();
    }
    // The photos of people are not KinoPub's: their services are told who asks.
    #[cfg_attr(not(feature = "test-channel"), allow(unused_mut))]
    let mut portraits: Arc<dyn net::Transport> =
        Arc::new(net::Http::within(people::PATIENCE, people::USER_AGENT.to_owned()));
    #[cfg(feature = "test-channel")]
    if fake.is_some() {
        portraits = Arc::new(fake::Portraits);
    }
    if api_base != kinopub::BASE_URL {
        app.journal.log(uptime_ms(), "warn", "KinoPub requests go to a test server (KPUPPY_API_BASE)");
    }
    app.connect(
        app::Network {
            transport: Arc::clone(&transport),
            base: api_base,
            dir: net_dir.clone(),
            hardware,
            photos: Some(Arc::clone(&portraits)),
        },
        0.0,
    );

    // Crashes, errors and reports for the owner (src/sentry.rs).
    #[cfg_attr(not(feature = "test-channel"), allow(unused_mut))]
    let (mut dsn, mut stand_in) = (sentry::DSN, None::<Arc<dyn net::Transport>>);
    #[cfg(feature = "test-channel")]
    if fake.is_some() {
        dsn = fake::Sentry::DSN;
        stand_in = Some(Arc::new(fake::Sentry));
    }
    let mut teller = teller(dsn, &app.local, net_dir.clone(), &build);
    teller.about.language = app.lang.code();
    let _ = TELLER.set(teller.clone());
    let crash = last_crash(&app.journal);
    if crash.is_some()
        && let Ok(Some(tv)) = model_answer.recv_timeout(Duration::from_millis(1500))
    {
        // Rare enough to wait a moment for it.
        (teller.about.model, teller.about.firmware) = tv;
    }
    app.telling = sentry::Telling::new(teller, stand_in);
    app.browse.pages.settings.can_tell = app.telling.teller.works();
    if let Some(event) = &crash {
        if !event.soon() {
            app.telling.crashed(event);
        } else if app.telling.teller.tell(event) {
            // This run may end as soon as the last one did.
            app.journal.log(uptime_ms(), "info", "the last run ended soon after its start: told of at once");
        }
    }

    // Receive Back and Exit instead of letting the TV handle them
    // (LG SDL hints from SDL_webOS.h; ignored by other SDL builds).
    sdl.set_hint("SDL_WEBOS_ACCESS_POLICY_KEYS_BACK", "true");
    sdl.set_hint("SDL_WEBOS_ACCESS_POLICY_KEYS_EXIT", "true");
    // The pointer hides after 5 s without moving, as in other webOS apps
    // (without the hint it stays on screen).
    sdl.set_hint("SDL_WEBOS_CURSOR_SLEEP_TIME", "5000");
    sdl.init(sdl::INIT_VIDEO).unwrap_or_else(|e| fatal(&format!("SDL_Init: {e}")));
    let t_sdl = Instant::now();

    let (window, gl_context, gl_config) = create_window(&sdl, &args).unwrap_or_else(|e| {
        sdl.quit();
        fatal(&format!("no OpenGL ES 2 window: {e}"))
    });
    let swap_ok = sdl.gl_set_swap_interval(if args.vsync { 1 } else { 0 });
    let raw = RawGl::load(&mut sdl).unwrap_or_else(|| fatal("glGetString is not available"));
    let gl_version = raw.string(glow::VERSION).unwrap_or_default();
    if !glow_can_parse(&gl_version) || !raw.utf8_ok(glow::VERSION) || !raw.utf8_ok(glow::EXTENSIONS) {
        fatal(&format!("unexpected GL_VERSION \"{gl_version}\""));
    }
    let gl = unsafe { glow::Context::from_loader_function_cstr(|name| sdl.gl_proc_address(name)) };
    let mut gfx = gfx::Gfx::new(gl).unwrap_or_else(|e| fatal(&format!("GL setup: {e}")));
    let t_gl = Instant::now();

    let mut text = text::Text::new(&fonts::ALL).unwrap_or_else(|e| fatal(&format!("fonts: {e}")));
    let t_fonts = Instant::now();
    // Posters: downloaded, kept on disk and decoded on four worker threads
    // at a lower priority (waiting for the network takes most of their
    // time), textures kept under 48 MB.
    let poster_cache = |limit| net_dir.as_ref().map(|d| images::DiskCache { dir: d.join("posters"), limit });
    if let Some(cache) = poster_cache(POSTER_CACHE_BYTES) {
        let folder = data_dir.as_ref().map(|(d, _)| d.clone());
        std::thread::spawn(move || {
            cache.trim();
            folder.map(|f| crash::remove_core_files(&f))
        });
    }
    let fetcher =
        images::Fetcher { transport: Arc::clone(&transport), portraits, cache: poster_cache(POSTER_CACHE_BYTES) };
    let mut images = images::Images::new(4, 48 << 20, Some(fetcher));
    // Where everything that moves is, and what stands behind the pages.
    let mut motion = motion::Motion::new();
    let mut stage = stage::Stage::default();
    app.journal.log(
        uptime_ms(),
        "info",
        &format!(
            "posters: {} threads, texture budget {} MB, disk cache {} MB {}",
            images.workers(),
            images.budget >> 20,
            POSTER_CACHE_BYTES >> 20,
            if net_dir.is_some() { "in the data folder" } else { "off (no data folder)" }
        ),
    );

    // Platform facts, gathered once.
    app.tv_keyboard = sdl.has_tv_keyboard();
    let sdl_version = sdl.linked_version();
    let driver = sdl.video_driver().unwrap_or_else(|| "?".into());
    let picture = if sdl.has_exported_windows() {
        "through a window of its own"
    } else if acb::here() {
        app.app_events = true;
        "on the TV's video plane (ACB)"
    } else {
        "—"
    };
    let mode = sdl.current_display_mode(0).or_else(|| sdl.desktop_display_mode(0));
    let panel = sdl.webos_panel_resolution();
    let webos_refresh = sdl.webos_refresh_rate();
    let refresh_hz =
        webos_refresh.filter(|&r| r > 0).or(mode.map(|m| m.refresh_rate).filter(|&r| r > 0)).unwrap_or(60) as f32;
    let (mut win_w, mut win_h) = sdl.window_size(window);
    let (mut draw_w, mut draw_h) = sdl.drawable_size(window);
    acb::set_size(draw_w, draw_h);

    let cpu = probe::parse_cpuinfo(&probe::read_small("/proc/cpuinfo").unwrap_or_default());
    let mem = probe::parse_meminfo(&probe::read_small("/proc/meminfo").unwrap_or_default());
    let extensions: Vec<String> =
        raw.string(glow::EXTENSIONS).unwrap_or_default().split_whitespace().map(str::to_owned).collect();
    let has_ext = |name: &str| extensions.iter().any(|e| e == name);
    let attr = |a| sdl.gl_get_attribute(a).map_or("?".to_owned(), |v| v.to_string());

    let libs = probe::libraries_present(
        &["/usr/lib", "/lib"],
        &[
            ("SDL2", "libSDL2-2.0.so"),
            ("GLESv2", "libGLESv2.so"),
            ("EGL", "libEGL.so"),
            ("wayland", "libwayland-client.so"),
            ("NDL", "libNDL_directmedia.so"),
            ("starfish", "libstarfish-media-pipeline.so"),
            ("GStreamer", "libgstreamer-1.0.so"),
            ("playerAPIs", "libplayerAPIs.so"),
            ("avcodec", "libavcodec.so"),
            ("PulseAudio", "libpulse.so"),
            ("curl", "libcurl.so"),
            ("OpenSSL", "libssl.so"),
        ],
    );
    let present: Vec<&str> = libs.iter().filter(|(_, p)| *p).map(|(n, _)| *n).collect();
    let missing: Vec<&str> = libs.iter().filter(|(_, p)| !*p).map(|(n, _)| *n).collect();
    let (font_count, font_names) = probe::system_fonts(Path::new("/usr/share/fonts"));
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "—".into());

    let mut system = Vec::new();
    let mut device = probe::webos_release().unwrap_or_else(|| "webOS: version not found (not a TV?)".into());
    if let Some(model) = probe::device_tree_model() {
        device.push_str(&format!(" · {model}"));
    }
    system.push(device.clone());
    system.push(format!("Previous run: {}", app.journal.previous.describe()));
    system.push(format!("{} · glibc {} · {}", probe::uname(), probe::glibc_version(), probe::ids()));
    // On 32-bit ARM the CPU's features come from AT_HWCAP: 64-bit kernels
    // list arm64 names in /proc/cpuinfo, not the ones a 32-bit program uses.
    let hwcap = if cfg!(target_arch = "arm") { probe::auxv_hwcap() } else { None };
    let mut cpu_line = format!("CPU: {}", cpu.summary(hwcap));
    if let Some(hw) = &cpu.hardware {
        cpu_line.push_str(&format!(" · {hw}"));
    }
    system.push(cpu_line);
    system.push(match mem.available_kb {
        Some(avail) => format!("RAM: {} MB, available {} MB", mb(mem.total_kb), mb(avail)),
        None => format!("RAM: {} MB", mb(mem.total_kb)),
    });
    system.push(format!(
        "SDL {}.{}.{} · driver {driver} · webOS extensions {} · key events {} · {}",
        sdl_version.major,
        sdl_version.minor,
        sdl_version.patch,
        yes_no(sdl.has_webos_extensions()),
        sdl.key_layout().name(),
        sdl.library_path
    ));
    let mode_text = match mode {
        Some(m) => format!("{}×{}@{} {}", m.w, m.h, m.refresh_rate, sdl::pixel_format_name(m.format)),
        None => "unknown".into(),
    };
    let panel_text = panel.map_or("—".to_owned(), |(w, h)| format!("{w}×{h}"));
    let refresh_text = webos_refresh.map_or("—".to_owned(), |r| format!("{r} Hz"));
    let display = format!(
        "Display {mode_text} · panel {panel_text} · webOS refresh {refresh_text} · displays {} · modes {}",
        sdl.num_displays(),
        sdl.num_display_modes(0)
    );
    let display_line_index = system.len();
    system.push(display.clone());
    let window_line_index = system.len();
    system.push(String::new()); // window and drawable size, filled in each frame
    system.push(format!("Picture of a film: {picture}"));
    system.push(format!(
        "GL: {} · {}",
        raw.string(glow::RENDERER).unwrap_or_default(),
        raw.string(glow::VENDOR).unwrap_or_default()
    ));
    system.push(format!("{gl_version} · GLSL {}", raw.string(glow::SHADING_LANGUAGE_VERSION).unwrap_or_default()));
    system.push(format!(
        "GL config ({gl_config}): RGBA {}/{}/{}/{} · depth {} · stencil {} · swap interval {}{} · max texture {}",
        attr(gl_attr::RED_SIZE),
        attr(gl_attr::GREEN_SIZE),
        attr(gl_attr::BLUE_SIZE),
        attr(gl_attr::ALPHA_SIZE),
        attr(gl_attr::DEPTH_SIZE),
        attr(gl_attr::STENCIL_SIZE),
        sdl.gl_swap_interval(),
        if swap_ok { "" } else { " (set failed)" },
        raw.integer(glow::MAX_TEXTURE_SIZE)
    ));
    system.push(format!(
        "GL extensions {}: EGL_image_external {} · NPOT {} · BGRA8888 {} · VAO {} · packed depth/stencil {}",
        extensions.len(),
        yes_no(has_ext("GL_OES_EGL_image_external")),
        yes_no(has_ext("GL_OES_texture_npot") || has_ext("GL_ARB_texture_non_power_of_two")),
        yes_no(has_ext("GL_EXT_texture_format_BGRA8888")),
        yes_no(has_ext("GL_OES_vertex_array_object")),
        yes_no(has_ext("GL_OES_packed_depth_stencil"))
    ));
    let startup_line_index = system.len();
    system.push("Startup: measuring…".into());
    system.push(format!("exe {}", exe.as_ref().map_or("?".into(), |e| e.display().to_string())));
    system.push(format!("launch params {}", args.launch_params.as_deref().unwrap_or("—")));
    system.push(format!("Journal: {journal_place}"));
    for s in &storage {
        system.push(s.describe(now_unix));
    }
    let list = |names: &[&str]| if names.is_empty() { "—".to_owned() } else { names.join(", ") };
    system.push(format!("Libraries present: {} · missing: {}", list(&present), list(&missing)));
    system.push(if font_count > 0 {
        format!("Fonts in /usr/share/fonts: {font_count} ({}…)", font_names.join(", "))
    } else {
        "Fonts in /usr/share/fonts: none found".into()
    });
    system.push(format!(
        "LANG={} · WAYLAND_DISPLAY={} · XDG_RUNTIME_DIR={} · APPID={}",
        env("LANG"),
        env("WAYLAND_DISPLAY"),
        env("XDG_RUNTIME_DIR"),
        env("APPID")
    ));
    let t_probe = Instant::now();

    // The window and start-up lines are filled in later and logged then.
    for line in system.iter().filter(|l| !l.is_empty() && !l.starts_with("Startup: measuring")) {
        eprintln!("kpuppy-native: {line}");
        app.journal.log(uptime_ms(), "info", line);
    }
    // The whole list goes to the journal only: later stages (video, effects)
    // need to know what the TV's driver offers.
    app.journal.log(uptime_ms(), "info", &format!("GL extension list: {}", extensions.join(" ")));

    let mut view = ui::View {
        title: "KPuppy Native · пульт и система".into(),
        meta: if cfg!(feature = "test-channel") {
            format!("v{version} (пакет {PACKAGE_VERSION}) · {commit} · {date}")
        } else {
            format!("v{version} · {commit} · {date}")
        },
        system,
        refresh_hz,
        frames: 0,
        device,
        display,
        journal_place,
        texture_bytes: gfx.texture_bytes(),
        images: Vec::new(),
        atlas: (0, false),
        painted: (0.0, 0),
        most_painted: std::cell::Cell::default(),
        test_banner: None,
    };
    let mut hud = browse_ui::Hud::default();
    let mut images_text_at = -1.0f64;
    // Glyphs of the browsing screens are made during the first frames
    // (before slow frames are counted), not while the user scrolls.
    let mut warmup = text::Warmup::browsing(draw_h.max(1) as f32 / 1080.0, app.lang);
    let mut warmed = false;
    let mut warm_frames = 0u32;
    let scales = |draw: (i32, i32), win: (i32, i32)| {
        let scale = draw.1.max(1) as f32 / 1080.0;
        let base = (draw.0 as f32 / scale, draw.1 as f32 / scale);
        let pointer = (draw.0 as f32 / win.0.max(1) as f32 / scale, draw.1 as f32 / win.1.max(1) as f32 / scale);
        (scale, base, pointer)
    };
    let (_, base, pointer) = scales((draw_w, draw_h), (win_w, win_h));
    app.set_view(base);
    app.pointer_scale = pointer;

    // Test-only: KPUPPY_TEST_CRASH=panic|segv crashes after
    // KPUPPY_TEST_CRASH_FRAME frames (default 60), to check crash reports.
    let test_crash = std::env::var("KPUPPY_TEST_CRASH").ok();
    let test_crash_frame: u64 =
        std::env::var("KPUPPY_TEST_CRASH_FRAME").ok().and_then(|v| v.parse().ok()).unwrap_or(60);

    // Slow frames go to the journal with where the time went: more than 1.5
    // presentation intervals once the rate is measured, before that more
    // than four intervals at the reported rate (at most 60 Hz).
    let fallback_ms = 1000.0 / refresh_hz.min(60.0);
    let mut slow_detail = String::new();
    let mut last_frame_end = Instant::now();
    let mut previous_parts = FrameParts::default();
    #[cfg(feature = "test-channel")]
    let mut snapshot_replies: Vec<std::sync::mpsc::Sender<control::Reply>> = Vec::new();
    let (mut slow_pending, mut slow_worst, mut slow_logged_at) = (0u32, 0.0f32, 0.0f64);
    let mut pointer_hide_failed = false;
    // The drawing rested before this frame.
    let mut rested = false;
    // Test builds: a film of the interface has its own, even time.
    #[cfg(feature = "test-channel")]
    let mut film = film::Film::from_env();
    loop {
        let now = start.elapsed().as_secs_f64();
        #[cfg(feature = "test-channel")]
        let now = film.as_mut().map_or(now, film::Film::next_frame);
        let (journal_before, layouts_before, glyphs_before) = (app.journal.total, text.layouts_built, text.rasterized);
        let text_time_before = text.text_time;
        let answers_before = app.answers_time;
        let driver_before = gfx.driver_time;
        let mut events = 0u32;
        while let Some(event) = sdl.poll_event() {
            if let Some(layout) = sdl.take_key_layout_switch() {
                let line = format!("key events have the {} layout; switched to it", layout.name());
                app.journal.log(uptime_ms(), "warn", &line);
            }
            app.handle(&event, now, &sdl);
            events += 1;
        }
        if ASKED_TO_END.load(Ordering::Relaxed) {
            app.request_exit("the TV asked the app to end (SIGTERM)");
        }
        app.update(now);
        match app.text_input.take() {
            Some(true) => {
                if !sdl.start_text_input() {
                    app.journal.log(uptime_ms(), "warn", "this SDL has no text input");
                }
            }
            Some(false) => sdl.stop_text_input(),
            None => {}
        }
        if app.exit.is_some() {
            break;
        }
        if let Ok(answer) = locale_answer.try_recv() {
            match answer {
                Ok(locale) => match i18n::Lang::from_locale(&locale) {
                    Some(lang) => {
                        app.journal.log(uptime_ms(), "info", &format!("TV menu language {locale}"));
                        app.set_tv_language(lang, now);
                        locale::remember(net_dir.as_deref(), lang);
                    }
                    None => {
                        let line =
                            format!("TV menu language {locale} is not one of the app's; keeping {}", app.lang.code());
                        app.journal.log(uptime_ms(), "info", &line);
                    }
                },
                Err(e) => app.journal.log(uptime_ms(), "info", &format!("TV menu language unknown: {e}")),
            }
        }
        if let Ok(Some(tv)) = model_answer.try_recv() {
            app.journal.log(uptime_ms(), "info", &format!("TV {}, firmware {}", tv.0, tv.1));
            (app.telling.teller.about.model, app.telling.teller.about.firmware) = tv;
        }
        app.network(now);
        // A remote key hides the pointer: the keys lead now (webOS apps do
        // the same); moving the remote shows it again.
        if std::mem::take(&mut app.hide_pointer)
            && let Some(done) = sdl.webos_cursor_visibility(false)
            && !done
            && !pointer_hide_failed
        {
            pointer_hide_failed = true;
            app.journal.log(uptime_ms(), "warn", "SDL_webOSCursorVisibility(false) failed");
        }
        if app.size_changed {
            app.size_changed = false;
            (win_w, win_h) = sdl.window_size(window);
            (draw_w, draw_h) = sdl.drawable_size(window);
            acb::set_size(draw_w, draw_h);
        }
        let (scale, base, pointer) = scales((draw_w, draw_h), (win_w, win_h));
        app.set_view(base);
        app.pointer_scale = pointer;
        // Content scrolling under a still pointer (wheel) moves the hover,
        // as in the browser.
        if *app.top() == Screen::Browse
            && app.browse.pointer_active
            && let Some((cx, cy)) = app.cursor
        {
            let (x, y) = app.base_point(cx, cy);
            app.browse.hover(x, y, now);
        }
        #[cfg(feature = "test-channel")]
        {
            let frame_info = test_build::FrameInfo { draw_w, draw_h, refresh_hz };
            snapshot_replies.extend(test_build::handle(
                &mut control,
                &mut app,
                &sdl,
                &view,
                &images.stats,
                &frame_info,
                fake.as_deref(),
                film.as_mut().map_or_else(Vec::new, |f| f.due(now)),
                now,
            ));
            if film.as_ref().is_some_and(|f| f.ended) {
                app.exit = Some("the film is done".into());
            }
            view.test_banner = showcase.is_none().then(|| test_build::banner(&control, fake.is_some()));
        }
        if let Some(by) = app.report_requested.take() {
            make_report(&mut app, by, &view, &mut text, &build, now, scale, draw_w);
        }
        if !app.visible {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }

        let t_input = Instant::now();
        view.system[window_line_index] =
            format!("Window {win_w}×{win_h} · drawable {draw_w}×{draw_h} · UI scale {scale:.2}");
        let cursor_px = app.cursor.map(|(x, y)| {
            (x as f32 * draw_w as f32 / win_w.max(1) as f32, y as f32 * draw_h as f32 / win_h.max(1) as f32)
        });
        if !warmed && view.frames >= 1 {
            warm_frames += 1;
            warmed = text.warm(&mut gfx, &mut warmup, Duration::from_millis(6));
            if warmed {
                let line = format!(
                    "glyph warm-up: {} glyphs and icons made ({} checked) in {warm_frames} frames; atlas rows {} of {}",
                    warmup.made,
                    warmup.total(),
                    text.atlas_used_rows(),
                    gfx::ATLAS_H
                );
                app.journal.log(uptime_ms(), "info", &line);
            }
        }
        view.texture_bytes = gfx.texture_bytes();
        view.atlas = (text.atlas_used_rows(), text.atlas_full);
        // Before the new frame starts these are the last one's.
        view.painted = (gfx.overdraw(), gfx.draw_calls);
        view.most_painted.set(view.most_painted.get().max(view.painted.0));
        if *app.top() == Screen::Diagnostics && now - images_text_at >= 0.25 {
            images_text_at = now;
            view.images = images_lines(&images);
        }
        // Player research (test builds): the window turns transparent so the
        // TV's video plane shows, with a panel of what the probe sees.
        #[cfg(feature = "test-channel")]
        let video_lines = test_build::video_lines(&control);
        #[cfg(not(feature = "test-channel"))]
        let video_lines: Option<Vec<String>> = None;
        // The player's video window: made when it wants one, removed once
        // the player is gone and every stream let go of it.
        manage_video_window(&mut app, &sdl, window);
        for url in app.prefetch.drain(..) {
            if let Some(picture) = item_ui::wide_picture(&url, base, scale) {
                images.prefetch(picture.key, 5, || picture.source.clone());
            }
        }
        let player_shows = scene::video_shows(&app);
        gfx.transparent = video_lines.is_some() || player_shows || app.left.picture.is_some();
        let t_begin = Instant::now();
        gfx.begin(draw_w, draw_h, ui::BG);
        images.begin_frame(now);
        let t_begun = Instant::now();
        if let Some(lines) = &video_lines {
            let mut screen = ui::Screen { gfx: &mut gfx, text: &mut text, s: scale, width: draw_w as f32 };
            ui::draw_video_probe(&mut screen, lines);
        } else if matches!(app.top(), Screen::Browse | Screen::Auth | Screen::Item | Screen::Seasons | Screen::Player) {
            let unix = probe::unix_now() as i64;
            #[cfg(feature = "test-channel")]
            let unix = showcase.map_or(unix, |s| s.clock(unix));
            let mut painter = browse_ui::Painter {
                gfx: &mut gfx,
                text: &mut text,
                images: &mut images,
                s: scale,
                now,
                unix,
                lang: app.lang,
                blocked: app.blocked(),
                clips: Vec::new(),
                top_inset: if view.test_banner.is_some() { 30.0 } else { 0.0 },
                motion: &mut motion,
                stage: &mut stage,
                pressed: app.flash(input::Button::Ok, now),
                starting: false,
                starting_slow: false,
                live: true,
                pointer: app.pointer(now),
                people: &app.people,
                top_edge: None,
            };
            painter.motion.begin(now);
            #[cfg(feature = "test-channel")]
            {
                let left = app.left.player.as_ref().filter(|_| app.left.picture.is_some()).map(|(p, _)| p);
                let player = app.player.as_ref().filter(|_| player_shows).or(left);
                if let Some(player) = player.filter(|_| showcase.is_some()) {
                    player_ui::draw_still(&mut painter, player, base);
                }
            }
            scene::draw(&mut painter, &app, base);
            if app.hud && *app.top() == Screen::Browse {
                hud.update(&app.stats, painter.images, now);
                let top = if view.test_banner.is_some() { 30.0 } else { 0.0 };
                hud.draw(&mut painter, &app.stats, base, top);
            }
        }
        if video_lines.is_none() {
            let mut screen = ui::Screen { gfx: &mut gfx, text: &mut text, s: scale, width: draw_w as f32 };
            ui::draw(&mut screen, &app, &view, now, cursor_px);
        }
        let t_built = Instant::now();
        gfx.end();
        let t_flushed = Instant::now();
        images.end_frame(&mut gfx);
        let t_images = Instant::now();
        text.end_frame();
        #[cfg_attr(not(feature = "test-channel"), allow(unused_mut))]
        let mut frame_notes: Vec<&str> = Vec::new();
        #[cfg(feature = "test-channel")]
        if !snapshot_replies.is_empty() {
            frame_notes.push("snapshot");
            let rgba = gfx.read_pixels(draw_w, draw_h);
            for reply in snapshot_replies.drain(..) {
                let pixels = control::Reply::Pixels { width: draw_w as u32, height: draw_h as u32, rgba: rgba.clone() };
                let _ = reply.send(pixels);
            }
        }
        #[cfg(feature = "test-channel")]
        if let Some(f) = film.as_mut().filter(|f| f.wants_frame()) {
            f.frame(&gfx.read_pixels(draw_w, draw_h));
        }
        let t_draw = Instant::now();
        app.stats.record_work(now, t_draw.duration_since(t_input).as_secs_f32() * 1000.0);
        sdl.gl_swap_window(window);
        let t_swapped = Instant::now();
        // With vsync the driver holds the first call that touches a frame
        // buffer until the display has freed one. Making that call here, at
        // the end of the frame, ends every frame in step with the display:
        // the next frame reads input and the clock right after the display
        // took this one (a frame less of input lag, animation times one
        // refresh apart), and the time between frame ends is the time
        // between frames on the screen.
        if app.visible {
            gfx.acquire(draw_w, draw_h, ui::BG);
        }
        view.frames += 1;

        let end = Instant::now();
        if let Some(hz) = app.stats.tick(end.duration_since(start).as_secs_f64()) {
            let reported = webos_refresh.map_or(String::new(), |r| format!("; webOS reports {r} Hz"));
            app.journal.log(uptime_ms(), "info", &format!("frames are presented at {hz:.0} Hz (measured{reported})"));
            view.display = format!("{} · shown at {hz:.0} Hz (measured)", view.display);
            view.system[display_line_index] = view.display.clone();
        }
        if view.frames == 1 {
            let line = format!(
                "Startup: {:.0} ms to first frame (SDL {:.0} · window+GL {:.0} · fonts {:.0} · probes {:.0} · drawing {:.0})",
                ms_since(t_swapped),
                ms_since(t_sdl),
                ms_since(t_gl) - ms_since(t_sdl),
                ms_since(t_fonts) - ms_since(t_gl),
                ms_since(t_probe) - ms_since(t_fonts),
                ms_since(t_swapped) - ms_since(t_probe)
            );
            eprintln!("kpuppy-native: {line}");
            app.journal.log(uptime_ms(), "info", &line);
            view.system[startup_line_index] = line;
        }
        // Slow frames go to the journal, at most one line every 2 seconds,
        // with the worst one's breakdown.
        let frame = end.duration_since(last_frame_end);
        let frame_ms = frame.as_secs_f32() * 1000.0;
        let threshold = app.stats.presented_ms().map_or(fallback_ms * 4.0, |ms| ms * 1.5);
        let part = |a: Instant, b: Instant| b.duration_since(a).as_secs_f32() * 1000.0;
        let parts = FrameParts {
            events: part(last_frame_end, t_input),
            answers: (app.answers_time - answers_before).as_secs_f32() * 1000.0,
            draw: part(t_input, t_draw),
            build: part(t_begun, t_built),
            text: (text.text_time - text_time_before).as_secs_f32() * 1000.0,
            driver: (gfx.driver_time - driver_before).as_secs_f32() * 1000.0,
            swap: part(t_draw, t_swapped),
            layouts: text.layouts_built - layouts_before,
            glyphs: text.rasterized - glyphs_before,
            uploads: gfx.uploads,
        };
        // A long frame after two frames the app had ready early was the TV's:
        // the display gave the buffer back late.
        let half = app.stats.presented_ms().unwrap_or(fallback_ms) / 2.0;
        let held = app.stats.last_was_long() && parts.own() < half && previous_parts.own() < half;
        if held {
            app.stats.mark_held();
        }
        // After a rest the display takes its time to give a buffer: that
        // frame is not late, nobody waits for it.
        if view.frames > 1 && !std::mem::take(&mut rested) && frame_ms > threshold {
            slow_pending += 1;
            if frame_ms > slow_worst {
                slow_worst = frame_ms;
                let screen = match app.top() {
                    Screen::Browse => app.browse.page_name(),
                    other => other.name(),
                };
                // A frame handed over late shows as a long wait in the
                // frame after it, so the previous frame's work is given too.
                // The TV's own part comes first: a report from afar has room
                // for no more than the beginning of a line.
                slow_detail = format!(
                    "swap {:.0} · wait {:.0} ms{}; {screen}; events {:.0} (answers {:.1}) · draw {:.0} (setup {:.0}, build {:.0} with text {:.1}, driver {:.1}, flush {:.0}, posters {:.0}); {events} events, {} journal lines, {} layouts, {} glyphs, {} uploads, {} draw calls, {} quads{}; the frame before: {}",
                    parts.swap,
                    part(t_swapped, end),
                    if held { ", held by the TV" } else { "" },
                    parts.events,
                    parts.answers,
                    parts.draw,
                    part(t_begin, t_begun),
                    parts.build,
                    parts.text,
                    parts.driver,
                    part(t_built, t_flushed),
                    part(t_flushed, t_images),
                    app.journal.total - journal_before,
                    parts.layouts,
                    parts.glyphs,
                    parts.uploads,
                    gfx.draw_calls,
                    gfx.quads,
                    frame_notes.iter().map(|n| format!("; {n}")).collect::<String>(),
                    previous_parts.describe()
                );
            }
        }
        previous_parts = parts;
        if slow_pending > 0 && now - slow_logged_at >= 2.0 {
            let line = format!("{slow_pending} slow frame(s), worst {slow_worst:.0} ms ({slow_detail})");
            app.journal.log(uptime_ms(), "warn", &line);
            (slow_pending, slow_worst, slow_logged_at) = (0, 0.0, now);
        }
        // If vsync is not in effect, do not spin: cap near the refresh rate.
        // With vsync, frames are about one refresh interval apart and this
        // never sleeps.
        let target = Duration::from_secs_f64(1.0 / refresh_hz as f64);
        if frame < target * 3 / 4 {
            std::thread::sleep(target - frame);
        }
        // The picture stands still: frames as before would only warm the TV
        // and take its memory from a film. A look now and then will do until
        // something changes; a key ends the rest at once.
        #[cfg(feature = "test-channel")]
        let resting = film.is_none();
        #[cfg(not(feature = "test-channel"))]
        let resting = true;
        if resting && warmed && gfx.same_frames() >= STILL && app.stats.presented_hz().is_some() && images.idle() {
            let rest = if app.player.is_some() { REST.0 } else { REST.1 };
            let until = Instant::now() + rest;
            while Instant::now() < until && !sdl.has_event() {
                std::thread::sleep(Duration::from_millis(8));
            }
            app.stats.pause();
            rested = true;
        }
        last_frame_end = Instant::now();
        if view.frames == test_crash_frame {
            match test_crash.as_deref() {
                Some("panic") => panic!("test crash requested (KPUPPY_TEST_CRASH)"),
                // A real invalid access, as a driver crash would be; raise()
                // would not do: the default handler returns from it.
                Some("segv") => unsafe { std::ptr::null_mut::<u8>().write_volatile(1) },
                _ => {}
            }
        }
        if args.frames.is_some_and(|n| view.frames >= n) {
            app.exit = Some(format!("{} frames drawn", view.frames));
            break;
        }
    }

    if slow_pending > 0 {
        let line = format!("{slow_pending} slow frame(s), worst {slow_worst:.0} ms ({slow_detail})");
        app.journal.log(uptime_ms(), "warn", &line);
    }
    #[cfg(feature = "test-channel")]
    test_build::stop_video(&mut control, &sdl);
    // The player leaves its position, then its streams unload before the
    // video window goes (at most a few seconds).
    let now = start.elapsed().as_secs_f64();
    app.shutdown_player(now);
    let waited = Instant::now();
    while !app.releasing.is_empty() && waited.elapsed() < Duration::from_secs(4) {
        app.releasing.retain_mut(|s| !s.released());
        std::thread::sleep(Duration::from_millis(30));
    }
    if let Some(api) = &mut app.api {
        // The last position must leave: a moment for the request.
        let sent = Instant::now();
        while api.busy() > 0 && sent.elapsed() < Duration::from_millis(1500) {
            let _ = api.poll();
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    if let Some(id) = app.video_window.take()
        && is_exported(&id)
    {
        sdl.webos_destroy_exported_window(&id);
    }
    // The last stream may still hold the TV's video plane: it goes with it.
    app.releasing.clear();
    if !acb::finish(Duration::from_secs(3)) {
        app.journal.log(uptime_ms(), "warn", "the TV did not take its video plane back in 3 s");
    }
    app.save_home_now();
    if let Some(api) = &mut app.api {
        api.shutdown();
    }
    let reason = app.exit.clone().unwrap_or_default();
    let summary = format!("exit: {reason} after {} frames, {} slow", view.frames, app.stats.long_frames);
    app.journal.log(uptime_ms(), "info", &summary);
    app.journal.log(uptime_ms(), "info", &images_lines(&images).join("; "));
    images.shutdown();
    eprintln!("kpuppy-native: {summary}; atlas rows used {}", text.atlas_used_rows());
    for key in &app.seen.keys {
        eprintln!("kpuppy-native: key {} ×{} (released ×{})", key.label, key.presses, key.releases);
    }
    gfx.destroy();
    sdl.gl_delete_context(gl_context);
    sdl.destroy_window(window);
    sdl.quit();
    // Marked clean only after SDL shut down without crashing.
    app.journal.close(probe::unix_now());
}

/// Stands in for the video window off the TV (the simulated player needs
/// none).
const DESKTOP_WINDOW: &str = "desktop";

fn is_exported(window: &str) -> bool {
    window != DESKTOP_WINDOW && window != acb::WINDOW
}

/// Test builds off the TV: the player asks a media server on the bus, a
/// stand-in, instead of the simulated stream (README.md, "webOS 3 and 4").
fn media_server_wanted() -> bool {
    cfg!(feature = "test-channel") && std::env::var_os("KPUPPY_MEDIA_SERVER").is_some()
}

/// Makes the player's video window when it wants one; removes it once the
/// player is gone and its streams let go. Before webOS 5 there is only the
/// TV's video plane, which each stream takes and gives back by itself
/// (src/acb.rs).
fn manage_video_window(app: &mut App, sdl: &Sdl, surface: Window) {
    let wants = app.player.as_ref().is_some_and(|p| p.wants_window());
    if wants && app.video_window.is_none() {
        if !sdl.has_exported_windows() && acb::here() {
            let line = match sdl.let_the_plane_through(surface) {
                Ok(()) => "the window lets the video plane through".to_owned(),
                Err(e) => format!("the window may hide the video plane: {e}"),
            };
            app.journal.log(uptime_ms(), "play", &line);
            app.video_window = Some(acb::WINDOW.to_owned());
            return;
        }
        match sdl.webos_create_exported_window(0) {
            Some(id) => {
                let screen = sdl::Rect { x: 0, y: 0, w: 1920, h: 1080 };
                let placed = sdl.webos_set_exported_window(&id, screen, screen);
                app.journal.log(uptime_ms(), "play", &format!("video window created, placed: {placed}"));
                app.video_window = Some(id);
            }
            None => app.video_window = Some(DESKTOP_WINDOW.to_owned()),
        }
    } else if !wants
        && app.player.is_none()
        && app.video_is_free()
        && let Some(id) = app.video_window.take()
        && is_exported(&id)
    {
        sdl.webos_destroy_exported_window(&id);
        app.journal.log(uptime_ms(), "play", "video window removed");
    }
}

/// Test builds only: the control channel's side in the app (native/SPEC.md,
/// section 9). Commands arrive on the channel's thread and are carried out
/// here, on the render thread, between frames.
#[cfg(feature = "test-channel")]
mod test_build {
    use std::sync::mpsc::Sender;

    use crate::app::{App, Screen};
    use crate::control::{self, Command, Control, Reply, Request, Status};
    use crate::images::ImageStats;
    use crate::input::Button;
    use crate::report::json_escape;
    use crate::{APP_ID, PACKAGE_VERSION, ui, uptime_ms, version_label};

    pub struct FrameInfo {
        pub draw_w: i32,
        pub draw_h: i32,
        pub refresh_hz: f32,
    }

    /// The control channel and what the journal last heard of it.
    pub struct Channel {
        control: Control,
        last: String,
        /// Player research (stage 3), the last stage journaled for it and
        /// the webOS exported window its picture goes to.
        video: Option<crate::video_probe::Probe>,
        video_noted: String,
        video_window: Option<String>,
    }

    /// The made-up KinoPub, if this launch asked for it (`FAKE next` left
    /// the marker, which is used once, or KPUPPY_FAKE=1): the app keeps its
    /// session, home screen and playback file in `fake/` and is signed in.
    pub fn fake_kinopub(
        app: &mut App,
        net_dir: &mut Option<std::path::PathBuf>,
    ) -> Option<std::sync::Arc<crate::fake::Fake>> {
        let dir = net_dir.clone()?;
        let marker = dir.join(crate::fake::MARKER);
        let asked = marker.exists() || std::env::var("KPUPPY_FAKE").is_ok_and(|v| v == "1");
        let _ = std::fs::remove_file(&marker);
        if !asked {
            return None;
        }
        let fake_dir = dir.join(crate::fake::DIR);
        let _ = std::fs::create_dir_all(&fake_dir);
        let session = crate::session::Session::open(Some(fake_dir.join(crate::app::SESSION_FILE)));
        if !session.logged_in() {
            session.set(&crate::kinopub::Tokens {
                access: "fake".into(),
                refresh: "fake".into(),
                expires_in: 315_360_000,
            });
        }
        app.journal.log(uptime_ms(), "warn", "made-up KinoPub for this launch (test build)");
        *net_dir = Some(fake_dir);
        Some(std::sync::Arc::new(crate::fake::Fake::new()))
    }

    /// Starts listening with a fresh code. The code is shown on screen and
    /// also written to the app's own data folder, readable over the TV's root
    /// SSH, so a scripted test can pair without anyone reading the screen.
    /// The code itself never goes into the journal or reports.
    pub fn start(app: &mut App) -> Channel {
        let code = control::new_code();
        if let Some(dir) = app.journal.dir() {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join("control-code");
            let _ = std::fs::remove_file(&path);
            if std::fs::write(&path, format!("{code}\n")).is_ok() {
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
            app.navigation_log = open_navigation_log(dir);
        }
        let mut channel = Channel {
            control: Control::start(code),
            last: String::new(),
            video: None,
            video_noted: String::new(),
            video_window: None,
        };
        channel.note_status(app);
        channel
    }

    impl Channel {
        /// Journals pairing, disconnects, the lock and failures.
        fn note_status(&mut self, app: &mut App) {
            let (key, text) = match self.control.status() {
                Status::Listening { .. } if self.last.is_empty() => {
                    ("listening".to_owned(), format!("control channel listening on port {}", control::PORT))
                }
                Status::Listening { .. } => ("listening".to_owned(), "control channel connection closed".to_owned()),
                Status::Paired { peer } => (format!("paired {peer}"), format!("control channel paired with {peer}")),
                Status::Locked => ("locked".to_owned(), "control channel locked after 5 wrong codes".to_owned()),
                Status::Failed(e) => (format!("failed {e}"), format!("control channel not working: {e}")),
            };
            if key != self.last {
                let kind = if key.starts_with("failed") || key == "locked" { "warn" } else { "ctrl" };
                app.journal.log(uptime_ms(), kind, &text);
                self.last = key;
            }
        }
    }

    /// navigation.log: focus moves and their causes for the navigation test
    /// (positions only, no titles), kept across runs up to 4 MB. Written on a
    /// thread: the flash may take half a second, which is not the frame's.
    fn open_navigation_log(dir: &std::path::Path) -> Option<Sender<String>> {
        use std::io::Write;
        let path = dir.join(crate::app::NAVIGATION_FILE);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 4 << 20) {
            let _ = std::fs::rename(&path, dir.join("navigation.prev.log"));
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).ok()?;
        let (log, lines) = std::sync::mpsc::channel::<String>();
        let start =
            format!("=== start {} build {} at unix {}\n", version_label(), PACKAGE_VERSION, crate::probe::unix_now());
        let writer = std::thread::Builder::new().name("navigation".into()).spawn(move || {
            crate::images::lower_thread_priority();
            for text in std::iter::once(start).chain(lines) {
                let _ = file.write_all(text.as_bytes());
            }
        });
        writer.is_ok().then_some(log)
    }

    /// Ends the player research before the app exits: the stream stops
    /// and its pipeline is torn down, then the video window goes.
    pub fn stop_video(channel: &mut Channel, sdl: &crate::sdl::Sdl) {
        channel.video = None;
        if let Some(id) = channel.video_window.take() {
            sdl.webos_destroy_exported_window(&id);
        }
    }

    /// Hands an action to the running player research.
    fn act(channel: &Channel, action: crate::video_probe::Action) -> String {
        match &channel.video {
            Some(probe) => {
                probe.act(action);
                "{\"ok\":true}".to_owned()
            }
            None => "{\"ok\":false,\"error\":\"nothing plays\"}".to_owned(),
        }
    }

    /// Lines for the panel over the video while the player research runs.
    pub fn video_lines(channel: &Channel) -> Option<Vec<String>> {
        channel.video.as_ref().map(|p| p.lines())
    }

    /// Journals the research's stage, decoder and error once each changes;
    /// stream addresses never go in.
    fn note_video(channel: &mut Channel, app: &mut App) {
        let Some(probe) = &channel.video else { return };
        let s = probe.state();
        let mut note = format!("video probe {}: {}", s.method, s.stage);
        if let Some(d) = &s.video_decoder {
            let kind = match s.hardware {
                Some(true) => "hardware",
                Some(false) => "software",
                None => "unknown",
            };
            note.push_str(&format!("; video decoder {d} ({kind})"));
        }
        if let Some(sink) = &s.video_sink {
            note.push_str(&format!("; sink {sink}"));
        }
        if let Some(e) = &s.error {
            note.push_str(&format!("; error {}", crate::media::without_urls(e)));
        }
        if note != channel.video_noted {
            app.journal.log(uptime_ms(), "play", &note);
            if let Some(lib) = s.library.as_ref().filter(|_| s.stage == "playing" || s.stage == "failed") {
                let elements = s.elements.join(" ");
                app.journal.log(uptime_ms(), "play", &format!("video probe {}: {lib}; elements {elements}", s.method));
            }
            channel.video_noted = note;
        }
    }

    pub fn banner(channel: &Channel, fake: bool) -> String {
        let state = match channel.control.status() {
            Status::Listening { code } => format!("канал управления: порт {}, код {code}", control::PORT),
            Status::Paired { peer } => format!("канал управления: подключён {peer}"),
            Status::Locked => "канал управления заблокирован: неверный код 5 раз, перезапустите приложение".to_owned(),
            Status::Failed(e) => format!("канал управления не работает: {e}"),
        };
        let kinopub = if fake { " · ПОДСТАВНОЙ KINOPUB" } else { "" };
        format!("ТЕСТОВАЯ СБОРКА {} · пакет {PACKAGE_VERSION}{kinopub} · {state}", version_label())
    }

    fn json_list<T>(items: impl IntoIterator<Item = T>, f: impl Fn(T) -> String) -> String {
        format!("[{}]", items.into_iter().map(f).collect::<Vec<_>>().join(","))
    }

    fn screen_name(app: &App, screen: &Screen) -> &'static str {
        match screen {
            Screen::Auth => "auth",
            Screen::Browse => app.browse.page_name(),
            Screen::Item => "card",
            Screen::Seasons => "seasons",
            Screen::Player => "player",
            Screen::Probe => "probe",
            Screen::Diagnostics => "diagnostics",
            Screen::Report(_) => "report",
        }
    }

    /// The browsing screens: menu, focus, scroll positions and what is on
    /// screen. No titles, ids or account names: positions and counts only
    /// (native/SPEC.md, section 8).
    fn browse_tree(app: &App, now: f64) -> (String, String) {
        use crate::browse::{Area, GridArea, MenuId};
        let b = &app.browse;
        let menu = format!(
            "{{\"role\":\"menu\",\"open\":{},\"newer\":{},\"selected\":\"{}\",\"focus\":\"{}\",\"page\":\"{}\",\"in_pages\":{},\"tabs\":{}}}",
            b.menu_open(),
            b.newer,
            b.menu.selected.name(),
            b.menu.focus.name(),
            b.menu.target().name(),
            b.menu.sub.is_some(),
            b.on_tabs
        );
        let page = match b.menu.selected {
            MenuId::Home => {
                let shown = b.shown_rows();
                let rows = json_list(shown.iter(), |&r| {
                    let row = &b.feed.rows[r];
                    let y = b.row_y(r, now);
                    format!(
                        "{{\"key\":\"{}\",\"items\":{},\"loading\":{},\"stale\":{},\"has_more\":{},\"column\":{},\"scroll_x\":{:.0},\"y\":{:.0},\"visible\":{}}}",
                        row.title_key,
                        row.card_count(),
                        row.loading,
                        row.stale,
                        row.has_more,
                        b.home.memory[r],
                        b.home.scroll_x[r].value(now),
                        y,
                        y + crate::browse::ROW_PITCH > 0.0 && y < b.view.1
                    )
                });
                let position = shown.iter().position(|&r| r == b.home.row).unwrap_or(0);
                let card = b.feed.rows.get(b.home.row).and_then(|r| r.items.get(b.home.col));
                format!(
                    "{{\"role\":\"rows\",\"row\":{position},\"column\":{},\"card_x\":{:.0},\"card_y\":{:.0},\"loaded_card\":{},\"offline\":{},\"story\":{},\"scroll_y\":{:.0},\"moving\":{},\"rows\":{rows}}}",
                    b.home.col,
                    b.card_x(b.home.row, b.home.col, now),
                    b.row_y(b.home.row, now) + crate::browse::ROW_CARDS_Y,
                    card.is_some(),
                    b.feed.home_failed().is_some(),
                    b.story_on(),
                    b.home.scroll_y.value(now),
                    b.animating(now)
                )
            }
            MenuId::Profile => format!(
                "{{\"role\":\"profile\",\"loaded\":{},\"failed\":{},\"active\":{}}}",
                b.profile.user.is_some(),
                b.profile.failed,
                b.profile.user.as_ref().is_some_and(|u| u.active)
            ),
            m if m.section().is_some() => match (b.grid(), b.grid_data(), m.section()) {
                (Some(grid), Some(data), Some(section)) => {
                    let (columns, card) = b.grid_layout();
                    let (x, y) = b.grid_cell(grid, grid.index, now);
                    let kinds = crate::browse::filter_kinds(section);
                    let set = json_list(kinds.iter(), |&k| format!("{}", crate::browse::filter_set(&data.filters, k)));
                    // Where the titles the owner allows for tests on the
                    // real account are (IMDb above 0 and below 5): positions
                    // only, no names.
                    let low = json_list(
                        data.items
                            .iter()
                            .enumerate()
                            .filter(|(_, i)| i.imdb > 0.0 && i.imdb < 5.0)
                            .map(|(n, _)| n)
                            .take(30),
                        |n| n.to_string(),
                    );
                    let dropdown = match &grid.dropdown {
                        Some(d) => format!(
                            "{{\"kind\":\"{:?}\",\"focus\":{},\"options\":{}}}",
                            d.kind,
                            d.focus,
                            b.options(section, d.kind).len()
                        ),
                        None => "null".to_owned(),
                    };
                    format!(
                        "{{\"role\":\"grid\",\"section\":\"{}\",\"index\":{},\"items\":{},\"total_items\":{},\"loading\":{},\"loading_more\":{},\"has_more\":{},\"failed\":{},\"columns\":{columns},\"card_width\":{},\"card_x\":{x:.0},\"card_y\":{y:.0},\"grid_top\":{:.0},\"scroll_y\":{:.0},\"max_scroll\":{:.0},\"moving\":{},\"area\":\"{}\",\"filter_focus\":{},\"chips\":{},\"filters_set\":{set},\"dropdown\":{dropdown},\"imdb_below_5\":{low}}}",
                        m.name(),
                        grid.index,
                        data.items.len(),
                        data.total_items,
                        data.loading,
                        data.loading_more,
                        data.has_more,
                        data.failed.is_some(),
                        card.poster_w,
                        b.grid_top(),
                        grid.scroll_y.value(now),
                        b.grid_max_scroll(section),
                        b.animating(now),
                        if grid.area == GridArea::Cards { "cards" } else { "filters" },
                        grid.filter_focus,
                        b.chip_count(section)
                    )
                }
                _ => "{}".to_owned(),
            },
            m if crate::pages::Pages::handles(m) => b.pages.tree(m, b.lang),
            m => format!("{{\"role\":\"placeholder\",\"section\":\"{}\"}}", m.name()),
        };
        let focus = match b.area {
            Area::Menu => "menu".to_owned(),
            Area::Content => b.page_name().to_owned(),
        };
        let toast = b.toast.as_ref().filter(|(_, t)| now - t < b.toast_for).map(|(text, _)| text.as_str());
        let elements = format!(
            "[{menu},{page},{{\"role\":\"toast\",\"text\":{}}},{{\"role\":\"banner\",\"name\":\"back-again\",\"visible\":{}}},{{\"role\":\"hud\",\"visible\":{}}},{{\"role\":\"pointer\",\"active\":{}}}]",
            toast.map_or("null".to_owned(), |t| format!("\"{}\"", json_escape(t))),
            app.back.is_armed(now),
            app.hud,
            b.pointer_active
        );
        (focus, elements)
    }

    /// The sign-in screen: its phase, never the code.
    fn auth_tree(app: &App) -> (String, String) {
        use crate::auth::Phase;
        let Some(auth) = &app.auth else { return ("none".into(), "[]".into()) };
        let phase = match auth.phase {
            Phase::Starting => "starting",
            Phase::Code(_) => "code",
            Phase::Offline => "offline",
            Phase::Failed(_) => "failed",
            Phase::Done => "done",
        };
        (
            "auth".into(),
            format!(
                "[{{\"role\":\"auth\",\"phase\":\"{phase}\",\"qr\":{},\"renewed\":{},\"poll_offline\":{},\"notice\":{}}}]",
                auth.qr.is_some(),
                auth.renewed,
                auth.poll_offline,
                auth.notice.map_or("null".to_owned(), |n| format!("\"{n}\""))
            ),
        )
    }

    /// The visible elements of the current screen and where the focus is.
    pub fn tree(app: &App, view: &ui::View) -> String {
        let now = crate::START.get().map_or(0.0, |s| s.elapsed().as_secs_f64());
        let stack = json_list(&app.screens, |s| format!("\"{}\"", screen_name(app, s)));
        let menu_over = || {
            format!("{{\"role\":\"menu\",\"open\":{},\"focus\":\"{}\"}}", app.menu_over, app.browse.menu.focus.name())
        };
        let (focus, elements) = match app.top() {
            Screen::Auth => auth_tree(app),
            Screen::Browse => browse_tree(app, now),
            Screen::Item => match app.items.last() {
                Some(page) => (
                    if app.menu_over { "menu".to_owned() } else { page.focus_text() },
                    format!("[{},{}]", crate::item_ui::item_tree(page), menu_over()),
                ),
                None => ("none".to_owned(), "[]".to_owned()),
            },
            Screen::Seasons => match app.seasons.last() {
                Some(page) => (
                    if app.menu_over { "menu".to_owned() } else { page.focus_text() },
                    format!("[{},{}]", crate::item_ui::seasons_tree(page), menu_over()),
                ),
                None => ("none".to_owned(), "[]".to_owned()),
            },
            Screen::Player => match &app.player {
                Some(p) => ("player".to_owned(), format!("[{{\"role\":\"player\",\"state\":{}}}]", p.state_json(now))),
                None => ("none".to_owned(), "[]".to_owned()),
            },
            Screen::Probe => {
                let keys = [
                    Button::Red,
                    Button::Green,
                    Button::Yellow,
                    Button::Blue,
                    Button::Up,
                    Button::Left,
                    Button::Ok,
                    Button::Right,
                    Button::Down,
                    Button::Back,
                    Button::Exit,
                    Button::ChannelUp,
                    Button::ChannelDown,
                ];
                let keys = json_list(keys, |b| {
                    format!(
                        "{{\"role\":\"key\",\"name\":\"{}\",\"seen\":{},\"held\":{}}}",
                        b.label(),
                        app.seen.find(b).is_some(),
                        app.held.contains(&b)
                    )
                });
                let elements = format!(
                    "[{{\"role\":\"group\",\"name\":\"remote-keys\",\"children\":{keys}}},\
                     {{\"role\":\"list\",\"name\":\"seen-keys\",\"count\":{}}},\
                     {{\"role\":\"panel\",\"name\":\"system\",\"lines\":{}}},\
                     {{\"role\":\"list\",\"name\":\"events\",\"count\":{}}},\
                     {{\"role\":\"banner\",\"name\":\"back-again\",\"visible\":{}}}]",
                    app.seen.keys.len(),
                    view.system.len(),
                    app.log.lines.len(),
                    app.back.is_armed(crate::START.get().map_or(0.0, |s| s.elapsed().as_secs_f64()))
                );
                ("none".to_owned(), elements)
            }
            Screen::Diagnostics => {
                let names = ["send-report", "frame-counter", "probe"];
                let buttons = json_list(names.iter().enumerate(), |(i, n)| {
                    format!("{{\"role\":\"button\",\"name\":\"{n}\",\"focused\":{}}}", app.diag_focus == i)
                });
                (
                    names[app.diag_focus.min(names.len() - 1)].to_owned(),
                    format!(
                        "[{{\"role\":\"group\",\"name\":\"buttons\",\"children\":{buttons}}},\
                         {{\"role\":\"list\",\"name\":\"journal\",\"count\":{}}}]",
                        app.journal.entries().len()
                    ),
                )
            }
            Screen::Report(r) => (
                "pager".to_owned(),
                format!(
                    "[{{\"role\":\"pager\",\"name\":\"report\",\"id\":\"{}\",\"page\":{},\"pages\":{},\"lines\":{}}}]",
                    json_escape(&r.id),
                    r.page + 1,
                    r.pages.len(),
                    r.pages.get(r.page).map_or(0, |p| p.len())
                ),
            ),
        };
        format!(
            "{{\"ok\":true,\"screen\":\"{}\",\"stack\":{stack},\"focus\":\"{focus}\",\"elements\":{elements}}}",
            screen_name(app, app.top())
        )
    }

    pub fn stats(app: &App, view: &ui::View, images: &ImageStats, now: f64) -> String {
        let (avg2, max2) = app.stats.frame_ms(now, 2.0).unwrap_or((0.0, 0.0));
        let (avg10, max10) = app.stats.frame_ms(now, 10.0).unwrap_or((0.0, 0.0));
        let (work_avg, work_max) = app.stats.work_ms(now, 2.0).unwrap_or((0.0, 0.0));
        let (work_avg10, work_max10) = app.stats.work_ms(now, 10.0).unwrap_or((0.0, 0.0));
        let (rss, peak) = control::memory_kb();
        let opt = |v: Option<u64>| v.map_or("null".to_owned(), |v| v.to_string());
        let presented = app.stats.presented_hz().map_or("null".to_owned(), |hz| format!("{hz:.0}"));
        format!(
            "{{\"ok\":true,\"uptime_s\":{now:.1},\"frames\":{},\"presented_hz\":{presented},\"fps\":{:.1},\"frame_avg_ms_2s\":{avg2:.2},\
             \"frame_max_ms_2s\":{max2:.2},\"frame_avg_ms_10s\":{avg10:.2},\"frame_max_ms_10s\":{max10:.2},\
             \"work_avg_ms_2s\":{work_avg:.2},\"work_max_ms_2s\":{work_max:.2},\"work_avg_ms_10s\":{work_avg10:.2},\
             \"work_max_ms_10s\":{work_max10:.2},\
             \"slow_frames_10s\":{},\"slow_frames_total\":{},\"held_frames_10s\":{},\"held_frames_total\":{},\"texture_bytes\":{},\"rss_kb\":{},\"rss_peak_kb\":{},\
             \"journal_entries\":{},\"atlas_rows\":{},\"atlas_full\":{},\"overdraw\":{:.2},\"overdraw_max\":{:.2},\"draw_calls\":{},\"posters\":{{\"textures\":{},\"bytes\":{},\"decoded\":{},\"decode_ms_avg\":{:.2},\
             \"decode_ms_max\":{:.2},\"uploaded\":{},\"reused\":{},\"upload_ms_avg\":{:.3},\"upload_ms_max\":{:.2},\"evicted\":{},\
             \"dropped\":{},\"failed\":{},\"waiting\":{},\"downloaded\":{},\"from_disk\":{},\"download_failed\":{},\"download_ms_avg\":{:.1},\
             \"frames\":{},\"frame_ms_avg\":{:.0},\"frame_ms_max\":{:.0},\"frame_waits\":{},\"frame_wait_ms_avg\":{:.0},\"frame_wait_ms_max\":{:.0},\
             \"faces\":{},\"face_ms_avg\":{:.1},\"face_ms_max\":{:.1}}},\
             \"requests_waiting\":{},\"signed_in\":{}}}",
            view.frames,
            app.stats.fps(now),
            app.stats.long_recent(),
            app.stats.long_frames,
            app.stats.held_recent(),
            app.stats.held_frames,
            view.texture_bytes,
            opt(rss),
            opt(peak),
            app.journal.total,
            view.atlas.0,
            view.atlas.1,
            view.painted.0,
            view.most_painted.take(),
            view.painted.1,
            images.textures,
            images.bytes,
            images.decoded,
            images.decode_ms.mean(),
            images.decode_ms.max,
            images.uploaded,
            images.reused,
            images.upload_ms.mean(),
            images.upload_ms.max,
            images.evicted,
            images.dropped,
            images.failed,
            images.queued + images.busy + images.pending,
            images.downloaded,
            images.from_disk,
            images.download_failed,
            images.download_ms.mean(),
            images.frame_ms.count,
            images.frame_ms.mean(),
            images.frame_ms.max,
            images.frame_wait_ms.count,
            images.frame_wait_ms.mean(),
            images.frame_wait_ms.max,
            images.face_ms.count,
            images.face_ms.mean(),
            images.face_ms.max,
            app.api.as_ref().map_or(0, |a| a.busy()),
            app.auth.is_none() && app.api.is_some()
        )
    }

    fn info(view: &ui::View, frame: &FrameInfo) -> String {
        format!(
            "{{\"ok\":true,\"channel\":\"{}/1\",\"app\":\"{APP_ID}\",\"version\":\"{}\",\"package_version\":\"{PACKAGE_VERSION}\",\
             \"kind\":\"test\",\"meta\":\"{}\",\"device\":\"{}\",\"journal\":\"{}\",\"drawable\":[{},{}],\"refresh_hz\":{}}}",
            control::MARKER,
            version_label(),
            json_escape(&view.meta),
            json_escape(&view.device),
            json_escape(&view.journal_place),
            frame.draw_w,
            frame.draw_h,
            frame.refresh_hz
        )
    }

    /// Carries out waiting commands; returns the snapshot requests, which
    /// are answered after the next frame is drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn handle(
        channel: &mut Channel,
        app: &mut App,
        sdl: &crate::sdl::Sdl,
        view: &ui::View,
        images: &ImageStats,
        frame: &FrameInfo,
        fake: Option<&crate::fake::Fake>,
        scripted: Vec<Command>,
        now: f64,
    ) -> Vec<Sender<Reply>> {
        channel.note_status(app);
        note_video(channel, app);
        let mut snapshots = Vec::new();
        // A film's own commands: nobody waits for the replies.
        let (silent, _) = std::sync::mpsc::channel();
        let scripted = scripted.into_iter().map(|command| Request { command, reply: silent.clone() });
        for request in scripted.chain(channel.control.poll()) {
            let answer = match request.command {
                // Answered by the channel's own thread; never sent here.
                Command::Pair(_) | Command::Ping => "{\"ok\":true}".to_owned(),
                Command::Press(button) => {
                    app.press(button, now);
                    format!("{{\"ok\":true,\"screen\":\"{}\"}}", screen_name(app, app.top()))
                }
                Command::Hold(button, down) => {
                    app.hold_key(button, down, now);
                    "{\"ok\":true}".to_owned()
                }
                Command::Screen(target) => {
                    app.go_to(target, now);
                    format!("{{\"ok\":true,\"screen\":\"{}\"}}", target.name())
                }
                Command::Snapshot => {
                    if app.visible {
                        snapshots.push(request.reply);
                    } else {
                        let _ =
                            request.reply.send(Reply::Json("{\"ok\":false,\"error\":\"the app is hidden\"}".into()));
                    }
                    continue;
                }
                Command::Stats => stats(app, view, images, now),
                Command::Tree => tree(app, view),
                Command::Player => match (&app.player, &channel.video) {
                    (Some(p), _) => format!("{{\"ok\":true,\"player\":{}}}", p.state_json(now)),
                    (None, Some(probe)) => format!(
                        "{{\"ok\":true,\"player\":{}}}",
                        serde_json::to_string(&probe.state()).unwrap_or_else(|_| "null".into())
                    ),
                    (None, None) => "{\"ok\":true,\"player\":null}".to_owned(),
                },
                Command::Play(control::PlayCommand::Stop) => {
                    if channel.video.take().is_some() {
                        app.journal.log(uptime_ms(), "play", "video probe stopped");
                    }
                    channel.video_noted.clear();
                    if let Some(id) = channel.video_window.take() {
                        sdl.webos_destroy_exported_window(&id);
                    }
                    "{\"ok\":true}".to_owned()
                }
                Command::Play(control::PlayCommand::Pause) => act(channel, crate::video_probe::Action::Pause),
                Command::Play(control::PlayCommand::Resume) => act(channel, crate::video_probe::Action::Resume),
                Command::Play(control::PlayCommand::Seek(s)) => act(channel, crate::video_probe::Action::Seek(s)),
                Command::Play(control::PlayCommand::Audio(i)) => act(channel, crate::video_probe::Action::Audio(i)),
                Command::Play(control::PlayCommand::Start { way, address }) => {
                    channel.video = None;
                    channel.video_noted.clear();
                    if let Some(id) = channel.video_window.take() {
                        sdl.webos_destroy_exported_window(&id);
                    }
                    // A full-screen video window under the app's own one.
                    let screen = crate::sdl::Rect { x: 0, y: 0, w: 1920, h: 1080 };
                    channel.video_window =
                        crate::video_probe::wants_window(&way).then(|| sdl.webos_create_exported_window(0)).flatten();
                    if let Some(id) = &channel.video_window {
                        let placed = sdl.webos_set_exported_window(id, screen, screen);
                        app.journal.log(uptime_ms(), "play", &format!("video window created, placed: {placed}"));
                    }
                    match crate::video_probe::Probe::start(&way, &address, channel.video_window.clone()) {
                        Ok(probe) => {
                            channel.video = Some(probe);
                            "{\"ok\":true}".to_owned()
                        }
                        Err(e) => format!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(&e)),
                    }
                }
                Command::Pointer(x, y) => {
                    app.pointer_to(x, y, now);
                    format!("{{\"ok\":true,\"pointer_active\":{}}}", app.browse.pointer_active)
                }
                Command::Ears => crate::voice::probe(),
                Command::Click => {
                    app.click(now);
                    format!("{{\"ok\":true,\"screen\":\"{}\"}}", screen_name(app, app.top()))
                }
                Command::Wheel(n) => {
                    app.wheel_at_pointer(n, now);
                    "{\"ok\":true}".to_owned()
                }
                Command::Type(text) => {
                    app.handle(&crate::sdl::Event::TextInput(text), now, sdl);
                    "{\"ok\":true}".to_owned()
                }
                Command::Away(away) => {
                    use crate::sdl::window_event::{HIDDEN, RESTORED};
                    let event = if away { HIDDEN } else { RESTORED };
                    app.handle(&crate::sdl::Event::Window { event, data1: 0, data2: 0 }, now, sdl);
                    format!("{{\"ok\":true,\"visible\":{}}}", app.visible)
                }
                Command::Lose(n) => {
                    crate::player::TAKEN.store(n, std::sync::atomic::Ordering::Relaxed);
                    "{\"ok\":true}".to_owned()
                }
                Command::Info => info(view, frame),
                Command::Fake(c) => {
                    use crate::control::FakeCommand;
                    let marker = app.journal.dir().map(|d| d.join(crate::fake::MARKER));
                    match (c, marker) {
                        (FakeCommand::State, _) => match fake {
                            Some(f) => format!("{{\"ok\":true,\"fake\":{}}}", f.state()),
                            None => "{\"ok\":true,\"fake\":null}".to_owned(),
                        },
                        (FakeCommand::Slow(ms), _) => match fake {
                            Some(f) => {
                                f.delay_ms.store(ms, std::sync::atomic::Ordering::Relaxed);
                                format!("{{\"ok\":true,\"slow_ms\":{ms}}}")
                            }
                            None => "{\"ok\":false,\"error\":\"not the made-up KinoPub\"}".to_owned(),
                        },
                        (FakeCommand::Refuse(n, status), _) => match fake {
                            Some(f) => {
                                f.refuse_with.store(status, std::sync::atomic::Ordering::Relaxed);
                                f.refuse.store(n, std::sync::atomic::Ordering::Relaxed);
                                format!("{{\"ok\":true,\"refuse\":{n}}}")
                            }
                            None => "{\"ok\":false,\"error\":\"not the made-up KinoPub\"}".to_owned(),
                        },
                        (FakeCommand::Servers(status, ids), _) => match fake {
                            Some(f) => {
                                let answer = format!("{{\"ok\":true,\"bad_servers\":{}}}", ids.len());
                                *f.bad_servers.lock().unwrap_or_else(|e| e.into_inner()) = (status, ids);
                                answer
                            }
                            None => "{\"ok\":false,\"error\":\"not the made-up KinoPub\"}".to_owned(),
                        },
                        (
                            c @ (FakeCommand::Account(..)
                            | FakeCommand::Blocked(_)
                            | FakeCommand::Hang(_)
                            | FakeCommand::Only(_)),
                            _,
                        ) => {
                            use std::sync::atomic::Ordering::Relaxed;
                            match (fake, c) {
                                (None, _) => "{\"ok\":false,\"error\":\"not the made-up KinoPub\"}".to_owned(),
                                (Some(f), c) => {
                                    match c {
                                        FakeCommand::Blocked(on) => f.blocked.store(on, Relaxed),
                                        FakeCommand::Hang(n) => f.hang.store(n, Relaxed),
                                        FakeCommand::Only(only) => {
                                            *f.only.lock().unwrap_or_else(|e| e.into_inner()) = only;
                                        }
                                        FakeCommand::Account(active, devices) => {
                                            *f.account.lock().unwrap_or_else(|e| e.into_inner()) = (active, devices);
                                        }
                                        _ => {}
                                    }
                                    "{\"ok\":true}".to_owned()
                                }
                            }
                        }
                        (FakeCommand::Newest(version), _) => {
                            *crate::fake::NEWEST.lock().unwrap_or_else(|e| e.into_inner()) = version;
                            app.newest.forget();
                            "{\"ok\":true}".to_owned()
                        }
                        (FakeCommand::Next, Some(m)) => match std::fs::write(&m, "1") {
                            Ok(()) => "{\"ok\":true,\"next_launch\":\"fake\"}".to_owned(),
                            Err(e) => format!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(&e.to_string())),
                        },
                        (FakeCommand::Off, Some(m)) => {
                            let _ = std::fs::remove_file(m);
                            "{\"ok\":true,\"next_launch\":\"kinopub\"}".to_owned()
                        }
                        (_, None) => "{\"ok\":false,\"error\":\"no data folder\"}".to_owned(),
                    }
                }
            };
            let _ = request.reply.send(Reply::Json(answer));
        }
        snapshots
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Args {
        Args::parse(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_arguments_and_webos_launch_json() {
        let a = args(&[r#"{"@system_native_app":true,"nid":"com.kpuppy.native"}"#]);
        assert_eq!(a.launch_params.as_deref(), Some(r#"{"@system_native_app":true,"nid":"com.kpuppy.native"}"#));
        let a = args(&["--windowed", "--size", "1920x1080", "--frames", "90", "--no-vsync"]);
        assert!(!a.fullscreen && !a.vsync);
        assert_eq!(a.size, Some((1920, 1080)));
        assert_eq!(a.frames, Some(90));
        assert_eq!(parse_size("0x5"), None);
    }

    #[test]
    fn mirrors_glow_version_parsing() {
        assert!(glow_can_parse("OpenGL ES 2.0 v1.r20p0-01rel0.9a7fca3f7ab0d1c4e4f6c2f4aed6bd5b"));
        assert!(glow_can_parse("OpenGL ES 3.2 Mesa 25.2.8-0ubuntu0.24.04.5"));
        assert!(glow_can_parse("4.6 (Compatibility Profile) Mesa 25.2.8"));
        assert!(!glow_can_parse("OpenGL ES"));
        assert!(!glow_can_parse(""));
    }

    #[test]
    fn picks_the_first_writable_persistent_folder() {
        use probe::{StorageOutcome, StorageResult};
        let base = std::env::temp_dir().join(format!("kpuppy-datadir-test-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let result = |label: &str, outcome| StorageResult { label: label.into(), path: base.join(label), outcome };
        let storage = vec![
            result("app dir", StorageOutcome::Writable { previous: None }),
            result("HOME", StorageOutcome::Writable { previous: None }),
            result("SDL pref path", StorageOutcome::NotWritable("read-only fs".into())),
        ];
        let (dir, label) = choose_data_dir(&storage).unwrap();
        assert_eq!(label, "HOME");
        assert_eq!(dir, base.join("HOME").join(".kpuppy-native"));
        assert!(dir.is_dir());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
