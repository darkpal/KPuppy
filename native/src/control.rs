//! Control channel for the agent's tests on the TV (native/SPEC.md,
//! section 9). Compiled only into test builds (cargo feature
//! `test-channel`); a release build contains none of this code.
//!
//! Rules enforced here:
//! - commands are accepted only after `PAIR <code>` with the code shown on
//!   the TV screen; five wrong codes lock the channel until the app restarts;
//! - connections are accepted only from loopback, private and link-local
//!   addresses;
//! - the commands are exactly: press a remote button, go to a screen, take a
//!   snapshot of the frame, frame and memory statistics, the tree of visible
//!   elements with focus, player state, and app info. Nothing else (no
//!   files, no shell, no settings).
//!
//! Protocol: one text command per line, one JSON object per line in reply.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::browse::MenuId;
use crate::input::Button;

pub const PORT: u16 = 5787;
/// Marker searched for by scripts/build-webos.sh: release binaries must not
/// contain it.
pub const MARKER: &str = "kpuppy-control-channel";
const MAX_LINE: usize = 256;
const MAX_FAILED_PAIRINGS: u32 = 5;
const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A section of the side menu (home, movies, …), focus on its content.
    Page(MenuId),
    Probe,
    Diagnostics,
    Report,
}

impl Target {
    pub fn name(self) -> &'static str {
        match self {
            Target::Page(id) => id.name(),
            Target::Probe => "probe",
            Target::Diagnostics => "diagnostics",
            Target::Report => "report",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Pair(String),
    Ping,
    Info,
    /// A key kept down (true) or let go: HOLD and RELEASE.
    Hold(Button, bool),
    Press(Button),
    Screen(Target),
    Snapshot,
    Stats,
    Tree,
    Player,
    /// Moves the pointer to a point in 1920×1080 units, as the Magic Remote
    /// does (`POINTER 914,520`).
    Pointer(f32, f32),
    /// The wheel pressed where the pointer is.
    Click,
    /// Whether the TV lets the app listen (the microphone stays off).
    Ears,
    /// Wheel notches where the pointer is; positive scrolls the content up.
    Wheel(i32),
    /// Player research: plays an address one way (`PLAY luna https://…`),
    /// acts on what plays (`PLAY seek 120`, `PLAY pause`, `PLAY resume`,
    /// `PLAY audio 1`) or stops (`PLAY stop`).
    Play(PlayCommand),
    /// The made-up KinoPub (src/fake.rs): `FAKE next` turns it on for the
    /// next launch only, `FAKE off` takes that back, `FAKE state` tells
    /// what it was sent.
    Fake(FakeCommand),
    /// Text as the TV's keyboard sends it (`TYPE abc`; `+` for a space).
    Type(String),
    /// The app goes to the background (`AWAY`) and comes back (`BACK`).
    Away(bool),
    /// `LOSE 3`: the next three pretended streams, the one that plays
    /// first, lose their decoder to another app.
    Lose(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FakeCommand {
    Next,
    Off,
    State,
    /// Answers wait this many milliseconds (loading states on screen).
    Slow(u64),
    /// So many times a video's addresses are refused by their server, with
    /// this status; 0: it says nothing, 1: there is none.
    Refuse(u32, u32),
    /// The servers with these ids answer with this status; none: all give
    /// their videos.
    Servers(u32, Vec<u64>),
    /// All qualities but this one are of a server that answers with this
    /// status.
    Only(Option<(u32, u32)>),
    /// Whether the subscription is active, and how many devices are bound.
    Account(bool, u32),
    /// Connections to it are cut, as by a provider.
    Blocked(bool),
    /// So many requests for a video's addresses, or for its place, get no
    /// answer.
    Hang(u32),
    /// There is this version to update to (none: no newer one), and the app
    /// asks at once.
    Newest(Option<[u32; 3]>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayCommand {
    Start {
        way: String,
        address: String,
    },
    Stop,
    Pause,
    Resume,
    /// Seconds from the start.
    Seek(f64),
    /// Audio track index.
    Audio(usize),
}

/// Parses one command line, e.g. `PRESS Up` or `SCREEN diagnostics`.
pub fn parse_command(line: &str) -> Result<Command, String> {
    let mut words = line.split_whitespace();
    let verb = words.next().unwrap_or("").to_ascii_uppercase();
    if verb == "PLAY" {
        let way = words.next().ok_or("PLAY needs a way (gst, ums, …) and an address, or stop")?.to_ascii_lowercase();
        let address = words.next().map(str::to_owned);
        if words.next().is_some() {
            return Err("too many arguments".into());
        }
        let number = |a: &Option<String>| a.as_deref().and_then(|a| a.parse::<f64>().ok()).filter(|n| n.is_finite());
        return match (way.as_str(), &address) {
            ("stop", None) => Ok(Command::Play(PlayCommand::Stop)),
            ("pause", None) => Ok(Command::Play(PlayCommand::Pause)),
            ("resume", None) => Ok(Command::Play(PlayCommand::Resume)),
            ("seek", Some(_)) => Ok(Command::Play(PlayCommand::Seek(
                number(&address).filter(|s| *s >= 0.0).ok_or("PLAY seek needs seconds")?,
            ))),
            ("audio", Some(_)) => Ok(Command::Play(PlayCommand::Audio(
                number(&address).filter(|n| *n >= 0.0 && n.fract() == 0.0).ok_or("PLAY audio needs a track number")?
                    as usize,
            ))),
            ("stop" | "pause" | "resume", Some(_)) => Err(format!("PLAY {way} takes nothing more")),
            (_, Some(address)) => Ok(Command::Play(PlayCommand::Start { way, address: address.clone() })),
            (_, None) => Err(format!("PLAY {way} needs an address")),
        };
    }
    let arg = words.next();
    if words.next().is_some() {
        return Err("too many arguments".into());
    }
    let need = |what: &str| arg.ok_or_else(|| format!("{verb} needs {what}"));
    Ok(match verb.as_str() {
        "PAIR" => Command::Pair(need("the code from the TV screen")?.to_owned()),
        "PING" => Command::Ping,
        "INFO" => Command::Info,
        "SNAPSHOT" => Command::Snapshot,
        "STATS" => Command::Stats,
        "TREE" => Command::Tree,
        "PLAYER" => Command::Player,
        "FAKE" => match need("next, off, state, slow:<ms> or refuse:<n>:<status>")?.to_ascii_lowercase().as_str() {
            "next" => Command::Fake(FakeCommand::Next),
            "off" => Command::Fake(FakeCommand::Off),
            "state" => Command::Fake(FakeCommand::State),
            other => {
                let mut words = other.split(':');
                let what = words.next().unwrap_or("");
                let numbers: Vec<Option<u32>> = words.map(|n| n.parse().ok()).collect();
                match (what, numbers.as_slice()) {
                    ("slow", [Some(ms @ 0..=60_000)]) => Command::Fake(FakeCommand::Slow(u64::from(*ms))),
                    ("refuse", [Some(n @ 0..=1000)]) => Command::Fake(FakeCommand::Refuse(*n, 403)),
                    ("refuse", [Some(n @ 0..=1000), Some(status @ (0 | 1 | 200..=599))]) => {
                        Command::Fake(FakeCommand::Refuse(*n, *status))
                    }
                    ("account", [Some(active @ 0..=1), Some(devices @ 0..=99)]) => {
                        Command::Fake(FakeCommand::Account(*active == 1, *devices))
                    }
                    ("blocked", [Some(on @ 0..=1)]) => Command::Fake(FakeCommand::Blocked(*on == 1)),
                    ("hang", [Some(n @ 0..=1000)]) => Command::Fake(FakeCommand::Hang(*n)),
                    ("only", []) => Command::Fake(FakeCommand::Only(None)),
                    ("newest", []) => Command::Fake(FakeCommand::Newest(None)),
                    ("newest", [Some(a), Some(b), Some(c)]) => Command::Fake(FakeCommand::Newest(Some([*a, *b, *c]))),
                    ("only", [Some(status @ (0 | 1 | 200..=599)), Some(quality)]) => {
                        Command::Fake(FakeCommand::Only(Some((*status, *quality))))
                    }
                    ("servers", [Some(status @ (0 | 1 | 200..=599)), ids @ ..]) if ids.iter().all(Option::is_some) => {
                        Command::Fake(FakeCommand::Servers(
                            *status,
                            ids.iter().flatten().map(|id| (*id).into()).collect(),
                        ))
                    }
                    _ => {
                        let known = "next, off, state, slow:<ms>, refuse:<n>:<status>, servers:<status>:<id>:…, \
                                     only:<status>:<quality>, account:<0 or 1>:<devices>, blocked:<0 or 1>, \
                                     hang:<n> or newest:<a>:<b>:<c>";
                        return Err(format!("FAKE {other}: {known}"));
                    }
                }
            }
        },
        "PRESS" | "HOLD" | "RELEASE" => {
            let name = need("a button")?;
            let button = Button::ALL
                .into_iter()
                .find(|b| b.label().eq_ignore_ascii_case(name))
                .ok_or_else(|| format!("unknown button {name}"))?;
            match verb.as_str() {
                "PRESS" => Command::Press(button),
                v => Command::Hold(button, v == "HOLD"),
            }
        }
        "POINTER" => {
            let point = need("x,y in 1920×1080 units")?;
            let (x, y) = point.split_once(',').ok_or("POINTER needs x,y")?;
            let parse =
                |v: &str| v.trim().parse::<f32>().ok().filter(|v| v.is_finite() && (-100.0..4000.0).contains(v));
            match (parse(x), parse(y)) {
                (Some(x), Some(y)) => Command::Pointer(x, y),
                _ => return Err(format!("bad point {point}")),
            }
        }
        "CLICK" => Command::Click,
        "EARS" => Command::Ears,
        "AWAY" => Command::Away(true),
        "BACK" => Command::Away(false),
        "LOSE" => {
            let n = need("how many streams")?;
            Command::Lose(n.parse::<u32>().ok().filter(|n| *n <= 20).ok_or_else(|| format!("bad number {n}"))?)
        }
        "TYPE" => {
            let text = need("the text (+ for a space)")?.replace('+', " ");
            if text.chars().count() > 200 {
                return Err("TYPE takes at most 200 characters".into());
            }
            Command::Type(text)
        }
        "WHEEL" => {
            let n = need("notches")?;
            Command::Wheel(n.parse::<i32>().ok().filter(|n| n.abs() <= 50).ok_or_else(|| format!("bad notches {n}"))?)
        }
        "SCREEN" => {
            let name = need("a menu section (home, movies, …), probe, diagnostics or report")?.to_ascii_lowercase();
            Command::Screen(match name.as_str() {
                "probe" => Target::Probe,
                "diagnostics" => Target::Diagnostics,
                "report" => Target::Report,
                other => match MenuId::ALL.iter().find(|m| m.name() == other) {
                    Some(&id) => Target::Page(id),
                    None => return Err(format!("unknown screen {other}")),
                },
            })
        }
        "" => return Err("empty command".into()),
        other => return Err(format!("unknown command {other}")),
    })
}

/// Loopback, private (RFC 1918, IPv6 ULA) and link-local addresses only.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairResult {
    Paired,
    Wrong { left: u32 },
    Locked,
}

/// The pairing state: the code shown on screen and the failed attempts.
#[derive(Debug)]
pub struct Pairing {
    code: String,
    failures: u32,
    pub paired: bool,
}

impl Pairing {
    pub fn new(code: String) -> Pairing {
        Pairing { code, failures: 0, paired: false }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn locked(&self) -> bool {
        self.failures >= MAX_FAILED_PAIRINGS
    }

    pub fn try_pair(&mut self, code: &str) -> PairResult {
        if self.locked() {
            return PairResult::Locked;
        }
        // Compare in constant time; the code is short, but this costs nothing.
        let matches = code.len() == self.code.len()
            && code.bytes().zip(self.code.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
        if matches {
            self.paired = true;
            PairResult::Paired
        } else {
            self.failures += 1;
            if self.locked() {
                PairResult::Locked
            } else {
                PairResult::Wrong { left: MAX_FAILED_PAIRINGS - self.failures }
            }
        }
    }
}

/// Six random digits from the kernel's generator.
pub fn new_code() -> String {
    let mut bytes = [0u8; 8];
    let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_ok();
    let mut n = u64::from_ne_bytes(bytes);
    if !ok {
        // Fall back to time and pid; still unknown to anyone off the screen.
        n = crate::probe::unix_now()
            ^ (u64::from(std::process::id()) << 20)
            ^ (std::time::Instant::now().elapsed().as_nanos() as u64);
    }
    format!("{:06}", n % 1_000_000)
}

/// What the main thread answers with.
pub enum Reply {
    Json(String),
    /// Bottom-up RGBA rows from glReadPixels; encoded off the render thread.
    Pixels {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
}

pub struct Request {
    pub command: Command,
    pub reply: Sender<Reply>,
}

/// Shown in the test-build banner.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Listening { code: String },
    Paired { peer: String },
    Locked,
    Failed(String),
}

pub struct Control {
    requests: Receiver<Request>,
    status: Arc<Mutex<Status>>,
}

impl Control {
    /// Binds [`PORT`] and serves it from a background thread.
    pub fn start(code: String) -> Control {
        let (tx, rx) = mpsc::channel();
        let failed = |e: String| Arc::new(Mutex::new(Status::Failed(e)));
        let status = match TcpListener::bind(("0.0.0.0", PORT)) {
            Ok(listener) => {
                let status = Arc::new(Mutex::new(Status::Listening { code: code.clone() }));
                let shared = Arc::clone(&status);
                let serving = move || serve(listener, Pairing::new(code), tx, shared);
                match std::thread::Builder::new().name("control".into()).spawn(serving) {
                    Ok(_) => status,
                    Err(e) => failed(e.to_string()),
                }
            }
            Err(e) => failed(format!("port {PORT}: {e}")),
        };
        Control { requests: rx, status }
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or(Status::Failed("status unavailable".into()))
    }

    /// Requests waiting for the main thread.
    pub fn poll(&self) -> Vec<Request> {
        self.requests.try_iter().collect()
    }
}

fn reply_line(stream: &mut TcpStream, json: &str) -> std::io::Result<()> {
    stream.write_all(json.as_bytes())?;
    stream.write_all(b"\n")
}

fn error_json(message: &str) -> String {
    format!("{{\"ok\":false,\"error\":\"{}\"}}", crate::report::json_escape(message))
}

fn serve(listener: TcpListener, mut pairing: Pairing, tx: Sender<Request>, status: Arc<Mutex<Status>>) {
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let Ok(peer) = stream.peer_addr() else { continue };
        if !is_local(peer.ip()) {
            // Not on the local network: close without a word.
            continue;
        }
        let _ = stream.set_read_timeout(Some(IDLE_TIMEOUT));
        let _ = stream.set_nodelay(true);
        let Ok(reader_stream) = stream.try_clone() else { continue };
        let mut reader = BufReader::new(reader_stream);
        // Pairing is per connection: a new connection must pair again.
        pairing.paired = false;
        loop {
            let mut line = Vec::new();
            let read = (&mut reader).take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line);
            match read {
                Ok(0) | Err(_) => break,
                Ok(_) if line.len() > MAX_LINE => {
                    let _ = reply_line(&mut stream, &error_json("line too long"));
                    break;
                }
                Ok(_) => {}
            }
            let text = String::from_utf8_lossy(&line).trim().to_owned();
            let command = match parse_command(&text) {
                Ok(c) => c,
                Err(e) => {
                    if reply_line(&mut stream, &error_json(&e)).is_err() {
                        break;
                    }
                    continue;
                }
            };
            let answer = match command {
                Command::Pair(code) => match pairing.try_pair(&code) {
                    PairResult::Paired => {
                        *status.lock().unwrap() = Status::Paired { peer: peer.ip().to_string() };
                        "{\"ok\":true,\"paired\":true}".to_owned()
                    }
                    PairResult::Wrong { left } => error_json(&format!("wrong code, {left} attempts left")),
                    PairResult::Locked => {
                        *status.lock().unwrap() = Status::Locked;
                        error_json("locked after too many wrong codes; restart the app")
                    }
                },
                Command::Ping => "{\"ok\":true}".to_owned(),
                _ if !pairing.paired => error_json("pair first: PAIR <code shown on the TV>"),
                command => {
                    let (reply_tx, reply_rx) = mpsc::channel();
                    if tx.send(Request { command, reply: reply_tx }).is_err() {
                        break;
                    }
                    match reply_rx.recv_timeout(REPLY_TIMEOUT) {
                        Ok(Reply::Json(json)) => json,
                        Ok(Reply::Pixels { width, height, rgba }) => {
                            let png = encode_png(width, height, &rgba);
                            format!(
                                "{{\"ok\":true,\"width\":{width},\"height\":{height},\"format\":\"png\",\"bytes\":{},\"base64\":\"{}\"}}",
                                png.len(),
                                base64(&png)
                            )
                        }
                        Err(_) => error_json("the app did not answer in time (hidden or busy)"),
                    }
                }
            };
            if reply_line(&mut stream, &answer).is_err() {
                break;
            }
        }
        if pairing.locked() {
            *status.lock().unwrap() = Status::Locked;
        } else if let Ok(mut s) = status.lock() {
            *s = Status::Listening { code: pairing.code().to_owned() };
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, entry) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *entry = c;
    }
    !data.iter().fold(!0u32, |crc, &b| table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8))
}

/// RGB PNG from bottom-up RGBA rows (as glReadPixels returns them).
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut raw = Vec::with_capacity(h * (w * 3 + 1));
    for row in (0..h).rev() {
        raw.push(0); // filter: none
        for px in rgba[row * w * 4..(row + 1) * w * 4].chunks_exact(4) {
            raw.extend_from_slice(&px[..3]);
        }
    }
    let idat = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 3);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        png.extend_from_slice(&body);
        png.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB, no interlace
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &idat);
    chunk(b"IEND", &[]);
    png
}

