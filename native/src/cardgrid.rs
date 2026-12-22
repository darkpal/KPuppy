//! A grid of title cards for the pages beside the catalog (search, history,
//! bookmarks, collections, «I'm watching»): the catalog grid's columns,
//! cards and scrolling, with its own focus and data, so each page can hold
//! one or more. The history's goes by days: their names stand above the
//! cards.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::anim::Tween;
use crate::browse::{self, CardStyle, EDGE_PUSH, GRID_END, GRID_GAP, GRID_ROW_GAP};
use crate::browse_ui::{Painter, WHITE};
use crate::covers::{self, Seen, Unfold};
use crate::images::{ImageKey, Source};
use crate::input::Button;
use crate::kinopub::Item;
use crate::look::{self, CardDraw, alpha};
use crate::motion::{FADE, Key as Moves, LAYER};
use crate::text::MEDIUM;
use crate::theme;

/// What a key did in the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Nothing to do (no cards).
    None,
    Moved,
    /// Left in the first column, Up in the first row, Down in the last.
    LeftEdge,
    TopEdge,
    BottomEdge,
    /// OK on a card: its index in `items`.
    Open(usize),
}

pub struct CardGrid {
    pub items: Vec<Item>,
    /// Lines under the titles by item index (see [`CardDraw::note`]).
    pub badges: Vec<Option<String>>,
    /// They tell what is new («3 new episodes»): amber.
    pub badges_new: bool,
    /// The order shown: indices into `items` (a sort).
    pub order: Vec<usize>,
    /// Focus: a position in `order`.
    pub index: usize,
    pub scroll: Tween,
    /// The history: smaller cards, the days they were watched on above
    /// them.
    pub by_day: bool,
    /// The day of each title (from 1970; 0 unknown) by item index.
    days: Vec<i64>,
    pub loading: bool,
    pub loading_more: bool,
    pub has_more: bool,
    pub failed: bool,
    /// The title in focus as drawn last, and since when.
    in_focus: Cell<(Option<u64>, f64)>,
    /// Sets its cards apart from another grid's in the motion.
    pub name: u64,
    /// The way the focus just went, for the card's lean.
    went: Cell<(f32, f32)>,
    /// Where the cards were drawn last: (box, position).
    pub hits: RefCell<Vec<([f32; 4], usize)>>,
    /// The grid opens from a tile, or closes into it: how far, for the next
    /// drawing.
    pub unfold: Cell<Option<Unfold>>,
    /// Its first posters are a tile's: the tile's pictures stand in for
    /// them until theirs are ready.
    pub of_tile: bool,
    /// Where each title's card was drawn last.
    drawn: RefCell<HashMap<u64, (f32, f32)>>,
    /// The cards stand in a new order, or without one of them: from where
    /// each goes to its new place, for the next drawing.
    moved: RefCell<HashMap<u64, (f32, f32)>>,
    /// The one taken out, while it fades.
    gone: Option<(Item, (f32, f32))>,
    /// When the cards set off.
    set_off: Cell<f64>,
}

/// Seconds the cards may be on their way to their new places.
const ON_THE_WAY: f64 = 1.2;

/// The names of the days: how high a line of them is, with the room below
/// it, and the room above it.
const DAYS_H: f32 = 54.0;
const DAYS_GAP: f32 = 8.0;
/// Between two cards of such a grid, and how wide its cards are about.
const DAY_CARD_GAP: f32 = 28.0;
const DAY_CARD_STEP: f32 = 245.0;

impl Default for CardGrid {
    fn default() -> Self {
        CardGrid {
            items: Vec::new(),
            badges: Vec::new(),
            badges_new: false,
            order: Vec::new(),
            index: 0,
            scroll: Tween::new(0.0),
            by_day: false,
            days: Vec::new(),
            loading: true,
            loading_more: false,
            has_more: false,
            failed: false,
            in_focus: Cell::default(),
            name: 0,
            went: Cell::default(),
            hits: RefCell::new(Vec::new()),
            unfold: Cell::default(),
            of_tile: false,
            drawn: RefCell::default(),
            moved: RefCell::default(),
            gone: None,
            set_off: Cell::new(f64::NEG_INFINITY),
        }
    }
}

