//! Live channels: what a channel's stream is made of, and a way round for
//! those the TV's media server never starts.
//!
//! The media server waits until it has seen every stream the channel's
//! table names. Some of KinoPub's channels name a second sound and never
//! send it (the owner's TV, 22 Dec 2026): such a channel loads for ever.
//! For those the app hands the stream over itself, on 127.0.0.1, with the
//! table telling only what is there: [`Relay`].
//!
//! Others are started by KinoPub when somebody asks for them, and answer
//! only 5–17 s later: [`look`] waits for them, and the player loads the
//! channel again if the media server gave up before that.
//!
//! No address goes to the journal: they are the user's own.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::net::{NetError, Request, Response, Transport, domain, host};

/// How long a channel may take to answer: KinoPub starts some of them only
/// when asked.
pub const PATIENCE: Duration = Duration::from_secs(60);
/// Asked again after this long.
const AGAIN: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });
/// An error waits for what its stream is made of: each playlist has so long.
const A_MOMENT: Duration = Duration::from_secs(5);
/// So much of a segment tells what the channel is made of.
const PIECE: u64 = 1 << 20;
const PACKET: usize = 188;

/// What a channel said when asked, before or while the TV loads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// The channel's segments can be had.
    pub ready: bool,
    /// The address to play instead of the channel's own: the app's.
    pub relay: Option<String>,
}

/// Asks a channel for its playlist until it has one, and looks into a piece
/// of its stream. `on` turns false when nobody waits any more. The second
/// value is the journal's line.
pub fn look(transport: &dyn Transport, relay: &Relay, url: &str, on: &dyn Fn() -> bool) -> (Found, String) {
    let since = Instant::now();
    let mut said = Vec::new();
    let mut tries = 0;
    let (list, text) = loop {
        tries += 1;
        match media_playlist(&|at| get(transport, at), url) {
            Ok((level, list, text)) if text.lines().any(|l| l.starts_with("#EXTINF")) => {
                said.push(format!("answered in {:.1} s", since.elapsed().as_secs_f32()));
                if tries > 1 {
                    said.push(format!("asked {tries} times"));
                }
                said.extend(level);
                break (list, text);
            }
            Ok(_) => {}
            // No such channel, or not for this account: waiting is no use.
            Err(Refusal::Status(s @ (401 | 403 | 404 | 410))) if tries > 1 => {
                return (Found::default(), format!("the channel answers {s}"));
            }
            Err(e) if since.elapsed() >= PATIENCE => return (Found::default(), format!("the channel: {e}")),
            Err(_) => {}
        }
        if !on() || since.elapsed() >= PATIENCE {
            return (Found::default(), "the channel has no segments yet".into());
        }
        std::thread::sleep(AGAIN);
    };
    let mut found = Found { ready: true, relay: None };
    said.push(format!("{} segments", text.lines().filter(|l| l.starts_with("#EXTINF")).count()));
    let encrypted = is_encrypted(&text);
    said.extend(marks(&text));
    // The last but one: the last may not be whole yet.
    let segments: Vec<&str> = text.lines().map(str::trim).filter(|l| is_address(l)).collect();
    let Some(segment) = segments.get(segments.len().saturating_sub(2)).filter(|_| on()) else {
        return (found, said.join(", "));
    };
    match first_piece(transport, &beside(&list, segment)) {
        Ok(piece) => {
            said.push(describe_segment(&piece));
            let silent = Streams::of(&piece).silent();
            if !silent.is_empty() && !encrypted && on() {
                found.relay = relay.serve(&list, silent);
                said.push(if found.relay.is_some() { "goes through the app" } else { "no relay" }.into());
            }
        }
        Err(e) => said.push(format!("a segment: {e}")),
    }
    (found, said.join(", "))
}

/// How a film's stream met the app itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// All of it is there.
    Open,
    /// A server does not give it: its HTTP status, or none if it gives
    /// something else in its place, such as a page.
    Refused(Option<u16>),
    /// No server answers.
    Cut,
}

/// What the app found where a film's stream comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub way: Way,
    /// The domains of the servers that were asked, that of the stream's
    /// address first.
    pub domains: Vec<String>,
}

/// Goes a stream's way: its playlist, its best level, the head of a piece.
/// For when the media server did not play it: is it the TV, the servers, or
/// the net? What was found, and the journal's line, without an address. Each
/// answer has `limit` to come, and once more as long: on a poor network a
/// single connection hangs while the next one gets through at once.
pub fn walk(transport: &dyn Transport, url: &str, limit: Duration) -> (Seen, String) {
    let since = Instant::now();
    let mut hung = 0;
    let mut ask = |at: &str| match transport.ask(at, limit) {
        // Nobody waits for the whole of it much longer than that.
        Err(NetError::Timeout) if since.elapsed() < limit * 2 => {
            hung += 1;
            transport.ask(at, limit)
        }
        answered => answered,
    };
    let mut domains: Vec<String> = Vec::new();
    let mut steps: Vec<String> = Vec::new();
    let mut at = url.to_owned();
    for what in ["playlist", "level"] {
        if !at.split(['?', '#']).next().unwrap_or("").ends_with(".m3u8") {
            break;
        }
        let asked = domain(host(&at)).to_owned();
        add(&mut domains, &asked);
        let (answer, giver) = match ask(&at) {
            Ok(answered) => answered,
            Err(e) => {
                steps.push(format!("{what} from {asked}: {}", Refusal::Net(e)));
                return (Seen { way: Way::Cut, domains }, steps.join("; "));
            }
        };
        let gave = domain(&giver.host);
        add(&mut domains, gave);
        let from = if gave == asked { asked } else { format!("{asked} → {gave}") };
        let from = if giver.said.is_empty() { from } else { format!("{from} ({})", giver.said) };
        if !answer.ok() {
            steps.push(format!("{what} {} {} from {from}", answer.status, words(&answer.body)));
            return (Seen { way: Way::Refused(Some(answer.status)), domains }, steps.join("; "));
        }
        let text = String::from_utf8_lossy(&answer.body);
        let first = || text.lines().map(str::trim).find(|l| is_address(l));
        let next = best_level(&text).map(|(_, address)| address).or_else(first);
        let Some(next) = next.filter(|_| text.trim_start().starts_with("#EXTM3U")) else {
            let page = words(&answer.body);
            steps.push(format!("{what} {} {page} from {from}, which is no playlist", answer.status));
            return (Seen { way: Way::Refused(None), domains }, steps.join("; "));
        };
        steps.push(format!("{what} {}", answer.status));
        at = beside(&at, next);
    }
    let asked = domain(host(&at)).to_owned();
    add(&mut domains, &asked);
    // Its head is enough; once more, as a single connection may hang.
    let (way, piece) = match transport.open(&at).or_else(|_| transport.open(&at)) {
        Ok((status @ 200..300, ..)) => (Way::Open, status.to_string()),
        Ok((status, ..)) => (Way::Refused(Some(status)), format!("{status} from {asked}")),
        Err(e) => (Way::Cut, format!("{} from {asked}", Refusal::Net(e))),
    };
    steps.push(format!("a piece: {piece}"));
    if hung > 0 {
        steps.push(format!("{hung} connection(s) hung"));
    }
    (Seen { way, domains }, steps.join("; "))
}

