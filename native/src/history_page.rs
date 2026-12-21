//! History (HistoryScreen.tsx): series and films watched, newest first.
//! The hub shows two rows of each with «See all»; a full list pages on.
//! Red takes a title out of the history.

use std::cell::Cell;
use std::collections::HashSet;

use crate::anim::Tween;
use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{GRID_PAD_X, MENU_W};
use crate::browse_ui::{Painter, RED, WHITE};
use crate::cardgrid::{self, CardGrid, Key};
use crate::gfx::Color;
use crate::i18n::tr;
use crate::input::Button;
use crate::kinopub::Item;
use crate::lists::{HistoryEntry, is_series_type};
use crate::pages::{PageOut, centred_note, spinner, title};
use crate::text::{BOLD, MEDIUM};

/// Rows of each kind on the hub (PREVIEW_ROWS).
const PREVIEW_ROWS: usize = 2;
/// Pages the hub reads at most, and how many of each kind it wants.
const HUB_MAX_PAGES: u32 = 4;
const HUB_TARGET: usize = 16;
const SECTION_HEADER: f32 = 56.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    SeriesAll,
    #[default]
    Series,
    MoviesAll,
    Movies,
}

#[derive(Default)]
pub struct Section {
    pub grid: CardGrid,
}

#[derive(Default)]
pub struct HistoryPage {
    pub series: Section,
    pub movies: Section,
    /// The full list of one kind (series true), when opened.
    pub list: Option<(bool, CardGrid)>,
    pub focus: Focus,
    pub wanted: Vec<(Call, Ticket)>,
    pub stale: bool,
    requested: bool,
    loading: bool,
    failed: bool,
    hub_entries: Vec<HistoryEntry>,
    hub_more: bool,
    list_page: u32,
    list_seen: HashSet<u64>,
    /// The hub's own scroll (both sections).
    scroll: Tween,
    top: Cell<f32>,
    /// «See all» buttons as drawn: series, movies.
    see_all: Cell<[Option<[f32; 4]>; 2]>,
}

/// A history entry as a card: a series shows its episode's frame and
/// «S2E5».
fn card(e: &HistoryEntry) -> (Item, Option<String>) {
    let mut item = e.item.clone();
    if !e.thumbnail.is_empty() {
        item.poster = e.thumbnail.clone();
    }
    // History cards show no progress bars.
    item.watched = 0.0;
    item.episodes = None;
    (item, e.episode.map(|(s, ep)| format!("S{s}E{ep}")))
}

/// splitHistoryItems: by kind, the first entry of each title.
fn split(entries: &[HistoryEntry], series: bool) -> (Vec<Item>, Vec<Option<String>>) {
    let mut seen = HashSet::new();
    entries.iter().filter(|e| is_series_type(&e.item.kind) == series && seen.insert(e.item.id)).map(card).unzip()
}

impl HistoryPage {
    pub fn opened(&mut self, _now: f64) {
        if !self.requested || self.stale {
            self.requested = true;
            self.stale = false;
            self.load_hub();
        }
    }

    fn load_hub(&mut self) {
        self.loading = true;
        self.failed = false;
        self.hub_entries.clear();
        self.wanted.push((Call::History { page: 1 }, Ticket::History { page: 1 }));
    }

    fn hub_counts(&self) -> (usize, usize) {
        let (s, _) = split(&self.hub_entries, true);
        let (m, _) = split(&self.hub_entries, false);
        (s.len(), m.len())
    }