pub fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Resident and peak memory of this process, from /proc/self/status.
pub fn memory_kb() -> (Option<u64>, Option<u64>) {
    let text = crate::probe::read_small("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        text.lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
    };
    (field("VmRSS:"), field("VmHWM:"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn parses_the_fixed_command_set() {
        assert_eq!(parse_command("PAIR 123456"), Ok(Command::Pair("123456".into())));
        assert_eq!(parse_command("press up"), Ok(Command::Press(Button::Up)));
        assert_eq!(parse_command("PRESS Back"), Ok(Command::Press(Button::Back)));
        assert_eq!(parse_command("SCREEN Diagnostics"), Ok(Command::Screen(Target::Diagnostics)));
        assert_eq!(parse_command("snapshot"), Ok(Command::Snapshot));
        assert_eq!(parse_command("STATS"), Ok(Command::Stats));
        assert_eq!(parse_command("TREE"), Ok(Command::Tree));
        assert_eq!(parse_command("PLAYER"), Ok(Command::Player));
        assert_eq!(parse_command("HOLD right"), Ok(Command::Hold(Button::Right, true)));
        assert_eq!(parse_command("RELEASE Right"), Ok(Command::Hold(Button::Right, false)));
        assert_eq!(parse_command("FAKE slow:1500"), Ok(Command::Fake(FakeCommand::Slow(1500))));
        assert_eq!(parse_command("FAKE refuse:2"), Ok(Command::Fake(FakeCommand::Refuse(2, 403))));
        assert_eq!(parse_command("FAKE refuse:1:404"), Ok(Command::Fake(FakeCommand::Refuse(1, 404))));
        assert!(parse_command("FAKE refuse:1:9").is_err() && parse_command("FAKE slow:1:1").is_err());
        let servers = |s: &str| parse_command(s).map_err(|_| ());
        assert_eq!(servers("FAKE servers:403:8:7"), Ok(Command::Fake(FakeCommand::Servers(403, vec![8, 7]))));
        assert_eq!(servers("FAKE servers:403"), Ok(Command::Fake(FakeCommand::Servers(403, vec![]))));
        assert_eq!(servers("FAKE servers:403:x"), Err(()));
        assert_eq!(servers("FAKE account:0:7"), Ok(Command::Fake(FakeCommand::Account(false, 7))));
        assert_eq!(servers("FAKE blocked:1"), Ok(Command::Fake(FakeCommand::Blocked(true))));
        assert_eq!(servers("FAKE blocked:2"), Err(()));
        assert_eq!(servers("FAKE hang:2"), Ok(Command::Fake(FakeCommand::Hang(2))));
        assert_eq!(servers("FAKE hang"), Err(()));
        assert_eq!(servers("FAKE only:0:1080"), Ok(Command::Fake(FakeCommand::Only(Some((0, 1080))))));
        assert_eq!(servers("FAKE only"), Ok(Command::Fake(FakeCommand::Only(None))));
        assert_eq!(servers("FAKE only:0:x"), Err(()));
        assert_eq!(servers("FAKE newest:9:8:7"), Ok(Command::Fake(FakeCommand::Newest(Some([9, 8, 7])))));
        assert_eq!(servers("FAKE newest:9:8"), Err(()));
        assert_eq!(parse_command("PLAY stop"), Ok(Command::Play(PlayCommand::Stop)));
        assert_eq!(parse_command("PLAY pause"), Ok(Command::Play(PlayCommand::Pause)));
        assert_eq!(parse_command("PLAY seek 90.5"), Ok(Command::Play(PlayCommand::Seek(90.5))));
        assert_eq!(parse_command("PLAY audio 1"), Ok(Command::Play(PlayCommand::Audio(1))));
        assert_eq!(
            parse_command("PLAY luna https://example.com/a.m3u8"),
            Ok(Command::Play(PlayCommand::Start { way: "luna".into(), address: "https://example.com/a.m3u8".into() }))
        );
        assert!(parse_command("PLAY seek -3").is_err());
        assert!(parse_command("PLAY audio 1.5").is_err());
        assert!(parse_command("PLAY luna").is_err());
        assert!(parse_command("PLAY stop now").is_err());
        assert!(parse_command("PRESS Power").is_err());
        assert_eq!(parse_command("PRESS ChannelUp"), Ok(Command::Press(Button::ChannelUp)));
        assert_eq!(parse_command("POINTER 914,520.5"), Ok(Command::Pointer(914.0, 520.5)));
        assert!(parse_command("POINTER 914").is_err());
        assert!(parse_command("POINTER 1e9,0").is_err());
        assert_eq!(parse_command("click"), Ok(Command::Click));
        assert_eq!(parse_command("AWAY"), Ok(Command::Away(true)));
        assert_eq!(parse_command("LOSE 3"), Ok(Command::Lose(3)));
        assert!(parse_command("LOSE").is_err());
        assert_eq!(parse_command("WHEEL -3"), Ok(Command::Wheel(-3)));
        assert!(parse_command("WHEEL 1000").is_err());
        assert_eq!(parse_command("SCREEN movies"), Ok(Command::Screen(Target::Page(MenuId::Movies))));
        assert_eq!(parse_command("SCREEN home"), Ok(Command::Screen(Target::Page(MenuId::Home))));
        assert!(parse_command("SCREEN nowhere").is_err());
        assert!(parse_command("SHELL ls").is_err());
        assert!(parse_command("READ /etc/passwd").is_err());
        assert!(parse_command("PRESS Up Down").is_err());
        assert!(parse_command("PAIR").is_err());
        assert!(parse_command("").is_err());
    }

    #[test]
    fn accepts_only_local_peers() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.9",
            "192.168.1.50",
            "169.254.10.1",
            "::1",
            "fe80::1",
            "fd12::5",
            "::ffff:192.168.0.2",
        ] {
            assert!(is_local(ip.parse().unwrap()), "{ip} should be local");
        }
        for ip in ["8.8.8.8", "100.64.0.1", "172.32.0.1", "2001:db8::1", "::ffff:1.1.1.1"] {
            assert!(!is_local(ip.parse().unwrap()), "{ip} should not be local");
        }
        assert!(!is_local(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9))));
        assert!(!is_local(IpAddr::V6(Ipv6Addr::new(0x2a00, 0, 0, 0, 0, 0, 0, 1))));
    }

    #[test]
    fn pairing_locks_after_five_wrong_codes() {
        let mut p = Pairing::new("482913".into());
        assert_eq!(p.try_pair("000000"), PairResult::Wrong { left: 4 });
        assert_eq!(p.try_pair("482913"), PairResult::Paired);
        let mut p = Pairing::new("482913".into());
        for left in (1..5).rev() {
            assert_eq!(p.try_pair("1"), PairResult::Wrong { left });
        }
        assert_eq!(p.try_pair("2"), PairResult::Locked);
        assert_eq!(p.try_pair("482913"), PairResult::Locked, "the right code no longer helps");
        assert!(!p.paired);
    }

    #[test]
    fn codes_are_six_digits() {
        let code = new_code();
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn png_is_well_formed() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        // 2×2: bottom-up rows red/green over blue/white.
        let rgba = [0, 0, 255, 255, 255, 255, 255, 255, 255, 0, 0, 255, 0, 255, 0, 255];
        let png = encode_png(2, 2, &rgba);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 2);
        assert!(png.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]));
        // The first stored row is the top one (the last in GL order).
        let idat_len = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&png[41..41 + idat_len]).unwrap();
        assert_eq!(raw, vec![0, 255, 0, 0, 0, 255, 0, 0, 0, 0, 255, 255, 255, 255]);
    }

    #[test]
    fn reads_own_memory() {
        let (rss, peak) = memory_kb();
        assert!(rss.is_some_and(|v| v > 0));
        assert!(peak >= rss);
    }
}