fn add(domains: &mut Vec<String>, domain: &str) {
    if !domain.is_empty() && !domains.iter().any(|d| d == domain) {
        domains.push(domain.to_owned());
    }
}

/// What a page says, in a few words, for the journal. Numbers, addresses
/// and names of machines stay out: they may be about who asks.
fn words(page: &[u8]) -> String {
    let text = String::from_utf8_lossy(&page[..page.len().min(4096)]);
    let mut plain = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => (in_tag, _) = (true, plain.push(' ')),
            '>' => in_tag = false,
            c if !in_tag => plain.push(c),
            _ => {}
        }
    }
    let word = |w: &str| {
        let status = w.len() == 3 && w.bytes().all(|b| b.is_ascii_digit());
        let safe = w.chars().count() <= 20 && !w.contains(|c: char| c.is_ascii_digit() || "@./\\=".contains(c));
        if status || safe { w.to_owned() } else { "…".to_owned() }
    };
    let said: Vec<String> = plain.split_whitespace().take(8).map(word).collect();
    if said.is_empty() { "“”".into() } else { format!("“{}”", said.join(" ")) }
}

/// What a film's stream is made of, for the error that the TV does not play
/// it (the owner's wish of 1 Jan 2027, when two films did not start on a TV
/// with webOS 3 and nobody could tell what sets them apart): the version of
/// HLS, how picture and sound are packed, the frame's size and rate, and what
/// the first piece holds. Nothing in it says which film that is.
pub fn inside(transport: &dyn Transport, url: &str) -> String {
    let mut said = Vec::new();
    let mut at = url.to_owned();
    let mut map = None;
    if url.split(['?', '#']).next().unwrap_or("").ends_with(".m3u8") {
        let get = |at: &str| text_of(transport.ask(at, A_MOMENT).map(|(answer, _)| answer));
        let (level, list, text) = match media_playlist(&get, url) {
            Ok(found) => found,
            Err(e) => return format!("the playlist: {e}"),
        };
        let after = |tag: &str| text.lines().find(|l| l.starts_with(tag));
        let version = after("#EXT-X-VERSION:").and_then(|l| l.rsplit(':').next()).map(str::trim);
        said.push(format!("HLS {}", version.filter(|v| v.parse::<u8>().is_ok()).unwrap_or("1")));
        said.extend(level);
        said.extend(marks(&text));
        map = after("#EXT-X-MAP").and_then(|l| attribute(l, "URI")).map(|to| beside(&list, to));
        let Some(piece) = text.lines().map(str::trim).find(|l| is_address(l)) else {
            said.push("no pieces".into());
            return said.join(", ");
        };
        at = beside(&list, piece);
    }
    match first_piece(transport, &at) {
        Ok(piece) => {
            let mut what = describe_segment(&piece);
            if what.ends_with("MP4") {
                // A fragmented one names its tracks apart from the pieces.
                let head = map.and_then(|m| first_piece(transport, &m).ok()).unwrap_or(piece);
                let tracks = tracks(&head);
                if !tracks.is_empty() {
                    what = format!("{what}: {}", tracks.join(" + "));
                }
            }
            said.push(what);
        }
        Err(e) => said.push(format!("a piece: {e}")),
    }
    said.join(", ")
}

/// How the tracks of an MP4 are packed, as its `stsd` boxes name it: "hvc1",
/// "ec-3".
fn tracks(b: &[u8]) -> Vec<String> {
    let named = |(i, _): (usize, &[u8])| {
        // The box's version and count, the first entry's length, its name.
        let name = b.get(i + 16..i + 20).filter(|n| n.iter().all(u8::is_ascii_graphic))?;
        Some(String::from_utf8_lossy(name).into_owned())
    };
    b.windows(4).enumerate().filter(|(_, w)| *w == b"stsd").filter_map(named).collect()
}

fn is_encrypted(playlist: &str) -> bool {
    playlist.lines().any(|l| l.starts_with("#EXT-X-KEY") && !l.contains("METHOD=NONE"))
}

/// What a playlist has that not every TV takes.
fn marks(playlist: &str) -> Vec<String> {
    let mut said: Vec<String> = is_encrypted(playlist).then(|| "encrypted".into()).into_iter().collect();
    for tag in ["#EXT-X-MAP", "#EXT-X-DISCONTINUITY", "#EXT-X-BYTERANGE", "#EXT-X-PART"] {
        let n = playlist.lines().filter(|l| l.starts_with(tag)).count();
        if n > 0 {
            said.push(format!("{} {n}", &tag["#EXT-X-".len()..]));
        }
    }
    said
}

#[derive(Debug)]
enum Refusal {
    Status(u16),
    Net(NetError),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Status(s) => write!(f, "HTTP {s}"),
            Refusal::Net(NetError::Timeout) => f.write_str("no answer"),
            Refusal::Net(_) => f.write_str("no connection"),
        }
    }
}

