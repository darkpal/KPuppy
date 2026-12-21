//! State of the app and how events change it. Independent of SDL and GL so
//! it can be tested on any machine.
//!
//! Screens form a stack: the browsing screens (menu, home rows, grids) at
//! the bottom, the diagnostics screen above them (opened from anywhere with
//! the arrow combination), and the report pager or the stage 0 probe screen
//! (remote codes and system facts) on top. Back returns to the screen below.

use crate::browse::{Browse, Outcome};
use crate::input::{
    BackAction, BackGate, Button, Combo, EventLog, HoldToExit, SC_POINTER_CLICK, SC_WEBOS_CURSOR_HIDE,
    SC_WEBOS_CURSOR_SHOW, SeenKeys, classify, describe_key, describe_key_short,
};
use crate::journal::Journal;
use crate::sdl::{Event, event_type_name, window_event, window_event_name};
use crate::stats::FrameStats;

/// Highlight time after a button press, seconds.
const FLASH: f64 = 0.35;

pub trait KeyNames {
    fn scancode_name(&self, scancode: i32) -> String;
    fn key_name(&self, keycode: i32) -> String;
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReportView {
    pub id: String,
    pub pages: Vec<Vec<String>>,
    pub page: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Browse,
    Probe,
    Diagnostics,
    Report(ReportView),
}

impl Screen {
    pub fn name(&self) -> &'static str {
        match self {
            Screen::Browse => "browse",
            Screen::Probe => "probe",
            Screen::Diagnostics => "diagnostics",
            Screen::Report(_) => "report",
        }
    }
}

/// Buttons of the diagnostics screen, top to bottom.
pub const DIAG_REPORT: usize = 0;
pub const DIAG_HUD: usize = 1;
pub const DIAG_PROBE: usize = 2;
pub const DIAG_BUTTONS: usize = 3;

/// Shown when a card is opened: the title screen comes in stage 4.
pub const OPEN_LATER: &str = "Карточка фильма появится на этапе 4";

pub struct App {
    pub seen: SeenKeys,
    pub log: EventLog,
    pub journal: Journal,
    pub screens: Vec<Screen>,
    pub back: BackGate,
    pub hold: HoldToExit,
    combo: Combo,
    last_press: [Option<f64>; 11],
    pub held: Vec<Button>,
    /// Last pointer position in window coordinates.
    pub cursor: Option<(i32, i32)>,
    /// From the webOS cursor show/hide keys, once one arrives.
    pub cursor_visible: Option<bool>,
    pub motion_events: u64,
    pub wheel: (i32, i32),
    pub visible: bool,
    pub size_changed: bool,
    /// Set by OK on the diagnostics screen; the main loop builds the report.
    pub report_requested: bool,
    pub exit: Option<String>,
    pub stats: FrameStats,
    pub browse: Browse,
    /// The frame counter drawn over the browsing screens.
    pub hud: bool,
    /// Focused button of the diagnostics screen.
    pub diag_focus: usize,
    /// Base units per window pixel, set by the main loop: the pointer comes
    /// in window coordinates.
    pub pointer_scale: (f32, f32),
}

impl Default for App {
    fn default() -> Self {
        App::new(Journal::open(None, env!("CARGO_PKG_VERSION"), 0))
    }
}

fn ms(now: f64) -> u64 {
    (now * 1000.0) as u64
}

impl App {
    pub fn new(journal: Journal) -> App {
        App {
            seen: SeenKeys::default(),
            log: EventLog::new(16),
            journal,
            screens: vec![Screen::Browse],
            back: BackGate::default(),
            hold: HoldToExit::default(),
            combo: Combo::default(),
            last_press: [None; 11],
            held: Vec::new(),
            cursor: None,
            cursor_visible: None,
            motion_events: 0,
            wheel: (0, 0),
            visible: true,
            size_changed: false,
            report_requested: false,
            exit: None,
            stats: FrameStats::default(),
            browse: Browse::new(),
            hud: true,
            diag_focus: DIAG_REPORT,
            pointer_scale: (1.0, 1.0),
        }
    }

