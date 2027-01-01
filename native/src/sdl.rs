//! Minimal SDL2 bindings, resolved at run time with `dlopen`.
//!
//! On the TV the app uses the system libSDL2 (2.0.10 on webOS 5 and 6, built
//! by LG with its webOS extensions). Nothing is linked at build time, so a
//! function that an older SDL lacks cannot stop the app from starting: every
//! required function exists since webOS 2, and the webOS extensions, which
//! came one by one, are looked up optionally. The libSDL2 in the build sysroot is only a stub without a
//! Wayland backend and must not be shipped.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::PathBuf;

pub const INIT_VIDEO: u32 = 0x0000_0020;

pub const WINDOW_FULLSCREEN: u32 = 0x0000_0001;
pub const WINDOW_OPENGL: u32 = 0x0000_0002;
pub const WINDOW_SHOWN: u32 = 0x0000_0004;
pub const WINDOW_RESIZABLE: u32 = 0x0000_0020;
pub const WINDOW_ALLOW_HIGHDPI: u32 = 0x0000_2000;
pub const WINDOWPOS_CENTERED: c_int = 0x2FFF_0000;
pub const WINDOWPOS_UNDEFINED: c_int = 0x1FFF_0000;

/// `SDL_GLattr` values used here.
pub mod gl_attr {
    use std::ffi::c_int;
    pub const RED_SIZE: c_int = 0;
    pub const GREEN_SIZE: c_int = 1;
    pub const BLUE_SIZE: c_int = 2;
    pub const ALPHA_SIZE: c_int = 3;
    pub const DOUBLEBUFFER: c_int = 5;
    pub const DEPTH_SIZE: c_int = 6;
    pub const STENCIL_SIZE: c_int = 7;
    pub const CONTEXT_MAJOR_VERSION: c_int = 17;
    pub const CONTEXT_MINOR_VERSION: c_int = 18;
    pub const CONTEXT_PROFILE_MASK: c_int = 21;
    pub const CONTEXT_PROFILE_ES: c_int = 0x0004;
}

/// `SDL_EventType` values.
pub mod event_type {
    pub const QUIT: u32 = 0x100;
    pub const APP_TERMINATING: u32 = 0x101;
    pub const APP_LOWMEMORY: u32 = 0x102;
    pub const APP_WILLENTERBACKGROUND: u32 = 0x103;
    pub const APP_DIDENTERBACKGROUND: u32 = 0x104;
    pub const APP_WILLENTERFOREGROUND: u32 = 0x105;
    pub const APP_DIDENTERFOREGROUND: u32 = 0x106;
    pub const DISPLAYEVENT: u32 = 0x150;
    pub const WINDOWEVENT: u32 = 0x200;
    pub const KEYDOWN: u32 = 0x300;
    pub const KEYUP: u32 = 0x301;
    pub const TEXTEDITING: u32 = 0x302;
    pub const TEXTINPUT: u32 = 0x303;
    pub const KEYMAPCHANGED: u32 = 0x304;
    pub const MOUSEMOTION: u32 = 0x400;
    pub const MOUSEBUTTONDOWN: u32 = 0x401;
    pub const MOUSEBUTTONUP: u32 = 0x402;
    pub const MOUSEWHEEL: u32 = 0x403;
    pub const JOYDEVICEADDED: u32 = 0x605;
    pub const JOYDEVICEREMOVED: u32 = 0x606;
    pub const CONTROLLERDEVICEADDED: u32 = 0x653;
    pub const CONTROLLERDEVICEREMOVED: u32 = 0x654;
    pub const FINGERDOWN: u32 = 0x700;
    pub const FINGERUP: u32 = 0x701;
    pub const FINGERMOTION: u32 = 0x702;
    pub const CLIPBOARDUPDATE: u32 = 0x900;
    pub const AUDIODEVICEADDED: u32 = 0x1100;
    pub const AUDIODEVICEREMOVED: u32 = 0x1101;
    pub const RENDER_TARGETS_RESET: u32 = 0x2000;
    pub const RENDER_DEVICE_RESET: u32 = 0x2001;
}

/// `SDL_WindowEventID` values.
pub mod window_event {
    pub const SHOWN: u8 = 1;
    pub const HIDDEN: u8 = 2;
    pub const EXPOSED: u8 = 3;
    pub const RESIZED: u8 = 5;
    pub const SIZE_CHANGED: u8 = 6;
    pub const MINIMIZED: u8 = 7;
    pub const RESTORED: u8 = 9;
    pub const FOCUS_GAINED: u8 = 12;
    pub const CLOSE: u8 = 14;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Version {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
}

/// `SDL_Rect`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DisplayMode {
    pub format: u32,
    pub w: c_int,
    pub h: c_int,
    pub refresh_rate: c_int,
    pub driverdata: *mut c_void,
}

