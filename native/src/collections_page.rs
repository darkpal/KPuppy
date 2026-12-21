//! Collections (CollectionsScreen.tsx): the collections in two columns,
//! with the colour keys: red A–Z, green shuffle, yellow a page down, blue
//! back to the top. A collection's titles in a grid, sorted by year
//! (yellow) or rating (blue).

use std::cell::{Cell, RefCell};

use crate::anim::Tween;
use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{GRID_PAD_X, MENU_W};
use crate::browse_ui::{Painter, RED, WHITE};
use crate::cardgrid::{self, CardGrid, Key};
use crate::gfx::Color;
use crate::i18n::tr;
use crate::input::Button;
use crate::lists::{Collection, Sort, sorted};
use crate::pages::{PageOut, centred_note, key_hint, sort_hints, spinner, title};
use crate::text::{BOLD, REGULAR};

const COLUMNS: usize = 2;
const ITEM_H: f32 = 96.0;
const GAP: f32 = 16.0;
const TOOLBAR_H: f32 = 64.0;

/// What to do with the whole list once every page has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    SortAz,
    Shuffle,
}

#[derive(Default)]
pub struct CollectionsPage {
    pub items: Vec<Collection>,
    pub index: usize,
    pub loading: bool,
    pub failed: bool,
    page: u32,
    has_more: bool,
    loading_more: bool,
    then: Option<Then>,
    /// The open collection and its titles.
    pub open: Option<Collection>,
    pub grid: CardGrid,
    sort: Sort,
    saved_index: usize,
    pub wanted: Vec<(Call, Ticket)>,
    requested: bool,
    scroll: Tween,
    top: Cell<f32>,
    boxes: RefCell<Vec<[f32; 4]>>,
    /// A seed for the shuffle, from the clock.
    seed: u64,
}

impl CollectionsPage {
    pub fn opened(&mut self, now: f64) {
        self.seed ^= (now * 1000.0) as u64;
        if !self.requested {
            self.requested = true;
            self.loading = true;
            self.failed = false;
            self.ask(1);
        }
    }

    fn ask(&mut self, page: u32) {
        self.wanted.push((Call::Collections { page }, Ticket::Collections { page }));
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, _now: f64) {
        match ticket {
            Ticket::Collections { page } => {
                self.loading = false;
                self.loading_more = false;
                let Ok(Data::Collections(c)) = answer.as_deref() else {
                    self.failed = self.items.is_empty();
                    self.then = None;
                    return;
                };
                for item in &c.items {
                    if !self.items.iter().any(|i| i.id == item.id) {
                        self.items.push(item.clone());
                    }
                }
                self.page = *page;
                self.has_more = *page < c.total;
                if self.then.is_some() && self.has_more {
                    self.loading_more = true;
                    self.ask(page + 1);
                } else if let Some(then) = self.then.take() {
                    self.apply(then);
                }
            }
            Ticket::CollectionItems { id } if self.open.as_ref().is_some_and(|c| c.id == *id) => {
                match answer.as_deref() {
                    Ok(Data::Items(items)) => self.grid.set(items.clone(), vec![]),
                    _ => {
                        // As the web app: back to the list.
                        self.open = None;
                        self.grid.clear();
                        self.index = self.saved_index;
                    }
                }
            }
            _ => {}
        }
    }

    /// Sorts or shuffles the whole list (ensureAllLoaded first).
    fn want_all(&mut self, then: Then) {
        if self.has_more {
            self.then = Some(then);
            if !self.loading_more {
                self.loading_more = true;
                let next = self.page + 1;
                self.ask(next);
            }
        } else {
            self.apply(then);
        }
    }

    fn apply(&mut self, then: Then) {
        match then {
            Then::SortAz => self.items.sort_by_key(|c| c.title.to_lowercase()),
            Then::Shuffle => {
                // xorshift: a different order each time.
                let mut x = self.seed | 1;
                for i in (1..self.items.len()).rev() {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    self.items.swap(i, (x % (i as u64 + 1)) as usize);
                }
                self.seed = x;
            }
        }
        self.index = 0;
        self.scroll.snap(0.0);
    }

