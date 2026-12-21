//! Remote-control input for the stage 0 probe: which button a key event is,
//! exit rules, the table of keys seen so far and a short event log.
//!
//! The webOS scancodes come from `SDL_webOS.h` in the build sysroot
//! (LG's SDL extension). Whether the TV really sends them is what stage 0
//! finds out, so every key is also shown with its raw codes.

use std::collections::VecDeque;

pub const SC_RETURN: i32 = 40;
/// Not an SDL scancode (those are never negative): a left click, which is
/// what pressing the Magic Remote's wheel sends while the pointer is shown.
pub const SC_POINTER_CLICK: i32 = -1;
pub const SC_ESCAPE: i32 = 41;
pub const SC_F1: i32 = 58;
pub const SC_F2: i32 = 59;
pub const SC_F3: i32 = 60;
pub const SC_F4: i32 = 61;
pub const SC_PAGEUP: i32 = 75;
pub const SC_PAGEDOWN: i32 = 78;
pub const SC_RIGHT: i32 = 79;
pub const SC_LEFT: i32 = 80;
pub const SC_DOWN: i32 = 81;
pub const SC_UP: i32 = 82;
pub const SC_KP_ENTER: i32 = 88;
pub const SC_SELECT: i32 = 119;
pub const SC_AC_BACK: i32 = 270;

pub const SC_WEBOS_CH_UP: i32 = 480;
pub const SC_WEBOS_CH_DOWN: i32 = 481;
pub const SC_WEBOS_BACK: i32 = 482;
pub const SC_WEBOS_CURSOR_SHOW: i32 = 484;
pub const SC_WEBOS_CURSOR_HIDE: i32 = 485;
pub const SC_WEBOS_RED: i32 = 486;
pub const SC_WEBOS_GREEN: i32 = 487;
pub const SC_WEBOS_YELLOW: i32 = 488;
pub const SC_WEBOS_BLUE: i32 = 489;
pub const SC_WEBOS_EXIT: i32 = 505;
/// Play on LG's Magic Remote (MR20GA, webOS 5.4.1): not in SDL_webOS.h, seen
/// on the owner's TV.
pub const SC_WEBOS_PLAY: i32 = 450;
/// The 0 key (digits arrive as keyboard 1–9 and 0, 30–39).
pub const SC_0: i32 = 39;
pub const SC_PAUSE: i32 = 72;
pub const SC_STOP: i32 = 120;
pub const SC_AUDIO_STOP: i32 = 260;
pub const SC_AUDIO_PLAY: i32 = 261;
pub const SC_AUDIO_REWIND: i32 = 285;
pub const SC_AUDIO_FORWARD: i32 = 286;

pub const SDLK_ESCAPE: i32 = 27;
pub const SDLK_AC_BACK: i32 = 0x4000_010E;

/// Seconds between two Back presses that close the app.
pub const BACK_WINDOW: f64 = 3.0;
/// Seconds OK must be held to close the app if Back never arrives.
pub const HOLD_EXIT: f64 = 3.0;
/// Hold progress is shown after this many seconds.
pub const HOLD_SHOW_AFTER: f64 = 0.6;