impl Default for DisplayMode {
    fn default() -> Self {
        Self { format: 0, w: 0, h: 0, refresh_rate: 0, driverdata: std::ptr::null_mut() }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Keysym {
    scancode: i32,
    sym: i32,
    modifiers: u16,
    unused: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeyboardEvent {
    type_: u32,
    timestamp: u32,
    window_id: u32,
    state: u8,
    repeat: u8,
    padding2: u8,
    padding3: u8,
    keysym: Keysym,
}

/// `SDL_KeyboardEvent` of LG's webOS SDL: an `inputSource` field follows
/// `windowID`, so everything after it sits 4 bytes later than in upstream
/// SDL (SDL_events.h of the webOS sysroot; confirmed on an LG OLED55GX3LA
/// with webOS 5.4.1). Text input and editing events have the same field,
/// mouse and window events do not.
#[repr(C)]
#[derive(Clone, Copy)]
struct WebOsKeyboardEvent {
    type_: u32,
    timestamp: u32,
    window_id: u32,
    input_source: u32,
    state: u8,
    repeat: u8,
    padding2: u8,
    padding3: u8,
    keysym: Keysym,
}

/// Which `SDL_KeyboardEvent` layout the loaded SDL uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyLayout {
    Upstream,
    WebOs,
}

impl KeyLayout {
    pub fn name(self) -> &'static str {
        match self {
            KeyLayout::Upstream => "upstream",
            KeyLayout::WebOs => "webOS (inputSource)",
        }
    }

    fn other(self) -> KeyLayout {
        match self {
            KeyLayout::Upstream => KeyLayout::WebOs,
            KeyLayout::WebOs => KeyLayout::Upstream,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseMotionEvent {
    type_: u32,
    timestamp: u32,
    window_id: u32,
    which: u32,
    state: u32,
    x: i32,
    y: i32,
    xrel: i32,
    yrel: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseButtonEvent {
    type_: u32,
    timestamp: u32,
    window_id: u32,
    which: u32,
    button: u8,
    state: u8,
    clicks: u8,
    padding1: u8,
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseWheelEvent {
    type_: u32,
    timestamp: u32,
    window_id: u32,
    which: u32,
    x: i32,
    y: i32,
    direction: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WindowEvent {
    type_: u32,
    timestamp: u32,
    window_id: u32,
    event: u8,
    padding1: u8,
    padding2: u8,
    padding3: u8,
    data1: i32,
    data2: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TextInputEvent {
    type_: u32,
    timestamp: u32,
    window_id: u32,
    text: [c_char; 32],
}

/// `SDL_Event`: 56 bytes on every platform SDL 2 supports.
#[repr(C)]
union RawEvent {
    type_: u32,
    key: KeyboardEvent,
    webos_key: WebOsKeyboardEvent,
    motion: MouseMotionEvent,
    button: MouseButtonEvent,
    wheel: MouseWheelEvent,
    window: WindowEvent,
    text: TextInputEvent,
    padding: [u8; 56],
}

const _: () = assert!(std::mem::size_of::<RawEvent>() == 56);

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Quit,
    /// `source` is LG's `inputSource` field (webOS SDL only).
    Key {
        down: bool,
        repeat: bool,
        scancode: i32,
        keycode: i32,
        modifiers: u16,
        source: Option<u32>,
    },
    MouseMotion {
        x: i32,
        y: i32,
    },
    MouseButton {
        down: bool,
        button: u8,
        clicks: u8,
        x: i32,
        y: i32,
    },
    MouseWheel {
        x: i32,
        y: i32,
        flipped: bool,
    },
    Window {
        event: u8,
        data1: i32,
        data2: i32,
    },
    TextInput(String),
    Other(u32),
}

type Window = *mut c_void;
type GlContext = *mut c_void;

struct Fns {
    set_hint: unsafe extern "C" fn(*const c_char, *const c_char) -> c_int,
    init: unsafe extern "C" fn(u32) -> c_int,
    quit: unsafe extern "C" fn(),
    get_error: unsafe extern "C" fn() -> *const c_char,
    get_version: unsafe extern "C" fn(*mut Version),
    get_current_video_driver: unsafe extern "C" fn() -> *const c_char,
    get_num_video_displays: unsafe extern "C" fn() -> c_int,
    get_num_display_modes: unsafe extern "C" fn(c_int) -> c_int,
    get_display_mode: unsafe extern "C" fn(c_int, c_int, *mut DisplayMode) -> c_int,
    get_current_display_mode: unsafe extern "C" fn(c_int, *mut DisplayMode) -> c_int,
    get_desktop_display_mode: unsafe extern "C" fn(c_int, *mut DisplayMode) -> c_int,
    create_window: unsafe extern "C" fn(*const c_char, c_int, c_int, c_int, c_int, u32) -> Window,
    destroy_window: unsafe extern "C" fn(Window),
    get_window_size: unsafe extern "C" fn(Window, *mut c_int, *mut c_int),
    gl_set_attribute: unsafe extern "C" fn(c_int, c_int) -> c_int,
    gl_get_attribute: unsafe extern "C" fn(c_int, *mut c_int) -> c_int,
    gl_reset_attributes: Option<unsafe extern "C" fn()>,
    gl_create_context: unsafe extern "C" fn(Window) -> GlContext,
    gl_delete_context: unsafe extern "C" fn(GlContext),
    gl_make_current: unsafe extern "C" fn(Window, GlContext) -> c_int,
    gl_get_proc_address: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    gl_set_swap_interval: unsafe extern "C" fn(c_int) -> c_int,
    gl_get_swap_interval: unsafe extern "C" fn() -> c_int,
    gl_swap_window: unsafe extern "C" fn(Window),
    gl_get_drawable_size: unsafe extern "C" fn(Window, *mut c_int, *mut c_int),
    poll_event: unsafe extern "C" fn(*mut RawEvent) -> c_int,
    get_scancode_name: unsafe extern "C" fn(c_int) -> *const c_char,
    get_key_name: unsafe extern "C" fn(i32) -> *const c_char,
    get_pref_path: unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    get_window_wm_info: Option<unsafe extern "C" fn(Window, *mut c_void) -> c_int>,
    // LG webOS extensions (`SDL_webOS.h`); absent on desktop SDL builds.
    webos_get_panel_resolution: Option<unsafe extern "C" fn(*mut c_int, *mut c_int) -> c_int>,
    webos_get_refresh_rate: Option<unsafe extern "C" fn(*mut c_int) -> c_int>,
    webos_cursor_visibility: Option<unsafe extern "C" fn(c_int) -> c_int>,
    webos_create_exported_window: Option<unsafe extern "C" fn(c_int) -> *const c_char>,
    webos_set_exported_window: Option<unsafe extern "C" fn(*const c_char, *mut Rect, *mut Rect) -> c_int>,
    webos_destroy_exported_window: Option<unsafe extern "C" fn(*const c_char)>,
    // Text input: on webOS the TV's keyboard (the text_model protocol).
    start_text_input: Option<unsafe extern "C" fn()>,
    stop_text_input: Option<unsafe extern "C" fn()>,
}

pub struct Sdl {
    fns: Fns,
    /// The library file that was actually loaded.
    pub library_path: String,
    gles_handle: *mut c_void,
    /// The keyboard event layout in use: webOS when the library has LG's
    /// extensions, switched if key events say otherwise.
    key_layout: std::cell::Cell<KeyLayout>,
    key_layout_switched: std::cell::Cell<bool>,
    /// Taken by [`Sdl::has_event`], not handed on yet.
    next_event: std::cell::Cell<Option<Event>>,
}

/// Reinterprets a symbol address from `dlsym` as the function pointer type
/// `T` of the field it is stored in.
///
/// Safety: `T` must be the C function pointer type of that symbol.
unsafe fn symbol<T: Copy>(ptr: *mut c_void) -> T {
    const { assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut c_void>()) };
    unsafe { std::mem::transmute_copy::<*mut c_void, T>(&ptr) }
}

fn dl_error() -> String {
    let err = unsafe { libc::dlerror() };
    if err.is_null() {
        "unknown dlopen error".to_owned()
    } else {
        unsafe { CStr::from_ptr(err) }.to_string_lossy().into_owned()
    }
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.to_path_buf())
}

impl Sdl {
    /// Loads libSDL2. A copy in `lib/` next to the executable wins, so a
    /// bundled SDL can be added later without code changes.
    pub fn load() -> Result<Sdl, String> {
        let mut candidates: Vec<String> = Vec::new();
        if let Ok(path) = std::env::var("KPUPPY_SDL_LIBRARY") {
            candidates.push(path);
        }
        if let Some(dir) = exe_dir() {
            let bundled = dir.join("lib").join("libSDL2-2.0.so.0");
            if bundled.exists() {
                candidates.push(bundled.to_string_lossy().into_owned());
            }
        }
        candidates.push("libSDL2-2.0.so.0".to_owned());
        candidates.push("libSDL2.so".to_owned());

        let mut errors = Vec::new();
        for name in candidates {
            let c_name = CString::new(name.clone()).map_err(|e| e.to_string())?;
            let handle = unsafe { libc::dlopen(c_name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if handle.is_null() {
                errors.push(dl_error());
                continue;
            }
            return Self::from_handle(handle, name);
        }
        Err(format!("libSDL2 not found: {}", errors.join("; ")))
    }

    fn from_handle(handle: *mut c_void, requested: String) -> Result<Sdl, String> {
        macro_rules! required {
            ($name:literal) => {{
                let ptr = unsafe { libc::dlsym(handle, concat!($name, "\0").as_ptr().cast()) };
                if ptr.is_null() {
                    return Err(format!("{} is missing in {}", $name, requested));
                }
                unsafe { symbol(ptr) }
            }};
        }
        macro_rules! optional {
            ($name:literal) => {{
                let ptr = unsafe { libc::dlsym(handle, concat!($name, "\0").as_ptr().cast()) };
                if ptr.is_null() { None } else { Some(unsafe { symbol(ptr) }) }
            }};
        }

        let fns = Fns {
            set_hint: required!("SDL_SetHint"),
            init: required!("SDL_Init"),
            quit: required!("SDL_Quit"),
            get_error: required!("SDL_GetError"),
            get_version: required!("SDL_GetVersion"),
            get_current_video_driver: required!("SDL_GetCurrentVideoDriver"),
            get_num_video_displays: required!("SDL_GetNumVideoDisplays"),
            get_num_display_modes: required!("SDL_GetNumDisplayModes"),
            get_display_mode: required!("SDL_GetDisplayMode"),
            get_current_display_mode: required!("SDL_GetCurrentDisplayMode"),
            get_desktop_display_mode: required!("SDL_GetDesktopDisplayMode"),
            create_window: required!("SDL_CreateWindow"),
            destroy_window: required!("SDL_DestroyWindow"),
            get_window_size: required!("SDL_GetWindowSize"),
            gl_set_attribute: required!("SDL_GL_SetAttribute"),
            gl_get_attribute: required!("SDL_GL_GetAttribute"),
            gl_reset_attributes: optional!("SDL_GL_ResetAttributes"),
            gl_create_context: required!("SDL_GL_CreateContext"),
            gl_delete_context: required!("SDL_GL_DeleteContext"),
            gl_make_current: required!("SDL_GL_MakeCurrent"),
            gl_get_proc_address: required!("SDL_GL_GetProcAddress"),
            gl_set_swap_interval: required!("SDL_GL_SetSwapInterval"),
            gl_get_swap_interval: required!("SDL_GL_GetSwapInterval"),
            gl_swap_window: required!("SDL_GL_SwapWindow"),
            gl_get_drawable_size: required!("SDL_GL_GetDrawableSize"),
            poll_event: required!("SDL_PollEvent"),
            get_scancode_name: required!("SDL_GetScancodeName"),
            get_key_name: required!("SDL_GetKeyName"),
            get_pref_path: required!("SDL_GetPrefPath"),
            free: required!("SDL_free"),
            get_window_wm_info: optional!("SDL_GetWindowWMInfo"),
            webos_get_panel_resolution: optional!("SDL_webOSGetPanelResolution"),
            webos_get_refresh_rate: optional!("SDL_webOSGetRefreshRate"),
            webos_cursor_visibility: optional!("SDL_webOSCursorVisibility"),
            webos_create_exported_window: optional!("SDL_webOSCreateExportedWindow"),
            webos_set_exported_window: optional!("SDL_webOSSetExportedWindow"),
            webos_destroy_exported_window: optional!("SDL_webOSDestroyExportedWindow"),
            start_text_input: optional!("SDL_StartTextInput"),
            stop_text_input: optional!("SDL_StopTextInput"),
        };

        let library_path = loaded_file_of(fns.init as *const c_void).unwrap_or_else(|| requested.clone());
        // On webOS 3 and older LG's SDL has none of the extensions, but the
        // same key events.
        let has_webos = fns.webos_get_panel_resolution.is_some() || fns.webos_get_refresh_rate.is_some();
        let key_layout = if has_webos || cfg!(target_arch = "arm") { KeyLayout::WebOs } else { KeyLayout::Upstream };
        Ok(Sdl {
            fns,
            library_path,
            gles_handle: std::ptr::null_mut(),
            key_layout: std::cell::Cell::new(key_layout),
            key_layout_switched: std::cell::Cell::new(false),
            next_event: std::cell::Cell::new(None),
        })
    }

    pub fn has_webos_extensions(&self) -> bool {
        self.fns.webos_get_panel_resolution.is_some() || self.fns.webos_get_refresh_rate.is_some()
    }

    pub fn set_hint(&self, name: &str, value: &str) -> bool {
        let (Ok(name), Ok(value)) = (CString::new(name), CString::new(value)) else {
            return false;
        };
        unsafe { (self.fns.set_hint)(name.as_ptr(), value.as_ptr()) != 0 }
    }

    pub fn init(&self, flags: u32) -> Result<(), String> {
        if unsafe { (self.fns.init)(flags) } == 0 { Ok(()) } else { Err(self.error()) }
    }

    pub fn error(&self) -> String {
        c_string(unsafe { (self.fns.get_error)() }).unwrap_or_default()
    }

    pub fn linked_version(&self) -> Version {
        let mut v = Version::default();
        unsafe { (self.fns.get_version)(&mut v) };
        v
    }

    pub fn video_driver(&self) -> Option<String> {
        c_string(unsafe { (self.fns.get_current_video_driver)() })
    }

    pub fn num_displays(&self) -> i32 {
        unsafe { (self.fns.get_num_video_displays)() }
    }

    pub fn num_display_modes(&self, display: i32) -> i32 {
        unsafe { (self.fns.get_num_display_modes)(display) }
    }

    pub fn display_mode(&self, display: i32, index: i32) -> Option<DisplayMode> {
        let mut mode = DisplayMode::default();
        (unsafe { (self.fns.get_display_mode)(display, index, &mut mode) } == 0).then_some(mode)
    }

    pub fn current_display_mode(&self, display: i32) -> Option<DisplayMode> {
        let mut mode = DisplayMode::default();
        (unsafe { (self.fns.get_current_display_mode)(display, &mut mode) } == 0).then_some(mode)
    }

    pub fn desktop_display_mode(&self, display: i32) -> Option<DisplayMode> {
        let mut mode = DisplayMode::default();
        (unsafe { (self.fns.get_desktop_display_mode)(display, &mut mode) } == 0).then_some(mode)
    }

    pub fn webos_panel_resolution(&self) -> Option<(i32, i32)> {
        let f = self.fns.webos_get_panel_resolution?;
        let (mut w, mut h) = (0, 0);
        (unsafe { f(&mut w, &mut h) } != 0).then_some((w, h))
    }

    /// Shows or hides the Magic Remote's pointer (webOS only); None where
    /// the library has no such function.
    pub fn webos_cursor_visibility(&self, visible: bool) -> Option<bool> {
        let f = self.fns.webos_cursor_visibility?;
        Some(unsafe { f(c_int::from(visible)) } != 0)
    }

    /// A webOS exported window: a place on the screen the TV's video
    /// plane shows through, named by an id the media pipeline's video sink
    /// takes (`window-id`). `kind` 0 is video.
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn webos_create_exported_window(&self, kind: i32) -> Option<String> {
        let f = self.fns.webos_create_exported_window?;
        let id = unsafe { f(kind) };
        (!id.is_null()).then(|| unsafe { CStr::from_ptr(id) }.to_string_lossy().into_owned())
    }

    /// Shows the part `src` of the video at `dst` on the screen.
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn webos_set_exported_window(&self, id: &str, mut src: Rect, mut dst: Rect) -> bool {
        let (Some(f), Ok(id)) = (self.fns.webos_set_exported_window, CString::new(id)) else { return false };
        unsafe { f(id.as_ptr(), &mut src, &mut dst) != 0 }
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn webos_destroy_exported_window(&self, id: &str) {
        if let (Some(f), Ok(id)) = (self.fns.webos_destroy_exported_window, CString::new(id)) {
            unsafe { f(id.as_ptr()) }
        }
    }

    /// Whether the TV gives an app's picture a window of its own (webOS 5
    /// and newer).
    pub fn has_exported_windows(&self) -> bool {
        self.fns.webos_create_exported_window.is_some()
    }

    /// Tells the Wayland compositor that nothing of the surface is opaque,
    /// so that what lies under it shows through where it is transparent. SDL
    /// calls the whole window opaque when it makes it. In force with the
    /// next frame.
    pub fn let_the_plane_through(&self, window: Window) -> Result<(), String> {
        /// `SDL_SysWMinfo`: the version asked for, the window system, then
        /// for Wayland its display and the surface. LG's SDL writes more
        /// than its header says, so there is room.
        #[repr(C)]
        struct WmInfo {
            version: Version,
            system: c_int,
            display: *mut c_void,
            surface: *mut c_void,
            room: [usize; 64],
        }
        const SYSWM_WAYLAND: c_int = 6;
        const SURFACE_SET_OPAQUE_REGION: u32 = 4;
        type Marshal = unsafe extern "C" fn(*mut c_void, u32, ...);
        let f = self.fns.get_window_wm_info.ok_or("SDL has no SDL_GetWindowWMInfo")?;
        let mut info: WmInfo = unsafe { std::mem::zeroed() };
        info.version = self.linked_version();
        if unsafe { f(window, (&raw mut info).cast()) } == 0 {
            return Err(self.error());
        }
        if info.system != SYSWM_WAYLAND || info.surface.is_null() {
            return Err(format!("the window system is {}, not Wayland", info.system));
        }
        let lib = unsafe { libc::dlopen(c"libwayland-client.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if lib.is_null() {
            return Err(dl_error());
        }
        let marshal = unsafe { libc::dlsym(lib, c"wl_proxy_marshal".as_ptr()) };
        if marshal.is_null() {
            return Err("no wl_proxy_marshal".into());
        }
        let none: *mut c_void = std::ptr::null_mut();
        unsafe { symbol::<Marshal>(marshal)(info.surface, SURFACE_SET_OPAQUE_REGION, none) };
        Ok(())
    }

    pub fn webos_refresh_rate(&self) -> Option<i32> {
        let f = self.fns.webos_get_refresh_rate?;
        let mut rate = 0;
        (unsafe { f(&mut rate) } != 0).then_some(rate)
    }

    /// Whether text input may be asked for. Not on webOS 3: LG's SDL there
    /// is 2.0.3 (libSDL2-2.0.so.0.2.1) without its later extensions, and
    /// asked for the TV's keyboard it ends the app, in libwayland-client (an
    /// OLED65C6V with webOS 3.4.3, 1 Jan 2027). On a computer it does no harm.
    pub fn has_tv_keyboard(&self) -> bool {
        let v = self.linked_version();
        let old = !self.has_webos_extensions() || (v.major, v.minor, v.patch) < (2, 0, 4);
        self.fns.start_text_input.is_some() && !(cfg!(target_arch = "arm") && old)
    }

    /// Asks for text input: on the TV, its own keyboard with voice input.
    /// Only where [`Sdl::has_tv_keyboard`] says so.
    pub fn start_text_input(&self) -> bool {
        match self.fns.start_text_input {
            Some(f) => {
                unsafe { f() };
                true
            }
            None => false,
        }
    }

    pub fn stop_text_input(&self) {
        if let Some(f) = self.fns.stop_text_input {
            unsafe { f() };
        }
    }

    pub fn create_window(&self, title: &str, x: i32, y: i32, w: i32, h: i32, flags: u32) -> Result<Window, String> {
        let title = CString::new(title).map_err(|e| e.to_string())?;
        let window = unsafe { (self.fns.create_window)(title.as_ptr(), x, y, w, h, flags) };
        if window.is_null() { Err(self.error()) } else { Ok(window) }
    }

    pub fn destroy_window(&self, window: Window) {
        unsafe { (self.fns.destroy_window)(window) }
    }

    pub fn window_size(&self, window: Window) -> (i32, i32) {
        let (mut w, mut h) = (0, 0);
        unsafe { (self.fns.get_window_size)(window, &mut w, &mut h) };
        (w, h)
    }

    pub fn drawable_size(&self, window: Window) -> (i32, i32) {
        let (mut w, mut h) = (0, 0);
        unsafe { (self.fns.gl_get_drawable_size)(window, &mut w, &mut h) };
        (w, h)
    }

    pub fn gl_reset_attributes(&self) {
        if let Some(f) = self.fns.gl_reset_attributes {
            unsafe { f() }
        }
    }

    pub fn gl_set_attribute(&self, attr: c_int, value: c_int) -> bool {
        unsafe { (self.fns.gl_set_attribute)(attr, value) == 0 }
    }

    pub fn gl_get_attribute(&self, attr: c_int) -> Option<i32> {
        let mut value = 0;
        (unsafe { (self.fns.gl_get_attribute)(attr, &mut value) } == 0).then_some(value)
    }

    pub fn gl_create_context(&self, window: Window) -> Result<GlContext, String> {
        let ctx = unsafe { (self.fns.gl_create_context)(window) };
        if ctx.is_null() { Err(self.error()) } else { Ok(ctx) }
    }

    pub fn gl_delete_context(&self, ctx: GlContext) {
        unsafe { (self.fns.gl_delete_context)(ctx) }
    }

    pub fn gl_make_current(&self, window: Window, ctx: GlContext) -> Result<(), String> {
        if unsafe { (self.fns.gl_make_current)(window, ctx) } == 0 { Ok(()) } else { Err(self.error()) }
    }

    pub fn gl_set_swap_interval(&self, interval: i32) -> bool {
        unsafe { (self.fns.gl_set_swap_interval)(interval) == 0 }
    }

    pub fn gl_swap_interval(&self) -> i32 {
        unsafe { (self.fns.gl_get_swap_interval)() }
    }

    pub fn gl_swap_window(&self, window: Window) {
        unsafe { (self.fns.gl_swap_window)(window) }
    }

    /// Resolves a GL function. Some EGL drivers return NULL from
    /// eglGetProcAddress for core GLES 2 functions, so libGLESv2 is the
    /// fallback.
    pub fn gl_proc_address(&mut self, name: &CStr) -> *const c_void {
        let ptr = unsafe { (self.fns.gl_get_proc_address)(name.as_ptr()) };
        if !ptr.is_null() {
            return ptr;
        }
        if self.gles_handle.is_null() {
            for lib in [c"libGLESv2.so.2", c"libGLESv2.so"] {
                self.gles_handle = unsafe { libc::dlopen(lib.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
                if !self.gles_handle.is_null() {
                    break;
                }
            }
        }
        if self.gles_handle.is_null() {
            return std::ptr::null();
        }
        unsafe { libc::dlsym(self.gles_handle, name.as_ptr()) }
    }

    /// Whether an event waits to be taken.
    pub fn has_event(&self) -> bool {
        let next = self.poll_event();
        let some = next.is_some();
        self.next_event.set(next);
        some
    }

    pub fn poll_event(&self) -> Option<Event> {
        self.next_event.take().or_else(|| self.take_event())
    }

    fn take_event(&self) -> Option<Event> {
        let mut raw = RawEvent { padding: [0; 56] };
        if unsafe { (self.fns.poll_event)(&mut raw) } == 0 {
            return None;
        }
        let (event, layout) = decode(&raw, self.key_layout.get());
        if layout != self.key_layout.get() {
            self.key_layout.set(layout);
            self.key_layout_switched.set(true);
        }
        Some(event)
    }

    pub fn key_layout(&self) -> KeyLayout {
        self.key_layout.get()
    }

    /// The layout key events turned out to have, once, if it differs from
    /// the one chosen at start.
    pub fn take_key_layout_switch(&self) -> Option<KeyLayout> {
        self.key_layout_switched.replace(false).then(|| self.key_layout.get())
    }

    pub fn scancode_name(&self, scancode: i32) -> String {
        c_string(unsafe { (self.fns.get_scancode_name)(scancode) }).unwrap_or_default()
    }

    pub fn key_name(&self, keycode: i32) -> String {
        c_string(unsafe { (self.fns.get_key_name)(keycode) }).unwrap_or_default()
    }

    /// Creates the directory if needed (SDL does).
    pub fn pref_path(&self, org: &str, app: &str) -> Option<String> {
        let (org, app) = (CString::new(org).ok()?, CString::new(app).ok()?);
        self.take_sdl_string(unsafe { (self.fns.get_pref_path)(org.as_ptr(), app.as_ptr()) })
    }

    fn take_sdl_string(&self, ptr: *mut c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
        unsafe { (self.fns.free)(ptr.cast()) };
        Some(s)
    }

    pub fn quit(&self) {
        unsafe { (self.fns.quit)() }
    }
}

/// Decodes an event; key events are read with `layout`, or with the other
/// layout if only that one gives a plausible key. Returns the layout used.
fn decode(raw: &RawEvent, layout: KeyLayout) -> (Event, KeyLayout) {
    use event_type::*;
    let ty = unsafe { raw.type_ };
    let event = match ty {
        QUIT => Event::Quit,
        KEYDOWN | KEYUP => {
            let down = ty == KEYDOWN;
            let chosen = read_key(raw, layout);
            let (used, key) = if key_plausible(&chosen, down) {
                (layout, chosen)
            } else {
                let other = read_key(raw, layout.other());
                if key_plausible(&other, down) { (layout.other(), other) } else { (layout, chosen) }
            };
            let event = Event::Key {
                down,
                repeat: key.repeat != 0,
                scancode: key.keysym.scancode,
                keycode: key.keysym.sym,
                modifiers: key.keysym.modifiers,
                source: key.source,
            };
            return (event, used);
        }
        MOUSEMOTION => {
            let m = unsafe { raw.motion };
            Event::MouseMotion { x: m.x, y: m.y }
        }
        MOUSEBUTTONDOWN | MOUSEBUTTONUP => {
            let b = unsafe { raw.button };
            Event::MouseButton { down: ty == MOUSEBUTTONDOWN, button: b.button, clicks: b.clicks, x: b.x, y: b.y }
        }
        MOUSEWHEEL => {
            let w = unsafe { raw.wheel };
            Event::MouseWheel { x: w.x, y: w.y, flipped: w.direction == 1 }
        }
        WINDOWEVENT => {
            let w = unsafe { raw.window };
            Event::Window { event: w.event, data1: w.data1, data2: w.data2 }
        }
        TEXTINPUT => {
            let t = unsafe { raw.text };
            let bytes: Vec<u8> = t.text.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
            Event::TextInput(String::from_utf8_lossy(&bytes).into_owned())
        }
        other => Event::Other(other),
    };
    (event, layout)
}

struct KeyFields {
    state: u8,
    repeat: u8,
    keysym: Keysym,
    source: Option<u32>,
}

fn read_key(raw: &RawEvent, layout: KeyLayout) -> KeyFields {
    match layout {
        KeyLayout::Upstream => {
            let k = unsafe { raw.key };
            KeyFields { state: k.state, repeat: k.repeat, keysym: k.keysym, source: None }
        }
        KeyLayout::WebOs => {
            let k = unsafe { raw.webos_key };
            KeyFields { state: k.state, repeat: k.repeat, keysym: k.keysym, source: Some(k.input_source) }
        }
    }
}

/// SDL_PRESSED for key down, SDL_RELEASED for key up, repeat 0 or 1, and a
/// scancode SDL can produce (0, or 4 to SDL_NUM_SCANCODES - 1).
fn key_plausible(key: &KeyFields, down: bool) -> bool {
    let scancode = key.keysym.scancode;
    key.state == u8::from(down) && key.repeat <= 1 && (scancode == 0 || (4..512).contains(&scancode))
}

fn c_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() { None } else { Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()) }
}

/// Path of the shared object that contains `addr`.
fn loaded_file_of(addr: *const c_void) -> Option<String> {
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    if unsafe { libc::dladdr(addr, &mut info) } == 0 || info.dli_fname.is_null() {
        return None;
    }
    c_string(info.dli_fname)
}

pub fn event_type_name(ty: u32) -> &'static str {
    use event_type::*;
    match ty {
        QUIT => "QUIT",
        APP_TERMINATING => "APP_TERMINATING",
        APP_LOWMEMORY => "APP_LOWMEMORY",
        APP_WILLENTERBACKGROUND => "APP_WILLENTERBACKGROUND",
        APP_DIDENTERBACKGROUND => "APP_DIDENTERBACKGROUND",
        APP_WILLENTERFOREGROUND => "APP_WILLENTERFOREGROUND",
        APP_DIDENTERFOREGROUND => "APP_DIDENTERFOREGROUND",
        DISPLAYEVENT => "DISPLAYEVENT",
        TEXTEDITING => "TEXTEDITING",
        KEYMAPCHANGED => "KEYMAPCHANGED",
        JOYDEVICEADDED => "JOYDEVICEADDED",
        JOYDEVICEREMOVED => "JOYDEVICEREMOVED",
        CONTROLLERDEVICEADDED => "CONTROLLERDEVICEADDED",
        CONTROLLERDEVICEREMOVED => "CONTROLLERDEVICEREMOVED",
        FINGERDOWN => "FINGERDOWN",
        FINGERUP => "FINGERUP",
        FINGERMOTION => "FINGERMOTION",
        CLIPBOARDUPDATE => "CLIPBOARDUPDATE",
        AUDIODEVICEADDED => "AUDIODEVICEADDED",
        AUDIODEVICEREMOVED => "AUDIODEVICEREMOVED",
        RENDER_TARGETS_RESET => "RENDER_TARGETS_RESET",
        RENDER_DEVICE_RESET => "RENDER_DEVICE_RESET",
        _ => "",
    }
}

pub fn window_event_name(id: u8) -> &'static str {
    match id {
        1 => "SHOWN",
        2 => "HIDDEN",
        3 => "EXPOSED",
        4 => "MOVED",
        5 => "RESIZED",
        6 => "SIZE_CHANGED",
        7 => "MINIMIZED",
        8 => "MAXIMIZED",
        9 => "RESTORED",
        10 => "ENTER",
        11 => "LEAVE",
        12 => "FOCUS_GAINED",
        13 => "FOCUS_LOST",
        14 => "CLOSE",
        15 => "TAKE_FOCUS",
        16 => "HIT_TEST",
        17 => "ICCPROF_CHANGED",
        18 => "DISPLAY_CHANGED",
        _ => "?",
    }
}

/// SDL pixel format as text, e.g. `XRGB8888` (decoded from
/// `SDL_DEFINE_PIXELFORMAT` fields).
pub fn pixel_format_name(format: u32) -> String {
    if format == 0 {
        return "unknown".into();
    }
    let ty = (format >> 24) & 0x0F;
    let order = (format >> 20) & 0x0F;
    let layout = (format >> 16) & 0x0F;
    // Packed 8/16/32-bit types.
    if (4..=6).contains(&ty) {
        let order = match order {
            1 => "XRGB",
            2 => "RGBX",
            3 => "ARGB",
            4 => "RGBA",
            5 => "XBGR",
            6 => "BGRX",
            7 => "ABGR",
            8 => "BGRA",
            _ => "",
        };
        let layout = match layout {
            1 => "332",
            2 => "4444",
            3 => "1555",
            4 => "5551",
            5 => "565",
            6 => "8888",
            7 => "2101010",
            8 => "1010102",
            _ => "",
        };
        if !order.is_empty() && !layout.is_empty() {
            return format!("{order}{layout}");
        }
    }
    format!("{format:#010x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An SDL_Event as raw bytes: key data at offset 12 (upstream) or 16
    /// (webOS, after `inputSource`).
    fn raw_key(ty: u32, webos: Option<u32>, state: u8, pads: [u8; 2], scancode: i32, sym: i32) -> RawEvent {
        let mut bytes = [0u8; 56];
        bytes[0..4].copy_from_slice(&ty.to_ne_bytes());
        bytes[4..8].copy_from_slice(&1234u32.to_ne_bytes());
        bytes[8..12].copy_from_slice(&1u32.to_ne_bytes());
        let mut at = 12;
        if let Some(source) = webos {
            bytes[12..16].copy_from_slice(&source.to_ne_bytes());
            at = 16;
        }
        bytes[at] = state;
        bytes[at + 1] = 0;
        bytes[at + 2..at + 4].copy_from_slice(&pads);
        bytes[at + 4..at + 8].copy_from_slice(&scancode.to_ne_bytes());
        bytes[at + 8..at + 12].copy_from_slice(&sym.to_ne_bytes());
        RawEvent { padding: bytes }
    }

    fn key_of(event: Event) -> (bool, i32, i32, Option<u32>) {
        match event {
            Event::Key { down, scancode, keycode, source, .. } => (down, scancode, keycode, source),
            other => panic!("not a key: {other:?}"),
        }
    }

    #[test]
    fn decodes_webos_key_events() {
        // As seen on the TV: inputSource, then state 1 and garbage padding.
        let raw = raw_key(event_type::KEYDOWN, Some(3), 1, [0xd4, 0xff], 486, 0x4000_0000 | 486);
        let (event, used) = decode(&raw, KeyLayout::WebOs);
        assert_eq!(used, KeyLayout::WebOs);
        assert_eq!(key_of(event), (true, 486, 0x4000_0000 | 486, Some(3)));
        // Read as upstream it is implausible, so the webOS layout wins.
        let (event, used) = decode(&raw, KeyLayout::Upstream);
        assert_eq!(used, KeyLayout::WebOs);
        assert_eq!(key_of(event).1, 486);
        let up = raw_key(event_type::KEYUP, Some(3), 0, [0, 0], 30, 0x31);
        assert_eq!(key_of(decode(&up, KeyLayout::WebOs).0), (false, 30, 0x31, Some(3)));
    }

    #[test]
    fn decodes_upstream_key_events() {
        let raw = raw_key(event_type::KEYDOWN, None, 1, [0, 0], 82, 0x4000_0052);
        let (event, used) = decode(&raw, KeyLayout::Upstream);
        assert_eq!(used, KeyLayout::Upstream);
        assert_eq!(key_of(event), (true, 82, 0x4000_0052, None));
        // Read as webOS the state byte is the scancode's low byte: implausible.
        let (event, used) = decode(&raw, KeyLayout::WebOs);
        assert_eq!(used, KeyLayout::Upstream);
        assert_eq!(key_of(event).1, 82);
    }

    #[test]
    fn pixel_formats_decode() {
        assert_eq!(pixel_format_name(0x1616_1804), "XRGB8888"); // SDL_PIXELFORMAT_RGB888
        assert_eq!(pixel_format_name(0x1646_2004), "RGBA8888");
        assert_eq!(pixel_format_name(0x1686_2004), "BGRA8888");
        assert_eq!(pixel_format_name(0x1515_1002), "XRGB565"); // SDL_PIXELFORMAT_RGB565
        assert_eq!(pixel_format_name(0), "unknown");
    }

    #[test]
    fn event_union_matches_sdl_layout() {
        assert_eq!(std::mem::size_of::<KeyboardEvent>(), 32);
        assert_eq!(std::mem::offset_of!(KeyboardEvent, keysym), 16);
        assert_eq!(std::mem::size_of::<WebOsKeyboardEvent>(), 36);
        assert_eq!(std::mem::offset_of!(WebOsKeyboardEvent, keysym), 20);
        assert_eq!(std::mem::size_of::<MouseButtonEvent>(), 28);
        assert_eq!(std::mem::size_of::<WindowEvent>(), 24);
        assert_eq!(std::mem::size_of::<DisplayMode>(), 16 + std::mem::size_of::<*mut c_void>());
    }
}
