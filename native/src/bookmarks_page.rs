//! Bookmarks (BookmarksScreen.tsx): the folders as tiles of three posters
//! with their counts, and «New folder»; a folder's titles in a grid. Red
//! deletes a folder (after asking) or takes a title out of the folder; a
//! new folder's name is typed on the on-screen keyboard.

use std::cell::{Cell, RefCell};

use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::MenuId;
use crate::browse_ui::{Painter, WHITE};
use crate::cardgrid::{self, CardGrid, Key};
use crate::covers::{self, Covers, Seen, Step, Tile, Unfold};
use crate::details::Folder;
use crate::gfx::Color;
use crate::i18n::{self, tr};
use crate::images::Images;
use crate::input::Button;
use crate::keyboard::{KeyOut, Keyboard};
use crate::look::{self, Label, alpha};
use crate::motion::{FADE, Key as MotionKey, LAYER};
use crate::pages::{PageOut, UNDER_TITLE, empty_note, heading, hint_line, inside, layer, outside, retry_note, spinner};
use crate::text::REGULAR;
use crate::theme;
use crate::voice::{Ears, Heard, Hearing, Listener};

/// Where the dialog was drawn last, for the pointer: its box, its keyboard,
/// and what can be chosen, by the focus it takes.
#[derive(Default)]
struct DialogAt {
    whole: Option<[f32; 4]>,
    keys: Option<(f32, f32)>,
    places: Vec<(usize, [f32; 4])>,
}