/// How a playlist is got.
type Get<'a> = &'a dyn Fn(&str) -> Result<String, Refusal>;

fn get(transport: &dyn Transport, url: &str) -> Result<String, Refusal> {
    text_of(transport.send(&Request::get(url.to_owned())))
}

fn text_of(answer: Result<Response, NetError>) -> Result<String, Refusal> {
    match answer {
        Ok(r) if r.ok() => Ok(String::from_utf8_lossy(&r.body).into_owned()),
        Ok(r) => Err(Refusal::Status(r.status)),
        Err(e) => Err(Refusal::Net(e)),
    }
}

/// The playlist of the segments: the channel's own, or that of its best
/// level; what its level is said to be; its address; its text.
fn media_playlist(get: Get, url: &str) -> Result<(Option<String>, String, String), Refusal> {
    let text = get(url)?;
    let Some((level, address)) = best_level(&text) else { return Ok((None, url.to_owned(), text)) };
    let list = beside(url, address);
    let text = get(&list)?;
    let said: Vec<&str> =
        ["CODECS", "RESOLUTION", "FRAME-RATE"].iter().filter_map(|name| attribute(level, name)).collect();
    Ok((Some(said.join(" ")).filter(|s| !s.is_empty()), list, text))
}

/// An attribute of a playlist's line, without its quotes.
fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    const QUOTE: char = '\u{22}';
    let mut rest = line.split_once(':')?.1;
    loop {
        let (key, value) = rest.split_once('=')?;
        let (value, after) = match value.strip_prefix(QUOTE) {
            Some(quoted) => quoted.split_once(QUOTE)?,
            None => value.split_at(value.find(',').unwrap_or(value.len())),
        };
        if key.trim() == name {
            return Some(value);
        }
        rest = after.trim_start_matches(',');
    }
}

fn is_address(line: &str) -> bool {
    !line.is_empty() && !line.starts_with('#')
}

/// The level of a master playlist with the most bits: its line and address.
fn best_level(text: &str) -> Option<(&str, &str)> {
    let mut best: Option<(u64, &str, &str)> = None;
    let mut lines = text.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if !line.starts_with("#EXT-X-STREAM-INF") {
            continue;
        }
        let bits = attribute(line, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0);
        let Some(address) = lines.by_ref().find(|l| is_address(l)) else { break };
        if best.is_none_or(|(b, ..)| bits > b) {
            best = Some((bits, line, address));
        }
    }
    best.map(|(_, line, address)| (line, address))
}

fn first_piece(transport: &dyn Transport, url: &str) -> Result<Vec<u8>, Refusal> {
    let (status, _, body) = transport.open(url).map_err(Refusal::Net)?;
    if !(200..300).contains(&status) {
        return Err(Refusal::Status(status));
    }
    let mut piece = Vec::new();
    match body.take(PIECE).read_to_end(&mut piece) {
        Ok(_) => Ok(piece),
        Err(_) if piece.len() > PACKET * 100 => Ok(piece),
        Err(_) => Err(Refusal::Net(NetError::Timeout)),
    }
}

/// An address given relative to another.
fn beside(base: &str, to: &str) -> String {
    if to.contains("://") {
        return to.to_owned();
    }
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let host = base.find("://").map_or(0, |i| i + 3);
    let host_end = base[host..].find('/').map_or(base.len(), |i| host + i);
    if to.starts_with('/') {
        format!("{}{to}", &base[..host_end])
    } else {
        let dir = base.rfind('/').filter(|i| *i >= host_end).unwrap_or(host_end);
        format!("{}/{to}", &base[..dir])
    }
}

/// What a segment is made of, in words.
fn describe_segment(b: &[u8]) -> String {
    match b {
        [0x47, ..] if b.get(PACKET) == Some(&0x47) => Streams::of(b).describe(),
        _ if b.len() > 8 && &b[4..8] == b"ftyp" => "MP4".into(),
        _ if b.len() > 8 && [&b"styp"[..], b"moof", b"sidx"].contains(&&b[4..8]) => "fragmented MP4".into(),
        [b'I', b'D', b'3', ..] => "bare sound".into(),
        _ => format!("not a stream: {:02x?}", &b[..b.len().min(8)]),
    }
}

fn pid_of(p: &[u8]) -> u16 {
    u16::from_be_bytes([p[1], p[2]]) & 0x1fff
}

/// Where a packet's section starts and ends, its checksum not counted, if
/// one starts in it and is whole.
fn section_in(p: &[u8]) -> Option<(usize, usize)> {
    let begins = p[1] & 0x40 != 0 && p[3] & 0x10 != 0;
    let payload = if p[3] & 0x20 != 0 { 5 + p[4] as usize } else { 4 };
    if !begins || payload >= PACKET {
        return None;
    }
    let from = payload + 1 + p[payload] as usize;
    if from + 12 > PACKET {
        return None;
    }
    let len = usize::from(p[from + 1] & 0x0f) << 8 | p[from + 2] as usize;
    let end = from + 3 + len;
    (len >= 13 && end <= PACKET).then_some((from, end - 4))
}

/// The streams of an MPEG transport stream: their types, from its tables,
/// and how many packets each has.
#[derive(Default)]
struct Streams {
    /// The program's table, its streams (type, number), its clock.
    table: Option<u16>,
    kinds: Vec<(u8, u16)>,
    clock: Option<u16>,
    packets: HashMap<u16, usize>,
    scrambled: usize,
}

impl Streams {
    fn of(b: &[u8]) -> Streams {
        let mut s = Streams::default();
        for p in b.as_chunks::<PACKET>().0 {
            if p[0] != 0x47 {
                return Streams::default();
            }
            let pid = pid_of(p);
            *s.packets.entry(pid).or_default() += 1;
            s.scrambled += usize::from(p[3] & 0xc0 != 0);
            if pid == 0 && s.table.is_none() {
                s.table = program_table(p);
            } else if Some(pid) == s.table && s.kinds.is_empty() {
                (s.kinds, s.clock) = streams_in(p);
            }
        }
        s
    }