/// Columns and card of a grid as wide as the content area. By days the
/// cards are those of a row of the home screen, so that two rows of them are
/// on the screen.
pub fn layout(view_w: f32, by_day: bool) -> (usize, CardStyle) {
    if !by_day {
        let (columns, width) = crate::browse::grid_layout(view_w);
        return (columns, crate::browse::grid_card(width));
    }
    let room = view_w - theme::LEFT - theme::RIGHT + DAY_CARD_GAP;
    let columns = ((room / DAY_CARD_STEP).round() as usize).max(1);
    let poster_w = (room / columns as f32).floor() - DAY_CARD_GAP;
    (columns, CardStyle { poster_w, poster_h: (poster_w * 1.5).round(), ..browse::ROW_CARD })
}

impl CardGrid {
    /// A grid with nothing to load yet (the search before a query).
    pub fn idle() -> CardGrid {
        CardGrid { loading: false, ..CardGrid::default() }
    }

    /// The history's; `name` as in [`CardGrid::name`].
    pub fn by_day(name: u64) -> CardGrid {
        CardGrid { by_day: true, name, ..CardGrid::default() }
    }

    /// One more title at its end, watched on `day`.
    pub fn push(&mut self, item: Item, badge: Option<String>, day: i64) {
        self.order.push(self.items.len());
        self.items.push(item);
        self.badges.push(badge);
        self.days.push(day);
    }

    /// The day of the title at a place.
    fn day_at(&self, pos: usize) -> i64 {
        self.order.get(pos).and_then(|&i| self.days.get(i)).copied().unwrap_or(0)
    }

    /// The last day that is known.
    pub fn last_day(&self) -> i64 {
        self.days.iter().rev().copied().find(|d| *d > 0).unwrap_or(0)
    }

    /// How many days have their names above the cards.
    #[cfg_attr(not(any(test, feature = "test-channel")), allow(dead_code))]
    pub fn days_shown(&self) -> usize {
        self.days.iter().filter(|d| **d > 0).collect::<std::collections::HashSet<_>>().len()
    }

    /// New contents: the order is the server's, the focus clamped.
    pub fn set(&mut self, items: Vec<Item>, badges: Vec<Option<String>>) {
        self.order = (0..items.len()).collect();
        self.badges = badges;
        self.items = items;
        self.index = self.index.min(self.items.len().saturating_sub(1));
        self.loading = false;
        self.failed = false;
    }

    /// More of the same list (a next page), without repeating a title.
    pub fn append(&mut self, items: Vec<Item>, badges: Vec<Option<String>>) {
        for (item, badge) in items.into_iter().zip(badges.into_iter().chain(std::iter::repeat(None))) {
            if self.items.iter().any(|i| i.id == item.id) {
                continue;
            }
            self.order.push(self.items.len());
            self.items.push(item);
            self.badges.push(badge);
        }
        self.loading_more = false;
    }

    /// The first titles of a tile that is being opened, until all come.
    pub fn preview(&mut self, items: &[Item]) {
        self.set(items.to_vec(), vec![]);
        self.loading_more = !items.is_empty();
        self.loading = items.is_empty();
        self.of_tile = true;
    }

    /// It stands at its start with these titles first: they can go back to
    /// where they came from.
    pub fn begins_with(&self, items: &[Item], now: f64) -> bool {
        let first = self.order.iter().filter_map(|&i| self.items.get(i)).map(|i| i.id);
        self.scroll.value(now) < 4.0 && !items.is_empty() && items.iter().map(|i| i.id).eq(first.take(items.len()))
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.badges.clear();
        self.days.clear();
        self.order.clear();
        self.index = 0;
        self.scroll.snap(0.0);
        self.loading = true;
        self.failed = false;
        self.has_more = false;
        self.loading_more = false;
    }