    fn view_rows(&self, view: (f32, f32)) -> usize {
        let h = cardgrid::bottom(view.1) - self.top.get() - TOOLBAR_H;
        ((h / (ITEM_H + GAP)).floor() as usize).max(1)
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        if self.open.is_some() {
            return self.press_items(b, view, now);
        }
        if self.loading {
            return if matches!(b, Button::Left | Button::Back) { PageOut::Menu } else { PageOut::None };
        }
        if self.failed {
            return match b {
                Button::Ok => {
                    self.requested = false;
                    self.opened(now);
                    PageOut::None
                }
                Button::Left | Button::Back => PageOut::Menu,
                _ => PageOut::None,
            };
        }
        let count = self.items.len();
        if count == 0 {
            return if matches!(b, Button::Left | Button::Back) { PageOut::Menu } else { PageOut::None };
        }
        let page = self.view_rows(view) * COLUMNS;
        match b {
            Button::Left if self.index.is_multiple_of(COLUMNS) => return PageOut::Menu,
            Button::Back => return PageOut::Menu,
            Button::Left => self.index -= 1,
            Button::Right => self.index = (self.index + 1).min(count - 1),
            Button::Up if self.index >= COLUMNS => self.index -= COLUMNS,
            Button::Down if self.index + COLUMNS < count => self.index += COLUMNS,
            Button::Ok => {
                let c = self.items[self.index].clone();
                self.saved_index = self.index;
                self.grid.clear();
                self.sort = Sort::Default;
                self.wanted.push((Call::CollectionItems(c.id), Ticket::CollectionItems { id: c.id }));
                self.open = Some(c);
                return PageOut::None;
            }
            Button::Red => self.want_all(Then::SortAz),
            Button::Green => self.want_all(Then::Shuffle),
            Button::Yellow | Button::ChannelDown => self.index = (self.index + page).min(count - 1),
            Button::ChannelUp => self.index = self.index.saturating_sub(page),
            Button::Blue => self.index = 0,
            _ => {}
        }
        // Near the end: the next page (the web app: within a screen).
        if self.has_more && !self.loading_more && self.index + page >= count {
            self.loading_more = true;
            let next = self.page + 1;
            self.ask(next);
        }
        self.follow(view, now);
        PageOut::None
    }

