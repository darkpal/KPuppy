//! Settings (SettingsScreen.tsx): a list in two parts, with what the line
//! in focus does beside it. «Application» holds this app's own (default
//! quality, player, «Continue watching» on the home screen, the menu kept
//! open, the language), kept in `settings.json`; «Playback» below it the
//! device's settings on the KinoPub server (4K, HEVC, HDR, SSL, mixed
//! playlists, the server and the stream type, saved at once) and «Apply
//! recommended settings». The app's own come first: below the others they
//! were off the screen, and the owner did not find them (22 Dec 2026).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use crate::anim::Tween;
use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::OPTION_H;
use crate::browse_ui::{Painter, PanelRow, WHITE, panel, panel_first};
use crate::details::{self, Choice, Device, TOGGLES};
use crate::gfx::Color;
use crate::i18n::{Lang, tr, tr_with};
use crate::icons::Icon;
use crate::images::{ImageKey, Source};
use crate::input::Button;
use crate::look::{self, alpha};
use crate::motion::{FOCUS, Key, LAYER, LIGHT, mix};
use crate::pages::{PageOut, UNDER_TITLE, heading};
use crate::sentry::Sending;
use crate::settings::{Local, QUALITIES};
use crate::text::{MEDIUM, REGULAR};
use crate::theme;

const ITEM_H: f32 = 72.0;
const ITEM_STEP: f32 = 86.0;
/// The list's width, and beside a menu kept open; what a line does is told
/// to the right of it.
const LIST_W: (f32, f32) = (900.0, 700.0);
/// A part's name above its lines.
const PART_H: f32 = 54.0;
const PART_GAP: f32 = 28.0;
/// TMDB's logo over its notice: less prominent than anything of the app's.
const TMDB_LOGO: [f32; 2] = [138.6, 18.0];
const LANGUAGES: [&str; 4] = ["English", "Русский", "Українська", "Deutsch"];
const QUALITY_KEYS: [&str; 5] = ["qualityAuto", "quality4k", "quality1080p", "quality720p", "quality480p"];
const TOGGLE_KEYS: [&str; 5] = ["support4k", "supportHevc", "supportHdr", "supportSsl", "mixedPlaylist"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Mirror,
    /// There is a newer version: opens Homebrew Channel.
    Update,
    /// One of the device's on/off settings (details::TOGGLES).
    Toggle(usize),
    Server,
    Streaming,
    Recommended,
    Quality,
    Player,
    Continue,
    Pin,
    Language,
    Newer,
    Crashes,
    Report,
}

impl Row {
    fn label(self) -> &'static str {
        match self {
            Row::Update => "newerVersion",
            Row::Toggle(i) => TOGGLE_KEYS[i],
            Row::Server => "server",
            Row::Streaming => "streaming",
            Row::Recommended => "applyRecommendedSettings",
            Row::Quality => "quality",
            Row::Player => "player",
            Row::Continue => "showContinueWatching",
            Row::Pin => "pinSideMenu",
            Row::Language => "language",
            Row::Mirror => "mirrorHost",
            Row::Newer => "tellNewer",
            Row::Crashes => "tellCrashes",
            Row::Report => "sendReport",
        }
    }

    /// What it does, for the text beside the list.
    fn about(self) -> &'static str {
        match self {
            Row::Update => "aboutUpdate",
            Row::Toggle(0) => "about4k",
            Row::Toggle(1) => "aboutHevc",
            Row::Toggle(2) => "aboutHdr",
            Row::Toggle(3) => "aboutSsl",
            Row::Toggle(_) => "aboutMixed",
            Row::Server => "aboutServer",
            Row::Streaming => "aboutStreaming",
            Row::Recommended => "aboutRecommended",
            Row::Quality => "aboutQuality",
            Row::Player => "aboutPlayer",
            Row::Continue => "aboutContinue",
            Row::Pin => "aboutPin",
            Row::Language => "aboutLanguage",
            Row::Mirror => "mirrorHelp",
            Row::Newer => "aboutNewer",
            Row::Crashes => "aboutCrashes",
            Row::Report => "aboutReport",
        }
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    fn name(self) -> String {
        match self {
            Row::Toggle(i) => TOGGLES[i].to_owned(),
            other => format!("{other:?}").to_lowercase(),
        }
    }
}

#[derive(Default)]
pub struct SettingsPage {
    pub device: Option<Device>,
    pub local: Local,
    /// Where `settings.json` lives; none on a computer without a data folder.
    pub dir: Option<PathBuf>,
    pub loading: bool,
    loaded: bool,
    /// Saves on their way to the server.
    pub saving: u32,
    /// The recommended settings are among them.
    applying: bool,
    /// «Recommended settings applied».
    pub status: Option<&'static str>,
    /// The build can tell of crashes: there is a switch for it.
    pub can_tell: bool,
    /// The version there is to update to.
    newer: Option<String>,
    /// The number of the report sent last, and how that is doing.
    pub report: Option<(String, Sending)>,
    pub col: usize,
    pub row: usize,
    /// The open list and its highlighted line.
    pub dropdown: Option<(Row, usize)>,
    pub wanted: Vec<(Call, Ticket)>,
    boxes: RefCell<Vec<(usize, usize, [f32; 4])>>,
    scroll: Tween,
    /// The first line shown of the open list, and where it is drawn.
    first: usize,
    options: Cell<Option<[f32; 4]>>,
    /// The list shown last, while its panel goes out.
    closing: Cell<Option<(Row, usize)>>,
}