    /// Removes the focused title (or `id`), keeping the focus near.
    pub fn remove(&mut self, id: u64) {
        let Some(at) = self.items.iter().position(|i| i.id == id) else { return };
        self.set_out();
        let item = self.items.remove(at);
        self.gone = self.drawn.borrow().get(&id).map(|&place| (item, place));
        if at < self.badges.len() {
            self.badges.remove(at);
        }
        if at < self.days.len() {
            self.days.remove(at);
        }
        self.order.retain(|&i| i != at);
        for i in &mut self.order {
            if *i > at {
                *i -= 1;
            }
        }
        self.index = self.index.min(self.order.len().saturating_sub(1));
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn focused(&self) -> Option<&Item> {
        self.order.get(self.index).and_then(|&i| self.items.get(i))
    }

    /// Middle of the focused card, as last drawn.
    pub fn focus_x(&self) -> f32 {
        let hits = self.hits.borrow();
        hits.iter().find(|(_, pos)| *pos == self.index).map_or(400.0, |(r, _)| r[0] + r[2] / 2.0)
    }

    /// Shows the items in this order (indices into `items`); the focus goes
    /// to the first card.
    pub fn reorder(&mut self, order: Vec<usize>) {
        self.set_out();
        self.order = order;
        self.focus(0);
    }

    /// The cards are about to stand differently: they go from where they
    /// are now.
    fn set_out(&mut self) {
        self.gone = None;
        *self.moved.borrow_mut() = self.drawn.borrow().clone();
    }

    /// How far a card is from its place at `x`, `y`, and how visible.
    /// `in_sight`: its place is on the screen.
    fn on_its_way(&self, p: &mut Painter, id: u64, x: f32, y: f32, in_sight: bool) -> (f32, f32, f32) {
        let key = |n: u64| Moves("cell", id, self.name << 2 | n);
        if let Some(from) = self.moved.borrow().get(&id) {
            p.motion.put(key(0), from.0 - x, LAYER);
            p.motion.put(key(1), from.1 - y, LAYER);
        } else if in_sight && !self.moved.borrow().is_empty() {
            // It comes from out of sight.
            p.motion.put(key(2), 0.0, FADE);
        }
        let mut now = |n: u64, rest: f32, way| p.motion.peek(key(n)).map_or(rest, |_| p.motion.to(key(n), rest, way));
        (now(0, 0.0, LAYER), now(1, 0.0, LAYER), now(2, 1.0, FADE))
    }

    pub fn focus(&mut self, index: usize) {
        self.index = index.min(self.order.len().saturating_sub(1));
    }

    /// Arrows, CH+ and CH− (a screen of rows) and OK.
    pub fn press(&mut self, b: Button, columns: usize, page_rows: usize, now: f64) -> Key {
        let count = self.order.len();
        if count == 0 {
            return match b {
                Button::Left => Key::LeftEdge,
                Button::Up => Key::TopEdge,
                _ => Key::None,
            };
        }
        let columns = columns.max(1);
        let index = self.index.min(count - 1);
        let next = match b {
            Button::Left if index.is_multiple_of(columns) => return Key::LeftEdge,
            Button::Left => index - 1,
            Button::Right => (index + 1).min(count - 1),
            Button::Up if index < columns => return Key::TopEdge,
            Button::Up => index - columns,
            Button::Down if index + columns < count => index + columns,
            // The last row may be short: Down goes to its last card.
            Button::Down if index / columns < (count - 1) / columns => count - 1,
            Button::Down => {
                self.scroll.bump(EDGE_PUSH, now);
                return Key::BottomEdge;
            }
            Button::ChannelDown => (index + page_rows * columns).min(count - 1),
            Button::ChannelUp => index.saturating_sub(page_rows * columns).max(index % columns),
            Button::Ok => return Key::Open(self.order[index]),
            _ => return Key::None,
        };
        self.focus(next);
        self.went.set(match b {
            Button::Left => (-1.0, 0.0),
            Button::Right => (1.0, 0.0),
            Button::Up | Button::ChannelUp => (0.0, -1.0),
            _ => (0.0, 1.0),
        });
        Key::Moved
    }

    /// Rows of cards.
    pub fn rows(&self, columns: usize) -> usize {
        self.order.len().div_ceil(columns.max(1))
    }

    /// Between a row of cards and what follows it.
    fn row_gap(&self) -> f32 {
        if self.by_day { DAYS_GAP } else { GRID_ROW_GAP }
    }

    /// What stands above the cards of a row: the names of their days.
    fn head(&self) -> f32 {
        if self.by_day { DAYS_H } else { 0.0 }
    }

    fn pitch(&self, view_w: f32) -> f32 {
        self.head() + layout(view_w, self.by_day).1.height() + self.row_gap()
    }

    /// Top of row `row` from the grid's top, unscrolled.
    fn row_top(&self, row: usize, view_w: f32) -> f32 {
        row as f32 * self.pitch(view_w)
    }

    /// The scroll with the focus in `row`, in a window `view_h` high: the
    /// row stands at its top; the last ones, once all are there, at its
    /// bottom.
    fn scroll_for(&self, row: usize, view_w: f32, view_h: f32) -> f32 {
        let rows = self.rows(layout(view_w, self.by_day).0);
        let more = if self.has_more { self.pitch(view_w) } else { 0.0 };
        let whole = self.row_top(rows, view_w) - self.row_gap() + GRID_END + more;
        browse::scroll_for(self.row_top(row, view_w), whole, view_h)
    }

    /// Scrolls to the focused card.
    pub fn follow(&mut self, view_w: f32, view_h: f32, now: f64) {
        let (columns, _) = layout(view_w, self.by_day);
        let to = self.scroll_for(self.index / columns.max(1), view_w, view_h);
        self.scroll.scroll_to(to, now, view_h);
    }

    /// Wheel notches: about a third of a card per notch.
    pub fn wheel(&mut self, notches: i32, view_w: f32, view_h: f32, now: f64) {
        let (columns, style) = layout(view_w, self.by_day);
        let max = self.scroll_for(self.rows(columns).saturating_sub(1), view_w, view_h);
        let to = (self.scroll.target() - notches as f32 * style.height() / 3.0).clamp(0.0, max);
        self.scroll.wheel_to(to, now);
    }

    /// Fewer than two rows are left below what the wheel has come to.
    pub fn near_end(&self, view_w: f32, view_h: f32) -> bool {
        let rows = self.rows(layout(view_w, self.by_day).0);
        self.scroll.target() + view_h > self.row_top(rows.saturating_sub(2), view_w)
    }

    /// Whether more should be asked for: the focus within two rows of the
    /// end (the web app's paging).
    pub fn wants_more(&self, columns: usize) -> bool {
        let columns = columns.max(1);
        self.has_more && !self.loading_more && self.index / columns + 2 >= self.rows(columns).saturating_sub(1)
    }

    /// The names of the days above the cards, once in every row, with a line
    /// to the last card of the day in it. The day of the title in focus is
    /// brighter.
    fn draw_days(&self, p: &mut Painter, view_w: f32, top: f32, bottom: f32, scroll: f32, has_focus: bool) {
        let (columns, style) = layout(view_w, true);
        let step = style.poster_w + DAY_CARD_GAP;
        let (count, today) = (self.order.len(), crate::kinopub::local_day(crate::probe::unix_now() as i64));
        let mine = if has_focus { self.day_at(self.index) } else { 0 };
        for row in 0..count.div_ceil(columns) {
            let y = top + self.row_top(row, view_w) - scroll;
            if y + DAYS_H < top - browse::EDGE.0 || y > bottom {
                continue;
            }
            let end = ((row + 1) * columns).min(count);
            let mut from = row * columns;
            while from < end {
                let day = self.day_at(from);
                let to = (from + 1..end).find(|&pos| self.day_at(pos) != day).unwrap_or(end);
                let (at, last) = (from % columns, to - 1 - row * columns);
                from = to;
                if day == 0 {
                    continue;
                }
                let key = |n: u64| Moves("day", day as u64, (self.name << 2 | n) << 32 | row as u64);
                let x = p.motion.to(key(0), theme::LEFT + at as f32 * step, LAYER);
                let right = p.motion.to(key(1), theme::LEFT + last as f32 * step + style.poster_w, LAYER);
                let lit = p.motion.to(key(2), if day == mine { 1.0 } else { 0.0 }, FADE).clamp(0.0, 1.0);
                let name = crate::i18n::day(day, today, p.lang);
                let w = p.text_box(MEDIUM, 26.0, 34.0, x, y, &name, alpha(WHITE, 0.62 + 0.38 * lit), right - x + 8.0);
                p.rect(x + w + 16.0, y + 18.0, right - x - w - 16.0, 2.0, alpha(WHITE, 0.14 + 0.10 * lit));
            }
        }
    }

    /// Draws the cards between `top` and `bottom` (base units), the first
    /// row at `top` minus `scroll`; `has_focus` when the grid holds the
    /// page's focus. Rows that leave at the top dissolve under the header.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, p: &mut Painter, view_w: f32, top: f32, bottom: f32, scroll: f32, has_focus: bool, now: f64) {
        let (columns, style) = layout(view_w, self.by_day);
        let gap = if self.by_day { DAY_CARD_GAP } else { GRID_GAP };
        let (pitch_x, pitch_y) = (style.poster_w + gap, self.pitch(view_w));
        let count = if self.loading && self.order.is_empty() { columns * 2 } else { self.order.len() };
        // Empty places after the last card while the next page loads.
        let shown = count + if self.loading_more { columns - count % columns } else { 0 };
        let mut hits = self.hits.borrow_mut();
        hits.clear();
        // The notes in the app's language («3 {new}» → «3 new episodes»).
        let lang = p.lang;
        let notes: Vec<Option<String>> = (0..count)
            .map(|pos| {
                let badge = self.order.get(pos).and_then(|&i| self.badges.get(i)).and_then(|b| b.as_deref());
                badge.map(|b| crate::i18n::note(b, lang))
            })
            .collect();
        let title = self.focused().filter(|_| has_focus).map(|i| i.id);
        if self.in_focus.get().0 != title {
            self.in_focus.set((title, now));
        }
        let since = self.in_focus.get().1;
        let mut cards = Vec::new();
        if !self.moved.borrow().is_empty() {
            self.set_off.set(now);
        }
        let on_the_way = now - self.set_off.get() < ON_THE_WAY;
        if let Some((item, (x, y))) = self.gone.as_ref().filter(|_| on_the_way) {
            let key = Moves("cell", item.id, self.name << 2 | 3);
            let left = p.motion.from(key, 1.0, 0.0, FADE);
            cards.push(CardDraw {
                x: *x,
                y: *y,
                id: look::name_of("gone", self.name, item.id),
                item: Some(item),
                style,
                focused: false,
                poster: p.poster(item, &style, 0),
                alpha: left.clamp(0.0, 1.0),
                focus_age: 0.0,
                note: None,
                note_new: false,
                below: 1.0,
            });
        }
        let mut drawn = self.drawn.borrow_mut();
        drawn.clear();
        let mut flying = Vec::new();
        let unfold = self.unfold.take();
        let tile = unfold.and_then(|u| if let Seen::Tile(t) = u.seen { Some((t, u.v)) } else { None });
        let focus_row = self.index / columns;
        for pos in 0..shown {
            let row = pos / columns;
            let y = top + row as f32 * pitch_y + self.head() - scroll;
            let x = theme::LEFT + (pos % columns) as f32 * pitch_x;
            let item = self.order.get(pos).filter(|_| pos < count).and_then(|&i| self.items.get(i));
            let priority = (row as i32 - focus_row as i32).abs() * 20 + (pos as i32 - self.index as i32).abs();
            let in_sight = |y: f32| y + style.height() >= top - browse::EDGE.0 && y <= bottom;
            let (dx, dy, came) = match item.filter(|_| on_the_way) {
                Some(item) => self.on_its_way(p, item.id, x, y, in_sight(y)),
                None => (0.0, 0.0, 1.0),
            };
            if !in_sight(y + dy) {
                if let Some(item) = item {
                    p.prefetch(item, &style, 10_000 + priority);
                }
                continue;
            }
            let focused = has_focus && pos == self.index && item.is_some();
            let mut poster = item.and_then(|item| p.poster(item, &style, priority));
            if self.of_tile
                && pos < covers::POSTERS
                && poster.is_none_or(|(_, age)| age < look::FADE_IN)
                && let Some(item) = item
            {
                let (width, height) = covers::fan_size(p);
                let key = ImageKey { id: item.id, width, height };
                poster = p.images.get(key, 0, || Source::Url(item.poster.clone())).or(poster);
            }
            if let Some(item) = item {
                hits.push(([x, y, style.poster_w, style.height()], pos));
                drawn.insert(item.id, (x + dx, y + dy));
            }
            let id = look::name_of("grid", self.name, item.map_or(pos as u64, |i| i.id));
            if focused {
                let (dx, dy) = self.went.take();
                look::lean(p, id, dx, dy);
            }
            let flies = tile.is_some() && item.is_some() && pos < covers::POSTERS;
            let card = CardDraw {
                x: x + dx,
                y: y + dy + unfold.map_or(0.0, |u| u.lower(pos)),
                id,
                item,
                style,
                focused,
                poster,
                alpha: came * unfold.map_or(1.0, |u| u.shown(pos)),
                focus_age: now - since,
                note: notes.get(pos).and_then(|n| n.as_deref()),
                note_new: self.badges_new,
                below: 1.0,
            };
            if flies { flying.push((pos, card)) } else { cards.push(card) }
        }
        drop(hits);
        self.moved.borrow_mut().clear();
        p.under(top);
        if self.by_day {
            self.draw_days(p, view_w, top, bottom, scroll, has_focus);
        }
        look::draw_cards(p, &cards);
        // Each poster lies on the one to its right, as in the tile.
        if let Some((tile, v)) = tile {
            for (j, card) in flying.into_iter().rev() {
                covers::fly(p, tile, v, j, card);
            }
        }
        p.whole();
    }