fn over(r: &[f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    /// A new folder: the name field (0), Cancel (1), OK (2); the keyboard
    /// while the name is typed.
    Create { focus: usize, keyboard: Option<Keyboard>, name: String },
    /// Deleting the focused folder: Cancel (0), Delete (1).
    Delete { focus: usize },
}

#[derive(Default)]
pub struct BookmarksPage {
    pub folders: Vec<Folder>,
    /// The tiles; `folders.len()` is «New folder».
    pub covers: Covers,
    pub loading: bool,
    pub failed: bool,
    /// The open folder and its titles.
    pub open: Option<Folder>,
    /// The one closed last, while it goes back into its tile.
    closed: Option<Folder>,
    pub grid: CardGrid,
    page: u32,
    pub dialog: Option<Dialog>,
    dialog_at: RefCell<DialogAt>,
    /// The dialog as drawn last, with its text: it fades when closed.
    dialog_was: RefCell<Option<(Dialog, String)>>,
    busy: bool,
    /// The app's language: the new folder's name and the keyboard.
    pub lang: crate::i18n::Lang,
    /// The new folder's name is being spoken, and what the app is asked for.
    pub hearing: Option<Hearing>,
    ears: Option<Ears>,
    pub wanted: Vec<(Call, Ticket)>,
    top: Cell<f32>,
}

impl BookmarksPage {
    /// Whether a folder's name is being typed (where the TV's keyboard types).
    pub fn wants_text(&self) -> bool {
        matches!(self.dialog, Some(Dialog::Create { keyboard: Some(_), .. }))
    }

    /// Text from the TV's keyboard, typed or spoken.
    pub fn typed(&mut self, text: &str) {
        if let Some(Dialog::Create { keyboard: Some(k), name, .. }) = &mut self.dialog
            && k.insert(text)
        {
            *name = k.text.clone();
        }
    }

    pub fn opened(&mut self, _now: f64) {
        // As the web screen does on each visit: the counts may have changed.
        self.loading = self.folders.is_empty();
        self.failed = false;
        self.wanted.push((Call::Folders, Ticket::Folders));
        if let Some(f) = &self.open {
            let folder = f.id;
            self.wanted.push((Call::BookmarkItems { folder, page: 1 }, Ticket::BookmarkItems { folder, page: 1 }));
        }
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, _now: f64) -> Vec<PageOut> {
        let mut out = Vec::new();
        match ticket {
            Ticket::Folders => match answer.as_deref() {
                Ok(Data::Folders(f)) => {
                    self.folders = f.clone();
                    self.covers.index = self.covers.index.min(self.folders.len());
                    self.loading = false;
                }
                _ => {
                    self.loading = false;
                    self.failed = self.folders.is_empty();
                }
            },
            Ticket::BookmarkItems { folder, page } if self.open.as_ref().is_none_or(|f| f.id != *folder) => {
                // For its tile.
                match answer.as_deref() {
                    Ok(Data::Page(p)) if *page <= 1 => self.covers.set(*folder, &p.items),
                    Ok(_) => {}
                    Err(_) => self.covers.failed(*folder),
                }
            }
            Ticket::BookmarkItems { folder, page } => match answer.as_deref() {
                Ok(Data::Page(p)) => {
                    if *page <= 1 {
                        self.covers.set(*folder, &p.items);
                        self.grid.set(p.items.clone(), vec![]);
                        self.grid.loading_more = false;
                    } else {
                        self.grid.append(p.items.clone(), vec![]);
                    }
                    self.grid.has_more = *page < p.pagination.total;
                    self.page = *page;
                }
                _ => {
                    self.grid.loading = false;
                    self.grid.loading_more = false;
                    self.grid.failed = self.grid.is_empty();
                }
            },
            Ticket::CreateFolder => {
                self.busy = false;
                match answer.as_deref() {
                    Ok(Data::Folder(f)) => {
                        self.folders.push(f.clone());
                        self.dialog = None;
                    }
                    _ => out.push(PageOut::Toast("errorLoading".into())),
                }
            }
            Ticket::RemoveFolder { folder } => {
                self.busy = false;
                if answer.is_ok() {
                    self.folders.retain(|f| f.id != *folder);
                    self.covers.index = self.covers.index.min(self.folders.len().saturating_sub(1));
                    self.dialog = None;
                } else {
                    out.push(PageOut::Toast("errorLoading".into()));
                }
            }
            Ticket::Bookmark { item, folder, add: false } if self.open.as_ref().is_some_and(|f| f.id == *folder) => {
                self.busy = false;
                if answer.is_ok() {
                    self.grid.remove(*item);
                    self.covers.set(*folder, &self.grid.items);
                    for f in self.folders.iter_mut().chain(&mut self.open).filter(|f| f.id == *folder) {
                        f.count = f.count.saturating_sub(1);
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// The posters of the tiles in sight.
    pub fn want_covers(&mut self) {
        for folder in self.covers.ask() {
            self.wanted.push((Call::BookmarkItems { folder, page: 1 }, Ticket::BookmarkItems { folder, page: 1 }));
        }
    }

    pub fn tint(&self, images: &Images) -> Option<([u8; 3], f32)> {
        if self.open.is_some() {
            return Some((images.tone(self.grid.focused()?.id)?, self.grid.focus_x()));
        }
        self.covers.tint(self.folders.get(self.covers.index)?.id, images)
    }

    fn open_folder(&mut self, folder: Folder) {
        self.grid.clear();
        self.grid.preview(self.covers.fan(folder.id));
        let id = folder.id;
        self.open = Some(folder);
        self.page = 1;
        self.wanted.push((Call::BookmarkItems { folder: id, page: 1 }, Ticket::BookmarkItems { folder: id, page: 1 }));
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        if let Some(d) = self.dialog.take() {
            self.dialog = self.press_dialog(d, b, view);
            return PageOut::None;
        }
        if self.open.is_some() {
            return self.press_items(b, view, now);
        }
        if self.loading {
            return crate::pages::leave(b);
        }
        if self.failed {
            return match b {
                Button::Ok => {
                    self.opened(now);
                    PageOut::None
                }
                _ => crate::pages::leave(b),
            };
        }
        let (columns, ..) = covers::layout(view.0);
        let index = self.covers.index;
        match b {
            Button::Back => return PageOut::Menu,
            Button::Ok => match self.folders.get(index) {
                Some(f) => self.open_folder(f.clone()),
                None => {
                    let name = tr(self.lang, "newFolderName").to_owned();
                    self.dialog = Some(Dialog::Create { focus: 0, keyboard: None, name });
                }
            },
            Button::Red if index < self.folders.len() => self.dialog = Some(Dialog::Delete { focus: 1 }),
            _ => match self.covers.press(b, self.folders.len() + 1, columns, now) {
                Step::LeftEdge => return PageOut::Menu,
                Step::TopEdge => return PageOut::Tabs,
                _ => {}
            },
        }
        self.covers.follow(self.folders.len() + 1, view, now);
        PageOut::None
    }

    fn press_dialog(&mut self, d: Dialog, b: Button, _view: (f32, f32)) -> Option<Dialog> {
        if self.hearing.is_some() {
            // Whichever key: enough heard.
            self.stop();
            return Some(d);
        }
        match d {
            Dialog::Create { focus, keyboard: Some(mut k), name } => match k.press(b) {
                KeyOut::Done | KeyOut::Down => Some(Dialog::Create { focus: 2, keyboard: None, name: k.text }),
                KeyOut::Up | KeyOut::Left => Some(Dialog::Create { focus, keyboard: Some(k), name }),
                KeyOut::System => {
                    self.hearing = Some(Hearing::default());
                    self.ears = Some(Ears::Listen);
                    Some(Dialog::Create { focus, keyboard: Some(k), name })
                }
                _ => {
                    let name = k.text.clone();
                    Some(Dialog::Create { focus, keyboard: Some(k), name })
                }
            },
            Dialog::Create { focus, keyboard: None, name } => match b {
                Button::Back => None,
                Button::Left => Some(Dialog::Create { focus: focus.saturating_sub(1), keyboard: None, name }),
                Button::Right => Some(Dialog::Create { focus: (focus + 1).min(2), keyboard: None, name }),
                Button::Ok if focus == 0 => {
                    let k = Keyboard::new(self.lang, &name, 60);
                    Some(Dialog::Create { focus, keyboard: Some(k), name })
                }
                Button::Ok if focus == 1 => None,
                Button::Ok => {
                    let title = name.trim().to_owned();
                    if !title.is_empty() && !self.busy {
                        self.busy = true;
                        self.wanted.push((Call::CreateFolder(title), Ticket::CreateFolder));
                    }
                    Some(Dialog::Create { focus, keyboard: None, name })
                }
                _ => Some(Dialog::Create { focus, keyboard: None, name }),
            },
            Dialog::Delete { focus } => match b {
                Button::Back => None,
                Button::Left => Some(Dialog::Delete { focus: 0 }),
                Button::Right => Some(Dialog::Delete { focus: 1 }),
                Button::Ok if focus == 0 => None,
                Button::Ok => {
                    if let Some(f) = self.folders.get(self.covers.index)
                        && !self.busy
                    {
                        self.busy = true;
                        let folder = f.id;
                        self.wanted.push((Call::RemoveFolder(folder), Ticket::RemoveFolder { folder }));
                    }
                    Some(Dialog::Delete { focus })
                }
                _ => Some(Dialog::Delete { focus }),
            },
        }
    }

    fn press_items(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        let (columns, style) = cardgrid::layout(view.0, false);
        let view_h = cardgrid::bottom(view.1) - self.top.get();
        let rows = (view_h / style.height()).round().max(1.0) as usize;
        match b {
            Button::Back => {
                self.closed = self.open.take();
                return PageOut::None;
            }
            Button::Red => {
                if let (Some(item), Some(f)) = (self.grid.focused(), &self.open)
                    && !self.busy
                {
                    self.busy = true;
                    let (item, folder) = (item.id, f.id);
                    self.wanted.push((
                        Call::Bookmark { item, folder, add: false },
                        Ticket::Bookmark { item, folder, add: false },
                    ));
                }
                return PageOut::None;
            }
            _ => {}
        }
        match self.grid.press(b, columns, rows, now) {
            Key::LeftEdge => return PageOut::Menu,
            Key::Open(i) => return PageOut::Open(Box::new(self.grid.items[i].clone())),
            _ => {}
        }
        self.grid.follow(view.0, view_h, now);
        if self.grid.wants_more(columns)
            && let Some(f) = &self.open
        {
            self.grid.loading_more = true;
            let (folder, page) = (f.id, self.page + 1);
            self.wanted.push((Call::BookmarkItems { folder, page }, Ticket::BookmarkItems { folder, page }));
        }
        PageOut::None
    }

    pub fn moving(&self, now: f64) -> bool {
        self.covers.moving(now) || self.grid.scroll.moving(now)
    }

    /// The dialog is open and the point is not on it.
    pub fn beside_dialog(&self, x: f32, y: f32) -> bool {
        self.dialog.is_some() && !self.dialog_at.borrow().whole.is_some_and(|r| over(&r, x, y))
    }

    /// In the dialog: a key of its keyboard, the name, a button.
    fn point_dialog(&mut self, x: f32, y: f32) -> bool {
        let at = self.dialog_at.borrow();
        let hit = at.places.iter().find(|(_, r)| over(r, x, y)).map(|p| p.0);
        match &mut self.dialog {
            Some(Dialog::Create { keyboard: Some(k), .. }) => at.keys.is_some_and(|keys| k.point(x, y, keys)),
            Some(Dialog::Create { focus, .. } | Dialog::Delete { focus }) => {
                *focus = hit.unwrap_or(*focus);
                hit.is_some()
            }
            None => false,
        }
    }

    pub fn pointer(&mut self, x: f32, y: f32) -> bool {
        if self.dialog.is_some() {
            return self.point_dialog(x, y);
        }
        if self.open.is_some() {
            return match self.grid.hit(x, y) {
                Some(pos) => {
                    self.grid.focus(pos);
                    true
                }
                None => false,
            };
        }
        match self.covers.hit(x, y) {
            Some(i) => {
                self.covers.index = i;
                true
            }
            None => false,
        }
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), now: f64) {
        if self.open.is_some() {
            self.grid.wheel(notches, view.0, cardgrid::bottom(view.1) - self.top.get(), now);
        } else {
            self.covers.wheel(notches, self.folders.len() + 1, view, now);
        }
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let now = p.now;
        let has_focus = has_focus && self.dialog.is_none();
        let open = self.open.is_some();
        let v = inside(p, MenuId::Bookmarks, open);
        let shown = self.open.as_ref().or(self.closed.as_ref().filter(|_| v > 0.002));
        // The folder's posters fly between its tile and the grid.
        let away = shown.filter(|f| v != 1.0 && self.grid.begins_with(self.covers.fan(f.id), now)).map(|f| f.id);
        if !open || outside(v) > 0.0 {
            layer(p, outside(v), !open, |p| self.draw_tiles(p, view, has_focus && !open, away));
        }
        if let Some(f) = shown {
            let unfold = Unfold { v, seen: away.map_or(Seen::Nothing, |_| Seen::Tile(self.covers.body())) };
            layer(p, 1.0, open, |p| self.draw_inside(p, f, view, has_focus && open, unfold));
        }
        let asks = if self.dialog.is_some() { 1.0 } else { 0.0 };
        let v = p.motion.to(MotionKey("dialog", 0, 0), asks, FADE).clamp(0.0, 1.0);
        if let Some(d) = &self.dialog {
            let text = match d {
                Dialog::Create { .. } => String::new(),
                Dialog::Delete { .. } => {
                    let name = self.folders.get(self.covers.index).map_or("", |f| f.title.as_str());
                    format!("{} {name}", tr(p.lang, "confirmDelete"))
                }
            };
            *self.dialog_was.borrow_mut() = Some((d.clone(), text));
        }
        if let Some((d, text)) = self.dialog_was.borrow().as_ref().filter(|_| v > 0.004) {
            layer(p, 1.0, self.dialog.is_some(), |p| self.draw_dialog(p, view, d, text, v));
        }
    }

    fn draw_inside(&self, p: &mut Painter, f: &Folder, view: (f32, f32), has_focus: bool, unfold: Unfold) {
        let (lang, now) = (p.lang, p.now);
        let hints = [(1, tr(lang, "takeOutOfFolder"), false)];
        let hints = if self.grid.is_empty() { &[][..] } else { &hints[..] };
        let note = if f.count > 0 { i18n::counted(f.count as u64, i18n::Counted::Films, lang) } else { String::new() };
        let mut top = UNDER_TITLE;
        layer(p, (unfold.v - 0.3) / 0.7, true, |p| top = heading(p, view.0, &f.title, &note, hints));
        if self.open.is_some() {
            self.top.set(top);
        }
        if self.grid.failed {
            layer(p, unfold.v, true, |p| empty_note(p, tr(lang, "errorLoading")));
        } else if !self.grid.loading && self.grid.is_empty() {
            layer(p, unfold.v, true, |p| empty_note(p, tr(lang, "errorNoItems")));
        } else {
            self.grid.unfold.set(Some(unfold).filter(|u| u.v != 1.0));
            self.grid.draw(p, view.0, top, view.1, self.grid.scroll.value(now).round(), has_focus, None, now);
        }
    }

    fn draw_tiles(&self, p: &mut Painter, view: (f32, f32), has_focus: bool, away: Option<u64>) {
        let lang = p.lang;
        if self.loading {
            spinner(p);
        } else if self.failed {
            retry_note(p, has_focus);
        } else {
            let on_folder = self.covers.index < self.folders.len();
            let hints = [(1, tr(lang, "deleteFolder"), false)];
            let top = hint_line(p, if on_folder { &hints } else { &[] });
            let mut tiles: Vec<Tile> = self
                .folders
                .iter()
                .map(|f| Tile { id: f.id, title: &f.title, count: Some(f.count), plus: false })
                .collect();
            tiles.push(Tile { id: u64::MAX, title: tr(lang, "createFolder"), count: None, plus: true });
            self.covers.draw(p, view, top, &tiles, has_focus, away);
        }
    }

    fn draw_dialog(&self, p: &mut Painter, view: (f32, f32), d: &Dialog, text: &str, v: f32) {
        let lang = p.lang;
        p.rect(-600.0, 0.0, view.0 + 700.0, view.1, Color([6, 7, 11, (170.0 * v) as u8]));
        let rise = 24.0 * (1.0 - v);
        let pad = 48.0;
        let (kw, kh) = Keyboard::size();
        let (title, yes, focus, w) = match d {
            Dialog::Create { focus, .. } => (tr(lang, "createFolder"), "OK", focus.checked_sub(1), kw + 2.0 * pad),
            Dialog::Delete { focus } => (tr(lang, "deleteFolder"), tr(lang, "deleteFolder"), Some(*focus), 860.0),
        };
        let lines = p.lines(REGULAR, 28.0, text, w - 2.0 * pad, 3);
        // The box grows for the keyboard, which comes in when there is room.
        let typing = matches!(d, Dialog::Create { keyboard: Some(_), .. });
        let room = p.motion.to(MotionKey("dialog", 1, 0), if typing { 1.0 } else { 0.0 }, LAYER);
        let middle = match d {
            Dialog::Create { .. } => 84.0 + (22.0 + kh) * room,
            Dialog::Delete { .. } => lines.len() as f32 * 42.0,
        };
        let h = pad + 53.0 + 26.0 + middle + 36.0 + 76.0 + pad;
        let (x, y) = ((view.0 - w) / 2.0, (view.1 - h) / 2.0 + rise);
        let mut places = DialogAt { whole: Some([x, y, w, h]), ..DialogAt::default() };
        p.round_rect(x, y, w, h, 18.0, Color([24, 26, 33, (255.0 * v) as u8]));
        let white = alpha(WHITE, v);
        p.text_box(REGULAR, 44.0, 53.0, x + pad, y + pad, title, white, w - 2.0 * pad);
        let mut at = y + pad + 53.0 + 26.0;
        match d {
            Dialog::Create { focus, keyboard, name } => {
                let id = look::name_of("folder-name", 0, 0);
                let on = *focus == 0 && keyboard.is_none();
                let rect = [x + pad, at, w - 2.0 * pad, 84.0];
                let held = look::held(p, id, on).clamp(0.0, 1.0);
                let fill = look::blend(theme::CHIP, theme::RAISED_HI, held);
                p.round_rect(rect[0], rect[1], rect[2], rect[3], theme::BUTTON_RADIUS, alpha(fill, v));
                let ears = if self.hearing.is_some() { 1.0 } else { 0.0 };
                let ears = p.motion.to(MotionKey("dialog", 2, 0), ears, LAYER).clamp(0.0, 1.0);
                if ears > 0.01 {
                    let (on, level) = self.hearing.as_ref().map_or((true, 0.0), |h| (h.on, h.level));
                    let on = p.motion.to(MotionKey("dialog", 3, 0), if on { 1.0 } else { 0.35 }, FADE);
                    let level = p.motion.to(MotionKey("dialog", 4, 0), level, FADE).clamp(0.0, 1.0);
                    look::microphone(p, rect[0] + rect[2] - 50.0, at + 42.0, ears * v, on, level);
                }
                let (text, color) = match &self.hearing {
                    Some(h) if h.words.is_empty() => (tr(lang, "voiceSpeak"), alpha(theme::TEXT_BODY, v)),
                    Some(h) => (h.words.as_str(), white),
                    None => (name.as_str(), white),
                };
                let tw = p.text_box(REGULAR, 36.0, 84.0, rect[0] + 26.0, at, text, color, rect[2] - 60.0 - 80.0 * ears);
                if keyboard.is_some() && self.hearing.is_none() {
                    p.rect(rect[0] + 30.0 + tw, at + 20.0, 4.0, 44.0, alpha(theme::ACCENT, v));
                }
                if on {
                    look::focus_button(p, id, rect, theme::BUTTON_RADIUS);
                }
                places.places.push((0, rect));
                places.keys = Some((x + pad, at + 84.0 + 22.0));
                at += 84.0;
                if let Some(k) = keyboard {
                    layer(p, v * (room * 2.0 - 1.0), true, |p| k.draw(p, x + pad, at + 22.0, true, lang));
                }
                at += (22.0 + kh) * room;
            }
            Dialog::Delete { .. } => {
                for line in &lines {
                    p.text_box(REGULAR, 28.0, 42.0, x + pad, at, line, alpha(theme::TEXT_BODY, v), w);
                    at += 42.0;
                }
            }
        }
        at += 36.0;
        let mut right = x + w - pad;
        for (i, text) in [(1, yes), (0, tr(lang, "cancel"))] {
            let label = Label::new(text).size(28.0);
            let bw = label.width(p);
            let on = !typing && focus == Some(i);
            let id = look::name_of("dialog", i as u64, 0);
            let kind = if i == 1 { look::Kind::Main } else { look::Kind::Plain };
            let rect = [right - bw, at, bw, 76.0];
            look::button(p, id, rect, &label, kind, on, self.busy && i == 1, v);
            places.places.push((i + usize::from(matches!(d, Dialog::Create { .. })), rect));
            right -= bw + 20.0;
        }
        *self.dialog_at.borrow_mut() = places;
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self) -> String {
        let dialog = match &self.dialog {
            None => "null".to_owned(),
            Some(Dialog::Create { focus, keyboard, .. }) => format!(
                "{{\"kind\":\"create\",\"focus\":{focus},\"keyboard\":{}}}",
                keyboard.as_ref().map_or("null".to_owned(), |k| format!("\"{}\"", k.focus_name()))
            ),
            Some(Dialog::Delete { focus }) => format!("{{\"kind\":\"delete\",\"focus\":{focus}}}"),
        };
        format!(
            "{{\"role\":\"bookmarks\",\"loading\":{},\"failed\":{},\"folders\":{},\"index\":{},\"open\":{},\"grid\":{},\"dialog\":{dialog}}}",
            self.loading,
            self.failed,
            self.folders.len(),
            self.covers.index,
            self.open.is_some(),
            self.grid.tree()
        )
    }
}

impl Listener for BookmarksPage {
    fn take_ears(&mut self) -> Option<Ears> {
        self.ears.take()
    }

    fn spoken(&self) -> crate::i18n::Lang {
        match &self.dialog {
            Some(Dialog::Create { keyboard: Some(k), .. }) => k.spoken(self.lang),
            _ => self.lang,
        }
    }

    fn stop(&mut self) {
        if self.hearing.take().is_some() {
            self.ears = Some(Ears::Stop);
        }
    }

    fn heard(&mut self, what: Heard, _now: f64) {
        let Some(h) = &mut self.hearing else { return };
        match what {
            Heard::Listening => h.on = true,
            Heard::Level(level) => h.level = level,
            Heard::Words(words) => h.words = words,
            Heard::Said(words) => {
                self.hearing = None;
                // A name begins with a capital letter.
                let mut rest = words.chars();
                let first: String = rest.next().into_iter().flat_map(char::to_uppercase).collect();
                self.typed(&(first + rest.as_str()));
            }
            Heard::Nothing(_) => self.hearing = None,
            // The TV's keyboard ends with Enter, which comes here as OK: on
            // «Done» it leaves for the dialog's button.
            Heard::Refused => {
                self.hearing = None;
                if let Some(Dialog::Create { keyboard: Some(k), .. }) = &mut self.dialog {
                    k.focus_done();
                }
            }
            Heard::Note(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn folders(n: u64) -> Answer {
        Ok(Arc::new(Data::Folders(
            (1..=n).map(|id| Folder { id, title: format!("F{id}"), count: id as u32 }).collect(),
        )))
    }

    #[test]
    fn the_pointer_uses_the_dialogs() {
        let view = (1920.0, 1080.0);
        let mut b = BookmarksPage::default();
        b.answer(&Ticket::Folders, &folders(2), 0.0);
        b.dialog = Some(Dialog::Delete { focus: 1 });
        let places = vec![(1, [900.0, 600.0, 100.0, 76.0]), (0, [700.0, 600.0, 100.0, 76.0])];
        b.dialog_at.replace(DialogAt { whole: Some([500.0, 300.0, 860.0, 400.0]), keys: None, places });
        assert!(b.beside_dialog(100.0, 100.0) && !b.beside_dialog(600.0, 350.0));
        assert!(!b.pointer(600.0, 350.0), "on the dialog, but on no button");
        assert!(b.pointer(720.0, 610.0));
        b.press(Button::Ok, view, 0.0);
        assert!(b.dialog.is_none() && !b.beside_dialog(100.0, 100.0), "Cancel");
        // The keyboard's keys, and only they, while a name is typed.
        b.dialog = Some(Dialog::Create { focus: 0, keyboard: Some(Keyboard::new(b.lang, "", 60)), name: "".into() });
        b.dialog_at.borrow_mut().keys = Some((520.0, 400.0));
        assert!(b.pointer(530.0, 410.0) && !b.pointer(910.0, 1000.0));
    }

    #[test]
    fn folders_open_create_and_delete() {
        let view = (1920.0, 1080.0);
        let mut b = BookmarksPage::default();
        b.opened(0.0);
        assert_eq!(b.wanted.drain(..).map(|(_, t)| t).collect::<Vec<_>>(), vec![Ticket::Folders]);
        b.answer(&Ticket::Folders, &folders(2), 0.0);
        // Right twice: «New folder»; OK opens the dialog on the name.
        b.press(Button::Right, view, 0.0);
        b.press(Button::Right, view, 0.0);
        b.press(Button::Ok, view, 0.0);
        assert!(matches!(&b.dialog, Some(Dialog::Create { focus: 0, keyboard: None, .. })));
        // OK on the name: the keyboard; type a letter; Done; OK makes it.
        b.press(Button::Ok, view, 0.0);
        b.press(Button::Ok, view, 0.0);
        b.press(Button::Back, view, 0.0);
        let Some(Dialog::Create { focus: 2, keyboard: None, name }) = &b.dialog else { panic!("{:?}", b.dialog) };
        assert!(name.ends_with('a') || name.ends_with('а'), "{name}");
        b.press(Button::Ok, view, 0.0);
        let (call, ticket) = b.wanted.pop().unwrap();
        assert!(matches!(call, Call::CreateFolder(_)));
        let made = Folder { id: 9, title: "x".into(), count: 0 };
        b.answer(&ticket, &Ok(Arc::new(Data::Folder(made))), 0.0);
        assert_eq!(b.folders.len(), 3);
        assert!(b.dialog.is_none());
        // Red on the first folder asks; OK deletes.
        b.covers.index = 0;
        b.press(Button::Red, view, 0.0);
        b.press(Button::Ok, view, 0.0);
        let (call, ticket) = b.wanted.pop().unwrap();
        assert_eq!(call, Call::RemoveFolder(1));
        b.answer(&ticket, &Ok(Arc::new(Data::Done)), 0.0);
        assert_eq!(b.folders.len(), 2);
        // A folder's titles, Red takes one out, Back returns.
        b.press(Button::Ok, view, 0.0);
        assert!(b.open.is_some());
        let page = crate::kinopub::Page {
            items: (1..=3).map(|id| crate::kinopub::Item { id, ..Default::default() }).collect(),
            pagination: crate::kinopub::Pagination { current: 1, total: 1, total_items: 3, perpage: 50 },
        };
        let (_, ticket) = b.wanted.pop().unwrap();
        b.answer(&ticket, &Ok(Arc::new(Data::Page(page))), 0.0);
        assert_eq!(b.grid.len(), 3);
        b.press(Button::Red, view, 0.0);
        let (_, ticket) = b.wanted.pop().unwrap();
        b.answer(&ticket, &Ok(Arc::new(Data::Done)), 0.0);
        assert_eq!(b.grid.len(), 2);
        b.press(Button::Back, view, 0.0);
        assert!(b.open.is_none());
    }
}