    fn of_pid(&self, pid: u16) -> usize {
        self.packets.get(&pid).copied().unwrap_or(0)
    }

    /// Streams the table names and the piece has nothing of, if the rest is
    /// a picture with sound.
    fn silent(&self) -> Vec<u16> {
        let sound = |k: u8| matches!(k, 0x03 | 0x04 | 0x0f | 0x11 | 0x81 | 0x87);
        let picture = |k: u8| matches!(k, 0x01 | 0x02 | 0x1b | 0x24);
        let there = |of: &dyn Fn(u8) -> bool| self.kinds.iter().any(|(k, pid)| of(*k) && self.of_pid(*pid) > 0);
        if !there(&sound) || !there(&picture) {
            return Vec::new();
        }
        let silent = self.kinds.iter().filter(|(_, pid)| self.of_pid(*pid) == 0 && Some(*pid) != self.clock);
        silent.map(|(_, pid)| *pid).collect()
    }

    fn describe(&self) -> String {
        let name = |kind: u8| match kind {
            0x01 | 0x02 => "MPEG-2 video",
            0x03 | 0x04 => "MPEG audio",
            0x0f => "AAC",
            0x11 => "AAC in LATM",
            0x1b => "H.264",
            0x24 => "HEVC",
            0x81 => "AC-3",
            0x87 => "E-AC-3",
            0x15 => "ID3",
            0x86 => "SCTE-35",
            0x06 => "private data",
            _ => "other",
        };
        let of = |(k, pid): &(u8, u16)| format!("{} ({k:#04x}) {} packets", name(*k), self.of_pid(*pid));
        let mut said: Vec<String> = self.kinds.iter().map(of).collect();
        if said.is_empty() {
            said.push("a transport stream without a table".into());
        }
        if self.scrambled > 0 {
            said.push(format!("{} scrambled", self.scrambled));
        }
        said.join(" + ")
    }
}

/// The program's table, as the table of programs has it.
fn program_table(p: &[u8]) -> Option<u16> {
    let (from, end) = section_in(p)?;
    p[from + 8..end].chunks_exact(4).find(|c| c[0] != 0 || c[1] != 0).map(|c| u16::from_be_bytes([c[2], c[3]]) & 0x1fff)
}

/// A program's streams (type, number) and its clock.
fn streams_in(p: &[u8]) -> (Vec<(u8, u16)>, Option<u16>) {
    let Some((from, end)) = section_in(p) else { return (Vec::new(), None) };
    let word = |at: usize| u16::from_be_bytes([p[at], p[at + 1]]);
    let mut at = from + 12 + usize::from(word(from + 10) & 0x0fff);
    let mut kinds = Vec::new();
    while at + 5 <= end {
        kinds.push((p[at], word(at + 1) & 0x1fff));
        at += 5 + usize::from(word(at + 3) & 0x0fff);
    }
    (kinds, Some(word(from + 8) & 0x1fff))
}

/// Takes the streams `silent` out of a program's table, in its packet.
fn mute(p: &mut [u8], silent: &[u16]) {
    let Some((from, end)) = section_in(p) else { return };
    let word = |p: &[u8], at: usize| usize::from(u16::from_be_bytes([p[at], p[at + 1]]));
    let mut at = from + 12 + (word(p, from + 10) & 0x0fff);
    let mut kept = p[from..at.min(end)].to_vec();
    while at + 5 <= end {
        let next = (at + 5 + (word(p, at + 3) & 0x0fff)).min(end);
        if !silent.contains(&((word(p, at + 1) & 0x1fff) as u16)) {
            kept.extend_from_slice(&p[at..next]);
        }
        at = next;
    }
    let len = kept.len() + 4 - 3;
    kept[1] = kept[1] & 0xf0 | (len >> 8) as u8;
    kept[2] = len as u8;
    let sum = checksum(&kept);
    kept.extend_from_slice(&sum.to_be_bytes());
    p[from..from + kept.len()].copy_from_slice(&kept);
    p[from + kept.len()..PACKET].fill(0xff);
}

/// The checksum of MPEG's tables.
fn checksum(b: &[u8]) -> u32 {
    let step = |crc: u32, bit: u32| if (crc >> 31) ^ bit != 0 { crc << 1 ^ 0x04c1_1db7 } else { crc << 1 };
    b.iter().fold(!0, |crc, byte| (0..8).rev().fold(crc, |crc, i| step(crc, u32::from(byte >> i & 1))))
}

/// A stream on its way through the app: cut into packets, its program's
/// tables set right. The length stays.
struct Muted<R> {
    from: R,
    silent: Vec<u16>,
    table: Option<u16>,
    /// Read and not given out yet: whole packets, but at the very end.
    ready: Vec<u8>,
    given: usize,
    ended: bool,
}

impl<R: Read> Muted<R> {
    fn new(from: R, silent: Vec<u16>) -> Muted<R> {
        Muted { from, silent, table: None, ready: Vec::new(), given: 0, ended: false }
    }

    fn fill(&mut self) -> std::io::Result<()> {
        self.ready.clear();
        self.given = 0;
        // As it comes, but to a whole packet: the first ones start the
        // picture.
        let mut chunk = [0; PACKET * 64];
        let mut have = 0;
        while have == 0 || have % PACKET != 0 {
            match self.from.read(&mut chunk[have..]) {
                Ok(0) => {
                    self.ended = true;
                    break;
                }
                Ok(n) => have += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        for p in chunk[..have].as_chunks_mut::<PACKET>().0 {
            if p[0] != 0x47 {
                continue;
            }
            let pid = pid_of(p);
            if pid == 0 {
                self.table = program_table(p).or(self.table);
            } else if Some(pid) == self.table {
                mute(p, &self.silent);
            }
        }
        self.ready.extend_from_slice(&chunk[..have]);
        Ok(())
    }
}

impl<R: Read> Read for Muted<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.given == self.ready.len() && !self.ended {
            self.fill()?;
        }
        let n = out.len().min(self.ready.len() - self.given);
        out[..n].copy_from_slice(&self.ready[self.given..self.given + n]);
        self.given += n;
        Ok(n)
    }
}