    /// The card under a point, as last drawn.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.hits
            .borrow()
            .iter()
            .find(|(r, _)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
            .map(|(_, i)| *i)
    }

    /// For the test channel: counts and the focus, never titles.
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self) -> String {
        format!(
            "{{\"items\":{},\"index\":{},\"loading\":{},\"loading_more\":{},\"has_more\":{},\"failed\":{},\"imdb_below_5\":[{}]}}",
            self.order.len(),
            self.index,
            self.loading,
            self.loading_more,
            self.has_more,
            self.failed,
            self.order
                .iter()
                .enumerate()
                .filter(|(_, i)| self.items.get(**i).is_some_and(|it| it.imdb > 0.0 && it.imdb < 5.0))
                .map(|(pos, _)| pos.to_string())
                .take(30)
                .collect::<Vec<_>>()
                .join(",")
        )
    }
}

/// Base-unit bottom of a page's content.
pub fn bottom(view_h: f32) -> f32 {
    view_h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: u64) -> Vec<Item> {
        (1..=n).map(|id| Item { id, ..Item::default() }).collect()
    }

    #[test]
    fn moves_like_the_web_grid() {
        let mut g = CardGrid::default();
        g.set(items(10), vec![]);
        assert_eq!(g.press(Button::Left, 4, 2, 0.0), Key::LeftEdge);
        assert_eq!(g.press(Button::Up, 4, 2, 0.0), Key::TopEdge);
        assert_eq!(g.press(Button::Down, 4, 2, 0.0), Key::Moved);
        assert_eq!(g.index, 4);
        g.press(Button::Right, 4, 2, 0.0);
        g.press(Button::Down, 4, 2, 0.0);
        assert_eq!(g.index, 9, "the short last row: its last card");
        assert_eq!(g.press(Button::Down, 4, 2, 0.0), Key::BottomEdge);
        assert_eq!(g.press(Button::Ok, 4, 2, 0.0), Key::Open(9));
        g.press(Button::ChannelUp, 4, 2, 0.0);
        assert_eq!(g.index, 1);
        // A sort changes what OK opens.
        g.reorder(vec![9, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
        assert_eq!(g.press(Button::Ok, 4, 2, 0.0), Key::Open(9));
        g.remove(10);
        assert_eq!(g.len(), 9);
        assert_eq!(g.focused().map(|i| i.id), Some(9));
        g.append(items(12), vec![]);
        assert_eq!(g.len(), 12, "only the ones not shown");
    }

    #[test]
    fn cards_can_go_back_only_from_where_they_came() {
        let mut g = CardGrid::default();
        g.preview(&items(3));
        assert!(g.loading_more && !g.loading, "three posters and empty places");
        g.set(items(10), vec![]);
        let tile = items(3);
        assert!(g.begins_with(&tile, 0.0));
        g.reorder(vec![9, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
        assert!(!g.begins_with(&tile, 0.0), "sorted: other posters come first");
        g.reorder((0..10).collect());
        g.scroll.snap(300.0);
        assert!(!g.begins_with(&tile, 0.0), "scrolled: they are out of sight");
        assert!(!g.begins_with(&[], 0.0));
    }
}
