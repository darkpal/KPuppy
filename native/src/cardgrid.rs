//! A grid of title cards for stage 5's pages (search, history, bookmarks,
//! collections, «I'm watching»): the catalog grid's columns, cards, focus
//! growth and scrolling (VirtualGrid.tsx, createGridNavigationHandlers),
//! with its own focus and data, so each page can hold one or more.

use std::cell::RefCell;

use crate::anim::Tween;
use crate::browse::{CardStyle, GRID_BOTTOM_PAD, GRID_CELL_MARGIN, GRID_FOCUS_PAD, GRID_GAP, GRID_PAD_X, MENU_W};
use crate::browse_ui::{CardDraw, FOCUS_GROW, FOCUS_SCALE, Painter, draw_cards, draw_spinner, ease};
use crate::input::Button;
use crate::kinopub::Item;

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
    /// Badges by item index (see CardDraw::badge).
    pub badges: Vec<Option<String>>,
    /// The badges tell what is new («3 new»): amber; else plain (the
    /// history's «S2E5»).
    pub badges_new: bool,
    /// The order shown: indices into `items` (a sort).
    pub order: Vec<usize>,
    /// Focus: a position in `order`.
    pub index: usize,
    pub scroll: Tween,
    /// 16:9 cards (the history's series, with the episode's frame).
    pub landscape: bool,
    pub hide_year: bool,
    pub loading: bool,
    pub loading_more: bool,
    pub has_more: bool,
    pub failed: bool,
    focus_since: f64,
    prev: (usize, f64),
    /// Where the cards were drawn last: (box, position).
    pub hits: RefCell<Vec<([f32; 4], usize)>>,
}

impl Default for CardGrid {
    fn default() -> Self {
        CardGrid {
            items: Vec::new(),
            badges: Vec::new(),
            badges_new: false,
            order: Vec::new(),
            index: 0,
            scroll: Tween::new(0.0),
            landscape: false,
            hide_year: false,
            loading: true,
            loading_more: false,
            has_more: false,
            failed: false,
            focus_since: 0.0,
            prev: (usize::MAX, 0.0),
            hits: RefCell::new(Vec::new()),
        }
    }
}

/// Columns and card of a grid as wide as the content area (useGridLayout).
pub fn layout(view_w: f32, landscape: bool) -> (usize, CardStyle) {
    let (columns, width) = crate::browse::grid_layout(view_w);
    let mut style = crate::browse::grid_card(width);
    if landscape {
        // .history-series-grid: the poster box is 16:9.
        style.poster_h = (style.poster_w * 9.0 / 16.0).round();
    }
    (columns, style)
}

impl CardGrid {
    /// A grid with nothing to load yet (the search before a query).
    pub fn idle() -> CardGrid {
        CardGrid { loading: false, ..CardGrid::default() }
    }