    fn fill_hub(&mut self) {
        let (s, sb) = split(&self.hub_entries, true);
        let (m, mb) = split(&self.hub_entries, false);
        self.series.grid.landscape = true;
        self.series.grid.hide_year = true;
        self.series.grid.set(s, sb);
        self.movies.grid.set(m, mb);
        if self.series.grid.is_empty() {
            self.focus = Focus::Movies;
        }
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, _now: f64) {
        match ticket {
            Ticket::History { page } => {
                let Ok(Data::History(h)) = answer.as_deref() else {
                    if self.list.is_none() {
                        self.loading = false;
                        self.failed = self.hub_entries.is_empty();
                        self.fill_hub();
                    } else if let Some((_, g)) = &mut self.list {
                        g.loading = false;
                        g.loading_more = false;
                        g.has_more = false;
                        g.failed = g.is_empty();
                    }
                    return;
                };
                let more = *page < h.total;
                match &mut self.list {
                    None => {
                        self.hub_entries.extend(h.entries.iter().cloned());
                        let (s, m) = self.hub_counts();
                        if more && *page < HUB_MAX_PAGES && (s < HUB_TARGET || m < HUB_TARGET) {
                            let next = page + 1;
                            self.wanted.push((Call::History { page: next }, Ticket::History { page: next }));
                        } else {
                            self.hub_more = more;
                            self.loading = false;
                            self.fill_hub();
                        }
                    }
                    Some((series, g)) => {
                        let mut items = Vec::new();
                        let mut badges = Vec::new();
                        for e in h.entries.iter().filter(|e| is_series_type(&e.item.kind) == *series) {
                            if self.list_seen.insert(e.item.id) {
                                let (item, badge) = card(e);
                                items.push(item);
                                badges.push(badge);
                            }
                        }
                        if g.loading {
                            g.set(items, badges);
                        } else {
                            g.append(items, badges);
                        }
                        g.has_more = more;
                        self.list_page = *page;
                        // As openFullList: at least four rows before
                        // showing, and a page that added nothing asks for
                        // the next.
                        if more && (g.len() < 24 || g.loading_more) {
                            g.loading_more = true;
                            let next = page + 1;
                            self.wanted.push((Call::History { page: next }, Ticket::History { page: next }));
                        }
                    }
                }
            }
            Ticket::ClearHistory { id } if answer.is_ok() => {
                self.hub_entries.retain(|e| e.item.id != *id);
                self.series.grid.remove(*id);
                self.movies.grid.remove(*id);
                if let Some((_, g)) = &mut self.list {
                    g.remove(*id);
                }
            }
            _ => {}
        }
    }

    fn shows_all(&self, series: bool, columns: usize) -> bool {
        let g = if series { &self.series.grid } else { &self.movies.grid };
        g.len() > columns * PREVIEW_ROWS || self.hub_more
    }

    fn columns(view: (f32, f32)) -> usize {
        cardgrid::layout(view.0, false).0
    }

    fn open_list(&mut self, series: bool) {
        let mut g = if series { CardGrid::landscape() } else { CardGrid::default() };
        g.loading = true;
        self.list = Some((series, g));
        self.list_seen.clear();
        self.list_page = 1;
        self.wanted.push((Call::History { page: 1 }, Ticket::History { page: 1 }));
    }

    fn back_to_hub(&mut self) {
        let series = self.list.take().is_some_and(|(s, _)| s);
        self.focus = if series { Focus::Series } else { Focus::Movies };
    }

