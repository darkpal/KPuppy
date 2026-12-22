// The player screen (stage 4) is the user; until then only the test
// build's player research calls this module.
#![cfg_attr(not(feature = "test-channel"), allow(dead_code))]

//! The webOS system bus (luna-service2), loaded with `dlopen`: the player
//! talks to the TV's media server through it (native/SPEC.md section 7).
//!
//! One thread runs a GLib main loop with the bus handle attached; calls from
//! other threads are queued to it with `g_main_context_invoke`, and replies
//! (one or a stream, for subscriptions) come back over a channel. The app's
//! `public` permissions cover `com.webos.media` (load, subscribe, play,
//! pause, seek, selectTrack, setDisplayWindow, unload).

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

/// A reply on the bus: which call it answers and its JSON payload.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub call: u64,
    pub payload: String,
}

#[repr(C)]
struct LsError {
    error_code: c_int,
    message: *mut c_char,
    file: *const c_char,
    line: c_int,
    func: *const c_char,
    padding: *mut c_void,
    magic: c_ulong,
}

impl LsError {
    fn new(lib: &Lib) -> LsError {
        let mut e = LsError {
            error_code: 0,
            message: std::ptr::null_mut(),
            file: std::ptr::null(),
            line: 0,
            func: std::ptr::null(),
            padding: std::ptr::null_mut(),
            magic: 0,
        };
        unsafe { (lib.error_init)(&mut e) };
        e
    }

    fn text(&mut self, lib: &Lib) -> String {
        let text = if self.message.is_null() {
            format!("error {}", self.error_code)
        } else {
            unsafe { CStr::from_ptr(self.message) }.to_string_lossy().into_owned()
        };
        unsafe { (lib.error_free)(self) };
        text
    }
}

type Filter = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> bool;
type Caller = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    *const c_char,
    Filter,
    *mut c_void,
    *mut c_ulong,
    *mut LsError,
) -> bool;

struct Lib {
    error_init: unsafe extern "C" fn(*mut LsError) -> bool,
    error_free: unsafe extern "C" fn(*mut LsError),
    register: unsafe extern "C" fn(*const c_char, *mut *mut c_void, *mut LsError) -> bool,
    context_attach: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut LsError) -> bool,
    call: Caller,
    call_one_reply: Caller,
    call_cancel: unsafe extern "C" fn(*mut c_void, c_ulong, *mut LsError) -> bool,
    unregister: unsafe extern "C" fn(*mut c_void, *mut LsError) -> bool,
    message_payload: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    context_new: unsafe extern "C" fn() -> *mut c_void,
    loop_new: unsafe extern "C" fn(*mut c_void, c_int) -> *mut c_void,
    loop_run: unsafe extern "C" fn(*mut c_void),
    loop_quit: unsafe extern "C" fn(*mut c_void),
    loop_unref: unsafe extern "C" fn(*mut c_void),
    context_unref: unsafe extern "C" fn(*mut c_void),
    context_invoke: unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(*mut c_void) -> c_int, *mut c_void),
}

// Function pointers only.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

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

impl Lib {
    fn load() -> Result<Lib, String> {
        let ls = open("libluna-service2.so.3")?;
        let glib = open("libglib-2.0.so.0")?;
        unsafe {
            Ok(Lib {
                error_init: symbol(ls, "LSErrorInit")?,
                error_free: symbol(ls, "LSErrorFree")?,
                register: symbol(ls, "LSRegister")?,
                context_attach: symbol(ls, "LSGmainContextAttach")?,
                call: symbol(ls, "LSCall")?,
                call_one_reply: symbol(ls, "LSCallOneReply")?,
                call_cancel: symbol(ls, "LSCallCancel")?,
                unregister: symbol(ls, "LSUnregister")?,
                message_payload: symbol(ls, "LSMessageGetPayload")?,
                context_new: symbol(glib, "g_main_context_new")?,
                loop_new: symbol(glib, "g_main_loop_new")?,
                loop_run: symbol(glib, "g_main_loop_run")?,
                loop_quit: symbol(glib, "g_main_loop_quit")?,
                loop_unref: symbol(glib, "g_main_loop_unref")?,
                context_unref: symbol(glib, "g_main_context_unref")?,
                context_invoke: symbol(glib, "g_main_context_invoke")?,
            })
        }
    }
}

