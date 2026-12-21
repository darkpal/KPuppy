//! Settings (SettingsScreen.tsx): two columns. «Playback» holds the
//! device's settings on the KinoPub server (4K, HEVC, HDR, SSL, mixed
//! playlists, the server and the stream type, saved at once) and «Apply
//! recommended settings»; «Application» holds this app's own (default
//! quality, player, «Continue watching» on the home screen, the menu kept
//! open, the language), kept in `settings.json`.

use std::cell::RefCell;
use std::path::PathBuf;

use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::MENU_W;
use crate::browse_ui::{CARD_BG, MUTED, Painter, RED, WHITE};
use crate::details::{self, Choice, Device, TOGGLES};
use crate::gfx::Color;
use crate::i18n::{Lang, tr};
use crate::icons::Icon;
use crate::input::Button;
use crate::pages::{PageOut, spinner};
use crate::settings::{Local, QUALITIES};
use crate::text::{BOLD, REGULAR};
use crate::theme;

const PAD_X: f32 = 24.0;
const ITEM_H: f32 = 20.0 + 28.0 + 20.0 + 4.0;
const ITEM_GAP: f32 = 8.0;
const OPTION_H: f32 = 56.0;
const LANGUAGES: [&str; 4] = ["English", "Русский", "Українська", "Deutsch"];
const QUALITY_KEYS: [&str; 5] = ["qualityAuto", "quality4k", "quality1080p", "quality720p", "quality480p"];
const TOGGLE_KEYS: [&str; 5] = ["support4k", "supportHevc", "supportHdr", "supportSsl", "mixedPlaylist"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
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
}

impl Row {
    fn label(self) -> &'static str {
        match self {
            Row::Toggle(i) => TOGGLE_KEYS[i],
            Row::Server => "server",
            Row::Streaming => "streaming",
            Row::Recommended => "applyRecommendedSettings",
            Row::Quality => "quality",
            Row::Player => "player",
            Row::Continue => "showContinueWatching",
            Row::Pin => "pinSideMenu",
            Row::Language => "language",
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
    /// «Recommended settings applied».
    pub status: Option<&'static str>,
    pub col: usize,
    pub row: usize,
    /// The open list and its highlighted line.
    pub dropdown: Option<(Row, usize)>,
    pub wanted: Vec<(Call, Ticket)>,
    boxes: RefCell<Vec<(usize, usize, [f32; 4])>>,
    options: RefCell<Vec<[f32; 4]>>,
}

impl SettingsPage {
    pub fn opened(&mut self, _now: f64) {
        if !self.loaded && !self.loading {
            self.loading = true;
            self.wanted.push((Call::Device, Ticket::SettingsDevice));
        }
    }

    fn columns(&self) -> [Vec<Row>; 2] {
        let mut client: Vec<Row> = (0..TOGGLES.len()).map(Row::Toggle).collect();
        if self.device.as_ref().is_some_and(|d| !d.server_location.is_empty()) {
            client.push(Row::Server);
        }
        if self.device.as_ref().is_some_and(|d| !d.streaming_type.is_empty()) {
            client.push(Row::Streaming);
        }
        client.push(Row::Recommended);
        [client, vec![Row::Quality, Row::Player, Row::Continue, Row::Pin, Row::Language]]
    }

