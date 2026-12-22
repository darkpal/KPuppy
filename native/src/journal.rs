//! The journal: a ring of recent events, mirrored line by line to a file so
//! it survives a crash, plus a session marker that tells the next launch
//! whether the previous run ended normally (native/SPEC.md, section 8).
//!
//! Every line is cleaned by [`sanitize`] when it is written, so personal data
//! never reaches memory, disk or a report. Callers must still log codes and
//! categories, not user content.
//!
//! A thread does the writing: the TV's storage can keep a write waiting for
//! several frames. Before a crash is recorded the thread gets a moment to
//! write what it still has.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

pub const JOURNAL_FILE: &str = "journal.log";
pub const PREVIOUS_FILE: &str = "journal.prev.log";
pub const SESSION_FILE: &str = "session";
const CAPACITY: usize = 400;
/// The file is rewritten from memory when it grows past this.
const MAX_FILE_BYTES: u64 = 256 * 1024;

const REDACTED: &str = "<redacted>";

/// Keys whose values are personal or secret: tokens and codes from the
/// KinoPub login, account names, and what the user watched or searched.
const SENSITIVE_KEYS: &[&str] = &[
    "access_token",
    "refresh_token",
    "token",
    "client_secret",
    "secret",
    "password",
    "passwd",
    "authorization",
    "device_code",
    "user_code",
    "code",
    "email",
    "login",
    "username",
    "user",
    "name",
    "title",
    "query",
    "search",
    "q",
    "id",
    "item",
    "item_id",
    "media_id",
    "episode",
    "season",
];

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'=')
}

fn is_url_end(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'"' | b'\'' | b')' | b']' | b'>' | b'<' | b',')
}

/// Removes personal and secret data from one journal line:
/// - URLs keep only scheme and host (`https://host/…`);
/// - e-mail addresses become `<email>`;
/// - values of sensitive keys (`token=…`, `"title": "…"`, `code: …`)
///   become `<redacted>`;
/// - `Bearer …` credentials and opaque strings of 20+ letters and digits
///   (tokens, hashes) become `<redacted>`.
pub fn sanitize(input: &str) -> String {
    let s = redact_urls(input);
    let s = redact_emails(&s);
    let s = redact_bearer(&s);
    let s = redact_key_values(&s);
    redact_opaque(&s)
}

fn redact_urls(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        let rest = &s[i..];
        let scheme = ["https://", "http://"]
            .into_iter()
            .find(|p| rest.len() >= p.len() && rest.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes()));
        let Some(scheme) = scheme else {
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        };
        let start = i + scheme.len();
        let mut end = start;
        while end < bytes.len() && !is_url_end(bytes[end]) && !matches!(bytes[end], b'/' | b'?' | b'#') {
            end += 1;
        }
        // Drop credentials in user:pass@host.
        let host = &s[start..end];
        let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
        out.push_str(&scheme.to_ascii_lowercase());
        out.push_str(host);
        let mut tail = end;
        while tail < bytes.len() && !is_url_end(bytes[tail]) {
            tail += 1;
        }
        if tail > end {
            out.push_str("/…");
        }
        i = tail;
    }
    out
}