    pub fn top(&self) -> &Screen {
        self.screens.last().unwrap_or(&Screen::Browse)
    }

    fn on_browse(&self) -> bool {
        *self.top() == Screen::Browse
    }

    fn base_point(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 * self.pointer_scale.0, y as f32 * self.pointer_scale.1)
    }

    fn note_section(&mut self, before: crate::browse::MenuId, now: f64) {
        let after = self.browse.menu.selected;
        if after != before {
            self.journal.log(ms(now), "info", &format!("section {} opened", after.name()));
        }
    }

    fn outcome(&mut self, outcome: Outcome, now: f64) {
        match outcome {
            Outcome::None => {}
            Outcome::BackFromMenu => {
                if self.back.press(now) == BackAction::Exit {
                    self.request_exit("Back");
                }
            }
            Outcome::Open(id) => {
                self.journal.log(ms(now), "info", &format!("card opened (stage 4), item {id}"));
                self.browse.show_toast(OPEN_LATER, now);
            }
        }
    }

    pub fn push(&mut self, screen: Screen, now: f64) {
        self.journal.log(ms(now), "info", &format!("screen {} opened", screen.name()));
        self.screens.push(screen);
    }

    fn pop(&mut self, now: f64) {
        if self.screens.len() > 1 {
            let closed = self.screens.pop().unwrap();
            self.journal.log(ms(now), "info", &format!("screen {} closed", closed.name()));
        }
    }

    /// 1 right after `button` was pressed, fading to 0.
    pub fn flash(&self, button: Button, now: f64) -> f32 {
        match self.last_press[button as usize] {
            Some(t) if now - t < FLASH => (1.0 - (now - t) / FLASH) as f32,
            _ => 0.0,
        }
    }

    pub fn request_exit(&mut self, reason: &str) {
        if self.exit.is_none() {
            self.exit = Some(reason.to_owned());
        }
    }

    pub fn handle(&mut self, event: &Event, now: f64, names: &impl KeyNames) {
        match *event {
            Event::Quit => {
                self.log.push(now, "QUIT (system asked the app to close)".into());
                self.journal.log(ms(now), "event", "SDL_QUIT");
                self.request_exit("SDL_QUIT");
            }
            Event::Key { down, repeat, scancode, keycode, modifiers, source } => {
                self.handle_key(down, repeat, scancode, keycode, modifiers, source, now, names)
            }
            Event::MouseMotion { x, y } => {
                // The first position is where the pointer happened to be when
                // the window opened, not a move.
                let moved = self.cursor.is_some_and(|c| c != (x, y));
                self.cursor = Some((x, y));
                self.motion_events += 1;
                self.log.push(now, "MOUSE MOTION".into());
                if moved && self.on_browse() {
                    let (bx, by) = self.base_point(x, y);
                    self.browse.pointer_moved(bx, by, now);
                }
            }
            Event::MouseButton { down, button, clicks, x, y } => {
                self.cursor = Some((x, y));
                let state = if down { "down" } else { "up" };
                let clicks = if clicks > 1 { format!(" · clicks {clicks}") } else { String::new() };
                let text = format!("MOUSE BUTTON {button} {state} at {x},{y}{clicks}");
                self.journal.log(ms(now), "event", &text);
                self.log.push(now, text);
                // The Magic Remote's wheel press arrives as a left click while
                // the pointer is shown (on the TV, nearly always): on the
                // browsing screens it opens what is under the pointer, on the
                // others it is OK.
                if button == 1 {
                    if down {
                        self.seen.record(SC_POINTER_CLICK, 1, || "щелчок колесом при курсоре (OK)".to_owned());
                        if self.on_browse() {
                            let (bx, by) = self.base_point(x, y);
                            let before = self.browse.menu.selected;
                            let outcome = self.browse.click(bx, by, now);
                            self.note_section(before, now);
                            self.outcome(outcome, now);
                        } else {
                            self.act(Button::Ok, false, now);
                        }
                    } else {
                        self.seen.record_release(SC_POINTER_CLICK, 1);
                        self.release(Button::Ok);
                    }
                }
            }
            Event::MouseWheel { x, y, flipped } => {
                self.wheel.0 += x;
                self.wheel.1 += y;
                if self.on_browse() && y != 0 {
                    let px = self.cursor.map_or(960.0, |(cx, cy)| self.base_point(cx, cy).0);
                    let notches = if flipped { -y } else { y };
                    self.browse.wheel(px, notches, now);
                }
                let flipped = if flipped { " · flipped" } else { "" };
                let text = format!("MOUSE WHEEL x {x} y {y}{flipped}");
                self.journal.log(ms(now), "event", &text);
                self.log.push(now, text);
            }
            Event::Window { event, data1, data2 } => {
                match event {
                    window_event::SHOWN
                    | window_event::EXPOSED
                    | window_event::RESTORED
                    | window_event::FOCUS_GAINED => self.visible = true,
                    window_event::HIDDEN | window_event::MINIMIZED => self.visible = false,
                    window_event::SIZE_CHANGED | window_event::RESIZED => self.size_changed = true,
                    window_event::CLOSE => self.request_exit("window closed"),
                    _ => {}
                }
                let data = match event {
                    window_event::SIZE_CHANGED | window_event::RESIZED => format!(" {data1}×{data2}"),
                    _ => String::new(),
                };
                let text = format!("WINDOW {}{data}", window_event_name(event));
                self.journal.log(ms(now), "event", &text);
                self.log.push(now, text);
            }
            Event::TextInput(_) => {
                // Typed text is user content: only the fact is recorded.
                self.journal.log(ms(now), "event", "TEXT INPUT");
                self.log.push(now, "TEXT INPUT".into());
            }
            Event::Other(ty) => {
                let name = event_type_name(ty);
                let text = if name.is_empty() { format!("EVENT {ty:#x}") } else { format!("EVENT {name} ({ty:#x})") };
                self.journal.log(ms(now), "event", &text);
                self.log.push(now, text);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_key(
        &mut self,
        down: bool,
        repeat: bool,
        scancode: i32,
        keycode: i32,
        modifiers: u16,
        source: Option<u32>,
        now: f64,
        names: &impl KeyNames,
    ) {
        let button = classify(scancode, keycode);
        if !down {
            self.seen.record_release(scancode, keycode);
            if let Some(b) = button {
                self.release(b);
            }
            return;
        }
        let (sc_name, key_name) = (names.scancode_name(scancode), names.key_name(keycode));
        let described = describe_key(scancode, keycode, &sc_name, &key_name);
        if !repeat {
            self.seen.record(scancode, keycode, || describe_key_short(scancode, keycode, &sc_name, &key_name));
            let source = source.map_or(String::new(), |s| format!(" · source {s}"));
            self.journal.log(ms(now), "key", &format!("{described} · mod {modifiers:#x}{source}"));
        }
        let mut text = format!("KEY {described}");
        if modifiers != 0 {
            text.push_str(&format!(" · mod {modifiers:#x}"));
        }
        if repeat {
            text.push_str(" · repeat");
        }
        self.log.push(now, text);
        match scancode {
            SC_WEBOS_CURSOR_SHOW => self.cursor_visible = Some(true),
            SC_WEBOS_CURSOR_HIDE => self.cursor_visible = Some(false),
            _ => {}
        }
        let Some(b) = button else { return };
        self.act(b, repeat, now);
    }

    fn release(&mut self, b: Button) {
        self.held.retain(|&h| h != b);
        if b == Button::Ok {
            self.hold.up();
        }
    }

    /// What a pressed button does on the current screen.
    fn act(&mut self, b: Button, repeat: bool, now: f64) {
        self.last_press[b as usize] = Some(now);
        if !self.held.contains(&b) {
            self.held.push(b);
        }
        if !repeat && self.combo.press(b, now) && matches!(self.top(), Screen::Browse | Screen::Probe) {
            self.diag_focus = DIAG_REPORT;
            self.push(Screen::Diagnostics, now);
            return;
        }
        if b == Button::Exit && !repeat {
            self.request_exit("Exit");
            return;
        }
        match self.screens.last_mut() {
            Some(Screen::Diagnostics) => match b {
                Button::Back if !repeat => self.pop(now),
                Button::Up => self.diag_focus = self.diag_focus.saturating_sub(1),
                Button::Down => self.diag_focus = (self.diag_focus + 1).min(DIAG_BUTTONS - 1),
                Button::Ok if !repeat => match self.diag_focus {
                    DIAG_HUD => {
                        self.hud = !self.hud;
                        let state = if self.hud { "on" } else { "off" };
                        self.journal.log(ms(now), "info", &format!("frame counter {state}"));
                    }
                    DIAG_PROBE => self.push(Screen::Probe, now),
                    _ => self.report_requested = true,
                },
                _ => {}
            },
            Some(Screen::Browse) | None => {
                // Holding an arrow repeats it; OK and Back act once.
                if repeat && matches!(b, Button::Ok | Button::Back) {
                    return;
                }
                let before = self.browse.menu.selected;
                let outcome = self.browse.press(b, now);
                self.note_section(before, now);
                self.outcome(outcome, now);
            }
            Some(Screen::Report(view)) => match b {
                Button::Back if !repeat => self.pop(now),
                Button::Left | Button::Up => view.page = view.page.saturating_sub(1),
                Button::Right | Button::Down | Button::Ok => {
                    view.page = (view.page + 1).min(view.pages.len().saturating_sub(1))
                }
                _ => {}
            },
            Some(Screen::Probe) => match b {
                Button::Back if !repeat => self.pop(now),
                Button::Ok => self.hold.down(now),
                _ => {}
            },
        }
    }

    /// A button press from the control channel (test builds): it acts like
    /// the remote but is not recorded as a remote key, so the table of codes
    /// shows only what the real remote sent.
    #[cfg(feature = "test-channel")]
    pub fn press(&mut self, b: Button, now: f64) {
        self.journal.log(ms(now), "ctrl", &format!("press {}", b.label()));
        self.log.push(now, format!("CONTROL PRESS {}", b.label()));
        self.act(b, false, now);
        self.release(b);
    }

    /// Opens a screen for the control channel: a menu section, the
    /// diagnostics screen, the probe screen over it, or a fresh report.
    #[cfg(feature = "test-channel")]
    pub fn go_to(&mut self, target: crate::control::Target, now: f64) {
        use crate::control::Target;
        self.journal.log(ms(now), "ctrl", &format!("screen {}", target.name()));
        while self.screens.len() > 1 {
            self.pop(now);
        }
        match target {
            Target::Page(id) => self.browse.select(id, now),
            Target::Diagnostics | Target::Report | Target::Probe => {
                self.diag_focus = DIAG_REPORT;
                self.push(Screen::Diagnostics, now);
                match target {
                    Target::Probe => self.push(Screen::Probe, now),
                    Target::Report => self.report_requested = true,
                    _ => {}
                }
            }
        }
    }

    pub fn update(&mut self, now: f64) {
        if self.hold.should_exit(now) {
            self.request_exit("OK held");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{DIAGNOSTICS_COMBO, SC_DOWN, SC_LEFT, SC_RETURN, SC_RIGHT, SC_UP, SC_WEBOS_BACK, SC_WEBOS_EXIT};

    struct Names;
    impl KeyNames for Names {
        fn scancode_name(&self, scancode: i32) -> String {
            if scancode == SC_UP { "Up".into() } else { String::new() }
        }
        fn key_name(&self, _keycode: i32) -> String {
            String::new()
        }
    }

    fn key(down: bool, scancode: i32) -> Event {
        Event::Key { down, repeat: false, scancode, keycode: 0, modifiers: 0, source: None }
    }

    fn press(app: &mut App, scancode: i32, now: f64) {
        app.handle(&key(true, scancode), now, &Names);
        app.handle(&key(false, scancode), now + 0.05, &Names);
    }

    fn open_diagnostics(app: &mut App, start: f64) {
        for (i, b) in DIAGNOSTICS_COMBO.iter().enumerate() {
            let sc = match b {
                Button::Up => SC_UP,
                Button::Down => SC_DOWN,
                Button::Left => SC_LEFT,
                _ => SC_RIGHT,
            };
            press(app, sc, start + i as f64 * 0.2);
        }
    }

    /// Opens the probe screen: diagnostics, then its third button.
    fn open_probe(app: &mut App, start: f64) {
        open_diagnostics(app, start);
        press(app, SC_DOWN, start + 2.0);
        press(app, SC_DOWN, start + 2.1);
        press(app, SC_RETURN, start + 2.2);
        assert_eq!(*app.top(), Screen::Probe);
    }

    #[test]
    fn back_goes_to_the_menu_then_twice_exits_and_logs_codes() {
        let mut app = App::default();
        app.handle(&key(true, SC_WEBOS_BACK), 1.0, &Names);
        app.handle(&key(false, SC_WEBOS_BACK), 1.1, &Names);
        assert_eq!(app.browse.area, crate::browse::Area::Menu, "Back from the content opens the menu");
        assert!(!app.back.is_armed(1.5));
        assert_eq!(app.log.lines.back().unwrap().text, "KEY scancode 482 WEBOS_BACK · keycode 0x0 ?");
        assert_eq!(app.journal.entries().last().unwrap().text, "scancode 482 WEBOS_BACK · keycode 0x0 ? · mod 0x0");
        app.handle(&key(true, SC_WEBOS_BACK), 2.0, &Names);
        app.handle(&key(false, SC_WEBOS_BACK), 2.1, &Names);
        assert!(app.exit.is_none());
        assert!(app.back.is_armed(2.5));
        app.handle(&key(true, SC_WEBOS_BACK), 3.0, &Names);
        assert_eq!(app.exit.as_deref(), Some("Back"));
        let back = &app.seen.keys[0];
        assert_eq!((back.presses, back.releases), (3, 2));
    }

    #[test]
    fn opening_a_card_says_when_it_comes() {
        let mut app = App::default();
        press(&mut app, SC_RETURN, 1.0);
        assert_eq!(app.browse.toast.as_ref().map(|t| t.0.as_str()), Some(OPEN_LATER));
        assert!(app.exit.is_none(), "OK on the browsing screens never exits");
        app.update(10.0);
        assert!(app.exit.is_none());
    }

    #[test]
    fn exit_button_and_quit_close_at_once() {
        let mut app = App::default();
        app.handle(&key(true, SC_WEBOS_EXIT), 1.0, &Names);
        assert_eq!(app.exit.as_deref(), Some("Exit"));
        let mut app = App::default();
        app.handle(&Event::Quit, 1.0, &Names);
        assert_eq!(app.exit.as_deref(), Some("SDL_QUIT"));
    }

    #[test]
    fn holding_ok_exits_only_on_the_probe_screen() {
        let mut app = App::default();
        open_probe(&mut app, 0.0);
        app.handle(&key(true, SC_RETURN), 10.0, &Names);
        app.update(12.9);
        assert!(app.exit.is_none());
        app.update(13.1);
        assert_eq!(app.exit.as_deref(), Some("OK held"));

        let mut app = App::default();
        open_diagnostics(&mut app, 0.0);
        app.handle(&key(true, SC_RETURN), 5.0, &Names);
        app.update(9.0);
        assert!(app.exit.is_none());
        assert!(app.report_requested);
    }

    #[test]
    fn diagnostics_buttons_send_report_toggle_counter_and_open_probe() {
        let mut app = App::default();
        open_diagnostics(&mut app, 0.0);
        assert_eq!(app.diag_focus, DIAG_REPORT);
        assert!(app.hud);
        press(&mut app, SC_DOWN, 3.0);
        press(&mut app, SC_RETURN, 3.1);
        assert!(!app.hud, "OK on the second button switches the counter off");
        assert!(!app.report_requested);
        press(&mut app, SC_DOWN, 3.2);
        press(&mut app, SC_DOWN, 3.3);
        assert_eq!(app.diag_focus, DIAG_PROBE, "stops at the last button");
        press(&mut app, SC_RETURN, 3.4);
        assert_eq!(*app.top(), Screen::Probe);
        press(&mut app, SC_WEBOS_BACK, 4.0);
        assert_eq!(*app.top(), Screen::Diagnostics);
        press(&mut app, SC_WEBOS_BACK, 4.1);
        assert_eq!(*app.top(), Screen::Browse);
        assert!(app.exit.is_none());
    }

    #[test]
    fn pointer_click_is_ok() {
        let click = |down| Event::MouseButton { down, button: 1, clicks: 1, x: 10, y: 10 };
        let mut app = App::default();
        open_probe(&mut app, 0.0);
        app.handle(&click(true), 10.0, &Names);
        assert!(app.seen.find(Button::Ok).is_some());
        app.handle(&click(false), 10.2, &Names);
        assert!(app.held.is_empty());
        // Held for 3 s it is the fallback exit, as OK is.
        app.handle(&click(true), 11.0, &Names);
        app.update(14.1);
        assert_eq!(app.exit.as_deref(), Some("OK held"));
        // On diagnostics a click sends the report, as OK does.
        let mut app = App::default();
        open_diagnostics(&mut app, 0.0);
        app.handle(&click(true), 5.0, &Names);
        assert!(app.report_requested);
        // Other buttons are not OK.
        let mut app = App::default();
        app.handle(&Event::MouseButton { down: true, button: 3, clicks: 1, x: 0, y: 0 }, 1.0, &Names);
        assert!(app.seen.find(Button::Ok).is_none());
    }

    #[test]
    fn releasing_ok_cancels_hold() {
        let mut app = App::default();
        app.handle(&key(true, SC_RETURN), 1.0, &Names);
        app.handle(&key(false, SC_RETURN), 2.0, &Names);
        app.update(10.0);
        assert!(app.exit.is_none());
        assert!(app.held.is_empty());
    }

    #[test]
    fn combo_opens_diagnostics_and_back_closes_screens() {
        let mut app = App::default();
        open_diagnostics(&mut app, 0.0);
        assert_eq!(*app.top(), Screen::Diagnostics);
        assert!(app.journal.entries().any(|e| e.text == "screen diagnostics opened"));
        let view = ReportView { id: "ABC123".into(), pages: vec![vec!["a".into()], vec!["b".into()]], page: 0 };
        app.push(Screen::Report(view), 2.0);
        press(&mut app, SC_RIGHT, 2.1);
        press(&mut app, SC_RIGHT, 2.2);
        match app.top() {
            Screen::Report(v) => assert_eq!(v.page, 1, "stops at the last page"),
            other => panic!("{other:?}"),
        }
        press(&mut app, SC_WEBOS_BACK, 2.3);
        assert_eq!(*app.top(), Screen::Diagnostics);
        press(&mut app, SC_WEBOS_BACK, 2.4);
        assert_eq!(*app.top(), Screen::Browse);
        assert!(app.exit.is_none(), "Back on other screens does not arm the exit");
        assert!(!app.back.is_armed(2.5));
    }

    #[test]
    fn pointer_on_browsing_screens_hovers_clicks_and_scrolls() {
        use crate::browse::{ROW_CARDS_Y, Target};
        // A 1280×720 window: 1.5 base units per window pixel.
        let mut app = App { pointer_scale: (1.5, 1.5), ..App::default() };
        let b = &app.browse;
        let (x, y) = (b.card_x(1, 2, 0.0) + 20.0, b.row_y(1, 0.0) + ROW_CARDS_Y + 20.0);
        assert_eq!(b.hit(x, y, 0.0), Some(Target::HomeCard(1, 2)));
        let (wx, wy) = ((x / 1.5) as i32, (y / 1.5) as i32);
        app.handle(&Event::MouseMotion { x: 5, y: 5 }, 0.5, &Names);
        assert_eq!((app.browse.home.row, app.browse.home.col), (0, 0), "the first position is not a move");
        app.handle(&Event::MouseMotion { x: wx, y: wy }, 1.0, &Names);
        assert_eq!((app.browse.home.row, app.browse.home.col), (1, 2), "hover focuses the card");
        app.handle(&Event::MouseButton { down: true, button: 1, clicks: 1, x: wx, y: wy }, 2.0, &Names);
        assert_eq!(app.browse.toast.as_ref().map(|t| t.0.as_str()), Some(OPEN_LATER));
        app.handle(&Event::MouseWheel { x: 0, y: -2, flipped: false }, 3.0, &Names);
        assert_eq!(app.browse.home.scroll_y.target(), 200.0);
        // A click on empty space does nothing.
        let mut app = App::default();
        app.handle(&Event::MouseButton { down: true, button: 1, clicks: 1, x: 1900, y: 8 }, 1.0, &Names);
        assert!(app.browse.toast.is_none());
    }

    #[cfg(feature = "test-channel")]
    #[test]
    fn control_presses_act_but_are_not_remote_keys() {
        use crate::control::Target;
        let mut app = App::default();
        for b in DIAGNOSTICS_COMBO {
            app.press(b, 1.0);
        }
        assert_eq!(*app.top(), Screen::Diagnostics);
        assert!(app.seen.keys.is_empty(), "synthetic presses are not remote codes");
        app.press(Button::Ok, 2.0);
        assert!(app.report_requested);
        app.report_requested = false;
        app.go_to(Target::Probe, 3.0);
        assert_eq!(app.screens, vec![Screen::Browse, Screen::Diagnostics, Screen::Probe]);
        app.go_to(Target::Report, 4.0);
        assert_eq!(*app.top(), Screen::Diagnostics);
        assert!(app.report_requested);
        let view = ReportView { id: "ABC123".into(), pages: vec![vec![]], page: 0 };
        app.push(Screen::Report(view), 4.5);
        app.go_to(Target::Diagnostics, 5.0);
        assert_eq!(app.screens, vec![Screen::Browse, Screen::Diagnostics]);
        app.go_to(Target::Page(crate::browse::MenuId::Movies), 5.5);
        assert_eq!(app.screens, vec![Screen::Browse]);
        assert_eq!(app.browse.page_name(), "grid");
        assert!(app.journal.entries().any(|e| e.kind == "ctrl" && e.text == "press OK"));
        // Holding is not simulated: a synthetic OK never closes the app.
        app.go_to(Target::Probe, 6.0);
        app.press(Button::Ok, 6.0);
        app.update(20.0);
        assert!(app.exit.is_none());
    }

    #[test]
    fn flash_fades_and_pointer_is_tracked() {
        let mut app = App::default();
        app.handle(&key(true, SC_UP), 5.0, &Names);
        assert!(app.flash(Button::Up, 5.0) > 0.99);
        assert_eq!(app.flash(Button::Up, 6.0), 0.0);
        assert_eq!(app.seen.keys[0].label, "82 Up · 0x0 ?");
        for i in 0..3 {
            app.handle(&Event::MouseMotion { x: 100 + i, y: 50 }, 6.0, &Names);
        }
        assert_eq!(app.cursor, Some((102, 50)));
        assert_eq!(app.log.lines.back().unwrap().repeats, 3);
    }

    #[test]
    fn typed_text_is_not_kept() {
        let mut app = App::default();
        app.handle(&Event::TextInput("secret".into()), 1.0, &Names);
        assert_eq!(app.log.lines.back().unwrap().text, "TEXT INPUT");
        assert!(app.journal.entries().all(|e| !e.text.contains("secret")));
    }

    #[test]
    fn window_events_toggle_visibility() {
        let mut app = App::default();
        app.handle(&Event::Window { event: window_event::HIDDEN, data1: 0, data2: 0 }, 1.0, &Names);
        assert!(!app.visible);
        app.handle(&Event::Window { event: window_event::SHOWN, data1: 0, data2: 0 }, 2.0, &Names);
        assert!(app.visible);
        app.handle(&Event::Window { event: window_event::SIZE_CHANGED, data1: 1280, data2: 720 }, 3.0, &Names);
        assert!(app.size_changed);
        assert_eq!(app.log.lines.back().unwrap().text, "WINDOW SIZE_CHANGED 1280×720");
        app.handle(&Event::Other(0x103), 4.0, &Names);
        assert_eq!(app.log.lines.back().unwrap().text, "EVENT APP_WILLENTERBACKGROUND (0x103)");
    }
}