enum Request {
    Call { call: u64, uri: CString, payload: CString, subscribe: bool, tx: Sender<Reply> },
    Cancel { call: u64 },
}

/// What a call's callback needs; freed when the call ends.
struct CallCtx {
    call: u64,
    payload_of: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    tx: Sender<Reply>,
}

struct Shared {
    lib: Lib,
    handle: usize,
    context: usize,
    main_loop: usize,
    queue: Mutex<Vec<Request>>,
    /// Bus tokens of the calls still running, and their callbacks' state.
    running: Mutex<HashMap<u64, (c_ulong, usize)>>,
}

/// The bus connection. Dropping it ends the loop thread; calls still
/// running are cancelled.
pub struct Luna {
    shared: Arc<Shared>,
    next: Mutex<u64>,
    thread: Option<std::thread::JoinHandle<()>>,
}

unsafe extern "C" fn on_reply(_sh: *mut c_void, msg: *mut c_void, ctx: *mut c_void) -> bool {
    let call = unsafe { &*(ctx as *const CallCtx) };
    let payload = unsafe { (call.payload_of)(msg) };
    if !payload.is_null() {
        let payload = unsafe { CStr::from_ptr(payload) }.to_string_lossy().into_owned();
        let _ = call.tx.send(Reply { call: call.call, payload });
    }
    true
}

/// Runs on the loop thread: carries out the queued calls and cancels.
/// `data`: the connection's [`Shared`], which its loop thread keeps.
unsafe extern "C" fn drain(data: *mut c_void) -> c_int {
    let shared = unsafe { &*(data as *const Shared) };
    let requests: Vec<Request> = shared.queue.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default();
    let handle = shared.handle as *mut c_void;
    for request in requests {
        match request {
            Request::Call { call, uri, payload, subscribe, tx } => {
                let ctx = CallCtx { call, payload_of: shared.lib.message_payload, tx: tx.clone() };
                let ctx = Box::into_raw(Box::new(ctx));
                let mut token: c_ulong = 0;
                let mut err = LsError::new(&shared.lib);
                let caller = if subscribe { shared.lib.call } else { shared.lib.call_one_reply };
                let ok = unsafe {
                    caller(handle, uri.as_ptr(), payload.as_ptr(), on_reply, ctx.cast(), &mut token, &mut err)
                };
                if ok {
                    if let Ok(mut running) = shared.running.lock() {
                        running.insert(call, (token, ctx as usize));
                    }
                } else {
                    let text = err.text(&shared.lib);
                    let payload = serde_json::json!({ "returnValue": false, "errorText": text }).to_string();
                    let _ = tx.send(Reply { call, payload });
                    drop(unsafe { Box::from_raw(ctx) });
                }
            }
            Request::Cancel { call } => {
                let entry = shared.running.lock().ok().and_then(|mut r| r.remove(&call));
                if let Some((token, ctx)) = entry {
                    let mut err = LsError::new(&shared.lib);
                    if !unsafe { (shared.lib.call_cancel)(handle, token, &mut err) } {
                        let _ = err.text(&shared.lib);
                    }
                    // A cancelled call's callback is not called again.
                    drop(unsafe { Box::from_raw(ctx as *mut CallCtx) });
                }
            }
        }
    }
    0
}