    pub fn landscape() -> CardGrid {
        CardGrid { landscape: true, hide_year: true, ..CardGrid::default() }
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

    pub fn clear(&mut self) {
        self.items.clear();
        self.badges.clear();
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
        self.items.remove(at);
        if at < self.badges.len() {
            self.badges.remove(at);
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

    /// Shows the items in this order (indices into `items`); the focus goes
    /// to the first card.
    pub fn reorder(&mut self, order: Vec<usize>, now: f64) {
        self.order = order;
        self.focus(0, now);
    }

    pub fn focus(&mut self, index: usize, now: f64) {
        let index = index.min(self.order.len().saturating_sub(1));
        if index != self.index {
            self.prev = (self.index, now);
            self.index = index;
            self.focus_since = now;
        }
    }

    /// Keeps the focus where it is but counts the moment it arrived (the
    /// card grows in again when the grid takes the focus).
    pub fn touch(&mut self, now: f64) {
        self.focus_since = now;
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
            Button::Down => return Key::BottomEdge,
            Button::ChannelDown => (index + page_rows * columns).min(count - 1),
            Button::ChannelUp => index.saturating_sub(page_rows * columns).max(index % columns),
            Button::Ok => return Key::Open(self.order[index]),
            _ => return Key::None,
        };
        self.focus(next, now);
        Key::Moved
    }

    /// Rows of cards.
    pub fn rows(&self, columns: usize) -> usize {
        self.order.len().div_ceil(columns.max(1))
    }

    /// Height of all the cards.
    pub fn content_h(&self, view_w: f32) -> f32 {
        let (columns, style) = layout(view_w, self.landscape);
        let rows = self.rows(columns).max(if self.loading { 2 } else { 0 }) as f32;
        GRID_CELL_MARGIN + rows * (style.height() + GRID_GAP)
    }

    /// Top of row `row` from the grid's top, unscrolled.
    pub fn row_top(&self, row: usize, view_w: f32) -> f32 {
        let (_, style) = layout(view_w, self.landscape);
        GRID_CELL_MARGIN + row as f32 * (style.height() + GRID_GAP)
    }

    /// Scrolls so the focused card shows `view_h` high, with room to spare.
    pub fn follow(&mut self, view_w: f32, view_h: f32, now: f64) {
        let (columns, style) = layout(view_w, self.landscape);
        let row = self.index / columns.max(1);
        let top = self.row_top(row, view_w);
        let bottom = top + style.height();
        let current = self.scroll.target();
        let target = if top < current + GRID_FOCUS_PAD {
            (top - GRID_FOCUS_PAD).max(0.0)
        } else if bottom > current + view_h - GRID_FOCUS_PAD {
            bottom - view_h + GRID_FOCUS_PAD
        } else {
            current
        };
        let max = (self.content_h(view_w) - view_h).max(0.0);
        self.scroll.scroll_to(target.clamp(0.0, max.max(target.min(current))), now, view_h);
    }

    /// Wheel notches: about a third of a card per notch.
    pub fn wheel(&mut self, notches: i32, view_w: f32, view_h: f32, now: f64) {
        let (_, style) = layout(view_w, self.landscape);
        let max = (self.content_h(view_w) - view_h).max(0.0);
        let to = (self.scroll.target() - notches as f32 * style.height() / 3.0).clamp(0.0, max);
        self.scroll.wheel_to(to, now);
    }

    /// Whether more should be asked for: the focus within two rows of the
    /// end (the web app's paging).
    pub fn wants_more(&self, columns: usize) -> bool {
        let columns = columns.max(1);
        self.has_more && !self.loading_more && self.index / columns + 2 >= self.rows(columns).saturating_sub(1)
    }

    fn scale(&self, pos: usize, focused: bool, now: f64) -> f32 {
        if focused {
            1.0 + FOCUS_SCALE * ease(((now - self.focus_since) / FOCUS_GROW) as f32)
        } else if pos == self.prev.0 {
            1.0 + FOCUS_SCALE * (1.0 - ease(((now - self.prev.1) / FOCUS_GROW) as f32))
        } else {
            1.0
        }
    }

    /// Draws the cards between `top` and `bottom` (base units), the first
    /// row `GRID_CELL_MARGIN` below `top` minus `scroll`; `has_focus` when
    /// the grid holds the page's focus. `max_rows` shows only the first
    /// rows (the history's previews).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        p: &mut Painter,
        view_w: f32,
        top: f32,
        bottom: f32,
        scroll: f32,
        has_focus: bool,
        max_rows: Option<usize>,
        now: f64,
    ) {
        let (columns, style) = layout(view_w, self.landscape);
        let left = MENU_W + GRID_PAD_X + GRID_CELL_MARGIN;
        let (pitch_x, pitch_y) = (style.width + GRID_GAP, style.height() + GRID_GAP);
        let count = match (self.loading && self.order.is_empty(), max_rows) {
            (true, _) => columns * 2,
            (false, Some(rows)) => self.order.len().min(rows * columns),
            (false, None) => self.order.len(),
        };
        let mut hits = self.hits.borrow_mut();
        hits.clear();
        // Badge texts in the app's language («3 {new}» → «3 новых»).
        let word = crate::i18n::tr(p.lang, "newEpisodesCount");
        let badges: Vec<Option<String>> = (0..count)
            .map(|pos| {
                self.order
                    .get(pos)
                    .and_then(|&i| self.badges.get(i))
                    .and_then(|b| b.as_deref())
                    .map(|b| b.replace("{new}", word))
            })
            .collect();
        let mut cards = Vec::new();
        let focus_row = self.index / columns;
        for (pos, badge) in badges.iter().enumerate() {
            let row = pos / columns;
            let (x, y) =
                (left + (pos % columns) as f32 * pitch_x, top + GRID_CELL_MARGIN + row as f32 * pitch_y - scroll);
            let item = self.order.get(pos).and_then(|&i| self.items.get(i));
            let priority = (row as i32 - focus_row as i32).abs() * 20 + (pos as i32 - self.index as i32).abs();
            if y + style.height() < top || y > bottom {
                if let Some(item) = item {
                    p.prefetch(item, &style, 10_000 + priority);
                }
                continue;
            }
            let focused = has_focus && pos == self.index && item.is_some();
            let poster = item.and_then(|item| p.poster(item, &style, priority));
            let badge = badge.as_deref();
            hits.push(([x, y, style.width, style.height()], pos));
            cards.push(CardDraw {
                x,
                y,
                item,
                style,
                focused,
                scale: self.scale(pos, focused, now),
                poster,
                focus_age: now - self.focus_since,
                badge,
                badge_new: self.badges_new,
                hide_year: self.hide_year,
            });
        }
        drop(hits);
        p.clip(MENU_W, top, view_w - MENU_W, bottom - top);
        draw_cards(p, &cards);
        if self.loading_more {
            let rows = self.rows(columns) as f32;
            let y = top + GRID_CELL_MARGIN + rows * pitch_y - scroll;
            if y < bottom {
                draw_spinner(p, MENU_W + (view_w - MENU_W) / 2.0, y + 16.0, 12.0);
            }
        }
        p.unclip();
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
    view_h - GRID_BOTTOM_PAD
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
        g.reorder(vec![9, 8, 7, 6, 5, 4, 3, 2, 1, 0], 0.0);
        assert_eq!(g.press(Button::Ok, 4, 2, 0.0), Key::Open(9));
        g.remove(10);
        assert_eq!(g.len(), 9);
        assert_eq!(g.focused().map(|i| i.id), Some(9));
        g.append(items(12), vec![]);
        assert_eq!(g.len(), 12, "only the ones not shown");
    }
}