impl SettingsPage {
    /// As it opens again: with what does not come from KinoPub.
    pub fn anew(self) -> SettingsPage {
        let SettingsPage { local, dir, can_tell, newer, report, .. } = self;
        SettingsPage { local, dir, can_tell, newer, report, ..SettingsPage::default() }
    }

    /// There is a newer version, or there is none any more: its line is the
    /// first, and the focus stays where it was.
    pub fn set_newer(&mut self, version: Option<String>) {
        if self.newer == version {
            return;
        }
        if self.col == 0 && (self.loading || self.loaded) {
            match (&self.newer, &version) {
                (None, Some(_)) => self.row += 1,
                (Some(_), None) => self.row = self.row.saturating_sub(1),
                _ => {}
            }
        }
        self.newer = version;
    }

    pub fn opened(&mut self, _now: f64) {
        if !self.loaded && !self.loading {
            self.loading = true;
            self.wanted.push((Call::Device, Ticket::SettingsDevice));
        }
    }

    /// The two parts: the app's own settings and the device's, which come
    /// from KinoPub.
    fn columns(&self) -> [Vec<Row>; 2] {
        let mut own: Vec<Row> = self.newer.is_some().then_some(Row::Update).into_iter().collect();
        own.extend([Row::Quality, Row::Player, Row::Continue, Row::Pin, Row::Language, Row::Newer]);
        own.extend(self.can_tell.then_some(Row::Crashes));
        own.push(Row::Report);
        if cfg!(feature = "mirror-plus") {
            own.push(Row::Mirror);
        }
        if self.loading {
            return [own, Vec::new()];
        }
        let mut client: Vec<Row> = (0..TOGGLES.len()).map(Row::Toggle).collect();
        if self.device.as_ref().is_some_and(|d| !d.server_location.is_empty()) {
            client.push(Row::Server);
        }
        if self.device.as_ref().is_some_and(|d| !d.streaming_type.is_empty()) {
            client.push(Row::Streaming);
        }
        client.push(Row::Recommended);
        [own, client]
    }

    pub fn focused(&self) -> Row {
        let columns = self.columns();
        let col = columns.get(self.col).filter(|c| !c.is_empty()).unwrap_or(&columns[0]);
        col[self.row.min(col.len() - 1)]
    }

    /// A list's lines: their labels and which is chosen.
    fn options(&self, row: Row, lang: Lang) -> Vec<(String, bool)> {
        let choices = |c: &[Choice]| c.iter().map(|c| (c.label.clone(), c.selected)).collect();
        match row {
            Row::Server => self.device.as_ref().map(|d| choices(&d.server_location)).unwrap_or_default(),
            Row::Streaming => self.device.as_ref().map(|d| choices(&d.streaming_type)).unwrap_or_default(),
            Row::Quality => QUALITIES
                .iter()
                .zip(QUALITY_KEYS)
                .map(|(q, key)| (tr(lang, key).to_owned(), self.local.quality.as_deref() == *q))
                .collect(),
            Row::Player => vec![
                (tr(lang, "playerNative").to_owned(), !self.local.builtin),
                (tr(lang, "playerBuiltin").to_owned(), self.local.builtin),
            ],
            Row::Language => Lang::ALL.iter().zip(LANGUAGES).map(|(l, label)| (label.to_owned(), *l == lang)).collect(),
            _ => Vec::new(),
        }
    }

    fn sending(&self) -> bool {
        self.report.as_ref().is_some_and(|(_, how)| *how == Sending::Going)
    }

    fn save_local(&mut self) -> PageOut {
        self.local.save(self.dir.as_ref());
        PageOut::Settings
    }

    fn save_device(&mut self, settings: serde_json::Value, recommended: bool) {
        let Some(id) = self.device.as_ref().map(|d| d.id) else { return };
        self.saving += 1;
        self.wanted.push((Call::DeviceSettings(id, settings.to_string()), Ticket::SettingsSave { recommended }));
    }

    /// The top of a line in the list, unscrolled.
    fn line_top(&self, col: usize, row: usize) -> f32 {
        let above = if col == 0 { 0.0 } else { self.columns()[0].len() as f32 * ITEM_STEP + PART_GAP + PART_H };
        above + PART_H + row as f32 * ITEM_STEP
    }