impl Luna {
    /// Connects to the bus under `name` (anonymously without one). The
    /// bus gives a client its permissions by name.
    pub fn start(name: Option<&str>) -> Result<Luna, String> {
        let lib = Lib::load()?;
        let name = name.map(CString::new).transpose().map_err(|_| "bad name".to_owned())?;
        let (ready_tx, ready_rx) = channel::<Result<Arc<Shared>, String>>();
        let thread = std::thread::Builder::new()
            .name("luna".into())
            .spawn(move || unsafe {
                let context = (lib.context_new)();
                let main_loop = (lib.loop_new)(context, 0);
                let mut handle: *mut c_void = std::ptr::null_mut();
                let mut err = LsError::new(&lib);
                let name_ptr = name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr());
                if !(lib.register)(name_ptr, &mut handle, &mut err) {
                    let _ = ready_tx.send(Err(format!("LSRegister: {}", err.text(&lib))));
                    return;
                }
                let mut err = LsError::new(&lib);
                if !(lib.context_attach)(handle, context, &mut err) {
                    let _ = ready_tx.send(Err(format!("LSGmainContextAttach: {}", err.text(&lib))));
                    return;
                }
                let shared = Arc::new(Shared {
                    lib,
                    handle: handle as usize,
                    context: context as usize,
                    main_loop: main_loop as usize,
                    queue: Mutex::new(Vec::new()),
                    running: Mutex::new(HashMap::new()),
                });
                let _ = ready_tx.send(Ok(shared.clone()));
                (shared.lib.loop_run)(main_loop);
                let mut err = LsError::new(&shared.lib);
                if !(shared.lib.unregister)(handle, &mut err) {
                    let _ = err.text(&shared.lib);
                }
            })
            .map_err(|e| e.to_string())?;
        let shared = ready_rx.recv().map_err(|_| "the bus thread ended".to_owned())??;
        Ok(Luna { shared, next: Mutex::new(1), thread: Some(thread) })
    }

    fn submit(&self, request: Request) {
        if let Ok(mut q) = self.shared.queue.lock() {
            q.push(request);
        }
        unsafe {
            let data = Arc::as_ptr(&self.shared) as *mut c_void;
            (self.shared.lib.context_invoke)(self.shared.context as *mut c_void, drain, data);
        }
    }

    /// Calls `uri` with a JSON payload; replies go to `tx` tagged with the
    /// returned call number. A subscription keeps replying until cancelled.
    pub fn call(&self, uri: &str, payload: &str, subscribe: bool, tx: Sender<Reply>) -> Result<u64, String> {
        let uri = CString::new(uri).map_err(|_| "bad address".to_owned())?;
        let payload = CString::new(payload).map_err(|_| "bad payload".to_owned())?;
        let call = {
            let mut next = self.next.lock().map_err(|_| "poisoned".to_owned())?;
            *next += 1;
            *next
        };
        self.submit(Request::Call { call, uri, payload, subscribe, tx });
        Ok(call)
    }

    /// Calls and waits for the first reply (at most `timeout`).
    pub fn call_wait(&self, uri: &str, payload: &str, timeout: std::time::Duration) -> Result<String, String> {
        let (tx, rx): (Sender<Reply>, Receiver<Reply>) = channel();
        self.call(uri, payload, false, tx)?;
        rx.recv_timeout(timeout).map(|r| r.payload).map_err(|_| format!("no reply from {uri}"))
    }

    pub fn cancel(&self, call: u64) {
        self.submit(Request::Cancel { call });
    }
}

impl Drop for Luna {
    fn drop(&mut self) {
        let running: Vec<u64> = self.shared.running.lock().map(|r| r.keys().copied().collect()).unwrap_or_default();
        for call in running {
            self.submit(Request::Cancel { call });
        }
        unsafe { (self.shared.lib.loop_quit)(self.shared.main_loop as *mut c_void) };
        if let Some(t) = self.thread.take()
            && t.join().is_ok()
        {
            unsafe {
                (self.shared.lib.loop_unref)(self.shared.main_loop as *mut c_void);
                (self.shared.lib.context_unref)(self.shared.context as *mut c_void);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ls_error_matches_the_c_layout() {
        // Seven words on 32-bit ARM (28 bytes); on 64-bit the two ints pad.
        let word = std::mem::size_of::<usize>();
        assert_eq!(std::mem::size_of::<LsError>(), if word == 4 { 28 } else { 56 });
    }
}