pub fn webos_scancode_name(scancode: i32) -> Option<&'static str> {
    Some(match scancode {
        SC_WEBOS_CH_UP => "WEBOS_CH_UP",
        SC_WEBOS_CH_DOWN => "WEBOS_CH_DOWN",
        SC_WEBOS_BACK => "WEBOS_BACK",
        SC_WEBOS_CURSOR_SHOW => "WEBOS_CURSOR_SHOW",
        SC_WEBOS_CURSOR_HIDE => "WEBOS_CURSOR_HIDE",
        SC_WEBOS_RED => "WEBOS_RED",
        SC_WEBOS_GREEN => "WEBOS_GREEN",
        SC_WEBOS_YELLOW => "WEBOS_YELLOW",
        SC_WEBOS_BLUE => "WEBOS_BLUE",
        SC_WEBOS_EXIT => "WEBOS_EXIT",
        SC_WEBOS_PLAY => "WEBOS_PLAY",
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    Exit,
    Red,
    Green,
    Yellow,
    Blue,
    /// The channel rocker (webOS scancodes 480 and 481): CH+, its up arrow,
    /// pages up; CH−, its down arrow, pages down. Page Up and Page Down on a
    /// keyboard.
    ChannelUp,
    ChannelDown,
    /// The media keys: Play and Pause on the owner's Magic Remote (450 and
    /// 72), Stop, rewind and fast forward on remotes that have them.
    Play,
    Pause,
    Stop,
    Rewind,
    Forward,
    /// The 0 key: stream details in the player (proposal 12).
    Info,
}

impl Button {
    /// Number of buttons, for tables indexed by `Button as usize`.
    pub const COUNT: usize = 19;
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub const ALL: [Button; Button::COUNT] = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::Ok,
        Button::Back,
        Button::Exit,
        Button::Red,
        Button::Green,
        Button::Yellow,
        Button::Blue,
        Button::ChannelUp,
        Button::ChannelDown,
        Button::Play,
        Button::Pause,
        Button::Stop,
        Button::Rewind,
        Button::Forward,
        Button::Info,
    ];

    pub const COLORS: [Button; 4] = [Button::Red, Button::Green, Button::Yellow, Button::Blue];

    pub fn label(self) -> &'static str {
        match self {
            Button::Up => "Up",
            Button::Down => "Down",
            Button::Left => "Left",
            Button::Right => "Right",
            Button::Ok => "OK",
            Button::Back => "Back",
            Button::Exit => "Exit",
            Button::Red => "Red",
            Button::Green => "Green",
            Button::Yellow => "Yellow",
            Button::Blue => "Blue",
            Button::ChannelUp => "ChannelUp",
            Button::ChannelDown => "ChannelDown",
            Button::Play => "Play",
            Button::Pause => "Pause",
            Button::Stop => "Stop",
            Button::Rewind => "Rewind",
            Button::Forward => "Forward",
            Button::Info => "0",
        }
    }
}

/// Maps a key event to a known remote button. F1–F4 stand in for the colour
/// buttons on a desktop keyboard; Escape stands in for Back.
pub fn classify(scancode: i32, keycode: i32) -> Option<Button> {
    Some(match scancode {
        SC_POINTER_CLICK => Button::Ok,
        SC_UP => Button::Up,
        SC_DOWN => Button::Down,
        SC_LEFT => Button::Left,
        SC_RIGHT => Button::Right,
        SC_RETURN | SC_KP_ENTER | SC_SELECT => Button::Ok,
        SC_WEBOS_BACK | SC_AC_BACK | SC_ESCAPE => Button::Back,
        SC_WEBOS_EXIT => Button::Exit,
        SC_WEBOS_RED | SC_F1 => Button::Red,
        SC_WEBOS_GREEN | SC_F2 => Button::Green,
        SC_WEBOS_YELLOW | SC_F3 => Button::Yellow,
        SC_WEBOS_BLUE | SC_F4 => Button::Blue,
        SC_WEBOS_CH_UP | SC_PAGEUP => Button::ChannelUp,
        SC_WEBOS_CH_DOWN | SC_PAGEDOWN => Button::ChannelDown,
        SC_WEBOS_PLAY | SC_AUDIO_PLAY => Button::Play,
        SC_PAUSE => Button::Pause,
        SC_STOP | SC_AUDIO_STOP => Button::Stop,
        SC_AUDIO_REWIND => Button::Rewind,
        SC_AUDIO_FORWARD => Button::Forward,
        SC_0 => Button::Info,
        _ => match keycode {
            SDLK_AC_BACK | SDLK_ESCAPE => Button::Back,
            _ => return None,
        },
    })
}

