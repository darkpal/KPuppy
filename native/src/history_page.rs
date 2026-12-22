//! History (HistoryScreen.tsx): series and films watched, newest first.
//! The hub shows two rows of each with «See all»; a full list pages on.
//! Red takes a title out of the history.

use std::cell::Cell;
use std::collections::HashSet;

use crate::anim::Tween;
use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{self, GRID_END, GRID_ROW_GAP, MenuId};
use crate::browse_ui::{Painter, WHITE, chip, chip_width};
use crate::cardgrid::{self, CardGrid, Key};
use crate::covers::{Seen, Unfold};
use crate::i18n::tr;
use crate::input::Button;
use crate::kinopub::Item;
use crate::lists::{HistoryEntry, is_series_type};
use crate::look;
use crate::motion::mix;
use crate::pages::{
    PageOut, UNDER_TABS, UNDER_TITLE, empty_note, heading, hint_line, inside, layer, outside, retry_note, spinner,
};
use crate::text::MEDIUM;
use crate::theme;

/// Rows of each kind on the hub (PREVIEW_ROWS).
const PREVIEW_ROWS: usize = 2;
/// Pages the hub reads at most, and how many of each kind it wants.
const HUB_MAX_PAGES: u32 = 4;
const HUB_TARGET: usize = 16;
const SECTION_HEADER: f32 = 66.0;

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
    /// The one closed last, while it goes back into the hub.
    closed: Option<(bool, CardGrid)>,
    pub focus: Focus,
    pub wanted: Vec<(Call, Ticket)>,
    pub stale: bool,
    requested: bool,
    loading: bool,
    failed: bool,
    hub_entries: Vec<HistoryEntry>,
    hub_more: bool,
    /// The last page read for the hub.
    hub_page: u32,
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
        self.list = None;
        self.loading = true;
        self.failed = false;
        self.hub_page = 0;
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
        self.series.grid.name = 1;
        self.movies.grid.name = 2;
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
                let read = if self.list.is_some() { self.list_page } else { self.hub_page };
                if *page != read + 1 {
                    // Asked for before the page was opened anew.
                    return;
                }
                match &mut self.list {
                    None => {
                        self.hub_entries.extend(h.entries.iter().cloned());
                        self.hub_page = *page;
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
                        let before = g.len();
                        let mut items = Vec::new();
                        let mut badges = Vec::new();
                        for e in h.entries.iter().filter(|e| is_series_type(&e.item.kind) == *series) {
                            if self.list_seen.insert(e.item.id) {
                                let (item, badge) = card(e);
                                items.push(item);
                                badges.push(badge);
                            }
                        }
                        g.append(items, badges);
                        g.has_more = more;
                        self.list_page = *page;
                        // As openFullList: at least four rows, and a page
                        // that added nothing asks for the next.
                        if more && (g.len() < 24 || g.len() == before) {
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

    fn shows_all(&self, series: bool, view: (f32, f32)) -> bool {
        let g = if series { &self.series.grid } else { &self.movies.grid };
        g.len() > Self::columns(view, series) * PREVIEW_ROWS || self.hub_more
    }

    /// Series stand as wide frames, films as posters.
    fn columns(view: (f32, f32), series: bool) -> usize {
        cardgrid::layout(view.0, series).0
    }

    /// The full list of one kind is open.
    pub fn inside(&self) -> bool {
        self.list.is_some()
    }

    pub fn focused_grid(&self) -> Option<&CardGrid> {
        match (&self.list, self.focus) {
            (Some((_, g)), _) => Some(g),
            (None, Focus::Series) => Some(&self.series.grid),
            (None, Focus::Movies) => Some(&self.movies.grid),
            _ => None,
        }
    }

    /// The full list begins with what the hub has read of it and goes on
    /// from there.
    fn open_list(&mut self, series: bool) {
        let mut g = if series { CardGrid::landscape() } else { CardGrid::default() };
        g.name = if series { self.series.grid.name } else { self.movies.grid.name };
        let (items, badges) = split(&self.hub_entries, series);
        self.list_seen = items.iter().map(|i| i.id).collect();
        self.list_page = self.hub_page;
        g.set(items, badges);
        g.has_more = self.hub_more;
        if g.has_more && g.len() < 24 {
            g.loading_more = true;
            let next = self.list_page + 1;
            self.wanted.push((Call::History { page: next }, Ticket::History { page: next }));
        }
        self.list = Some((series, g));
    }

    fn back_to_hub(&mut self, view: (f32, f32), now: f64) {
        let Some((series, g)) = self.list.take() else { return };
        self.focus = if series { Focus::Series } else { Focus::Movies };
        // On the same title, if the hub shows it.
        let on = g.focused().map(|i| i.id);
        let hub = if series { &mut self.series.grid } else { &mut self.movies.grid };
        let seen = hub.len().min(Self::columns(view, series) * PREVIEW_ROWS);
        let at = hub.first(seen).iter().position(|i| Some(i.id) == on).unwrap_or(0);
        hub.focus(at);
        self.closed = Some((series, g));
        self.follow_hub(view, now);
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
            return crate::pages::leave(b);
        }
        if self.failed {
            return match b {
                Button::Ok => {
                    self.load_hub();
                    PageOut::None
                }
                _ => crate::pages::leave(b),
            };
        }
        let (series_columns, movie_columns) = (Self::columns(view, true), Self::columns(view, false));
        if b == Button::Red {
            self.clear_focused();
            return PageOut::None;
        }
        if let Some((_, g)) = &mut self.list {
            let view_h = cardgrid::bottom(view.1) - self.top.get();
            let rows = (view_h / cardgrid::layout(view.0, g.landscape).1.height()).round().max(1.0) as usize;
            if b == Button::Back {
                self.back_to_hub(view, now);
                return PageOut::None;
            }
            let columns = cardgrid::layout(view.0, g.landscape).0;
            match g.press(b, columns, rows, now) {
                Key::LeftEdge => {
                    self.back_to_hub(view, now);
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
        let series_all = self.shows_all(true, view);
        let movies_all = self.shows_all(false, view);
        match self.focus {
            Focus::SeriesAll | Focus::MoviesAll => {
                let series = self.focus == Focus::SeriesAll;
                match b {
                    Button::Left => return PageOut::Menu,
                    Button::Ok => self.open_list(series),
                    Button::Down if series => {
                        if !self.series.grid.is_empty() {
                            self.focus = Focus::Series;
                            self.series.grid.focus(0);
                        } else if movies_all {
                            self.focus = Focus::MoviesAll;
                        } else if !self.movies.grid.is_empty() {
                            self.focus = Focus::Movies;
                            self.movies.grid.focus(0);
                        }
                    }
                    Button::Down => {
                        if !self.movies.grid.is_empty() {
                            self.focus = Focus::Movies;
                            self.movies.grid.focus(0);
                        }
                    }
                    Button::Up if !series && !self.series.grid.is_empty() => {
                        let shown = self.series.grid.len().min(series_columns * PREVIEW_ROWS);
                        self.focus = Focus::Series;
                        self.series.grid.focus((shown - 1) / series_columns * series_columns);
                    }
                    Button::Up => return PageOut::Tabs,
                    _ => {}
                }
            }
            Focus::Series | Focus::Movies => {
                let series = self.focus == Focus::Series;
                let columns = if series { series_columns } else { movie_columns };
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
                        if !series_all {
                            return PageOut::Tabs;
                        }
                        self.focus = Focus::SeriesAll;
                    }
                    Key::TopEdge => {
                        if movies_all {
                            self.focus = Focus::MoviesAll;
                        } else if !self.series.grid.is_empty() {
                            let s_shown = self.series.grid.len().min(series_columns * PREVIEW_ROWS);
                            let last_row = (s_shown - 1) / series_columns * series_columns;
                            // The one above on the screen.
                            let col = index % columns * series_columns / columns;
                            self.focus = Focus::Series;
                            self.series.grid.focus((last_row + col).min(s_shown - 1));
                        } else {
                            return PageOut::Tabs;
                        }
                    }
                    Key::BottomEdge if series => {
                        let col = index % columns * movie_columns / columns;
                        if movies_all && self.movies.grid.is_empty() {
                            self.focus = Focus::MoviesAll;
                        } else if !self.movies.grid.is_empty() {
                            self.focus = Focus::Movies;
                            let m_shown = self.movies.grid.len().min(movie_columns * PREVIEW_ROWS);
                            self.movies.grid.focus(col.min(m_shown - 1));
                        }
                    }
                    _ => {}
                }
            }
        }
        self.follow_hub(view, now);
        PageOut::None
    }

    /// Where each part of the hub starts and how high it is.
    fn hub_layout(&self, view: (f32, f32)) -> [(f32, f32); 4] {
        let height = |g: &CardGrid| {
            let (columns, style) = cardgrid::layout(view.0, g.landscape);
            let rows = g.len().min(columns * PREVIEW_ROWS).div_ceil(columns);
            rows as f32 * (style.height() + GRID_ROW_GAP)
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

    /// The focused row stands below its section's name, or a little below
    /// the top.
    fn follow_hub(&mut self, view: (f32, f32), now: f64) {
        let parts = self.hub_layout(view);
        let view_h = cardgrid::bottom(view.1) - self.top.get();
        let target = match self.focus {
            Focus::SeriesAll => parts[0].0,
            Focus::MoviesAll => parts[2].0,
            Focus::Series | Focus::Movies => {
                let (g, header, (y0, _)) = if self.focus == Focus::Series {
                    (&self.series.grid, parts[0].0, parts[1])
                } else {
                    (&self.movies.grid, parts[2].0, parts[3])
                };
                let row = g.index / cardgrid::layout(view.0, g.landscape).0;
                if row == 0 { header } else { y0 + g.row_top(row, view.0) }
            }
        };
        let whole = parts.iter().map(|p| p.0 + p.1).fold(0.0, f32::max) - GRID_ROW_GAP + GRID_END;
        self.scroll.scroll_to(browse::scroll_for(target, whole, view_h), now, view_h);
    }

    pub fn moving(&self, now: f64) -> bool {
        self.scroll.moving(now) || self.list.as_ref().is_some_and(|(_, g)| g.scroll.moving(now))
    }

    pub fn pointer(&mut self, x: f32, y: f32) -> bool {
        if let Some((_, g)) = &mut self.list {
            return match g.hit(x, y) {
                Some(pos) => {
                    g.focus(pos);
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
            self.series.grid.focus(pos);
            return true;
        }
        if let Some(pos) = self.movies.grid.hit(x, y) {
            self.focus = Focus::Movies;
            self.movies.grid.focus(pos);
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
        let total = (parts[3].0 + parts[3].1).max(parts[1].0 + parts[1].1);
        let max = (total + 60.0 - view_h).max(0.0);
        self.scroll.wheel_to((self.scroll.target() - notches as f32 * 120.0).clamp(0.0, max), now);
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let now = p.now;
        let open = self.list.is_some();
        let v = inside(p, MenuId::History, open);
        let shown = self.list.as_ref().or(self.closed.as_ref().filter(|_| v > 0.002));
        // The cards of the hub's rows go to their places in the list and
        // back: they are the same.
        let mut away = None;
        if let Some((series, g)) = shown.filter(|_| v != 1.0) {
            let hub = if *series { &self.series.grid } else { &self.movies.grid };
            let n = hub.len().min(Self::columns(view, *series) * PREVIEW_ROWS);
            let part = self.hub_layout(view)[if *series { 1 } else { 3 }].0;
            if g.begins_with(&hub.first(n), now) {
                away = Some((*series, n, UNDER_TABS + part - self.scroll.value(now).round() - UNDER_TITLE));
            }
        }
        self.top.set(if open { UNDER_TITLE } else { UNDER_TABS });
        if !open || outside(v) > 0.0 {
            layer(p, outside(v), !open, |p| self.draw_hub(p, view, has_focus && !open, away.map(|a| a.0)));
        }
        let top = mix(UNDER_TABS, UNDER_TITLE, v);
        if let Some((series, n, dy)) = away.filter(|_| !open) {
            let hub = if series { &self.series.grid } else { &self.movies.grid };
            let y = UNDER_TITLE + dy * (1.0 - v);
            let focus = has_focus && self.focus == if series { Focus::Series } else { Focus::Movies };
            let rows = n.div_ceil(Self::columns(view, series));
            hub.draw(p, view.0, top, cardgrid::bottom(view.1), top - y, focus, Some(rows), now);
        }
        if let Some((series, g)) = shown {
            let seen = away.map_or(Seen::Nothing, |(_, n, dy)| Seen::Cards(n, dy));
            layer(p, 1.0, open, |p| self.draw_list(p, *series, g, view, has_focus && open, Unfold { v, seen }));
        }
    }

    fn draw_list(
        &self,
        p: &mut Painter,
        series: bool,
        g: &CardGrid,
        view: (f32, f32),
        has_focus: bool,
        unfold: Unfold,
    ) {
        let (lang, now) = (p.lang, p.now);
        let hints = [(1, tr(lang, "removeFromHistory"), false)];
        let kind = tr(lang, if series { "categorySeries" } else { "categoryMovies" });
        layer(p, (unfold.v - 0.3) / 0.7, true, |p| {
            heading(p, view.0, kind, tr(lang, "menuHistory"), &hints);
        });
        if !g.loading && g.is_empty() {
            layer(p, unfold.v, true, |p| empty_note(p, tr(lang, "errorNoItems")));
        } else {
            g.unfold.set(Some(unfold).filter(|u| u.v != 1.0));
            let top = mix(UNDER_TABS, UNDER_TITLE, unfold.v.clamp(0.0, 1.0));
            let scroll = g.scroll.value(now).round() + top - UNDER_TITLE;
            g.draw(p, view.0, top, cardgrid::bottom(view.1), scroll, has_focus, None, now);
        }
    }

    /// `away`: the section whose cards are drawn on their way to or from
    /// its list (series true).
    fn draw_hub(&self, p: &mut Painter, view: (f32, f32), has_focus: bool, away: Option<bool>) {
        let (lang, now) = (p.lang, p.now);
        let hints = [(1, tr(lang, "removeFromHistory"), false)];
        let bottom = cardgrid::bottom(view.1);
        if self.loading {
            spinner(p);
            return;
        }
        if self.failed {
            retry_note(p, has_focus);
            return;
        }
        if self.series.grid.is_empty() && self.movies.grid.is_empty() {
            empty_note(p, tr(lang, "errorNoItems"));
            return;
        }
        let on_card = matches!(self.focus, Focus::Series | Focus::Movies);
        let top = hint_line(p, if on_card { &hints } else { &[] });
        let parts = self.hub_layout(view);
        let scroll = self.scroll.value(now).round();
        let mut see_all = [None, None];
        for (series, header, grid_part) in [(true, parts[0], parts[1]), (false, parts[2], parts[3])] {
            let grid = if series { &self.series.grid } else { &self.movies.grid };
            if grid.is_empty() {
                continue;
            }
            let hy = top + header.0 - scroll;
            p.under(top);
            if hy > top - 100.0 && hy < view.1 {
                let name = tr(lang, if series { "categorySeries" } else { "categoryMovies" });
                p.text_box(MEDIUM, 32.0, 48.0, theme::LEFT, hy, name, WHITE, 900.0);
                if self.shows_all(series, view) {
                    let label = tr(lang, "seeAll");
                    let w = chip_width(p, None, label, false);
                    let focused = has_focus && self.focus == if series { Focus::SeriesAll } else { Focus::MoviesAll };
                    let (bx, by) = (view.0 - theme::RIGHT - w, hy - 6.0);
                    chip(p, look::name_of("see-all", u64::from(series), 0), bx, by, None, label, false, focused);
                    see_all[usize::from(!series)] = Some([bx, by, w, crate::browse::CHIP_H]);
                }
            }
            p.whole();
            if away == Some(series) {
                continue;
            }
            let focus = has_focus && self.focus == if series { Focus::Series } else { Focus::Movies };
            grid.draw(p, view.0, top, bottom, scroll - grid_part.0, focus, Some(PREVIEW_ROWS), now);
        }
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

    #[test]
    fn the_full_list_goes_on_from_the_hub() {
        let mut h = HistoryPage::default();
        h.opened(0.0);
        h.wanted.clear();
        let films = |ids: std::ops::RangeInclusive<u64>| ids.map(|i| entry(i, "movie", None)).collect::<Vec<_>>();
        let mut first = films(1..=16);
        first.extend((101..=116).map(|i| entry(i, "serial", Some((1, 1)))));
        h.answer(&Ticket::History { page: 1 }, &page(first, 9), 0.0);
        assert!(h.wanted.is_empty() && !h.loading, "one page was enough for the hub");
        let view = (1920.0, 1080.0);
        h.focus = Focus::MoviesAll;
        h.press(Button::Ok, view, 0.0);
        let g = &h.list.as_ref().unwrap().1;
        assert_eq!((g.len(), g.loading), (16, false), "at once, what the hub had read");
        let asked: Vec<_> = h.wanted.drain(..).map(|(_, t)| t).collect();
        assert_eq!(asked, vec![Ticket::History { page: 2 }], "and the next page: four rows at least");
        // A page without films: on to the next one.
        h.answer(&Ticket::History { page: 2 }, &page(vec![entry(120, "serial", None)], 9), 0.0);
        h.answer(&Ticket::History { page: 7 }, &page(films(90..=95), 9), 0.0);
        assert_eq!(h.list.as_ref().unwrap().1.len(), 16, "an answer nobody waits for");
        assert_eq!(h.wanted.drain(..).map(|(_, t)| t).collect::<Vec<_>>(), vec![Ticket::History { page: 3 }]);
        h.answer(&Ticket::History { page: 3 }, &page(films(10..=30), 9), 0.0);
        assert_eq!(h.list.as_ref().unwrap().1.len(), 30);
        // Back: the hub on the title the list was left at, if it shows it.
        for b in [Button::Right, Button::Right, Button::Back] {
            h.press(b, view, 0.0);
        }
        assert_eq!((h.focus, h.movies.grid.index), (Focus::Movies, 2));
        // Watched something: the hub anew, also with a list open.
        h.focus = Focus::MoviesAll;
        h.press(Button::Ok, view, 0.0);
        h.stale = true;
        h.wanted.clear();
        h.opened(0.0);
        assert!(h.list.is_none() && h.loading);
        h.answer(&Ticket::History { page: 1 }, &page(films(1..=40), 1), 0.0);
        assert!(!h.loading, "no waiting for ever");
    }
}