    /// Keeps the focused line in sight, with one more past it.
    fn follow(&mut self, view: (f32, f32), now: f64) {
        let y = self.line_top(self.col, self.row);
        let room = view.1 - UNDER_TITLE;
        let last = self.line_top(1, self.columns()[1].len().saturating_sub(1)) + ITEM_STEP + 40.0;
        let at = self.scroll.target();
        let to = if y - PART_H < at {
            if self.row == 0 && self.col == 0 { 0.0 } else { y - ITEM_STEP - PART_H }
        } else if y + 2.0 * ITEM_STEP > at + room {
            y + 2.0 * ITEM_STEP - room
        } else {
            at
        };
        self.scroll.scroll_to(to.clamp(0.0, (last - room).max(0.0)), now, view.1);
    }

    pub fn moving(&self, now: f64) -> bool {
        self.scroll.moving(now)
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), lang: Lang, now: f64) {
        if let Some((row, _)) = self.dropdown {
            let count = self.options(row, lang).len();
            let last = (count + 1).saturating_sub(((view.1 - crate::browse::PANEL_TOP) / OPTION_H) as usize);
            self.first = (self.first as i64 - notches as i64).clamp(0, last as i64) as usize;
            return;
        }
        let last = self.line_top(1, self.columns()[1].len().saturating_sub(1)) + ITEM_STEP + 40.0;
        let max = (last - (view.1 - UNDER_TITLE)).max(0.0);
        self.scroll.wheel_to((self.scroll.target() - notches as f32 * 100.0).clamp(0.0, max), now);
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), lang: Lang, now: f64) -> PageOut {
        if let Some((row, index)) = self.dropdown {
            let count = self.options(row, lang).len();
            let to = match b {
                Button::Up => index.saturating_sub(1),
                Button::Down => (index + 1).min(count.saturating_sub(1)),
                Button::Ok => return self.choose(row, index),
                Button::Back | Button::Left => {
                    self.dropdown = None;
                    return PageOut::None;
                }
                _ => index,
            };
            self.first = panel_first(view.1, to, count, self.first);
            self.dropdown = Some((row, to));
            return PageOut::None;
        }
        let columns = self.columns();
        let len = columns[self.col].len();
        match b {
            Button::Left | Button::Back => return PageOut::Menu,
            Button::Up if self.row > 0 => self.row -= 1,
            Button::Up if self.col > 0 => (self.col, self.row) = (0, columns[0].len() - 1),
            Button::Down if self.row + 1 < len => self.row += 1,
            Button::Down if self.col == 0 && !columns[1].is_empty() => (self.col, self.row) = (1, 0),
            Button::Up | Button::Down => {
                self.scroll.bump(if b == Button::Down { 420.0 } else { -420.0 }, now);
                return PageOut::None;
            }
            Button::Ok => {
                let out = self.activate(self.focused(), lang);
                if let Some((row, index)) = self.dropdown {
                    self.first = panel_first(view.1, index, self.options(row, lang).len(), index.saturating_sub(4));
                }
                return out;
            }
            _ => {}
        }
        self.follow(view, now);
        PageOut::None
    }

    fn activate(&mut self, row: Row, lang: Lang) -> PageOut {
        match row {
            Row::Recommended => {
                self.saving += 1;
                self.applying = true;
                self.status = None;
                self.wanted.push((Call::Device, Ticket::SettingsRecommend));
            }
            Row::Toggle(i) => {
                if let Some(d) = &mut self.device {
                    d.toggles[i] = !d.toggles[i];
                    let value = u8::from(d.toggles[i]);
                    self.save_device(serde_json::json!({ TOGGLES[i]: value }), false);
                }
            }
            Row::Continue => {
                self.local.show_continue = !self.local.show_continue;
                return self.save_local();
            }
            Row::Pin => {
                self.local.pin_menu = !self.local.pin_menu;
                return self.save_local();
            }
            Row::Newer => {
                self.local.tell_newer = !self.local.tell_newer;
                return self.save_local();
            }
            Row::Crashes => {
                self.local.tell_crashes = !self.local.tell_crashes;
                return self.save_local();
            }
            Row::Mirror => return PageOut::Mirror,
            Row::Update => return PageOut::Update,
            // One at a time.
            Row::Report if self.sending() => {}
            Row::Report => return PageOut::Report,
            _ => {
                let selected = self.options(row, lang).iter().position(|(_, s)| *s).unwrap_or(0);
                self.dropdown = Some((row, selected));
            }
        }
        PageOut::None
    }

    fn choose(&mut self, row: Row, index: usize) -> PageOut {
        self.dropdown = None;
        match row {
            Row::Quality => {
                let Some(q) = QUALITIES.get(index) else { return PageOut::None };
                self.local.quality = q.map(str::to_owned);
                self.save_local()
            }
            Row::Player => {
                self.local.builtin = index == 1;
                self.save_local()
            }
            Row::Language => {
                let Some(lang) = Lang::ALL.get(index) else { return PageOut::None };
                self.local.language = Some(lang.code().to_owned());
                self.save_local()
            }
            Row::Server | Row::Streaming => {
                let Some(d) = &mut self.device else { return PageOut::None };
                let (key, choices) = match row {
                    Row::Server => ("serverLocation", &mut d.server_location),
                    _ => ("streamingType", &mut d.streaming_type),
                };
                let Some(id) = choices.get(index).map(|c| c.id) else { return PageOut::None };
                for c in choices.iter_mut() {
                    c.selected = c.id == id;
                }
                self.save_device(serde_json::json!({ key: id }), false);
                PageOut::None
            }
            _ => PageOut::None,
        }
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, _now: f64) -> Vec<PageOut> {
        match ticket {
            Ticket::SettingsDevice => {
                self.loading = false;
                self.loaded = true;
                if let Ok(Data::Device(d)) = answer.as_deref() {
                    self.device = Some(d.clone());
                }
                if self.saving > 0 {
                    // The reload after the recommended settings.
                    self.saving -= 1;
                    if answer.is_ok() {
                        self.status = Some("recommendedSettingsApplied");
                    }
                }
                self.clamp();
            }
            Ticket::SettingsRecommend => match answer.as_deref() {
                Ok(Data::Device(d)) => {
                    self.device = Some(d.clone());
                    // The save counts for this press.
                    self.saving -= 1;
                    let mut settings = details::preferred_settings(d, crate::probe::shows_4k());
                    // Not the server: which of them give video differs with
                    // the country, and the player finds one (the owner, 23
                    // Dec 2026).
                    if let Some(s) = settings.as_object_mut() {
                        s.remove("serverLocation");
                    }
                    self.save_device(settings, true);
                }
                _ => self.saving = self.saving.saturating_sub(1),
            },
            Ticket::SettingsSave { recommended } => {
                if *recommended && answer.is_ok() {
                    // Shown once loaded again (applyRecommended in the web
                    // app reads the device's settings after saving).
                    self.wanted.push((Call::Device, Ticket::SettingsDevice));
                } else {
                    self.saving = self.saving.saturating_sub(1);
                }
            }
            _ => {}
        }
        self.applying &= self.saving > 0;
        Vec::new()
    }

    fn clamp(&mut self) {
        let columns = self.columns();
        self.col = self.col.min(1);
        self.row = self.row.min(columns[self.col].len().saturating_sub(1));
    }

    pub fn pointer(&mut self, x: f32, y: f32) -> bool {
        let inside = |r: &[f32; 4]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
        if let Some((row, _)) = self.dropdown {
            let Some(r) = self.options.get().filter(|r| inside(r)) else { return false };
            let i = self.first + ((y - r[1]) / OPTION_H) as usize;
            // As many lines as the list drew.
            let count = (r[3] / OPTION_H).round() as usize;
            if i < count {
                self.dropdown = Some((row, i));
            }
            return i < count;
        }
        let hit = self.boxes.borrow().iter().find(|(_, _, r)| inside(r)).map(|(c, r, _)| (*c, *r));
        if let Some((c, r)) = hit {
            self.col = c;
            self.row = r;
        }
        hit.is_some()
    }

    fn value(&self, row: Row, lang: Lang) -> Option<String> {
        if row == Row::Mirror {
            return Some(crate::mirror::host(&self.dir));
        }
        match row {
            Row::Update => self.newer.clone(),
            Row::Report => {
                self.report.as_ref().filter(|(_, how)| *how == Sending::Sent).map(|(number, _)| number.clone())
            }
            Row::Server | Row::Streaming | Row::Quality | Row::Player | Row::Language => Some(
                self.options(row, lang)
                    .into_iter()
                    .find(|(_, s)| *s)
                    .map(|(l, _)| l)
                    .unwrap_or_else(|| tr(lang, "notSelected").to_owned()),
            ),
            _ => None,
        }
    }

    fn switch(&self, row: Row) -> Option<bool> {
        match row {
            Row::Toggle(i) => self.device.as_ref().map(|d| d.toggles[i]),
            Row::Continue => Some(self.local.show_continue),
            Row::Pin => Some(self.local.pin_menu),
            Row::Newer => Some(self.local.tell_newer),
            Row::Crashes => Some(self.local.tell_crashes),
            _ => None,
        }
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        // Only a save that takes its time is told of.
        let slow = p.motion.to(Key("saving", 0, 0), if self.saving > 0 { 1.0 } else { 0.0 }, LIGHT) > 0.7;
        let done = self.status.filter(|_| self.saving == 0).map_or("", |k| tr(lang, k));
        let note = if slow { tr(lang, "saving") } else { done };
        let top = heading(p, view.0, tr(lang, "settings"), note, &[]);
        let scroll = self.scroll.value(p.now).round();
        let list_w = if view.0 < 1700.0 { LIST_W.1 } else { LIST_W.0 };
        let mut boxes = Vec::new();
        p.under(top);
        for (c, rows) in self.columns().iter().enumerate() {
            let y = top + self.line_top(c, 0) - PART_H - scroll;
            let name = tr(lang, if c == 0 { "localSettings" } else { "clientSettings" });
            let nw = p.text_box(MEDIUM, 32.0, 40.0, theme::LEFT, y, name, theme::TEXT_BODY, list_w);
            if rows.is_empty() {
                // On their way from KinoPub.
                look::waiting(p, theme::LEFT + nw + 36.0, y + 21.0, 14.0, theme::TEXT_2);
            }
            for (r, row) in rows.iter().enumerate() {
                let y = top + self.line_top(c, r) - scroll;
                if y + ITEM_H < top - 40.0 || y > view.1 {
                    continue;
                }
                let here = self.col == c && self.row == r;
                let rect = [theme::LEFT, y, list_w, ITEM_H];
                self.draw_line(p, *row, rect, here && has_focus && self.dropdown.is_none(), 1.0);
                boxes.push((c, r, rect));
            }
        }
        p.whole();
        *self.boxes.borrow_mut() = boxes;
        // What the line in focus does.
        let row = self.focused();
        let x = theme::LEFT + list_w + 106.0;
        let w = (view.0 - theme::RIGHT - x).min(660.0);
        if w > 300.0 {
            // The number of a report is what it is all about.
            let report = self.report.as_ref().filter(|_| row == Row::Report);
            let (head, number, about) = match report {
                Some((_, Sending::Going)) => ("reportGoing", None, row.about()),
                Some((id, Sending::Sent)) => ("reportSent", Some(id), "reportTell"),
                Some((_, Sending::Failed)) => ("reportFailed", None, "reportAgain"),
                Some((_, Sending::Nowhere)) | None => (row.label(), None, row.about()),
            };
            let id = look::name_of("about", crate::images::url_hash(head), self.row as u64);
            let a = look::appear(p, "about", id);
            let mut y = top + PART_H + 6.0;
            for line in p.lines(REGULAR, 44.0, tr(lang, head), w, 2) {
                p.text_box(REGULAR, 44.0, 54.0, x, y, &line, alpha(WHITE, a), w + 10.0);
                y += 54.0;
            }
            y += 20.0;
            if let Some(number) = number {
                p.text_box(MEDIUM, 84.0, 100.0, x, y, number, alpha(WHITE, a), w + 10.0);
                y += 116.0;
            }
            let about = tr_with(lang, about, &[("a", env!("CARGO_PKG_VERSION"))]);
            for line in p.lines(REGULAR, 28.0, &about, w, 9) {
                p.text_box(REGULAR, 28.0, 42.0, x, y, &line, alpha(theme::TEXT_BODY, a), w + 10.0);
                y += 42.0;
            }
            if self.col == 1 && row != Row::Recommended {
                y += 20.0;
                for line in p.lines(REGULAR, 28.0, tr(lang, "aboutKeptInKinoPub"), w, 3) {
                    p.text_box(REGULAR, 28.0, 42.0, x, y, &line, alpha(theme::TEXT_2, a), w + 10.0);
                    y += 42.0;
                }
            }
        }
        if p.people.tmdb() {
            // Its logo, and the notice in these words, as TMDB wants them.
            let text = "This product uses the TMDB API but is not endorsed or certified by TMDB.";
            let lines = p.lines(REGULAR, 22.0, text, w, 2);
            let [w1, h1] = TMDB_LOGO;
            let mut y = view.1 - 42.0 - lines.len() as f32 * 30.0;
            let key = ImageKey { id: crate::images::url_hash("tmdb"), width: p.px(w1) as u32, height: p.px(h1) as u32 };
            if let Some((t, age)) = p.images.get(key, 40, || Source::BuiltIn(include_bytes!("../assets/tmdb/logo.png")))
            {
                let (s, a) = (p.s, (255.0 * (age / look::FADE_IN).min(1.0)) as u8);
                p.gfx.image(&t, x * s, (y - 32.0) * s, w1 * s, h1 * s, 0.0, a);
            }
            for line in lines {
                p.text_box(REGULAR, 22.0, 30.0, x, y, &line, theme::TEXT_3, w + 10.0);
                y += 30.0;
            }
        }
        self.draw_choices(p, view);
    }

    fn draw_line(&self, p: &mut Painter, row: Row, rect: [f32; 4], focused: bool, a: f32) {
        let lang = p.lang;
        let [x, y, w, h] = rect;
        let id = look::name_of("setting", crate::images::url_hash(row.label()), 0);
        let held = look::held(p, id, focused).clamp(0.0, 1.0);
        let fill = look::blend(Color([255, 255, 255, 18]), Color([255, 255, 255, 46]), held);
        p.round_rect(x, y, w, h, theme::BUTTON_RADIUS, alpha(fill, a));
        let mut right = x + w - 24.0;
        if let Some(on) = self.switch(row) {
            // The knob slides, the track turns green.
            let t = p.motion.to(Key("switch", id, 0), if on { 1.0 } else { 0.0 }, FOCUS);
            let track = look::blend(Color([255, 255, 255, 56]), theme::POSITIVE, t);
            let (tx, ty, s) = (right - 68.0, y + (h - 40.0) / 2.0, p.s);
            p.round_rect(tx, ty, 68.0, 40.0, 20.0, alpha(track, a));
            let knob = tx + mix(3.0, 31.0, t);
            p.gfx.round_rect(knob * s, (ty + 3.0) * s, 34.0 * s, 34.0 * s, 17.0 * s, alpha(WHITE, a));
            right = tx - 20.0;
        } else if let Some(value) = self.value(row, lang) {
            let vw = p.measure(REGULAR, 28.0, &value).min(w * 0.5);
            // What is new has the colour of new episodes.
            let c = if row == Row::Update { theme::ATTENTION } else { theme::TEXT_2 };
            p.text_box(REGULAR, 28.0, h, right - vw, y, &value, alpha(c, a), vw + 2.0);
            right -= vw + 24.0;
        } else if row == Row::Recommended && self.applying || row == Row::Report && self.sending() {
            look::waiting(p, right - 18.0, y + h / 2.0, 14.0, alpha(WHITE, a));
            right -= 60.0;
        }
        p.text_box(MEDIUM, 30.0, h, x + 24.0, y, tr(lang, row.label()), alpha(WHITE, a), right - x - 24.0);
        if focused {
            look::focus_button(p, id, rect, theme::BUTTON_RADIUS);
        }
    }

    /// A line's choices: a panel that comes in from the right.
    fn draw_choices(&self, p: &mut Painter, view: (f32, f32)) {
        let open = self.dropdown.is_some();
        if open {
            self.closing.set(self.dropdown);
        } else {
            self.options.set(None);
        }
        let v = p.motion.to(Key("choices", 0, 0), if open { 1.0 } else { 0.0 }, LAYER);
        let Some((row, index)) = self.closing.get().filter(|_| v > 0.004) else { return };
        let lang = p.lang;
        let options = self.options(row, lang);
        let rows: Vec<PanelRow> = options
            .iter()
            .map(|(text, chosen)| PanelRow { text, right: "", current: *chosen, icon: None::<Icon> })
            .collect();
        let list = panel(p, view, v, tr(lang, row.label()), &rows, index, self.first, open);
        if open {
            self.options.set(Some([list[0], list[1], list[2], rows.len() as f32 * OPTION_H]));
        }
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self, lang: Lang) -> String {
        let columns = self.columns();
        let rows: Vec<String> = columns
            .iter()
            .enumerate()
            .flat_map(|(c, rows)| {
                rows.iter().enumerate().map(move |(r, row)| {
                    let value = match (self.switch(*row), self.value(*row, lang)) {
                        (Some(on), _) => on.to_string(),
                        (None, Some(v)) => serde_json::to_string(&v).unwrap_or_default(),
                        _ => "null".to_owned(),
                    };
                    format!("{{\"col\":{c},\"row\":{r},\"name\":\"{}\",\"value\":{value}}}", row.name())
                })
            })
            .collect();
        let dropdown = match self.dropdown {
            Some((row, i)) => {
                format!("{{\"row\":\"{}\",\"index\":{i},\"options\":{}}}", row.name(), self.options(row, lang).len())
            }
            None => "null".to_owned(),
        };
        let report = self.report.as_ref().map_or("null".to_owned(), |(id, how)| {
            format!("{{\"id\":\"{id}\",\"state\":\"{}\"}}", format!("{how:?}").to_lowercase())
        });
        format!(
            "{{\"role\":\"settings\",\"report\":{report},\"loading\":{},\"device\":{},\"saving\":{},\"status\":{},\"focus\":\"{}\",\"col\":{},\"row\":{},\"dropdown\":{dropdown},\"rows\":[{}]}}",
            self.loading,
            self.device.is_some(),
            self.saving,
            self.status.map_or("null".to_owned(), |s| format!("\"{s}\"")),
            self.focused().name(),
            self.col,
            self.row,
            rows.join(",")
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn device() -> Device {
        Device {
            id: 42,
            server_location: vec![
                Choice { id: 7, label: "Германия".into(), selected: true },
                Choice { id: 8, label: "Нидерланды".into(), selected: false },
            ],
            streaming_type: vec![Choice { id: 1, label: "HLS".into(), selected: false }],
            toggles: [false, true, false, true, false],
        }
    }

    #[test]
    fn toggles_save_at_once_and_lists_choose() {
        let mut s = SettingsPage::default();
        s.opened(0.0);
        assert_eq!(s.wanted.drain(..).map(|w| w.1).collect::<Vec<_>>(), [Ticket::SettingsDevice]);
        s.answer(&Ticket::SettingsDevice, &Ok(Arc::new(Data::Device(device()))), 0.0);
        let lang = Lang::Ru;
        // Below the app's own part.
        assert_eq!(s.focused(), Row::Quality);
        for _ in 0..s.columns()[0].len() {
            s.press(Button::Down, (1920.0, 1080.0), lang, 0.0);
        }
        assert_eq!(s.focused(), Row::Toggle(0));
        s.press(Button::Ok, (1920.0, 1080.0), lang, 0.0);
        assert!(s.device.as_ref().unwrap().toggles[0]);
        let (call, ticket) = s.wanted.pop().unwrap();
        assert_eq!(call, Call::DeviceSettings(42, r#"{"support4k":1}"#.into()));
        assert_eq!(ticket, Ticket::SettingsSave { recommended: false });
        assert_eq!(s.saving, 1);
        s.answer(&ticket, &Ok(Arc::new(Data::Done)), 0.0);
        assert_eq!(s.saving, 0);
        // The server list: Down to it, OK opens it on the chosen line.
        for _ in 0..5 {
            s.press(Button::Down, (1920.0, 1080.0), lang, 0.0);
        }
        assert_eq!(s.focused(), Row::Server);
        s.press(Button::Ok, (1920.0, 1080.0), lang, 0.0);
        assert_eq!(s.dropdown, Some((Row::Server, 0)));
        s.press(Button::Down, (1920.0, 1080.0), lang, 0.0);
        s.press(Button::Down, (1920.0, 1080.0), lang, 0.0);
        s.press(Button::Ok, (1920.0, 1080.0), lang, 0.0);
        assert_eq!(s.dropdown, None);
        assert_eq!(s.wanted.pop().unwrap().0, Call::DeviceSettings(42, r#"{"serverLocation":8}"#.into()));
        assert_eq!(s.value(Row::Server, lang).as_deref(), Some("Нидерланды"));
        assert!(s.scroll.target() > 0.0, "the list follows the focus");
        // The app's own part stands above.
        for _ in 0..s.columns()[0].len() + 2 {
            s.press(Button::Up, (1920.0, 1080.0), lang, 0.0);
        }
        assert_eq!(s.focused(), Row::Pin);
        assert_eq!(s.press(Button::Ok, (1920.0, 1080.0), lang, 0.0), PageOut::Settings);
        assert!(s.local.pin_menu);
        s.press(Button::Down, (1920.0, 1080.0), lang, 0.0);
        s.press(Button::Ok, (1920.0, 1080.0), lang, 0.0);
        // The list opens on the language in use; Back closes it unchanged.
        assert_eq!(s.dropdown, Some((Row::Language, 1)));
        s.press(Button::Back, (1920.0, 1080.0), lang, 0.0);
        assert_eq!((s.dropdown, s.local.language.as_deref()), (None, None));
        s.press(Button::Ok, (1920.0, 1080.0), lang, 0.0);
        s.press(Button::Down, (1920.0, 1080.0), lang, 0.0);
        assert_eq!(s.press(Button::Ok, (1920.0, 1080.0), lang, 0.0), PageOut::Settings);
        assert_eq!(s.local.language.as_deref(), Some("uk"));
        for _ in 0..4 {
            s.press(Button::Up, (1920.0, 1080.0), lang, 0.0);
        }
        s.press(Button::Ok, (1920.0, 1080.0), lang, 0.0);
        s.press(Button::Down, (1920.0, 1080.0), lang, 0.0);
        s.press(Button::Down, (1920.0, 1080.0), lang, 0.0);
        s.press(Button::Ok, (1920.0, 1080.0), lang, 0.0);
        assert_eq!(s.local.quality.as_deref(), Some("1080p"));
        assert_eq!((s.press(Button::Left, (1920.0, 1080.0), lang, 0.0), s.scroll.target()), (PageOut::Menu, 0.0));
    }

    /// The app's own settings do not wait for KinoPub.
    #[test]
    fn the_app_s_own_settings_are_there_at_once() {
        let mut s = SettingsPage::default();
        let view = (1920.0, 1080.0);
        s.opened(0.0);
        assert!(s.loading);
        for _ in 0..9 {
            s.press(Button::Down, view, Lang::Ru, 0.0);
        }
        if cfg!(feature = "mirror-plus") {
            assert_eq!(s.focused(), Row::Mirror);
            assert_eq!(s.press(Button::Ok, view, Lang::Ru, 0.0), PageOut::Mirror);
            s.press(Button::Up, view, Lang::Ru, 0.0);
        }
        assert_eq!(s.focused(), Row::Report);
        for _ in 0..4 {
            s.press(Button::Up, view, Lang::Ru, 0.0);
        }
        assert_eq!(s.press(Button::Ok, view, Lang::Ru, 0.0), PageOut::Settings);
        assert!(!s.local.show_continue);
        // KinoPub's come below; the focus stays.
        s.answer(&Ticket::SettingsDevice, &Ok(Arc::new(Data::Device(device()))), 0.0);
        assert_eq!(s.focused(), Row::Continue);
    }

    /// A newer version comes first on the page, without taking the focus away
    /// from what the viewer is at.
    #[test]
    fn a_newer_version_is_the_first_line() {
        let view = (1920.0, 1080.0);
        let mut s = SettingsPage::default();
        s.opened(0.0);
        s.press(Button::Down, view, Lang::Ru, 0.0);
        assert_eq!(s.focused(), Row::Player);
        s.set_newer(Some("0.7.9".into()));
        assert_eq!((s.focused(), s.row), (Row::Player, 2));
        s.set_newer(Some("0.8.0".into()));
        assert_eq!((s.focused(), s.row), (Row::Player, 2));
        // Opened again, the page begins with it.
        let mut s = s.anew();
        s.opened(0.0);
        assert_eq!((s.focused(), s.value(Row::Update, Lang::Ru).as_deref()), (Row::Update, Some("0.8.0")));
        assert_eq!(s.press(Button::Ok, view, Lang::Ru, 0.0), PageOut::Update);
        // Whoever does not want to know has it no more.
        for _ in 0..6 {
            s.press(Button::Down, view, Lang::Ru, 0.0);
        }
        assert_eq!((s.focused(), s.switch(Row::Newer)), (Row::Newer, Some(!cfg!(feature = "mirror-plus"))));
        assert_eq!(s.press(Button::Ok, view, Lang::Ru, 0.0), PageOut::Settings);
        assert_eq!(s.local.tell_newer, cfg!(feature = "mirror-plus"));
        s.set_newer(None);
        assert_eq!((s.focused(), s.columns()[0][0]), (Row::Newer, Row::Quality));
    }

    #[test]
    fn crashes_are_told_of_unless_switched_off_and_a_report_by_hand() {
        let view = (1920.0, 1080.0);
        let last = |s: &mut SettingsPage| {
            for _ in 0..9 {
                s.press(Button::Down, view, Lang::Ru, 0.0);
            }
        };
        // A build that has nowhere to tell of them has no switch.
        let mut s = SettingsPage { loading: true, ..SettingsPage::default() };
        assert!(!s.columns()[0].contains(&Row::Crashes));
        s.can_tell = true;
        last(&mut s);
        if cfg!(feature = "mirror-plus") {
            s.press(Button::Up, view, Lang::Ru, 0.0);
        }
        assert_eq!(s.focused(), Row::Report);
        assert_eq!(s.press(Button::Ok, view, Lang::Ru, 0.0), PageOut::Report);
        // One at a time; its number shows once it has gone.
        s.report = Some(("7K2M9Q".into(), Sending::Going));
        assert_eq!(s.press(Button::Ok, view, Lang::Ru, 0.0), PageOut::None);
        assert_eq!(s.value(Row::Report, Lang::Ru), None);
        s.report = Some(("7K2M9Q".into(), Sending::Sent));
        assert_eq!(s.value(Row::Report, Lang::Ru).as_deref(), Some("7K2M9Q"));
        assert_eq!(s.press(Button::Ok, view, Lang::Ru, 0.0), PageOut::Report);
        s.press(Button::Up, view, Lang::Ru, 0.0);
        assert_eq!((s.focused(), s.switch(Row::Crashes)), (Row::Crashes, Some(!cfg!(feature = "mirror-plus"))));
        assert_eq!(s.press(Button::Ok, view, Lang::Ru, 0.0), PageOut::Settings);
        assert_eq!(s.local.tell_crashes, cfg!(feature = "mirror-plus"));
        // Opened again, the number is still there.
        let s = s.anew();
        assert!(
            s.can_tell && s.local.tell_crashes == cfg!(feature = "mirror-plus") && s.report.is_some() && s.row == 0
        );
    }

    #[test]
    fn recommended_saves_then_reads_again() {
        let mut s = SettingsPage::default();
        s.answer(&Ticket::SettingsDevice, &Ok(Arc::new(Data::Device(device()))), 0.0);
        s.col = 1;
        s.row = 7;
        assert_eq!(s.focused(), Row::Recommended);
        s.press(Button::Ok, (1920.0, 1080.0), Lang::Ru, 0.0);
        assert_eq!(s.wanted.pop().unwrap(), (Call::Device, Ticket::SettingsRecommend));
        assert_eq!(s.saving, 1);
        s.answer(&Ticket::SettingsRecommend, &Ok(Arc::new(Data::Device(device()))), 0.0);
        let (call, ticket) = s.wanted.pop().unwrap();
        let Call::DeviceSettings(42, json) = call else { panic!("{call:?}") };
        let sent: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!((sent["serverLocation"].as_u64(), sent["streamingType"].as_u64()), (None, Some(1)));
        s.answer(&ticket, &Ok(Arc::new(Data::Done)), 0.0);
        assert_eq!(s.wanted.pop().unwrap(), (Call::Device, Ticket::SettingsDevice));
        assert_eq!((s.saving, s.status), (1, None));
        s.answer(&Ticket::SettingsDevice, &Ok(Arc::new(Data::Device(device()))), 0.0);
        assert_eq!((s.saving, s.status), (0, Some("recommendedSettingsApplied")));
    }
}