/// Opens the diagnostics screen from anywhere: arrows only, so it works on
/// every LG remote, and too long a pattern to happen by accident.
pub const DIAGNOSTICS_COMBO: [Button; 8] =
    [Button::Up, Button::Up, Button::Down, Button::Down, Button::Left, Button::Right, Button::Left, Button::Right];
pub const DIAGNOSTICS_COMBO_TEXT: &str = "Up Up Down Down Left Right Left Right";
/// Seconds within which the whole combination must be pressed.
pub const COMBO_WINDOW: f64 = 6.0;

#[derive(Debug, Default)]
pub struct Combo {
    recent: VecDeque<(Button, f64)>,
}

impl Combo {
    /// Records a press; true when it completes the combination.
    pub fn press(&mut self, button: Button, now: f64) -> bool {
        if !matches!(button, Button::Up | Button::Down | Button::Left | Button::Right) {
            self.recent.clear();
            return false;
        }
        self.recent.push_back((button, now));
        while self.recent.len() > DIAGNOSTICS_COMBO.len() {
            self.recent.pop_front();
        }
        let complete = self.recent.len() == DIAGNOSTICS_COMBO.len()
            && self.recent.iter().map(|(b, _)| *b).eq(DIAGNOSTICS_COMBO)
            && self.recent.front().is_some_and(|&(_, t)| now - t <= COMBO_WINDOW);
        if complete {
            self.recent.clear();
        }
        complete
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackAction {
    /// First press: ask for a second one.
    Armed,
    Exit,
}

/// Back closes the app on the second press within [`BACK_WINDOW`], so the
/// first press stays on screen long enough to read its codes.
#[derive(Debug, Default)]
pub struct BackGate {
    armed_at: Option<f64>,
}

impl BackGate {
    pub fn press(&mut self, now: f64) -> BackAction {
        match self.armed_at {
            Some(t) if now - t <= BACK_WINDOW => BackAction::Exit,
            _ => {
                self.armed_at = Some(now);
                BackAction::Armed
            }
        }
    }

    pub fn is_armed(&self, now: f64) -> bool {
        self.armed_at.is_some_and(|t| now - t <= BACK_WINDOW)
    }
}

/// Fallback exit: hold OK for [`HOLD_EXIT`] seconds.
#[derive(Debug, Default)]
pub struct HoldToExit {
    down_since: Option<f64>,
}

impl HoldToExit {
    pub fn down(&mut self, now: f64) {
        if self.down_since.is_none() {
            self.down_since = Some(now);
        }
    }

    pub fn up(&mut self) {
        self.down_since = None;
    }

    /// 0..=1 once the hold is long enough to show, else `None`.
    pub fn progress(&self, now: f64) -> Option<f32> {
        let held = now - self.down_since?;
        (held >= HOLD_SHOW_AFTER).then(|| (held / HOLD_EXIT).min(1.0) as f32)
    }

    pub fn should_exit(&self, now: f64) -> bool {
        self.down_since.is_some_and(|t| now - t >= HOLD_EXIT)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeenKey {
    pub scancode: i32,
    pub keycode: i32,
    pub label: String,
    pub presses: u32,
    /// Key-up events; a key that never reports one is worth knowing about.
    pub releases: u32,
}

/// Distinct keys in the order they were first pressed.
#[derive(Debug, Default)]
pub struct SeenKeys {
    pub keys: Vec<SeenKey>,
}

impl SeenKeys {
    pub fn record(&mut self, scancode: i32, keycode: i32, label: impl FnOnce() -> String) {
        if let Some(k) = self.keys.iter_mut().find(|k| k.scancode == scancode && k.keycode == keycode) {
            k.presses += 1;
        } else {
            self.keys.push(SeenKey { scancode, keycode, label: label(), presses: 1, releases: 0 });
        }
    }

    pub fn record_release(&mut self, scancode: i32, keycode: i32) {
        if let Some(k) = self.keys.iter_mut().find(|k| k.scancode == scancode && k.keycode == keycode) {
            k.releases += 1;
        }
    }

    pub fn find(&self, button: Button) -> Option<&SeenKey> {
        self.keys.iter().find(|k| classify(k.scancode, k.keycode) == Some(button))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub time: f64,
    pub text: String,
    pub repeats: u32,
}

/// Newest-last log of recent events; an identical event right after the
/// previous one is counted instead of added again.
#[derive(Debug)]
pub struct EventLog {
    pub lines: VecDeque<LogLine>,
    capacity: usize,
    pub total: u64,
}

impl EventLog {
    pub fn new(capacity: usize) -> EventLog {
        EventLog { lines: VecDeque::with_capacity(capacity), capacity, total: 0 }
    }

    pub fn push(&mut self, time: f64, text: String) {
        self.total += 1;
        if let Some(last) = self.lines.back_mut()
            && last.text == text
        {
            last.repeats += 1;
            last.time = time;
            return;
        }
        if self.lines.len() == self.capacity {
            self.lines.pop_front();
        }
        self.lines.push_back(LogLine { time, text, repeats: 1 });
    }
}

fn names<'a>(scancode: i32, sdl_scancode_name: &'a str, sdl_key_name: &'a str) -> (&'a str, &'a str) {
    let sc_name = match webos_scancode_name(scancode) {
        Some(n) => n,
        None if !sdl_scancode_name.is_empty() => sdl_scancode_name,
        None => "?",
    };
    (sc_name, if sdl_key_name.is_empty() { "?" } else { sdl_key_name })
}

/// Description of a key for the event log.
pub fn describe_key(scancode: i32, keycode: i32, sdl_scancode_name: &str, sdl_key_name: &str) -> String {
    let (sc_name, key_name) = names(scancode, sdl_scancode_name, sdl_key_name);
    format!("scancode {scancode} {sc_name} · keycode {keycode:#x} {key_name}")
}

/// Compact form for the table of seen keys.
pub fn describe_key_short(scancode: i32, keycode: i32, sdl_scancode_name: &str, sdl_key_name: &str) -> String {
    let (sc_name, key_name) = names(scancode, sdl_scancode_name, sdl_key_name);
    if sc_name == key_name {
        format!("{scancode} {sc_name} · {keycode:#x}")
    } else {
        format!("{scancode} {sc_name} · {keycode:#x} {key_name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_webos_and_desktop_keys() {
        assert_eq!(classify(SC_WEBOS_BACK, 0), Some(Button::Back));
        assert_eq!(classify(0, SDLK_AC_BACK), Some(Button::Back));
        assert_eq!(classify(SC_ESCAPE, SDLK_ESCAPE), Some(Button::Back));
        assert_eq!(classify(SC_WEBOS_EXIT, 0), Some(Button::Exit));
        assert_eq!(classify(SC_WEBOS_RED, 0), Some(Button::Red));
        assert_eq!(classify(SC_F4, 0), Some(Button::Blue));
        assert_eq!(classify(SC_UP, 0x4000_0052), Some(Button::Up));
        assert_eq!(classify(SC_RETURN, 13), Some(Button::Ok));
        assert_eq!(classify(4, 97), None);
        assert_eq!(webos_scancode_name(SC_WEBOS_CURSOR_HIDE), Some("WEBOS_CURSOR_HIDE"));
        assert_eq!(webos_scancode_name(40), None);
    }

    #[test]
    fn back_needs_two_presses_within_window() {
        let mut gate = BackGate::default();
        assert_eq!(gate.press(10.0), BackAction::Armed);
        assert!(gate.is_armed(12.0));
        assert_eq!(gate.press(12.5), BackAction::Exit);

        let mut late = BackGate::default();
        assert_eq!(late.press(1.0), BackAction::Armed);
        assert!(!late.is_armed(4.5));
        assert_eq!(late.press(4.5), BackAction::Armed);
        assert_eq!(late.press(5.0), BackAction::Exit);
    }

    #[test]
    fn hold_ok_exits_after_three_seconds() {
        let mut hold = HoldToExit::default();
        assert_eq!(hold.progress(1.0), None);
        hold.down(1.0);
        hold.down(1.5); // key repeat does not restart the hold
        assert_eq!(hold.progress(1.2), None);
        assert!((hold.progress(2.5).unwrap() - 0.5).abs() < 1e-6);
        assert!(!hold.should_exit(3.9));
        assert!(hold.should_exit(4.0));
        hold.up();
        assert!(!hold.should_exit(9.0));
    }

    #[test]
    fn seen_keys_counts_presses_in_first_seen_order() {
        let mut seen = SeenKeys::default();
        seen.record(SC_UP, 1, || "up".into());
        seen.record(SC_WEBOS_BACK, 2, || "back".into());
        seen.record(SC_UP, 1, || unreachable!());
        assert_eq!(seen.keys.len(), 2);
        assert_eq!(seen.keys[0].presses, 2);
        assert_eq!(seen.find(Button::Back).unwrap().label, "back");
        assert!(seen.find(Button::Red).is_none());
    }

    #[test]
    fn log_coalesces_repeats_and_keeps_capacity() {
        let mut log = EventLog::new(3);
        log.push(0.0, "a".into());
        log.push(0.1, "a".into());
        log.push(0.2, "b".into());
        log.push(0.3, "c".into());
        log.push(0.4, "d".into());
        assert_eq!(log.lines.len(), 3);
        assert_eq!(log.lines[0].text, "b");
        assert_eq!(log.total, 5);
        let mut log = EventLog::new(3);
        log.push(0.0, "a".into());
        log.push(0.5, "a".into());
        assert_eq!(log.lines[0].repeats, 2);
        assert_eq!(log.lines[0].time, 0.5);
    }

    #[test]
    fn describes_keys() {
        assert_eq!(describe_key(SC_WEBOS_BACK, 0x4000_01e2, "", ""), "scancode 482 WEBOS_BACK · keycode 0x400001e2 ?");
        assert_eq!(describe_key(82, 0x4000_0052, "Up", "Up"), "scancode 82 Up · keycode 0x40000052 Up");
        assert_eq!(describe_key_short(82, 0x4000_0052, "Up", "Up"), "82 Up · 0x40000052");
        assert_eq!(describe_key_short(SC_WEBOS_RED, 0, "", ""), "486 WEBOS_RED · 0x0 ?");
    }

    #[test]
    fn combo_opens_only_on_the_exact_sequence_in_time() {
        let mut combo = Combo::default();
        let mut t = 0.0;
        let mut press = |combo: &mut Combo, b: Button| {
            t += 0.3;
            combo.press(b, t)
        };
        let results: Vec<bool> = DIAGNOSTICS_COMBO.iter().map(|&b| press(&mut combo, b)).collect();
        assert_eq!(results, [false, false, false, false, false, false, false, true]);
        // Extra arrows before the sequence do not matter.
        for b in [Button::Left, Button::Down].into_iter().chain(DIAGNOSTICS_COMBO) {
            if press(&mut combo, b) {
                assert_eq!(b, Button::Right);
            }
        }
        // Another button in between breaks it.
        let mut combo = Combo::default();
        for (i, &b) in DIAGNOSTICS_COMBO.iter().enumerate() {
            if i == 4 {
                assert!(!combo.press(Button::Ok, 1.0));
            }
            assert!(!combo.press(b, 1.0 + i as f64 * 0.1));
        }
        // Too slow.
        let mut combo = Combo::default();
        let slow: Vec<bool> = DIAGNOSTICS_COMBO.iter().enumerate().map(|(i, &b)| combo.press(b, i as f64)).collect();
        assert!(!slow.contains(&true));
    }

    #[test]
    fn counts_releases() {
        let mut seen = SeenKeys::default();
        seen.record(SC_UP, 1, || "up".into());
        seen.record_release(SC_UP, 1);
        seen.record_release(SC_DOWN, 1); // never pressed: ignored
        assert_eq!(seen.keys[0].releases, 1);
        assert_eq!(seen.keys.len(), 1);
    }
}