fn redact_emails(s: &str) -> String {
    let bytes = s.as_bytes();
    let local = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-');
    let domain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-');
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let mut a = i;
            while a > last && local(bytes[a - 1]) {
                a -= 1;
            }
            let mut b = i + 1;
            while b < bytes.len() && domain(bytes[b]) {
                b += 1;
            }
            let dom = s[i + 1..b].trim_end_matches('.');
            let tld_ok = dom.rsplit_once('.').is_some_and(|(h, t)| !h.is_empty() && t.len() >= 2);
            if a < i && tld_ok {
                out.push_str(&s[last..a]);
                out.push_str("<email>");
                last = i + 1 + dom.len();
                i = last;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

fn redact_bearer(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut from = 0;
    while let Some(pos) = lower[from..].find("bearer ") {
        let start = from + pos + "bearer ".len();
        let mut end = start;
        let bytes = s.as_bytes();
        while end < bytes.len() && !bytes[end].is_ascii_whitespace() && !matches!(bytes[end], b'"' | b'\'' | b',') {
            end += 1;
        }
        if end > start {
            out.push_str(&s[last..start]);
            out.push_str(REDACTED);
            last = end;
        }
        from = end.max(start);
    }
    out.push_str(&s[last..]);
    out
}

fn redact_key_values(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut i = 0;
    while i < bytes.len() {
        // A key starts at a word boundary.
        let boundary = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if !boundary || !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
            i += 1;
            continue;
        }
        let mut k = i;
        while k < bytes.len() && (bytes[k].is_ascii_alphanumeric() || bytes[k] == b'_') {
            k += 1;
        }
        let key = s[i..k].to_ascii_lowercase();
        if !SENSITIVE_KEYS.contains(&key.as_str()) {
            i = k;
            continue;
        }
        // Optional closing quote of a JSON key, spaces, then = or :.
        let mut j = k;
        if j < bytes.len() && bytes[j] == b'"' {
            j += 1;
        }
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        if j >= bytes.len() || !matches!(bytes[j], b'=' | b':') {
            i = k;
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        // A quoted value keeps its quotes: only the inside is replaced.
        let quoted = j < bytes.len() && matches!(bytes[j], b'"' | b'\'');
        let value_start = if quoted { j + 1 } else { j };
        let value_end = if quoted {
            let quote = bytes[j];
            let mut e = j + 1;
            while e < bytes.len() && bytes[e] != quote {
                e += if bytes[e] == b'\\' { 2 } else { 1 };
            }
            e.min(bytes.len())
        } else {
            let mut e = j;
            while e < bytes.len()
                && !bytes[e].is_ascii_whitespace()
                && !matches!(bytes[e], b'&' | b',' | b';' | b'}' | b')')
            {
                e += 1;
            }
            e
        };
        if value_end > value_start && &s[value_start..value_end] != REDACTED {
            out.push_str(&s[last..value_start]);
            out.push_str(REDACTED);
            last = value_end;
        }
        i = value_end.max(k);
    }
    out.push_str(&s[last..]);
    out
}

fn redact_opaque(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut i = 0;
    while i < bytes.len() {
        if !is_token_char(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_token_char(bytes[i]) {
            i += 1;
        }
        let run = &s[start..i];
        // `<redacted>` itself is not a token; skip it.
        let letters = run.bytes().any(|b| b.is_ascii_alphabetic());
        let digits = run.bytes().any(|b| b.is_ascii_digit());
        if run.len() >= 20 && letters && digits {
            out.push_str(&s[last..start]);
            out.push_str(REDACTED);
            last = i;
        }
    }
    out.push_str(&s[last..]);
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Milliseconds since the app started.
    pub time_ms: u64,
    pub kind: &'static str,
    pub text: String,
}

impl Entry {
    pub fn line(&self) -> String {
        format!("{:>9.3} {:<5} {}", self.time_ms as f64 / 1000.0, self.kind, self.text)
    }
}

/// How the previous run ended, from the session marker and its journal.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviousRun {
    FirstRun,
    Clean {
        version: String,
    },
    /// Ended without a clean exit; `cause` is the last panic or fatal signal
    /// line of its journal, if any (else it was killed or the TV was
    /// switched off).
    Abnormal {
        version: String,
        cause: Option<String>,
    },
}

impl PreviousRun {
    pub fn describe(&self) -> String {
        match self {
            PreviousRun::FirstRun => "first run with this data folder".into(),
            PreviousRun::Clean { version } => format!("ended normally (v{version})"),
            PreviousRun::Abnormal { version, cause: Some(c) } => format!("CRASHED (v{version}): {c}"),
            PreviousRun::Abnormal { version, cause: None } => {
                format!("did not exit cleanly (v{version}): killed, frozen or TV switched off")
            }
        }
    }
}

/// File descriptor of the journal file for the fatal-signal handler.
static SIGNAL_FD: AtomicI32 = AtomicI32::new(-1);
/// What the writing thread gets before a crash is recorded, ms.
const LAST_LINES: u64 = 40;
/// A write slower than this is told in the journal.
const SLOW_WRITE: u32 = 30;

/// For the thread that writes the file.
enum Job {
    Line(String),
    /// The file from the beginning.
    All(String),
}

/// `slowest`: the slowest write since it was last told, ms.
fn write_down(mut file: File, dir: PathBuf, rx: Receiver<Job>, slowest: Arc<AtomicU32>) {
    for write in rx {
        let started = std::time::Instant::now();
        match write {
            // One write per line, unbuffered: a crash loses nothing logged.
            Job::Line(line) => {
                let _ = file.write_all(line.as_bytes());
            }
            Job::All(text) => {
                let (path, tmp) = (dir.join(JOURNAL_FILE), dir.join("journal.tmp"));
                if fs::write(&tmp, &text).is_ok()
                    && fs::rename(&tmp, &path).is_ok()
                    && let Ok(new) = OpenOptions::new().append(true).open(&path)
                {
                    SIGNAL_FD.store(new.as_raw_fd(), Ordering::Relaxed);
                    file = new;
                }
            }
        }
        slowest.fetch_max(started.elapsed().as_millis() as u32, Ordering::Relaxed);
    }
}

pub struct Journal {
    entries: VecDeque<Entry>,
    dir: Option<PathBuf>,
    writer: Option<(Sender<Job>, JoinHandle<()>)>,
    slowest: Arc<AtomicU32>,
    written: u64,
    pub total: u64,
    pub previous: PreviousRun,
    /// Tail of the previous run's journal, kept for the report, and when
    /// that run began (Unix seconds).
    pub previous_tail: Vec<String>,
    pub previous_began: u64,
    version: String,
}

impl Journal {
    /// Opens the journal in `dir`. The previous run's journal moves to
    /// journal.prev.log, and the session marker is set to "running".
    pub fn open(dir: Option<&Path>, version: &str, now_unix: u64) -> Journal {
        let mut journal = Journal {
            entries: VecDeque::with_capacity(CAPACITY),
            dir: dir.map(Path::to_path_buf),
            writer: None,
            slowest: Arc::default(),
            written: 0,
            total: 0,
            previous: PreviousRun::FirstRun,
            previous_tail: Vec::new(),
            previous_began: 0,
            version: version.to_owned(),
        };
        let Some(dir) = dir else { return journal };
        let _ = fs::create_dir_all(dir);
        let current = dir.join(JOURNAL_FILE);
        let previous = dir.join(PREVIOUS_FILE);
        if current.exists() {
            let _ = fs::rename(&current, &previous);
        }
        let previous_text = fs::read_to_string(&previous).unwrap_or_default();
        journal.previous_tail =
            previous_text.lines().rev().take(60).collect::<Vec<_>>().into_iter().rev().map(str::to_owned).collect();
        journal.previous = match fs::read_to_string(dir.join(SESSION_FILE)) {
            Err(_) => PreviousRun::FirstRun,
            Ok(marker) => {
                let mut parts = marker.split_whitespace();
                let state = parts.next().unwrap_or("");
                let version = parts.next().unwrap_or("?").to_owned();
                journal.previous_began = parts.next().and_then(|t| t.parse().ok()).unwrap_or(0);
                if state == "clean" {
                    PreviousRun::Clean { version }
                } else {
                    // By the kind of the line: others tell of the run before.
                    // A panic explains more than the SIGABRT that follows it.
                    let last = |kind: &str| {
                        let of_kind = |l: &&str| l.split_whitespace().nth(1) == Some(kind);
                        previous_text.lines().rev().find(of_kind).map(|l| l.trim().to_owned())
                    };
                    let cause = last("panic").or_else(|| last("fatal"));
                    PreviousRun::Abnormal { version, cause }
                }
            }
        };
        let _ = fs::write(dir.join(SESSION_FILE), format!("running {version} {now_unix}\n"));
        if let Ok(file) = OpenOptions::new().create(true).append(true).open(&current) {
            SIGNAL_FD.store(file.as_raw_fd(), Ordering::Relaxed);
            let (tx, rx) = channel();
            let (dir, slowest) = (dir.to_path_buf(), Arc::clone(&journal.slowest));
            let thread = std::thread::Builder::new().name("kpuppy-journal".into());
            journal.writer = thread.spawn(move || write_down(file, dir, rx, slowest)).ok().map(|t| (tx, t));
        }
        journal
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    #[cfg(test)]
    pub fn is_persistent(&self) -> bool {
        self.writer.is_some()
    }

    pub fn log(&mut self, time_ms: u64, kind: &'static str, text: &str) {
        let entry = Entry { time_ms, kind, text: sanitize(text) };
        self.total += 1;
        if self.entries.len() == CAPACITY {
            self.entries.pop_front();
        }
        let line = entry.line();
        self.entries.push_back(entry);
        let Some((writer, _)) = &self.writer else { return };
        self.written += line.len() as u64 + 1;
        let _ = writer.send(if self.written > MAX_FILE_BYTES {
            // The file grew: again from the latest lines in memory.
            let mut lines: Vec<String> = Vec::new();
            let mut room = MAX_FILE_BYTES as usize / 2;
            for line in self.entries.iter().rev().map(|e| e.line() + "\n") {
                if line.len() > room {
                    break;
                }
                room -= line.len();
                lines.push(line);
            }
            let text: String = lines.into_iter().rev().collect();
            self.written = text.len() as u64;
            Job::All(text)
        } else {
            Job::Line(line + "\n")
        });
        let slowest = self.slowest.swap(0, Ordering::Relaxed);
        if slowest > SLOW_WRITE {
            self.log(time_ms, "warn", &format!("the TV's storage kept a journal line waiting for {slowest} ms"));
        }
    }

    /// Everything logged so far is in the file, and nothing more goes there.
    fn stop_writing(&mut self) {
        if let Some((writer, thread)) = self.writer.take() {
            drop(writer);
            let _ = thread.join();
        }
    }

    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> + ExactSizeIterator {
        self.entries.iter()
    }

    /// Marks the session as ended normally.
    pub fn close(&mut self, now_unix: u64) {
        self.stop_writing();
        SIGNAL_FD.store(-1, Ordering::Relaxed);
        if let Some(dir) = &self.dir {
            let _ = fs::write(dir.join(SESSION_FILE), format!("clean {} {now_unix}\n", self.version));
        }
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        self.stop_writing();
    }
}

/// Appends one sanitized line straight to the journal file in `dir`, for
/// paths that cannot reach the [`Journal`] (panic hook, fatal start-up
/// errors).
pub fn append_line(dir: &Path, time_ms: u64, kind: &'static str, text: &str) {
    let entry = Entry { time_ms, kind, text: sanitize(text) };
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(dir.join(JOURNAL_FILE)) {
        let _ = f.write_all(format!("{}\n", entry.line()).as_bytes());
    }
}

/// Appends a sanitized panic line (location and message) to the journal
/// file. Called from the panic hook, which runs before the process aborts.
pub fn record_panic(dir: &Path, time_ms: u64, info: &std::panic::PanicHookInfo) {
    std::thread::sleep(std::time::Duration::from_millis(LAST_LINES));
    let location = info.location().map_or("unknown place".to_owned(), |l| format!("{}:{}", l.file(), l.line()));
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_default();
    append_line(dir, time_ms, "panic", &format!("at {location}: {message}"));
}

const FATAL_SIGNALS: [libc::c_int; 5] = [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGABRT];
static mut PREVIOUS_ACTIONS: [Option<libc::sigaction>; 5] = [None; 5];

/// Records a fatal signal and its place in the journal (async-signal-safe,
/// see [`crate::crash`]), then hands the signal to the handler that was
/// there before (Rust's stack-overflow handler) or to the default action.
extern "C" fn on_fatal_signal(sig: libc::c_int, info: *mut libc::siginfo_t, ctx: *mut libc::c_void) {
    let moment = libc::timespec { tv_sec: 0, tv_nsec: (LAST_LINES * 1_000_000) as _ };
    unsafe { libc::nanosleep(&moment, std::ptr::null_mut()) };
    let fd = SIGNAL_FD.load(Ordering::Relaxed);
    if fd >= 0 {
        let line = crate::crash::line(sig, info, ctx);
        unsafe { libc::write(fd, line.bytes().as_ptr().cast(), line.bytes().len()) };
    }
    // Before webOS 5 a video plane that is not given back stays dark in the
    // next run.
    crate::acb::let_go_in_a_crash();
    let index = FATAL_SIGNALS.iter().position(|&s| s == sig);
    let previous = index.and_then(|i| unsafe { (*std::ptr::addr_of!(PREVIOUS_ACTIONS))[i] });
    unsafe {
        match previous {
            Some(prev) if prev.sa_sigaction != libc::SIG_DFL && prev.sa_sigaction != libc::SIG_IGN => {
                if prev.sa_flags & libc::SA_SIGINFO != 0 {
                    let f: extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void) =
                        std::mem::transmute(prev.sa_sigaction);
                    f(sig, info, ctx);
                } else {
                    let f: extern "C" fn(libc::c_int) = std::mem::transmute(prev.sa_sigaction);
                    f(sig);
                }
            }
            _ => {
                libc::signal(sig, libc::SIG_DFL);
                libc::raise(sig);
            }
        }
    }
}

/// Installs [`on_fatal_signal`] for crashes that bypass Rust's panic hook
/// (a segfault in the GPU driver, for example).
pub fn install_signal_handlers() {
    for (i, &sig) in FATAL_SIGNALS.iter().enumerate() {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_fatal_signal as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;
            libc::sigemptyset(&mut action.sa_mask);
            let mut previous: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(sig, &action, &mut previous) == 0 {
                (*std::ptr::addr_of_mut!(PREVIOUS_ACTIONS))[i] = Some(previous);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_keep_only_scheme_and_host() {
        assert_eq!(
            sanitize("GET https://api.service-kp.com/v1/items/12345?access_token=abc OK"),
            "GET https://api.service-kp.com/… OK"
        );
        assert_eq!(
            sanitize("stream http://user:pw@cdn.example.net:8080/hls/x.m3u8"),
            "stream http://cdn.example.net:8080/…"
        );
        assert_eq!(sanitize("host https://example.com done"), "host https://example.com done");
        assert_eq!(sanitize("(see https://a.b/c)"), "(see https://a.b/…)");
    }

    #[test]
    fn emails_are_replaced() {
        assert_eq!(sanitize("user john.doe+tv@mail.example.ua logged in"), "user <email> logged in");
        assert_eq!(sanitize("not an address: a@b and @home"), "not an address: a@b and @home");
        // "email:" is itself a sensitive key.
        assert_eq!(sanitize("email: a@b"), "email: <redacted>");
    }

    #[test]
    fn sensitive_values_are_redacted() {
        assert_eq!(sanitize("token=abc123 status=200"), "token=<redacted> status=200");
        assert_eq!(
            sanitize(r#"{"access_token": "eyJhbGci", "expires_in": 3600}"#),
            r#"{"access_token": "<redacted>", "expires_in": 3600}"#
        );
        assert_eq!(sanitize("device code: XK7Q2M, poll 5 s"), "device code: <redacted>, poll 5 s");
        assert_eq!(sanitize("search q=\"Матрица\" results 4"), "search q=\"<redacted>\" results 4");
        assert_eq!(sanitize("open title='Some Film' id=4411"), "open title='<redacted>' id=<redacted>");
        assert_eq!(sanitize("video: wayland · user=Ivan"), "video: wayland · user=<redacted>");
        assert_eq!(sanitize("Authorization: Bearer abc.def-ghi"), "Authorization: <redacted> <redacted>");
        assert_eq!(sanitize("CODE=777"), "CODE=<redacted>");
    }

    #[test]
    fn bearer_and_opaque_tokens_are_redacted() {
        assert_eq!(sanitize("header Bearer xyz987"), "header Bearer <redacted>");
        assert_eq!(sanitize("refresh with 5f2b8c1e9a7d4e3f2a1b0c9d ok"), "refresh with <redacted> ok");
        assert_eq!(sanitize("jwt eyJhbGciOiJIUzI1NiIsInR5cCI6.eyJzdWIiOiIxMjM0NTY3OD"), "jwt <redacted>.<redacted>");
    }

    #[test]
    fn ordinary_diagnostics_pass_unchanged() {
        for line in [
            "KEY scancode 482 WEBOS_BACK · keycode 0x400001e2 ?",
            "SDL 2.0.10 · driver wayland · /usr/lib/libSDL2-2.0.so.0",
            "OpenGL ES 3.2 v1.r20p0-01rel0.9a7fca3f7ab0d1c4e4 · GLSL",
            "WINDOW SIZE_CHANGED 1920×1080",
            "Нажмите Back ещё раз, чтобы выйти",
            "frame 33.4 ms (long) · fps 58",
            "screen: diagnostics",
            "kpuppy-native 0.1.0 build abc1234",
            "webOS 6.3.1 (kisscurl-kongsfjorden) build 1234",
        ] {
            assert_eq!(sanitize(line), line, "changed: {line}");
        }
        // Longer driver hashes look like tokens and are removed; the
        // driver release in front of them stays.
        assert_eq!(sanitize("v1.r20p0-01rel0.9a7fca3f7ab0d1c4e4f6c2f4aed6bd5b"), "v1.r20p0-01rel0.<redacted>");
        // Cyrillic text right after a would-be scheme must not split a character.
        assert_eq!(sanitize("httpЖ://x"), "httpЖ://x");
    }

    #[test]
    fn sanitizing_is_idempotent() {
        let once = sanitize("token=abc https://x.y/z john@ex.am.pl 0123456789abcdef0123456789");
        assert_eq!(sanitize(&once), once);
    }

    #[test]
    fn journal_survives_restart_and_detects_crash() {
        let dir = std::env::temp_dir().join(format!("kpuppy-journal-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let mut first = Journal::open(Some(&dir), "0.1.0", 100);
        assert_eq!(first.previous, PreviousRun::FirstRun);
        first.log(5, "info", "started token=secret123");
        first.log(9, "key", "KEY scancode 82 Up");
        // Simulate a crash: no close(); a panic line written by the hook.
        drop(first);
        let mut raw = OpenOptions::new().append(true).open(dir.join(JOURNAL_FILE)).unwrap();
        raw.write_all(b"    0.010 panic at src/ui.rs:10: boom\n").unwrap();

        let mut second = Journal::open(Some(&dir), "0.1.1", 200);
        match &second.previous {
            PreviousRun::Abnormal { version, cause: Some(c) } => {
                assert_eq!(version, "0.1.0");
                assert!(c.contains("panic at src/ui.rs:10"), "{c}");
                assert_eq!(second.previous_began, 100);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(second.previous_tail.iter().any(|l| l.contains("token=<redacted>")));
        assert!(!second.previous_tail.iter().any(|l| l.contains("secret123")));
        second.log(1, "info", "second run");
        // Killed, or the TV was switched off: its journal tells of the crash
        // before it, and that is no crash of its own.
        second.log(2, "info", &format!("previous run: {}", second.previous.describe()));
        drop(second);
        let mut second = Journal::open(Some(&dir), "0.1.1", 250);
        assert_eq!(second.previous, PreviousRun::Abnormal { version: "0.1.1".into(), cause: None });
        second.log(1, "info", "second run");
        second.close(300);

        let third = Journal::open(Some(&dir), "0.1.1", 400);
        assert_eq!(third.previous, PreviousRun::Clean { version: "0.1.1".into() });
        assert_eq!(third.previous_tail.len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_long_journal_starts_its_file_again() {
        let dir = std::env::temp_dir().join(format!("kpuppy-journal-long-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut j = Journal::open(Some(&dir), "0.1.0", 0);
        let long = "word ".repeat(200);
        let lines = 3 * MAX_FILE_BYTES as usize / 1000 / 2;
        for i in 0..lines {
            j.log(i as u64, "info", &format!("{i} {long}"));
        }
        j.close(1);
        let text = fs::read_to_string(dir.join(JOURNAL_FILE)).unwrap();
        assert!(text.len() < 2 * MAX_FILE_BYTES as usize, "{}", text.len());
        assert!(text.lines().last().unwrap().contains(&format!(" {} word", lines - 1)));
        assert!(!text.contains(" 0 word"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ring_keeps_the_latest_entries() {
        let mut j = Journal::open(None, "0.1.0", 0);
        for i in 0..(CAPACITY + 25) {
            j.log(i as u64, "info", &format!("line {i}"));
        }
        assert_eq!(j.entries().len(), CAPACITY);
        assert_eq!(j.entries().next().unwrap().text, "line 25");
        assert_eq!(j.total as usize, CAPACITY + 25);
        assert!(!j.is_persistent());
    }
}