/// Hands one channel at a time over to the media server.
pub struct Relay {
    transport: Arc<dyn Transport>,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    /// `http://127.0.0.1:<port>/<secret>`, once it listens.
    address: Option<String>,
    /// The channel's number, its playlist, the streams to leave out.
    channel: Option<(u32, String, Vec<u16>)>,
    count: u32,
    /// The segments' addresses, by the numbers they have here.
    segments: VecDeque<(u64, String)>,
    next: u64,
}

/// More segments than any playlist names at a time.
const SEGMENTS: usize = 64;

impl Relay {
    pub fn new(transport: Arc<dyn Transport>) -> Relay {
        Relay { transport, state: Arc::default() }
    }

    /// The app's address of a channel whose segments' playlist is `list`,
    /// without the streams `silent`.
    fn serve(&self, list: &str, silent: Vec<u16>) -> Option<String> {
        let mut state = self.state.lock().ok()?;
        if state.address.is_none() {
            // On this address alone, under a name nobody else knows.
            let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
            let port = listener.local_addr().ok()?.port();
            let secret = secret()?;
            let (transport, shared) = (Arc::clone(&self.transport), Arc::clone(&self.state));
            let name = secret.clone();
            let serve = move || {
                for call in listener.incoming().flatten() {
                    let (transport, shared, name) = (Arc::clone(&transport), Arc::clone(&shared), name.clone());
                    let one = move || {
                        crate::images::lower_thread_priority();
                        let _ = answer(call, transport.as_ref(), &shared, &name);
                    };
                    let _ = std::thread::Builder::new().name("kpuppy-live".into()).spawn(one);
                }
            };
            std::thread::Builder::new().name("kpuppy-relay".into()).spawn(serve).ok()?;
            state.address = Some(format!("http://127.0.0.1:{port}/{secret}"));
        }
        state.count += 1;
        state.channel = Some((state.count, list.to_owned(), silent));
        state.segments.clear();
        Some(format!("{}/{}/live.m3u8", state.address.as_ref()?, state.count))
    }
}

/// A name no other app on the TV can guess.
fn secret() -> Option<String> {
    let mut b = [0; 16];
    std::fs::File::open("/dev/urandom").ok()?.read_exact(&mut b).ok()?;
    Some(b.iter().map(|b| format!("{b:02x}")).collect())
}