    fn press_items(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        let (columns, style) = cardgrid::layout(view.0, false);
        let view_h = cardgrid::bottom(view.1) - self.top.get();
        let rows = (view_h / style.height()).round().max(1.0) as usize;
        match b {
            Button::Back => {
                self.open = None;
                self.grid.clear();
                self.index = self.saved_index;
                return PageOut::None;
            }
            Button::Yellow | Button::Blue => {
                let to = if b == Button::Yellow { Sort::Year } else { Sort::Rating };
                self.sort = self.sort.toggle(to);
                let order = sorted(&self.grid.items, self.sort);
                self.grid.reorder(order, now);
                self.grid.scroll.snap(0.0);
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
        PageOut::None
    }

    fn follow(&mut self, view: (f32, f32), now: f64) {
        let view_h = cardgrid::bottom(view.1) - self.top.get() - TOOLBAR_H;
        let y = (self.index / COLUMNS) as f32 * (ITEM_H + GAP);
        let current = self.scroll.target();
        let target = if y < current {
            y
        } else if y + ITEM_H > current + view_h {
            y + ITEM_H - view_h
        } else {
            current
        };
        self.scroll.scroll_to(target.max(0.0), now, view_h);
    }

    pub fn moving(&self, now: f64) -> bool {
        self.scroll.moving(now) || self.grid.scroll.moving(now)
    }

    pub fn pointer(&mut self, x: f32, y: f32, now: f64) -> bool {
        if self.open.is_some() {
            return match self.grid.hit(x, y) {
                Some(pos) => {
                    self.grid.focus(pos, now);
                    true
                }
                None => false,
            };
        }
        let hit = self.boxes.borrow().iter().position(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]);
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
            let total = self.items.len().div_ceil(COLUMNS) as f32 * (ITEM_H + GAP);
            let max = (total - view_h + TOOLBAR_H).max(0.0);
            self.scroll.wheel_to((self.scroll.target() - notches as f32 * 100.0).clamp(0.0, max), now);
        }
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        let now = p.now;
        let bottom = cardgrid::bottom(view.1);
        if let Some(c) = &self.open {
            // The sort hints at the title's right (collections-toolbar--inline),
            // before the clock in the corner.
            let right = crate::browse_ui::clock_left(p, view.0) - 24.0;
            let w = if self.grid.is_empty() { 0.0 } else { crate::pages::sort_hints_width(p) };
            let top = crate::pages::title_to(p, &c.title, right - w - 24.0);
            if !self.grid.is_empty() {
                sort_hints(p, right - w, crate::browse::GRID_TITLE_TOP + p.top_inset - 6.0, self.sort);
            }
            self.top.set(top);
            if self.grid.loading {
                spinner(p, view, view.1 / 2.0);
            } else if self.grid.is_empty() {
                centred_note(p, view, top + 120.0, tr(lang, "errorNoItems"));
            } else {
                self.grid.draw(p, view.0, top, bottom, self.grid.scroll.value(now).round(), has_focus, None, now);
            }
            return;
        }
        let top = title(p, view.0, tr(lang, "menuCollections"));
        self.top.set(top);
        if self.loading {
            spinner(p, view, view.1 / 2.0);
            return;
        }
        if self.failed {
            centred_note(p, view, top + 120.0, tr(lang, "errorLoading"));
            centred_note(p, view, top + 150.0, &format!("OK — {}", tr(lang, "retry")));
            return;
        }
        if self.items.is_empty() {
            centred_note(p, view, top + 120.0, tr(lang, "errorNoItems"));
            return;
        }
        let left = MENU_W + GRID_PAD_X;
        let mut x = left;
        for (dots, key) in
            [(1, "collectionsSortAz"), (2, "collectionsShuffle"), (3, "collectionsPageDown"), (4, "collectionsJumpTop")]
        {
            x += key_hint(p, x, top - 8.0, dots, tr(lang, key), false) + 14.0;
        }
        let list_top = top + TOOLBAR_H;
        let width = view.0 - left - GRID_PAD_X;
        let item_w = (width - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32;
        let scroll = self.scroll.value(now).round();
        let mut boxes = Vec::new();
        p.clip(MENU_W, list_top, view.0 - MENU_W, bottom - list_top);
        for (i, c) in self.items.iter().enumerate() {
            let (col, row) = (i % COLUMNS, i / COLUMNS);
            let (ix, iy) = (left + col as f32 * (item_w + GAP), list_top + row as f32 * (ITEM_H + GAP) - scroll);
            if iy + ITEM_H < list_top || iy > bottom {
                boxes.push([0.0, -1000.0, 0.0, 0.0]);
                continue;
            }
            let focused = has_focus && i == self.index;
            p.round_rect(ix, iy, item_w, ITEM_H, 8.0, if focused { RED } else { Color([255, 255, 255, 13]) });
            let mut text_w = item_w - 48.0;
            if c.count > 0 {
                let count = c.count.to_string();
                let cw = p.measure(BOLD, 20.0, &count) + 28.0;
                let (bg, fg) = if focused {
                    (Color([255, 255, 255, 64]), WHITE)
                } else {
                    (Color([255, 255, 255, 31]), Color([255, 255, 255, 179]))
                };
                let (cx, cy) = (ix + item_w - 24.0 - cw, iy + (ITEM_H - 36.0) / 2.0);
                p.round_rect(cx, cy, cw, 36.0, 14.0, bg);
                p.text_centred(BOLD, 20.0, 36.0, cx + cw / 2.0, cy, &count, fg);
                text_w -= cw + 16.0;
            }
            let lines = p.lines(BOLD, 26.0, &c.title, text_w, 2);
            let line_h = 33.8;
            let ty = iy + (ITEM_H - line_h * lines.len() as f32) / 2.0;
            for (n, line) in lines.iter().enumerate() {
                p.text_box(BOLD, 26.0, line_h, ix + 24.0, ty + n as f32 * line_h, line, WHITE, text_w);
            }
            boxes.push([ix, iy, item_w, ITEM_H]);
        }
        if self.loading_more {
            let rows = self.items.len().div_ceil(COLUMNS) as f32;
            let y = list_top + rows * (ITEM_H + GAP) - scroll;
            if y < bottom {
                spinner(p, view, y + 24.0);
            }
        }
        p.unclip();
        *self.boxes.borrow_mut() = boxes;
        let _ = REGULAR;
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self) -> String {
        format!(
            "{{\"role\":\"collections\",\"loading\":{},\"failed\":{},\"items\":{},\"index\":{},\"has_more\":{},\"open\":{},\"sort\":\"{:?}\",\"grid\":{}}}",
            self.loading,
            self.failed,
            self.items.len(),
            self.index,
            self.has_more,
            self.open.is_some(),
            self.sort,
            self.grid.tree()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn page(ids: std::ops::Range<u64>, total: u32) -> Answer {
        Ok(Arc::new(Data::Collections(crate::lists::CollectionsPage {
            items: ids.map(|id| Collection { id, title: format!("{}", (b'z' - id as u8) as char), count: 1 }).collect(),
            total,
        })))
    }

    #[test]
    fn red_loads_everything_then_sorts() {
        let view = (1920.0, 1080.0);
        let mut c = CollectionsPage::default();
        c.opened(0.0);
        c.wanted.clear();
        c.answer(&Ticket::Collections { page: 1 }, &page(1..5, 2), 0.0);
        c.press(Button::Red, view, 0.0);
        let asked: Vec<_> = c.wanted.drain(..).map(|(_, t)| t).collect();
        assert_eq!(asked, vec![Ticket::Collections { page: 2 }]);
        c.answer(&Ticket::Collections { page: 2 }, &page(5..9, 2), 0.0);
        let titles: Vec<_> = c.items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["r", "s", "t", "u", "v", "w", "x", "y"]);
        // Blue to the top, a collection, its sort, Back.
        c.press(Button::Down, view, 0.0);
        c.press(Button::Blue, view, 0.0);
        assert_eq!(c.index, 0);
        c.press(Button::Ok, view, 0.0);
        assert!(c.open.is_some());
        let items =
            (1..=3).map(|id| crate::kinopub::Item { id, year: 2000 + id as u16, ..Default::default() }).collect();
        c.answer(&Ticket::CollectionItems { id: 8 }, &Ok(Arc::new(Data::Items(items))), 0.0);
        c.press(Button::Yellow, view, 0.0);
        assert_eq!(c.grid.focused().map(|i| i.id), Some(3), "newest first");
        c.press(Button::Back, view, 0.0);
        assert!(c.open.is_none());
    }
}