    pub fn focused(&self) -> Row {
        let columns = self.columns();
        let col = &columns[self.col.min(1)];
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

    fn save_local(&mut self) -> PageOut {
        self.local.save(self.dir.as_ref());
        PageOut::Settings
    }

    fn save_device(&mut self, settings: serde_json::Value, recommended: bool) {
        let Some(id) = self.device.as_ref().map(|d| d.id) else { return };
        self.saving += 1;
        self.wanted.push((Call::DeviceSettings(id, settings.to_string()), Ticket::SettingsSave { recommended }));
    }

    pub fn press(&mut self, b: Button, _view: (f32, f32), lang: Lang, _now: f64) -> PageOut {
        if self.loading {
            return if matches!(b, Button::Left | Button::Back) { PageOut::Menu } else { PageOut::None };
        }
        if let Some((row, index)) = self.dropdown {
            let count = self.options(row, lang).len();
            match b {
                Button::Up => self.dropdown = Some((row, index.saturating_sub(1))),
                Button::Down => self.dropdown = Some((row, (index + 1).min(count.saturating_sub(1)))),
                Button::Ok => return self.choose(row, index),
                Button::Back => self.dropdown = None,
                _ => {}
            }
            return PageOut::None;
        }
        let columns = self.columns();
        let len = columns[self.col].len();
        match b {
            Button::Left if self.col > 0 => {
                self.col -= 1;
                self.row = self.row.min(columns[self.col].len() - 1);
            }
            Button::Left | Button::Back => return PageOut::Menu,
            Button::Right if self.col == 0 => {
                self.col = 1;
                self.row = self.row.min(columns[1].len() - 1);
            }
            Button::Up => self.row = self.row.saturating_sub(1),
            Button::Down => self.row = (self.row + 1).min(len - 1),
            Button::Ok => return self.activate(self.focused(), lang),
            _ => {}
        }
        PageOut::None
    }

    fn activate(&mut self, row: Row, lang: Lang) -> PageOut {
        match row {
            Row::Recommended => {
                self.saving += 1;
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
                    self.save_device(details::preferred_settings(d), true);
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
        Vec::new()
    }

    fn clamp(&mut self) {
        let columns = self.columns();
        self.col = self.col.min(1);
        self.row = self.row.min(columns[self.col].len() - 1);
    }

    pub fn pointer(&mut self, x: f32, y: f32, _now: f64) -> bool {
        let inside = |r: &[f32; 4]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
        if let Some((row, _)) = self.dropdown {
            let hit = self.options.borrow().iter().position(inside);
            if let Some(i) = hit {
                self.dropdown = Some((row, i));
            }
            return hit.is_some();
        }
        let hit = self.boxes.borrow().iter().find(|(_, _, r)| inside(r)).map(|(c, r, _)| (*c, *r));
        if let Some((c, r)) = hit {
            self.col = c;
            self.row = r;
        }
        hit.is_some()
    }

    fn value(&self, row: Row, lang: Lang) -> Option<String> {
        match row {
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
            _ => None,
        }
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        let left = MENU_W + PAD_X;
        let top = 30.0 + p.top_inset;
        p.text_box(BOLD, 40.0, 47.0, left, top, tr(lang, "settings"), WHITE, view.0 - left - 300.0);
        if self.loading {
            spinner(p, view, view.1 / 2.0);
            return;
        }
        let note = if self.saving > 0 { Some(tr(lang, "saving")) } else { self.status.map(|k| tr(lang, k)) };
        if let Some(note) = note {
            let w = p.measure(REGULAR, 18.0, note);
            p.text_box(REGULAR, 18.0, 21.0, view.0 - PAD_X - w, top, note, MUTED, w + 2.0);
        }
        let columns = self.columns();
        let width = view.0 - left - PAD_X;
        let col_w = (width - 24.0) / 2.0;
        let mut boxes = Vec::new();
        for (c, rows) in columns.iter().enumerate() {
            let x = left + c as f32 * (col_w + 24.0);
            let mut y = top + 47.0 + 32.0;
            let heading = tr(lang, if c == 0 { "clientSettings" } else { "localSettings" }).to_uppercase();
            p.text_box(BOLD, 20.0, 23.5, x + 4.0, y, &heading, MUTED, col_w - 4.0);
            y += 23.5 + 16.0;
            for (r, row) in rows.iter().enumerate() {
                let focused = has_focus && self.dropdown.is_none() && self.col == c && self.row == r
                    || self.dropdown.is_some_and(|(open, _)| open == *row);
                self.draw_item(p, *row, x, y, col_w, focused && has_focus);
                boxes.push((c, r, [x, y, col_w, ITEM_H]));
                y += ITEM_H + ITEM_GAP;
            }
        }
        *self.boxes.borrow_mut() = boxes;
        if let Some((row, index)) = self.dropdown {
            self.draw_dropdown(p, view, row, index);
        } else {
            self.options.borrow_mut().clear();
        }
    }

    fn draw_item(&self, p: &mut Painter, row: Row, x: f32, y: f32, w: f32, focused: bool) {
        let lang = p.lang;
        if focused {
            p.bordered(x, y, w, ITEM_H, 6.0, 2.0, RED, theme::RAISED);
        } else {
            p.round_rect(x, y, w, ITEM_H, 6.0, CARD_BG);
        }
        let (ix, iw) = (x + 2.0 + 24.0, w - 4.0 - 48.0);
        let label = tr(lang, row.label());
        let right = x + w - 2.0 - 24.0;
        let mid = y + ITEM_H / 2.0;
        // The value on the right, then the label in the room left.
        let mut used = 0.0;
        if let Some(on) = self.switch(row) {
            let text = tr(lang, if on { "on" } else { "off" });
            let tw = p.measure(REGULAR, 18.0, text).max(36.0);
            let tx = right - tw;
            p.text_box(REGULAR, 18.0, 21.0, tx, mid - 10.5, text, MUTED, tw + 2.0);
            let track_x = tx - 12.0 - 48.0;
            // Scheme A: a switch that is on is green (in use), not red.
            p.round_rect(track_x, mid - 14.0, 48.0, 28.0, 14.0, if on { theme::POSITIVE } else { theme::RAISED_HI });
            let thumb_x = track_x + 2.0 + if on { 20.0 } else { 0.0 };
            p.round_rect(thumb_x, mid - 12.0, 24.0, 24.0, 12.0, WHITE);
            used = right - track_x + 16.0;
        } else if let Some(value) = self.value(row, lang) {
            let arrow_x = right - 14.0;
            p.icon(Icon::Play, arrow_x, mid - 7.0, 14.0, theme::TEXT_3);
            let max = (iw * 0.55).max(80.0);
            let vw = p.measure(REGULAR, 20.0, &value).min(max);
            let vx = arrow_x - 12.0 - vw;
            p.text_box(REGULAR, 20.0, 23.5, vx, mid - 11.75, &value, MUTED, vw + 1.0);
            used = right - vx + 16.0;
        } else if row == Row::Recommended {
            p.icon(Icon::Play, right - 14.0, mid - 7.0, 14.0, theme::TEXT_3);
            used = 30.0;
        }
        p.text_box(REGULAR, 24.0, 28.0, ix, mid - 14.0, label, WHITE, (iw - used).max(40.0));
    }

    fn draw_dropdown(&self, p: &mut Painter, view: (f32, f32), row: Row, index: usize) {
        let lang = p.lang;
        let options = self.options(row, lang);
        let check = 22.0;
        let widest = options.iter().map(|(l, _)| p.measure(REGULAR, 20.0, l)).fold(0.0, f32::max);
        let w = (widest + 16.0 + check + 48.0 + 4.0).max(300.0).min(view.0 - 80.0);
        let list_h = options.len() as f32 * OPTION_H + 16.0;
        let h = list_h.min(400.0) + 4.0;
        let (x, y) = ((view.0 - w) / 2.0, (view.1 - h) / 2.0);
        p.gfx.shadow(p.px(x), p.px(y + 8.0), p.px(w), p.px(h), p.px(32.0), Color([0, 0, 0, 204]));
        p.bordered(x, y, w, h, 10.0, 2.0, RED, CARD_BG);
        // A long list scrolls with its highlighted line.
        let room = h - 4.0 - 16.0;
        let scroll = ((index as f32 + 1.0) * OPTION_H - room).max(0.0);
        p.clip(x + 2.0, y + 2.0, w - 4.0, h - 4.0);
        let mut boxes = Vec::new();
        for (i, (label, selected)) in options.iter().enumerate() {
            let oy = y + 2.0 + 8.0 + i as f32 * OPTION_H - scroll;
            let focused = i == index;
            if focused {
                p.rect(x + 2.0, oy, w - 4.0, OPTION_H, RED);
            }
            let colour = if *selected && !focused { RED } else { WHITE };
            p.text_box(REGULAR, 20.0, OPTION_H, x + 2.0 + 24.0, oy, label, colour, w - 4.0 - 48.0 - check);
            if *selected {
                p.icon(Icon::Check, x + w - 2.0 - 24.0 - check, oy + (OPTION_H - check) / 2.0, check, colour);
            }
            boxes.push([x + 2.0, oy, w - 4.0, OPTION_H]);
        }
        p.unclip();
        *self.options.borrow_mut() = boxes;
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
        format!(
            "{{\"role\":\"settings\",\"loading\":{},\"device\":{},\"saving\":{},\"status\":{},\"focus\":\"{}\",\"col\":{},\"row\":{},\"dropdown\":{dropdown},\"rows\":[{}]}}",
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
        // The app's own column: Right keeps the row where it can.
        s.press(Button::Right, (1920.0, 1080.0), lang, 0.0);
        assert_eq!(s.focused(), Row::Language);
        s.press(Button::Up, (1920.0, 1080.0), lang, 0.0);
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
        assert_eq!(s.press(Button::Left, (1920.0, 1080.0), lang, 0.0), PageOut::None);
        assert_eq!(s.press(Button::Left, (1920.0, 1080.0), lang, 0.0), PageOut::Menu);
    }

    #[test]
    fn recommended_saves_then_reads_again() {
        let mut s = SettingsPage::default();
        s.answer(&Ticket::SettingsDevice, &Ok(Arc::new(Data::Device(device()))), 0.0);
        s.col = 0;
        s.row = 7;
        assert_eq!(s.focused(), Row::Recommended);
        s.press(Button::Ok, (1920.0, 1080.0), Lang::Ru, 0.0);
        assert_eq!(s.wanted.pop().unwrap(), (Call::Device, Ticket::SettingsRecommend));
        assert_eq!(s.saving, 1);
        s.answer(&Ticket::SettingsRecommend, &Ok(Arc::new(Data::Device(device()))), 0.0);
        let (call, ticket) = s.wanted.pop().unwrap();
        let Call::DeviceSettings(42, json) = call else { panic!("{call:?}") };
        let sent: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!((sent["serverLocation"].as_u64(), sent["streamingType"].as_u64()), (Some(8), Some(1)));
        s.answer(&ticket, &Ok(Arc::new(Data::Done)), 0.0);
        assert_eq!(s.wanted.pop().unwrap(), (Call::Device, Ticket::SettingsDevice));
        assert_eq!((s.saving, s.status), (1, None));
        s.answer(&Ticket::SettingsDevice, &Ok(Arc::new(Data::Device(device()))), 0.0);
        assert_eq!((s.saving, s.status), (0, Some("recommendedSettingsApplied")));
    }
}