/// One request of the media server.
fn answer(call: TcpStream, transport: &dyn Transport, state: &Mutex<State>, secret: &str) -> std::io::Result<()> {
    call.set_read_timeout(Some(Duration::from_secs(10)))?;
    call.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut lines = BufReader::new(call.try_clone()?).take(16 << 10);
    let mut first = String::new();
    lines.read_line(&mut first)?;
    let mut line = String::new();
    while lines.read_line(&mut line)? > 2 {
        line.clear();
    }
    let mut out = call;
    let mut words = first.split_whitespace();
    let head = words.next() == Some("HEAD");
    let path = words.next().unwrap_or("").split('?').next().unwrap_or("");
    let mut parts = path.trim_start_matches('/').split('/');
    let known = parts.next() == Some(secret);
    let (number, name) = (parts.next().and_then(|n| n.parse::<u32>().ok()), parts.next().unwrap_or(""));
    let channel = state.lock().ok().and_then(|s| s.channel.clone());
    let Some((_, list, silent)) = channel.filter(|(n, ..)| known && Some(*n) == number) else {
        return write!(out, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let gone = "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    if name == "live.m3u8" {
        let Ok(text) = get(transport, &list) else { return out.write_all(gone.as_bytes()) };
        let text = state.lock().map(|mut s| s.rename(&list, &text)).unwrap_or_default();
        let kind = "application/vnd.apple.mpegurl";
        let len = text.len();
        write!(out, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n")?;
        return if head { Ok(()) } else { out.write_all(text.as_bytes()) };
    }
    let wanted = name.strip_suffix(".ts").and_then(|n| n.parse::<u64>().ok());
    let address = state.lock().ok().and_then(|s| {
        let of = |n: u64| s.segments.iter().find(|(i, _)| *i == n).map(|(_, a)| a.clone());
        wanted.and_then(of)
    });
    let Some(address) = address else {
        return write!(out, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let Ok((status @ 200..=299, len, body)) = transport.open(&address) else { return out.write_all(gone.as_bytes()) };
    let _ = status;
    let len = len.map(|n| format!("Content-Length: {n}\r\n")).unwrap_or_default();
    write!(out, "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\n{len}Connection: close\r\n\r\n")?;
    if !head {
        std::io::copy(&mut Muted::new(body, silent), &mut out)?;
    }
    Ok(())
}

impl State {
    /// The playlist with the app's own names for the segments; one that
    /// came before keeps its name.
    fn rename(&mut self, list: &str, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for line in text.lines() {
            let line = line.trim();
            if is_address(line) {
                let address = beside(list, line);
                let known = self.segments.iter().find(|(_, a)| *a == address).map(|(n, _)| *n);
                let number = known.unwrap_or_else(|| {
                    self.next += 1;
                    self.segments.push_back((self.next, address));
                    if self.segments.len() > SEGMENTS {
                        self.segments.pop_front();
                    }
                    self.next
                });
                out.push_str(&format!("{number}.ts"));
            } else {
                out.push_str(line);
            }
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::{Script, answer as says};

    fn packet(pid: u16, section: Option<&[u8]>) -> [u8; PACKET] {
        let mut p = [0xffu8; PACKET];
        let begins = if section.is_some() { 0x40 } else { 0 };
        p[..4].copy_from_slice(&[0x47, begins | (pid >> 8) as u8, pid as u8, 0x10]);
        if let Some(s) = section {
            p[4] = 0;
            p[5..5 + s.len()].copy_from_slice(s);
            let sum = checksum(s);
            p[5 + s.len()..9 + s.len()].copy_from_slice(&sum.to_be_bytes());
        }
        p
    }

    /// One program: H.264 with the clock, AAC, and a second AAC with a
    /// language (its packets come if `both`).
    fn transport_stream(both: bool) -> Vec<u8> {
        let programs = [0, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xe1, 0x00];
        let mut streams = vec![2, 0xb0, 0, 0, 1, 0xc1, 0, 0, 0xe1, 0x01, 0xf0, 0];
        streams.extend([0x1b, 0xe1, 0x01, 0xf0, 0]);
        streams.extend([0x0f, 0xe1, 0x02, 0xf0, 0]);
        streams.extend([0x0f, 0xe1, 0x03, 0xf0, 6, 0x0a, 4, b'e', b'n', b'g', 0]);
        streams[2] = (streams.len() + 4 - 3) as u8;
        let mut out = Vec::new();
        out.extend(packet(0, Some(&programs)));
        out.extend(packet(0x100, Some(&streams)));
        for pid in [0x101, 0x101, 0x102] {
            out.extend(packet(pid, None));
        }
        if both {
            out.extend(packet(0x103, None));
        }
        out
    }

    #[test]
    fn a_stream_is_walked_along() {
        let master =
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=9\nhigh/i.m3u8?t=1\n";
        let list = "#EXTM3U\n#EXTINF:6,\nseg-1.ts\n#EXTINF:6,\nseg-2.ts\n";
        let t = Script::new(vec![says(200, master), says(200, list), says(403, "")]);
        let (seen, line) = walk(&t, "https://s1.cdn.net/secret/9.m3u8", Duration::ZERO);
        assert_eq!(seen.way, Way::Refused(Some(403)));
        assert_eq!(line, "playlist 200; level 200; a piece: 403 from cdn.net");
        let asked: Vec<String> = t.seen.lock().unwrap().iter().map(|r| r.url.clone()).collect();
        assert_eq!(
            asked[1..],
            ["https://s1.cdn.net/secret/high/i.m3u8?t=1", "https://s1.cdn.net/secret/high/seg-1.ts"]
        );
        for (answers, file, way, said) in [
            (vec![says(404, "<html>")], "9.m3u8", Way::Refused(Some(404)), "playlist 404 “” from cdn.net"),
            (
                vec![says(200, "<html>Access denied")],
                "9.m3u8",
                Way::Refused(None),
                "playlist 200 “Access denied” from cdn.net, which is no playlist",
            ),
            (vec![says(200, master)], "9.m3u8", Way::Cut, "level from cdn.net: no connection"),
            (vec![], "9.m3u8", Way::Cut, "playlist from cdn.net: no connection"),
            (vec![says(200, list), says(200, "")], "9.m3u8", Way::Open, "a piece: 200"),
            (vec![says(206, "")], "9.mp4", Way::Open, "a piece: 206"),
            (vec![Err(NetError::Timeout), says(200, "")], "9.mp4", Way::Open, "a piece: 200"),
            (vec![Err(NetError::Timeout); 2], "9.mp4", Way::Cut, "a piece: no answer from cdn.net"),
        ] {
            let (seen, line) = walk(&Script::new(answers), &format!("https://cdn.net/{file}"), Duration::ZERO);
            assert_eq!((seen.way, line.rsplit("; ").next().unwrap()), (way, said));
            assert_eq!(seen.domains, ["cdn.net"]);
        }
    }

    /// A viewer's TV, 26 Dec 2026: the playlist came, the level did not. The
    /// next connection often gets through.
    #[test]
    fn a_connection_that_hangs_is_made_once_more() {
        let hung = || Err(NetError::Timeout);
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nlow.m3u8\n";
        let list = "#EXTM3U\n#EXTINF:6,\nseg-1.ts\n";
        let limit = Duration::from_secs(6);
        let found = |answers| {
            let (seen, line) = walk(&Script::new(answers), "https://cdn.net/9.m3u8", limit);
            (seen.way, line)
        };
        assert_eq!(
            found(vec![hung(), says(200, master), hung(), says(200, list), says(206, "")]),
            (Way::Open, "playlist 200; level 200; a piece: 206; 2 connection(s) hung".into())
        );
        assert_eq!(
            found(vec![says(200, master), hung(), hung(), says(200, list)]),
            (Way::Cut, "playlist 200; level from cdn.net: no answer".into())
        );
    }

    /// The error that a TV does not play a film says what the film is made
    /// of, and nothing by which the film could be known.
    #[test]
    fn what_a_stream_is_made_of_is_told_and_not_which_it_is() {
        let level = "CODECS=\"hvc1.2.4.L153.B0,ec-3\",RESOLUTION=3840x1600,FRAME-RATE=23.976,NAME=\"Secret film\"";
        let master = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=9000001,{level}\nsecret/i.m3u8?t=1\n");
        let master = || says(200, master.as_str());
        let list = "#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:6,Secret film\nsecret-1.ts\n#EXTINF:6,\nsecret-2.ts\n";
        let cut = "#EXTM3U\n#EXT-X-VERSION: 7\n#EXT-X-MAP:URI=\"head.mp4?t=2\"\n#EXTINF:6,\nsecret-1.m4s\n";
        // The box that names a track: its version, a count, the entry.
        let entry = |name: &str| [&b"\0\0\0\x20stsd\0\0\0\0\0\0\0\x01\0\0\0\x10"[..], name.as_bytes()].concat();
        let head = |names: [&str; 2]| [&b"\0\0\0\x18ftypiso5"[..], &entry(names[0]), &entry(names[1])].concat();
        let of = |name: &str, answers| {
            let t = Script::new(answers);
            let line = format!("inside the stream: {}", inside(&t, &format!("https://cdn.net/secret/{name}?t=0")));
            assert!(!line.to_lowercase().contains("secret") && !line.contains("9000001"), "{line}");
            assert_eq!(crate::journal::sanitize(&line), line);
            (line["inside the stream: ".len()..].to_owned(), asked(&t))
        };
        let packed = "hvc1.2.4.L153.B0,ec-3 3840x1600 23.976";

        let (said, went) = of("9.m3u8", vec![master(), says(200, list), says(200, transport_stream(true))]);
        let sound = "AAC (0x0f) 1 packets";
        assert_eq!(said, format!("HLS 3, {packed}, H.264 (0x1b) 2 packets + {sound} + {sound}"));
        assert_eq!(
            went[1..],
            ["https://cdn.net/secret/secret/i.m3u8?t=1", "https://cdn.net/secret/secret/secret-1.ts"]
        );

        let pieces = vec![master(), says(200, cut), says(200, "\0\0\0\x18moof…"), says(206, head(["hvc1", "ec-3"]))];
        let (said, went) = of("9.m3u8", pieces);
        assert_eq!(said, format!("HLS 7, {packed}, MAP 1, fragmented MP4: hvc1 + ec-3"));
        assert_eq!(went[3], "https://cdn.net/secret/secret/head.mp4?t=2");

        for (name, answers, said) in [
            ("9.mp4", vec![says(206, head(["avc1", "mp4a"]))], "MP4: avc1 + mp4a"),
            ("9.mp4", vec![says(206, "\0\0\0\x18ftypiso5 and no track in sight")], "MP4"),
            ("9.m3u8", vec![says(200, "#EXTM3U\n#EXTINF:6,\n1.ts\n"), says(200, "ID3")], "HLS 1, bare sound"),
            ("9.m3u8", vec![master(), says(200, "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128\n")], ""),
            ("9.m3u8", vec![master(), says(200, list), says(404, "")], ""),
            ("9.m3u8", vec![says(403, "")], "the playlist: HTTP 403"),
            ("9.m3u8", vec![], "the playlist: no connection"),
        ] {
            let found = of(name, answers).0;
            match said {
                "" => {
                    assert!(found.ends_with("encrypted, no pieces") || found.ends_with("a piece: HTTP 404"), "{found}")
                }
                said => assert_eq!(found, said),
            }
        }
        let usual = "inside the stream: HLS 3, avc1.640028,mp4a.40.2 1920x1080 25.000, H.264 (0x1b) 4312 packets";
        assert_eq!(crate::journal::sanitize(usual), usual);
        // Cut short anywhere, it is no trouble.
        let whole = head(["avc1", "mp4a"]);
        for n in 0..whole.len() {
            tracks(&whole[..n]);
        }
    }

    #[test]
    fn a_page_s_words_tell_nothing_of_who_asks() {
        let nginx = "<html>\r\n<head><title>403 Forbidden</title></head>\r\n<body><h1>403 Forbidden</h1><hr>nginx";
        assert_eq!(words(nginx.as_bytes()), "“403 Forbidden 403 Forbidden nginx”");
        let own = "Your IP 203.0.113.7 (user7@site.net) is not allowed: token=a81fbc2 https://x/y nginx/1.18";
        assert_eq!(words(own.as_bytes()), "“Your IP … … is not allowed: …”");
        assert_eq!(words(b""), "“”");
    }

    #[test]
    fn a_segment_tells_what_is_in_it() {
        let ts = transport_stream(false);
        let said = "H.264 (0x1b) 2 packets + AAC (0x0f) 1 packets + AAC (0x0f) 0 packets";
        assert_eq!(describe_segment(&ts), said);
        assert_eq!(Streams::of(&ts).silent(), [0x103]);
        assert_eq!(Streams::of(&transport_stream(true)).silent(), [0u16; 0]);
        assert_eq!(describe_segment(b"\0\0\0\x18styp...."), "fragmented MP4");
        assert!(describe_segment(b"<html>").contains("not a stream"));
        // Cut or broken ones do not matter.
        for cut in [0, 1, 188, 189, 300, 500] {
            describe_segment(&ts[..cut]);
        }
        let mut broken = ts.clone();
        for i in (0..broken.len()).filter(|i| i % PACKET > 3) {
            broken[i] = 0xff;
        }
        describe_segment(&broken);
        for b in 0..=255 {
            broken[4] = b;
            broken[PACKET + 4] = b;
            broken[PACKET + 7] = b;
            describe_segment(&broken);
            mute(&mut broken[PACKET..2 * PACKET], &[0x103]);
        }
        assert!(Streams::of(&broken).silent().is_empty());
    }

    #[test]
    fn the_table_loses_the_streams_that_never_come() {
        // The checksum of a known table (a plain table of programs).
        assert_eq!(checksum(b"123456789"), 0x0376_e6e7);
        let ts = transport_stream(false);
        let mut out = Vec::new();
        // Byte by byte: packets are put together again.
        struct Slow<'a>(&'a [u8]);
        impl Read for Slow<'_> {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.len().min(out.len()).min(7);
                out[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        Muted::new(Slow(&ts), vec![0x103]).read_to_end(&mut out).unwrap();
        assert_eq!(out.len(), ts.len());
        let s = Streams::of(&out);
        assert_eq!(s.kinds, [(0x1b, 0x101), (0x0f, 0x102)]);
        assert_eq!(s.clock, Some(0x101));
        let p = &out[PACKET..2 * PACKET];
        let (from, end) = section_in(p).unwrap();
        assert_eq!(checksum(&p[from..end + 4]), 0, "the table's checksum fits");
        // The rest is as it was.
        assert_eq!(out[..PACKET], ts[..PACKET]);
        assert_eq!(out[2 * PACKET..], ts[2 * PACKET..]);
        // Something else goes through untouched.
        let mut out = Vec::new();
        Muted::new(&b"#EXTM3U and no stream"[..], vec![1]).read_to_end(&mut out).unwrap();
        assert_eq!(out, b"#EXTM3U and no stream");
    }

    #[test]
    fn addresses_beside_one_another() {
        assert_eq!(beside("https://h/a/b.m3u8?t=1", "c/d.m3u8"), "https://h/a/c/d.m3u8");
        assert_eq!(beside("https://h/a/b.m3u8", "/d.m3u8"), "https://h/d.m3u8");
        assert_eq!(beside("https://h", "d.m3u8"), "https://h/d.m3u8");
        assert_eq!(beside("https://h/a", "https://i/d"), "https://i/d");
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"a,b\"\nlow\n\n#EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=9,BANDWIDTH=5\n#x\nhigh\n";
        assert_eq!(best_level(master).unwrap().1, "high");
        assert_eq!(best_level("#EXTM3U\n#EXTINF:6,\n1.ts\n"), None);
        assert_eq!(best_level("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1"), None);
        let line = "#EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=9,BANDWIDTH=5, CODECS=\"a,b=c\",RESOLUTION=1x2";
        assert_eq!(attribute(line, "BANDWIDTH"), Some("5"));
        assert_eq!((attribute(line, "CODECS"), attribute(line, "RESOLUTION")), (Some("a,b=c"), Some("1x2")));
        assert_eq!((attribute(line, "b"), attribute("#X:A=\"b", "A"), attribute("", "A")), (None, None, None));
    }

    const MASTER: &str = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"avc1,mp4a\"\nlow/list.m3u8\n";
    const LIST: &str = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n#EXTINF:6,\n1.ts?key=q\n#EXTINF:6,\n2.ts?key=q\n";
    const SECRET_URL: &str = "https://h/secret/index.m3u8?token=xyz";

    fn asked(t: &Script) -> Vec<String> {
        t.seen.lock().unwrap().iter().map(|r| r.url.clone()).collect()
    }

    #[test]
    fn a_channel_is_asked_until_it_has_segments() {
        let t = Arc::new(Script::new(vec![
            Err(NetError::Timeout),
            says(503, ""),
            says(200, MASTER),
            says(200, "#EXTM3U\n"),
            says(200, MASTER),
            says(200, LIST),
            says(200, transport_stream(true)),
        ]));
        let relay = Relay::new(t.clone());
        let (found, said) = look(t.as_ref(), &relay, SECRET_URL, &|| true);
        assert_eq!(found, Found { ready: true, relay: None });
        assert!(said.contains("asked 4 times, avc1,mp4a, 2 segments, H.264 (0x1b) 2 packets"), "{said}");
        assert!(!said.contains("secret") && !said.contains("xyz") && !said.contains("key"), "{said}");
        assert_eq!(asked(&t)[5..], ["https://h/secret/low/list.m3u8", "https://h/secret/low/1.ts?key=q"]);
        // Nobody waits any more.
        let t = Arc::new(Script::new(vec![Err(NetError::Timeout)]));
        let (found, _) = look(t.as_ref(), &relay, SECRET_URL, &|| false);
        assert_eq!((found, asked(&t).len()), (Found::default(), 1));
        // Refused twice.
        let t = Arc::new(Script::new(vec![says(403, ""), says(403, "")]));
        let (found, said) = look(t.as_ref(), &relay, SECRET_URL, &|| true);
        assert_eq!((found, said.as_str()), (Found::default(), "the channel answers 403"));
    }

    fn fetch(address: &str, path: &str) -> (String, Vec<u8>) {
        let host = address.trim_start_matches("http://").split('/').next().unwrap();
        let mut s = TcpStream::connect(host).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\nRange: bytes=0-\r\n\r\n").unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        let cut = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8_lossy(&all[..cut]).into_owned(), all[cut + 4..].to_vec())
    }

    #[test]
    fn a_channel_with_a_silent_stream_goes_through_the_app() {
        let ts = transport_stream(false);
        let next = LIST.replace("SEQUENCE:7", "SEQUENCE:8").replace("1.ts", "3.ts");
        let t = Arc::new(Script::new(vec![
            says(200, MASTER),
            says(200, LIST),
            says(200, &ts),
            says(200, LIST),
            says(200, next),
            says(200, &ts),
            says(500, ""),
        ]));
        let relay = Relay::new(t.clone());
        let (found, said) = look(t.as_ref(), &relay, SECRET_URL, &|| true);
        assert!(said.ends_with("goes through the app"), "{said}");
        let address = found.relay.unwrap();
        assert!(address.starts_with("http://127.0.0.1:") && !address.contains("secret"), "{address}");
        let path = |a: &str| format!("/{}", a.splitn(4, '/').nth(3).unwrap());
        let (head, list) = fetch(&address, &path(&address));
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        let list = String::from_utf8(list).unwrap();
        assert_eq!(list, "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n#EXTINF:6,\n1.ts\n#EXTINF:6,\n2.ts\n");
        // Read again, a segment keeps its name.
        let (_, list) = fetch(&address, &path(&address));
        assert!(String::from_utf8(list).unwrap().contains("\n3.ts\n#EXTINF:6,\n2.ts\n"));
        let (head, body) = fetch(&address, &path(&beside(&address, "2.ts")));
        assert!(head.contains(&format!("Content-Length: {}", ts.len())), "{head}");
        assert_eq!(Streams::of(&body).kinds.len(), 2);
        assert_eq!(asked(&t).last().unwrap(), "https://h/secret/low/2.ts?key=q");
        // What the channel does not give, an unknown name, another's guess.
        assert!(fetch(&address, &path(&beside(&address, "1.ts"))).0.starts_with("HTTP/1.1 502"));
        assert!(fetch(&address, &path(&beside(&address, "9.ts"))).0.starts_with("HTTP/1.1 404"));
        assert!(fetch(&address, "/guess/1/live.m3u8").0.starts_with("HTTP/1.1 404"));
        // Another channel: the first one's address is no more.
        let other = relay.serve("https://h/b", vec![5]).unwrap();
        assert_ne!(other, address);
        assert!(fetch(&address, &path(&address)).0.starts_with("HTTP/1.1 404"));
    }

    /// By hand: hands the channel `KPUPPY_CHANNEL` over for a minute, for a
    /// player on this computer.
    #[test]
    #[ignore = "needs a channel's address in KPUPPY_CHANNEL"]
    fn hands_a_channel_over() {
        let http = Arc::new(crate::net::Http::new("test".into()));
        let relay = Relay::new(http.clone());
        let (found, said) = look(http.as_ref(), &relay, &std::env::var("KPUPPY_CHANNEL").unwrap(), &|| true);
        println!("{said}\n{found:?}");
        std::thread::sleep(Duration::from_secs(60));
    }
}
