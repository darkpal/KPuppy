//! Bookmarks (BookmarksScreen.tsx): the folders with their counts and
//! «+ Create folder»; a folder's titles in a grid. Red deletes a folder
//! (after asking) or takes a title out of the folder; a new folder's name
//! is typed on the on-screen keyboard.

use std::cell::Cell;

use crate::anim::Tween;
use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{GRID_PAD_X, MENU_W};
use crate::browse_ui::{Painter, RED, WHITE};
use crate::cardgrid::{self, CardGrid, Key};
use crate::details::Folder;
use crate::gfx::Color;
use crate::i18n::tr;
use crate::input::Button;
use crate::keyboard::{KeyOut, Keyboard};
use crate::pages::{PageOut, centred_note, spinner, title};
use crate::text::{BOLD, MEDIUM, REGULAR};

const ROW_H: f32 = 68.0;
const ROW_GAP: f32 = 8.0;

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
    /// Focus in the list; `folders.len()` is «+ Create folder».
    pub index: usize,
    pub loading: bool,
    pub failed: bool,
    /// The open folder and its titles.
    pub open: Option<Folder>,
    pub grid: CardGrid,
    page: u32,
    pub dialog: Option<Dialog>,
    busy: bool,
    /// The app's language: the new folder's name and the keyboard.
    pub lang: crate::i18n::Lang,
    /// The microphone key was pressed: the app opens the TV's keyboard.
    pub system_keyboard: bool,
    pub wanted: Vec<(Call, Ticket)>,
    scroll: Tween,
    top: Cell<f32>,
    rows: std::cell::RefCell<Vec<[f32; 4]>>,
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
                    self.index = self.index.min(self.folders.len());
                    self.loading = false;
                }
                _ => {
                    self.loading = false;
                    self.failed = self.folders.is_empty();
                }
            },
            Ticket::BookmarkItems { folder, page } if self.open.as_ref().is_some_and(|f| f.id == *folder) => {
                match answer.as_deref() {
                    Ok(Data::Page(p)) => {
                        if *page <= 1 {
                            self.grid.set(p.items.clone(), vec![]);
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
                }
            }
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
                    self.index = self.index.min(self.folders.len().saturating_sub(1));
                    self.dialog = None;
                } else {
                    out.push(PageOut::Toast("errorLoading".into()));
                }
            }
            Ticket::Bookmark { item, folder, add: false } if self.open.as_ref().is_some_and(|f| f.id == *folder) => {
                self.busy = false;
                if answer.is_ok() {
                    self.grid.remove(*item);
                    if let Some(f) = self.folders.iter_mut().find(|f| f.id == *folder) {
                        f.count = f.count.saturating_sub(1);
                    }
                }
            }
            _ => {}
        }
        out
    }

    fn open_folder(&mut self, folder: Folder) {
        self.grid.clear();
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
            return if matches!(b, Button::Left | Button::Back) { PageOut::Menu } else { PageOut::None };
        }
        if self.failed {
            return match b {
                Button::Ok => {
                    self.opened(now);
                    PageOut::None
                }
                Button::Left | Button::Back => PageOut::Menu,
                _ => PageOut::None,
            };
        }
        match b {
            Button::Left | Button::Back => return PageOut::Menu,
            Button::Up => self.index = self.index.saturating_sub(1),
            Button::Down => self.index = (self.index + 1).min(self.folders.len()),
            Button::Ok => match self.folders.get(self.index) {
                Some(f) => self.open_folder(f.clone()),
                None => {
                    let name = tr(self.lang, "newFolderName").to_owned();
                    self.dialog = Some(Dialog::Create { focus: 0, keyboard: None, name });
                }
            },
            Button::Red if self.index < self.folders.len() => self.dialog = Some(Dialog::Delete { focus: 1 }),
            _ => {}
        }
        self.follow(view, now);
        PageOut::None
    }

    fn press_dialog(&mut self, d: Dialog, b: Button, _view: (f32, f32)) -> Option<Dialog> {
        match d {
            Dialog::Create { focus, keyboard: Some(mut k), name } => match k.press(b) {
                KeyOut::Done | KeyOut::Down => Some(Dialog::Create { focus: 2, keyboard: None, name: k.text }),
                KeyOut::Up | KeyOut::Left => Some(Dialog::Create { focus, keyboard: Some(k), name }),
                KeyOut::System => {
                    self.system_keyboard = true;
                    k.focus_done();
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
                    if let Some(f) = self.folders.get(self.index)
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
                self.open = None;
                self.grid.clear();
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

    fn follow(&mut self, view: (f32, f32), now: f64) {
        let view_h = cardgrid::bottom(view.1) - self.top.get() - 40.0;
        let y = 20.0 + self.index as f32 * (ROW_H + ROW_GAP);
        let current = self.scroll.target();
        let target = if y < current {
            y - 20.0
        } else if y + ROW_H > current + view_h {
            y + ROW_H - view_h
        } else {
            current
        };
        self.scroll.scroll_to(target.max(0.0), now, view_h);
    }

    pub fn moving(&self, now: f64) -> bool {
        self.scroll.moving(now) || self.grid.scroll.moving(now)
    }

    pub fn pointer(&mut self, x: f32, y: f32, now: f64) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        if self.open.is_some() {
            return match self.grid.hit(x, y) {
                Some(pos) => {
                    self.grid.focus(pos, now);
                    true
                }
                None => false,
            };
        }
        let hit = self.rows.borrow().iter().position(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]);
        if let Some(i) = hit {
            self.index = i;
        }
        hit.is_some()
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), now: f64) {
        let view_h = cardgrid::bottom(view.1) - self.top.get();
        if self.open.is_some() {
            self.grid.wheel(notches, view.0, view_h, now);
        } else {
            let total = 40.0 + (self.folders.len() + 1) as f32 * (ROW_H + ROW_GAP);
            let max = (total - view_h).max(0.0);
            self.scroll.wheel_to((self.scroll.target() - notches as f32 * 100.0).clamp(0.0, max), now);
        }
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        let now = p.now;
        let heading = self.open.as_ref().map_or_else(|| tr(lang, "menuBookmarks").to_owned(), |f| f.title.clone());
        let top = title(p, view.0, &heading);
        self.top.set(top);
        let bottom = cardgrid::bottom(view.1);
        if self.open.is_some() {
            if self.grid.failed {
                centred_note(p, view, top + 120.0, tr(lang, "errorLoading"));
            } else if !self.grid.loading && self.grid.is_empty() {
                centred_note(p, view, top + 120.0, tr(lang, "errorNoItems"));
            } else {
                self.grid.draw(p, view.0, top, bottom, self.grid.scroll.value(now).round(), has_focus, None, now);
            }
        } else if self.loading {
            spinner(p, view, view.1 / 2.0);
        } else if self.failed {
            centred_note(p, view, top + 120.0, tr(lang, "errorLoading"));
            centred_note(p, view, top + 150.0, &format!("OK — {}", tr(lang, "retry")));
        } else {
            self.draw_folders(p, view, top, bottom, has_focus && self.dialog.is_none());
        }
        if let Some(d) = &self.dialog {
            self.draw_dialog(p, view, d);
        }
    }

    fn draw_folders(&self, p: &mut Painter, view: (f32, f32), top: f32, bottom: f32, has_focus: bool) {
        let lang = p.lang;
        let left = MENU_W + GRID_PAD_X;
        let width = view.0 - left - GRID_PAD_X;
        let scroll = self.scroll.value(p.now).round();
        let mut rows = Vec::new();
        p.clip(MENU_W, top, view.0 - MENU_W, bottom - top);
        for i in 0..=self.folders.len() {
            let y = top + 20.0 + i as f32 * (ROW_H + ROW_GAP) - scroll;
            if y + ROW_H < top || y > bottom {
                continue;
            }
            let focused = has_focus && i == self.index;
            let (x, w) = if focused { (left - width * 0.01, width * 1.02) } else { (left, width) };
            match self.folders.get(i) {
                Some(f) => {
                    p.round_rect(x, y, w, ROW_H, 10.0, if focused { RED } else { Color([255, 255, 255, 13]) });
                    let count = f.count.to_string();
                    let cw = p.measure(REGULAR, 18.0, &count) + 24.0;
                    p.text_box(MEDIUM, 22.0, ROW_H, x + 24.0, y, &f.title, WHITE, w - 72.0 - cw);
                    let (bg, fg) = if focused {
                        (Color([255, 255, 255, 51]), WHITE)
                    } else {
                        (Color([255, 255, 255, 26]), Color([255, 255, 255, 153]))
                    };
                    let (cx, cy) = (x + w - 24.0 - cw, y + (ROW_H - 32.0) / 2.0);
                    p.round_rect(cx, cy, cw, 32.0, 12.0, bg);
                    p.text_centred(REGULAR, 18.0, 32.0, cx + cw / 2.0, cy, &count, fg);
                }
                None => {
                    // «+ Create folder»: a dashed box.
                    if focused {
                        p.round_rect(x, y, w, ROW_H, 10.0, RED);
                    }
                    p.dashed_outline(x, y, w, ROW_H, 10.0, 2.0, Color([255, 255, 255, 77]));
                    let label = format!("+ {}", tr(lang, "createFolder"));
                    p.text_box(MEDIUM, 22.0, ROW_H, x + 24.0, y, &label, WHITE, w - 48.0);
                }
            }
            rows.push([x, y, w, ROW_H]);
        }
        // «Delete folder: Red» under the list (.bookmarks-hint).
        if !self.folders.is_empty() {
            let y = top + 20.0 + (self.folders.len() + 1) as f32 * (ROW_H + ROW_GAP) + 20.0 + 8.0 - scroll;
            let hint = format!("{}: Red", tr(lang, "deleteFolder"));
            p.text_box(REGULAR, 14.0, 16.5, left, y, &hint, Color([255, 255, 255, 102]), width);
        }
        p.unclip();
        *self.rows.borrow_mut() = rows;
    }

    fn draw_dialog(&self, p: &mut Painter, view: (f32, f32), d: &Dialog) {
        let lang = p.lang;
        p.rect(0.0, 0.0, view.0, view.1, Color([0, 0, 0, 204]));
        let w = 560.0f32;
        let button = |p: &mut Painter, x: f32, y: f32, label: &str, focused: bool, bg: Color| -> f32 {
            let bw = p.measure(MEDIUM, 18.0, label) + 48.0;
            if focused {
                p.outline(x - 5.0, y - 5.0, bw + 10.0, 54.0, 10.0, 3.0, WHITE);
            }
            p.round_rect(x, y, bw, 44.0, 8.0, bg);
            p.text_centred(MEDIUM, 18.0, 44.0, x + bw / 2.0, y, label, WHITE);
            bw
        };
        let plain = Color([255, 255, 255, 26]);
        match d {
            Dialog::Create { focus, keyboard, name } => {
                let h = 32.0 + 40.0 + 24.0 + 60.0 + 24.0 + 44.0 + 32.0;
                let kb = keyboard.as_ref().map(|_| Keyboard::size());
                let total_h = h + kb.map_or(0.0, |(_, kh)| kh + 24.0);
                let (x, y) = ((view.0 - w.max(kb.map_or(0.0, |(kw, _)| kw + 64.0))) / 2.0, (view.1 - total_h) / 2.0);
                let w = w.max(kb.map_or(0.0, |(kw, _)| kw + 64.0));
                p.round_rect(x, y, w, total_h, 12.0, Color::rgb(0x1a1a1a));
                p.text_box(BOLD, 24.0, 40.0, x + 32.0, y + 32.0, tr(lang, "createFolder"), WHITE, w - 64.0);
                let (fx, fy) = (x + 32.0, y + 32.0 + 40.0 + 24.0);
                let field_focus = *focus == 0;
                p.bordered(
                    fx,
                    fy,
                    w - 64.0,
                    60.0,
                    8.0,
                    2.0,
                    if field_focus { RED } else { Color([255, 255, 255, 51]) },
                    Color::rgb(0x333333),
                );
                let shown = if keyboard.is_some() { format!("{name}|") } else { name.clone() };
                p.text_box(REGULAR, 20.0, 60.0, fx + 16.0, fy, &shown, WHITE, w - 96.0);
                let by = fy + 60.0 + 24.0;
                if let Some(k) = keyboard {
                    k.draw(p, fx, by, true, lang);
                }
                let by = by + kb.map_or(0.0, |(_, kh)| kh + 24.0);
                let ok_w = p.measure(MEDIUM, 18.0, "OK") + 48.0;
                let cancel = tr(lang, "cancel");
                let cancel_w = p.measure(MEDIUM, 18.0, cancel) + 48.0;
                let bx = x + w - 32.0 - ok_w - 12.0 - cancel_w;
                button(p, bx, by, cancel, keyboard.is_none() && *focus == 1, plain);
                let label = if self.busy { "…" } else { "OK" };
                button(p, bx + cancel_w + 12.0, by, label, keyboard.is_none() && *focus == 2, RED);
            }
            Dialog::Delete { focus } => {
                let h = 32.0 + 40.0 + 24.0 + 28.0 + 16.0 + 28.0 + 24.0 + 44.0 + 32.0;
                let (x, y) = ((view.0 - w) / 2.0, (view.1 - h) / 2.0);
                p.round_rect(x, y, w, h, 12.0, Color::rgb(0x1a1a1a));
                p.text_box(BOLD, 24.0, 40.0, x + 32.0, y + 32.0, tr(lang, "deleteFolder"), WHITE, w - 64.0);
                let ty = y + 32.0 + 40.0 + 24.0;
                p.text_box(
                    REGULAR,
                    18.0,
                    28.0,
                    x + 32.0,
                    ty,
                    tr(lang, "confirmDelete"),
                    Color([255, 255, 255, 204]),
                    w - 64.0,
                );
                let name = self.folders.get(self.index).map_or("", |f| f.title.as_str());
                p.text_box(BOLD, 18.0, 28.0, x + 32.0, ty + 44.0, name, WHITE, w - 64.0);
                let by = ty + 44.0 + 28.0 + 24.0;
                let cancel = tr(lang, "cancel");
                let delete = if self.busy { "…" } else { tr(lang, "deleteFolder") };
                let cancel_w = p.measure(MEDIUM, 18.0, cancel) + 48.0;
                let delete_w = p.measure(MEDIUM, 18.0, delete) + 48.0;
                let bx = x + w - 32.0 - delete_w - 12.0 - cancel_w;
                button(p, bx, by, cancel, *focus == 0, plain);
                button(p, bx + cancel_w + 12.0, by, delete, *focus == 1, RED);
            }
        }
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
            self.index,
            self.open.is_some(),
            self.grid.tree()
        )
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
    fn folders_open_create_and_delete() {
        let view = (1920.0, 1080.0);
        let mut b = BookmarksPage::default();
        b.opened(0.0);
        assert_eq!(b.wanted.drain(..).map(|(_, t)| t).collect::<Vec<_>>(), vec![Ticket::Folders]);
        b.answer(&Ticket::Folders, &folders(2), 0.0);
        // Down twice: «+ Create folder»; OK opens the dialog on the name.
        b.press(Button::Down, view, 0.0);
        b.press(Button::Down, view, 0.0);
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
        b.index = 0;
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
