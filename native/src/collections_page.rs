//! Collections (CollectionsScreen.tsx): tiles of three posters, with the
//! colour keys: red A–Z, green shuffle, yellow a page down, blue back to
//! the top. A collection's titles in a grid, sorted by year (yellow) or
//! rating (blue).

use std::cell::Cell;

use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::MenuId;
use crate::browse_ui::Painter;
use crate::cardgrid::{self, CardGrid, Key};
use crate::covers::{self, Covers, Seen, Step, Tile, Unfold};
use crate::i18n::{self, tr};
use crate::images::Images;
use crate::input::Button;
use crate::lists::{Collection, Sort, sorted};
use crate::pages::{
    PageOut, UNDER_TITLE, empty_note, heading, hint_line, inside, layer, outside, retry_note, sort_hints, spinner,
};

/// How long the focus rests on a tile before its titles are asked for.
const REST: f64 = 0.6;

/// What to do with the whole list once every page has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    SortAz,
    Shuffle,
}

#[derive(Default)]
pub struct CollectionsPage {
    pub items: Vec<Collection>,
    pub covers: Covers,
    pub loading: bool,
    pub failed: bool,
    page: u32,
    has_more: bool,
    loading_more: bool,
    then: Option<Then>,
    /// The open collection and its titles.
    pub open: Option<Collection>,
    /// The one closed last, while it goes back into its tile.
    closed: Option<Collection>,
    pub grid: CardGrid,
    sort: Sort,
    pub wanted: Vec<(Call, Ticket)>,
    requested: bool,
    top: Cell<f32>,
    /// The tile in focus as drawn last, and when.
    seen: Cell<Option<(u64, f64)>>,
    /// The tile the focus rests on, and since when.
    rest: (u64, f64),
    /// The one whose titles were asked for ahead.
    ahead: u64,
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
            Ticket::CollectionItems { id } => {
                let mine = self.open.as_ref().is_some_and(|c| c.id == *id);
                match answer.as_deref() {
                    Ok(Data::Items(items)) => {
                        self.covers.set(*id, items);
                        if mine {
                            self.grid.set(items.clone(), vec![]);
                            self.grid.loading_more = false;
                        }
                    }
                    _ => {
                        self.covers.failed(*id);
                        if mine {
                            // As the web app: back to the list.
                            self.open = None;
                            self.grid.clear();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The posters of the tiles in sight, and the titles of the one the
    /// focus rests on: a large collection takes KinoPub seconds.
    pub fn want_covers(&mut self) {
        for id in self.covers.ask() {
            self.wanted.push((Call::CollectionItems(id), Ticket::CollectionItems { id }));
        }
        let Some((id, now)) = self.seen.take() else { return };
        if self.rest.0 != id {
            self.rest = (id, now);
        } else if self.ahead != id && now - self.rest.1 >= REST && self.covers.idle() {
            self.ahead = id;
            self.wanted.push((Call::CollectionItems(id), Ticket::CollectionItems { id }));
        }
    }

    pub fn tint(&self, images: &Images) -> Option<([u8; 3], f32)> {
        if self.open.is_some() {
            return Some((images.tone(self.grid.focused()?.id)?, self.grid.focus_x()));
        }
        self.covers.tint(self.items.get(self.covers.index)?.id, images)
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
        self.covers.index = 0;
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        if self.open.is_some() {
            return self.press_items(b, view, now);
        }
        if self.loading {
            return crate::pages::leave(b);
        }
        if self.failed {
            return match b {
                Button::Ok => {
                    self.requested = false;
                    self.opened(now);
                    PageOut::None
                }
                Button::Left | Button::Back => PageOut::Menu,
                Button::Up => PageOut::Tabs,
                _ => PageOut::None,
            };
        }
        let count = self.items.len();
        if count == 0 {
            return crate::pages::leave(b);
        }
        let (columns, ..) = covers::layout(view.0);
        let page = Covers::page_rows(view) * columns;
        let index = self.covers.index;
        match b {
            Button::Back => return PageOut::Menu,
            Button::Ok => {
                let c = self.items[index].clone();
                self.grid.clear();
                self.grid.preview(self.covers.fan(c.id));
                self.sort = Sort::Default;
                self.wanted.push((Call::CollectionItems(c.id), Ticket::CollectionItems { id: c.id }));
                self.open = Some(c);
                return PageOut::None;
            }
            Button::Red => self.want_all(Then::SortAz),
            Button::Green => self.want_all(Then::Shuffle),
            Button::Yellow | Button::ChannelDown => self.covers.index = (index + page).min(count - 1),
            Button::ChannelUp => self.covers.index = index.saturating_sub(page),
            Button::Blue => self.covers.index = 0,
            _ => match self.covers.press(b, count, columns, now) {
                Step::LeftEdge => return PageOut::Menu,
                Step::TopEdge => return PageOut::Tabs,
                Step::None => return PageOut::None,
                Step::Moved => {}
            },
        }
        // Near the end: the next page (the web app: within a screen).
        if self.has_more && !self.loading_more && self.covers.index + page >= count {
            self.loading_more = true;
            let next = self.page + 1;
            self.ask(next);
        }
        self.covers.follow(self.items.len() + if self.has_more { covers::layout(view.0).0 } else { 0 }, view, now);
        PageOut::None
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
            Button::Yellow | Button::Blue => {
                let to = if b == Button::Yellow { Sort::Year } else { Sort::Rating };
                self.sort = self.sort.toggle(to);
                let order = sorted(&self.grid.items, self.sort);
                self.grid.reorder(order);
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

    pub fn moving(&self, now: f64) -> bool {
        self.covers.moving(now) || self.grid.scroll.moving(now)
    }

    pub fn pointer(&mut self, x: f32, y: f32) -> bool {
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
            self.covers.wheel(notches, self.items.len(), view, now);
        }
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let open = self.open.is_some();
        let v = inside(p, MenuId::Collections, open);
        let shown = self.open.as_ref().or(self.closed.as_ref().filter(|_| v > 0.002));
        // The collection's posters fly between its tile and the grid.
        let flies = |c: &&Collection| v != 1.0 && self.grid.begins_with(self.covers.fan(c.id), p.now);
        let away = shown.filter(flies).map(|c| c.id);
        if !open {
            self.top.set(UNDER_TITLE);
        }
        if !open || outside(v) > 0.0 {
            layer(p, outside(v), !open, |p| self.draw_tiles(p, view, has_focus && !open, away));
        }
        if let Some(c) = shown {
            let unfold = Unfold { v, seen: away.map_or(Seen::Nothing, |_| Seen::Tile(self.covers.body())) };
            layer(p, 1.0, open, |p| self.draw_inside(p, c, view, has_focus && open, unfold));
        }
    }

    fn draw_inside(&self, p: &mut Painter, c: &Collection, view: (f32, f32), has_focus: bool, unfold: Unfold) {
        let (lang, now) = (p.lang, p.now);
        let hints = if self.grid.is_empty() { &[][..] } else { &sort_hints(lang, self.sort)[..] };
        let n = if self.grid.is_empty() || self.grid.loading_more { c.count as u64 } else { self.grid.len() as u64 };
        let note = if n > 0 { i18n::counted(n, i18n::Counted::Films, lang) } else { String::new() };
        let mut top = UNDER_TITLE;
        layer(p, (unfold.v - 0.3) / 0.7, true, |p| top = heading(p, view.0, &c.title, &note, hints));
        if self.open.is_some() {
            self.top.set(top);
        }
        if !self.grid.loading && self.grid.is_empty() {
            layer(p, unfold.v, true, |p| empty_note(p, tr(lang, "errorNoItems")));
        } else {
            self.grid.unfold.set(Some(unfold).filter(|u| u.v != 1.0));
            self.grid.draw(p, view.0, top, view.1, self.grid.scroll.value(now).round(), has_focus, None, now);
        }
    }

    fn draw_tiles(&self, p: &mut Painter, view: (f32, f32), has_focus: bool, away: Option<u64>) {
        let lang = p.lang;
        if self.failed {
            retry_note(p, has_focus);
            return;
        }
        if self.loading {
            spinner(p);
            return;
        }
        if self.items.is_empty() {
            empty_note(p, tr(lang, "errorNoItems"));
            return;
        }
        let top = hint_line(
            p,
            &[
                (1, tr(lang, "byAlphabet"), false),
                (2, tr(lang, "collectionsShuffle"), false),
                (3, tr(lang, "collectionsPageDown"), false),
                (4, tr(lang, "collectionsJumpTop"), false),
            ],
        );
        let tiles: Vec<Tile> = self
            .items
            .iter()
            .map(|c| Tile { id: c.id, title: &c.title, count: (c.count > 0).then_some(c.count), plus: false })
            .collect();
        self.covers.draw(p, view, top, &tiles, has_focus, away);
        self.seen.set(self.items.get(self.covers.index).filter(|_| has_focus).map(|c| (c.id, p.now)));
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self) -> String {
        format!(
            "{{\"role\":\"collections\",\"loading\":{},\"failed\":{},\"items\":{},\"index\":{},\"has_more\":{},\"open\":{},\"sort\":\"{:?}\",\"grid\":{}}}",
            self.loading,
            self.failed,
            self.items.len(),
            self.covers.index,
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
        assert_eq!(c.covers.index, 0);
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