    /// Red: the focused title leaves the history.
    fn clear_focused(&mut self) {
        let item = match (&self.list, self.focus) {
            (Some((_, g)), _) => g.focused(),
            (None, Focus::Series) => self.series.grid.focused(),
            (None, Focus::Movies) => self.movies.grid.focused(),
            _ => None,
        };
        if let Some(id) = item.map(|i| i.id) {
            self.wanted.push((Call::ClearHistory(id), Ticket::ClearHistory { id }));
        }
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        if self.loading {
            return if matches!(b, Button::Left | Button::Back) { PageOut::Menu } else { PageOut::None };
        }
        if self.failed {
            return match b {
                Button::Ok => {
                    self.load_hub();
                    PageOut::None
                }
                Button::Left | Button::Back => PageOut::Menu,
                _ => PageOut::None,
            };
        }
        let columns = Self::columns(view);
        if b == Button::Red {
            self.clear_focused();
            return PageOut::None;
        }
        if let Some((_, g)) = &mut self.list {
            let view_h = cardgrid::bottom(view.1) - self.top.get();
            let rows = (view_h / cardgrid::layout(view.0, g.landscape).1.height()).round().max(1.0) as usize;
            if b == Button::Back {
                self.back_to_hub();
                return PageOut::None;
            }
            match g.press(b, columns, rows, now) {
                Key::LeftEdge => {
                    self.back_to_hub();
                    return PageOut::None;
                }
                Key::Open(i) => return PageOut::Open(Box::new(g.items[i].clone())),
                _ => {}
            }
            g.follow(view.0, view_h, now);
            if g.wants_more(columns) {
                g.loading_more = true;
                let next = self.list_page + 1;
                self.wanted.push((Call::History { page: next }, Ticket::History { page: next }));
            }
            return PageOut::None;
        }
        if b == Button::Back {
            return PageOut::Menu;
        }
        let series_all = self.shows_all(true, columns);
        let movies_all = self.shows_all(false, columns);
        match self.focus {
            Focus::SeriesAll | Focus::MoviesAll => {
                let series = self.focus == Focus::SeriesAll;
                match b {
                    Button::Left => return PageOut::Menu,
                    Button::Ok => self.open_list(series),
                    Button::Down if series => {
                        if !self.series.grid.is_empty() {
                            self.focus = Focus::Series;
                            self.series.grid.focus(0, now);
                        } else if movies_all {
                            self.focus = Focus::MoviesAll;
                        } else if !self.movies.grid.is_empty() {
                            self.focus = Focus::Movies;
                            self.movies.grid.focus(0, now);
                        }
                    }
                    Button::Down => {
                        if !self.movies.grid.is_empty() {
                            self.focus = Focus::Movies;
                            self.movies.grid.focus(0, now);
                        }
                    }
                    Button::Up if !series => {
                        if !self.series.grid.is_empty() {
                            let shown = self.series.grid.len().min(columns * PREVIEW_ROWS);
                            self.focus = Focus::Series;
                            self.series.grid.focus((shown - 1) / columns * columns, now);
                        } else if series_all {
                            self.focus = Focus::SeriesAll;
                        }
                    }
                    _ => {}
                }
            }
            Focus::Series | Focus::Movies => {
                let series = self.focus == Focus::Series;
                let grid = if series { &mut self.series.grid } else { &mut self.movies.grid };
                // Only the preview rows can take the focus.
                let shown = grid.len().min(columns * PREVIEW_ROWS);
                let index = grid.index.min(shown.saturating_sub(1));
                let key = match b {
                    Button::Down if index + columns >= shown => Key::BottomEdge,
                    Button::Right if index + 1 >= shown => Key::None,
                    Button::ChannelUp | Button::ChannelDown => Key::None,
                    _ => grid.press(b, columns, PREVIEW_ROWS, now),
                };
                match key {
                    Key::LeftEdge => return PageOut::Menu,
                    Key::Open(i) => return PageOut::Open(Box::new(grid.items[i].clone())),
                    Key::TopEdge if series => {
                        if series_all {
                            self.focus = Focus::SeriesAll;
                        }
                    }
                    Key::TopEdge => {
                        let col = index % columns;
                        if movies_all {
                            self.focus = Focus::MoviesAll;
                        } else if !self.series.grid.is_empty() {
                            let s_shown = self.series.grid.len().min(columns * PREVIEW_ROWS);
                            let last_row = (s_shown - 1) / columns * columns;
                            self.focus = Focus::Series;
                            self.series.grid.focus((last_row + col).min(s_shown - 1), now);
                        }
                    }
                    Key::BottomEdge if series => {
                        let col = index % columns;
                        if movies_all && self.movies.grid.is_empty() {
                            self.focus = Focus::MoviesAll;
                        } else if !self.movies.grid.is_empty() {
                            self.focus = Focus::Movies;
                            let m_shown = self.movies.grid.len().min(columns * PREVIEW_ROWS);
                            self.movies.grid.focus(col.min(m_shown - 1), now);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.follow_hub(view, now);
        PageOut::None
    }

    /// The hub's height above each part, to keep the focus in view.
    fn hub_layout(&self, view: (f32, f32)) -> [(f32, f32); 4] {
        let columns = Self::columns(view);
        let rows = |g: &CardGrid| g.len().min(columns * PREVIEW_ROWS).div_ceil(columns);
        let height = |g: &CardGrid| {
            let (_, style) = cardgrid::layout(view.0, g.landscape);
            cardgrid_rows_h(rows(g), style.height())
        };
        let mut y = 0.0;
        let mut out = [(0.0, 0.0); 4];
        if !self.series.grid.is_empty() {
            out[0] = (y, SECTION_HEADER);
            y += SECTION_HEADER;
            let h = height(&self.series.grid);
            out[1] = (y, h);
            y += h;
        }
        if !self.movies.grid.is_empty() {
            out[2] = (y, SECTION_HEADER);
            y += SECTION_HEADER;
            out[3] = (y, height(&self.movies.grid));
        }
        out
    }

    fn follow_hub(&mut self, view: (f32, f32), now: f64) {
        let parts = self.hub_layout(view);
        let view_h = cardgrid::bottom(view.1) - self.top.get();
        let columns = Self::columns(view);
        let (top, h) = match self.focus {
            Focus::SeriesAll => parts[0],
            Focus::MoviesAll => parts[2],
            Focus::Series | Focus::Movies => {
                let (g, (y0, _)) = if self.focus == Focus::Series {
                    (&self.series.grid, parts[1])
                } else {
                    (&self.movies.grid, parts[3])
                };
                let (_, style) = cardgrid::layout(view.0, g.landscape);
                let row = g.index / columns;
                (y0 + g.row_top(row, view.0), style.height())
            }
        };
        let current = self.scroll.target();
        let target = if top < current + 24.0 {
            (top - SECTION_HEADER).max(0.0)
        } else if top + h > current + view_h - 24.0 {
            top + h - view_h + 24.0
        } else {
            current
        };
        self.scroll.scroll_to(target.max(0.0), now, view_h);
    }

    pub fn moving(&self, now: f64) -> bool {
        self.scroll.moving(now) || self.list.as_ref().is_some_and(|(_, g)| g.scroll.moving(now))
    }

    pub fn pointer(&mut self, x: f32, y: f32, now: f64) -> bool {
        if let Some((_, g)) = &mut self.list {
            return match g.hit(x, y) {
                Some(pos) => {
                    g.focus(pos, now);
                    true
                }
                None => false,
            };
        }
        let [series_all, movies_all] = self.see_all.get();
        let inside =
            |r: Option<[f32; 4]>| r.is_some_and(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]);
        if inside(series_all) {
            self.focus = Focus::SeriesAll;
            return true;
        }
        if inside(movies_all) {
            self.focus = Focus::MoviesAll;
            return true;
        }
        if let Some(pos) = self.series.grid.hit(x, y) {
            self.focus = Focus::Series;
            self.series.grid.focus(pos, now);
            return true;
        }
        if let Some(pos) = self.movies.grid.hit(x, y) {
            self.focus = Focus::Movies;
            self.movies.grid.focus(pos, now);
            return true;
        }
        false
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), now: f64) {
        let view_h = cardgrid::bottom(view.1) - self.top.get();
        if let Some((_, g)) = &mut self.list {
            g.wheel(notches, view.0, view_h, now);
            return;
        }
        let parts = self.hub_layout(view);
        let total = parts[3].0 + parts[3].1.max(parts[1].1);
        let max = (total - view_h).max(0.0);
        self.scroll.wheel_to((self.scroll.target() - notches as f32 * 120.0).clamp(0.0, max), now);
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        let now = p.now;
        let heading = match &self.list {
            None => tr(lang, "menuHistory").to_owned(),
            Some((series, _)) => {
                format!(
                    "{} · {}",
                    tr(lang, "menuHistory"),
                    tr(lang, if *series { "categorySeries" } else { "categoryMovies" })
                )
            }
        };
        let top = title(p, view.0, &heading);
        self.top.set(top);
        let bottom = cardgrid::bottom(view.1);
        if let Some((_, g)) = &self.list {
            if !g.loading && g.is_empty() {
                centred_note(p, view, top + 120.0, tr(lang, "errorNoItems"));
            } else {
                g.draw(p, view.0, top, bottom, g.scroll.value(now).round(), has_focus, None, now);
            }
            return;
        }
        if self.loading {
            spinner(p, view, view.1 / 2.0);
            return;
        }
        if self.failed {
            centred_note(p, view, top + 120.0, tr(lang, "errorLoading"));
            centred_note(p, view, top + 150.0, &format!("OK — {}", tr(lang, "retry")));
            return;
        }
        if self.series.grid.is_empty() && self.movies.grid.is_empty() {
            centred_note(p, view, top + 120.0, tr(lang, "errorNoItems"));
            return;
        }
        let parts = self.hub_layout(view);
        let scroll = self.scroll.value(now).round();
        let columns = Self::columns(view);
        let mut see_all = [None, None];
        p.clip(MENU_W, top, view.0 - MENU_W, bottom - top);
        for (series, header, grid_part) in [(true, parts[0], parts[1]), (false, parts[2], parts[3])] {
            let grid = if series { &self.series.grid } else { &self.movies.grid };
            if grid.is_empty() {
                continue;
            }
            let hy = top + header.0 - scroll;
            let left = MENU_W + GRID_PAD_X;
            let name = tr(lang, if series { "categorySeries" } else { "categoryMovies" });
            p.text_box(BOLD, 22.0, SECTION_HEADER, left, hy, name, WHITE, 600.0);
            if self.shows_all(series, columns) {
                let label = tr(lang, "seeAll");
                let w = p.measure(MEDIUM, 20.0, label) + 36.0;
                let (bx, by) = (view.0 - GRID_PAD_X - 8.0 - w, hy + 8.0);
                let focused = has_focus && self.focus == if series { Focus::SeriesAll } else { Focus::MoviesAll };
                if focused {
                    p.bordered(bx, by, w, 40.0, 6.0, 2.0, RED, Color([229, 9, 20, 46]));
                }
                let fg = if focused { WHITE } else { Color([255, 255, 255, 191]) };
                p.text_box(MEDIUM, 20.0, 40.0, bx + 18.0, by, label, fg, w);
                see_all[usize::from(!series)] = Some([bx, by, w, 40.0]);
            }
            let focus = has_focus && self.focus == if series { Focus::Series } else { Focus::Movies };
            grid.draw(p, view.0, top + grid_part.0 - scroll, bottom, 0.0, focus, Some(PREVIEW_ROWS), now);
        }
        p.unclip();
        self.see_all.set(see_all);
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self) -> String {
        let focus = match self.focus {
            Focus::SeriesAll => "series-all",
            Focus::Series => "series",
            Focus::MoviesAll => "movies-all",
            Focus::Movies => "movies",
        };
        let list = match &self.list {
            None => "null".to_owned(),
            Some((series, g)) => format!("{{\"series\":{series},\"grid\":{}}}", g.tree()),
        };
        format!(
            "{{\"role\":\"history\",\"loading\":{},\"failed\":{},\"focus\":\"{focus}\",\"series\":{},\"movies\":{},\"list\":{list}}}",
            self.loading,
            self.failed,
            self.series.grid.tree(),
            self.movies.grid.tree()
        )
    }
}

/// Height of `rows` rows of cards `card_h` high.
fn cardgrid_rows_h(rows: usize, card_h: f32) -> f32 {
    use crate::browse::{GRID_CELL_MARGIN, GRID_GAP};
    GRID_CELL_MARGIN + rows as f32 * (card_h + GRID_GAP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn entry(id: u64, kind: &str, ep: Option<(u32, u32)>) -> HistoryEntry {
        HistoryEntry {
            item: Item { id, kind: kind.into(), ..Item::default() },
            episode: ep,
            thumbnail: if ep.is_some() { format!("https://t/{id}.jpg") } else { String::new() },
        }
    }

    fn page(entries: Vec<HistoryEntry>, total: u32) -> Answer {
        Ok(Arc::new(Data::History(crate::lists::HistoryPage { entries, total })))
    }

    #[test]
    fn hub_reads_pages_until_it_has_enough_and_red_clears() {
        let mut h = HistoryPage::default();
        h.opened(0.0);
        assert_eq!(h.wanted.drain(..).count(), 1);
        let first: Vec<_> = (1..=10).map(|i| entry(i, "serial", Some((1, i as u32)))).collect();
        h.answer(&Ticket::History { page: 1 }, &page(first, 3), 0.0);
        let asked: Vec<_> = h.wanted.drain(..).map(|(_, t)| t).collect();
        assert_eq!(asked, vec![Ticket::History { page: 2 }], "too few of each: the next page");
        let second: Vec<_> = (11..=30).map(|i| entry(i, if i % 2 == 0 { "movie" } else { "serial" }, None)).collect();
        h.answer(&Ticket::History { page: 2 }, &page(second, 3), 0.0);
        // 20 series, 10 films: films still short of 16, so page 3.
        h.answer(&Ticket::History { page: 3 }, &page(vec![entry(1, "serial", Some((2, 1)))], 3), 0.0);
        assert!(!h.loading);
        assert_eq!(h.series.grid.len(), 20, "a title once, its newest episode");
        assert_eq!(h.series.grid.badges[0].as_deref(), Some("S1E1"));
        assert_eq!(h.series.grid.items[0].poster, "https://t/1.jpg");
        assert_eq!(h.movies.grid.len(), 10);
        // Red on the focused series.
        let view = (1920.0, 1080.0);
        h.press(Button::Red, view, 0.0);
        let (call, ticket) = h.wanted.pop().unwrap();
        assert_eq!(call, Call::ClearHistory(1));
        h.answer(&ticket, &Ok(Arc::new(Data::Done)), 0.0);
        assert_eq!(h.series.grid.len(), 19);
        // «See all» above the series, then the full list and back.
        h.press(Button::Up, view, 0.0);
        assert_eq!(h.focus, Focus::SeriesAll);
        h.press(Button::Ok, view, 0.0);
        assert!(h.list.is_some());
        h.press(Button::Back, view, 0.0);
        assert!(h.list.is_none());
        assert_eq!(h.focus, Focus::Series);
    }
}
