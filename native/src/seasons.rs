//! The seasons and episodes of a series (src/screens/SeasonsScreen.tsx):
//! one row of episodes per season, or a grid when there are one or two
//! seasons. OK plays an episode, the green button marks it watched or not
//! (at once on screen, undone if the server refuses). Drawing is in
//! src/item_ui.rs.

use std::cell::{Cell, RefCell};

use crate::anim::Tween;
use crate::api::{Answer, Call, Data, Ticket};
use crate::details::{Details, Video, WATCHED, Watching};
use crate::input::Button;

/// A card's box (x, y, w, h) and its season and episode.
pub type Hit = ([f32; 4], (usize, usize));

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    None,
    Back,
    Menu,
    Play { season: u32, episode: u32 },
}

/// Layout shared with the drawing, base units (src/styles/seasons.css).
pub const PAD_X: f32 = 24.0;
pub const TOP: f32 = 30.0;
pub const HEADER_H: f32 = 100.0;
pub const ROW_CARD_W: f32 = 280.0;
pub const ROW_THUMB_H: f32 = 158.0;
pub const ROW_GAP: f32 = 32.0;
pub const ROW_TITLE_H: f32 = 47.0;
pub const INFO_H: f32 = 80.0;
pub const ROW_H: f32 = ROW_TITLE_H + ROW_THUMB_H + INFO_H + 32.0;
pub const GRID_SECTION_H: f32 = 56.0;
pub const SCROLL_TIME: f64 = 0.14;

pub struct SeasonsPage {
    pub id: u64,
    pub details: Option<Details>,
    pub failed: Option<String>,
    pub row: usize,
    pub col: usize,
    /// The last episode focused in each season (rowColMemory).
    memory: Vec<usize>,
    /// Columns of the grid, as last drawn.
    pub columns: Cell<usize>,
    pub scroll_y: Tween,
    pub scroll_x: Vec<Tween>,
    pub wanted: Vec<(Call, Ticket)>,
    /// Toggles waiting for the server: season, episode, the state before.
    pending: Vec<(u32, u32, bool)>,
    pub hits: RefCell<Vec<Hit>>,
    pub pointer_active: bool,
    pointer_anchor: Option<(f32, f32)>,
    /// The screen's size in base units, as last drawn.
    pub view: Cell<(f32, f32)>,
}

impl SeasonsPage {
    pub fn new(id: u64, details: Option<Details>) -> SeasonsPage {
        let mut page = SeasonsPage {
            id,
            details: None,
            failed: None,
            row: 0,
            col: 0,
            memory: Vec::new(),
            columns: Cell::new(6),
            scroll_y: Tween::new(0.0),
            scroll_x: Vec::new(),
            wanted: Vec::new(),
            pending: Vec::new(),
            hits: RefCell::new(Vec::new()),
            pointer_active: false,
            pointer_anchor: None,
            view: Cell::new((1920.0, 1080.0)),
        };
        match details {
            Some(d) => page.set_details(d),
            None => page.wanted.push((Call::Details(id), Ticket::Details { id })),
        }
        page
    }

    pub fn reload(&mut self) {
        self.wanted.push((Call::Details(self.id), Ticket::Details { id: self.id }));
    }

    fn set_details(&mut self, d: Details) {
        let n = d.seasons.len();
        self.memory.resize(n, 0);
        self.scroll_x.resize_with(n, || Tween::new(0.0));
        self.row = self.row.min(n.saturating_sub(1));
        let count = d.seasons.get(self.row).map_or(0, |s| s.episodes.len());
        self.col = self.col.min(count.saturating_sub(1));
        self.details = Some(d);
    }

    pub fn grid_mode(&self) -> bool {
        self.details.as_ref().is_some_and(|d| !d.seasons.is_empty() && d.seasons.len() <= 2)
    }

    pub fn episode(&self) -> Option<(u32, &Video)> {
        let s = self.details.as_ref()?.seasons.get(self.row)?;
        Some((s.number, s.episodes.get(self.col)?))
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer) -> bool {
        match ticket {
            Ticket::Details { id } if *id == self.id => {
                match answer.as_deref() {
                    Ok(Data::Details(d)) => self.set_details((**d).clone()),
                    Err(e) if self.details.is_none() => self.failed = Some(e.to_string()),
                    _ => {}
                }
                true
            }
            Ticket::ToggleWatched { id, season: Some(s), video: Some(e) } if *id == self.id => {
                let Some(i) = self.pending.iter().position(|p| (p.0, p.1) == (*s, *e)) else { return true };
                let (_, _, was) = self.pending.remove(i);
                if answer.is_err() {
                    self.set_watched(*s, *e, was);
                }
                true
            }
            _ => false,
        }
    }

    fn set_watched(&mut self, season: u32, episode: u32, watched: bool) {
        let Some(v) = self.details.as_mut().and_then(|d| d.episode_mut(season, episode)) else { return };
        v.watched = watched;
        let time = v.watching.and_then(|w| w.time);
        v.watching = Some(Watching {
            status: Some(if watched { WATCHED } else { crate::details::NOT_STARTED }),
            time: if watched { time } else { Some(0.0) },
        });
    }

    fn toggle_watched(&mut self) {
        let Some((season, episode, was)) = self.episode().map(|(s, e)| (s, e.number, e.finished())) else { return };
        self.set_watched(season, episode, !was);
        self.pending.push((season, episode, was));
        let (id, season, video) = (self.id, Some(season), Some(episode));
        self.wanted.push((Call::ToggleWatched { id, video, season }, Ticket::ToggleWatched { id, season, video }));
    }

    fn episodes_in(&self, row: usize) -> usize {
        self.details.as_ref().and_then(|d| d.seasons.get(row)).map_or(0, |s| s.episodes.len())
    }

    fn seasons(&self) -> usize {
        self.details.as_ref().map_or(0, |d| d.seasons.len())
    }

    fn focus(&mut self, row: usize, col: usize, now: f64) {
        self.row = row;
        self.col = col;
        if let Some(m) = self.memory.get_mut(row) {
            *m = col;
        }
        self.scroll_to_focus(now);
    }

    /// Keeps the focused episode on screen.
    pub fn scroll_to_focus(&mut self, now: f64) {
        let (view_w, view_h) = self.view.get();
        let viewport = view_h - TOP - HEADER_H;
        if self.grid_mode() {
            let (y, h) = self.grid_cell_y(self.row, self.col);
            let current = self.scroll_y.target();
            let target = if y < current {
                y
            } else if y + h > current + viewport {
                y + h - viewport
            } else {
                current
            };
            self.scroll_y.go(target.max(0.0), now, SCROLL_TIME);
        } else {
            let top = self.row as f32 * ROW_H;
            let current = self.scroll_y.target();
            let target = if top < current {
                top
            } else if top + ROW_H > current + viewport {
                top + ROW_H - viewport
            } else {
                current
            };
            self.scroll_y.go(target.max(0.0), now, SCROLL_TIME);
            let width = view_w - crate::browse::MENU_W - 2.0 * PAD_X;
            if let Some(sx) = self.scroll_x.get_mut(self.row) {
                let x = self.col as f32 * (ROW_CARD_W + ROW_GAP);
                let current = sx.target();
                let target = if x < current {
                    x
                } else if x + ROW_CARD_W > current + width {
                    x + ROW_CARD_W - width
                } else {
                    current
                };
                sx.go(target.max(0.0), now, SCROLL_TIME);
            }
        }
    }

    /// The grid's card size: width and height (thumbnail 16:9 and the
    /// information under it).
    pub fn grid_card(&self) -> (f32, f32) {
        let (cols, w) = crate::browse::grid_layout(self.view.get().0);
        let _ = cols;
        (w, w * 0.5625 + INFO_H)
    }

    /// Top of a grid card from the top of the content, and its height.
    pub fn grid_cell_y(&self, row: usize, col: usize) -> (f32, f32) {
        let cols = self.columns.get().max(1);
        let (_, h) = self.grid_card();
        let pitch = h + crate::browse::GRID_GAP;
        let mut y = 0.0;
        let two = self.seasons() > 1;
        for r in 0..row {
            if two {
                y += GRID_SECTION_H;
            }
            y += self.episodes_in(r).div_ceil(cols) as f32 * pitch;
        }
        if two {
            y += GRID_SECTION_H;
        }
        (y + (col / cols) as f32 * pitch, h)
    }

    pub fn press(&mut self, b: Button, now: f64) -> Outcome {
        self.pointer_active = false;
        self.pointer_anchor = None;
        if self.details.is_none() {
            return if b == Button::Back { Outcome::Back } else { Outcome::None };
        }
        let (row, col) = (self.row, self.col);
        let count = self.episodes_in(row);
        match b {
            Button::Back => return Outcome::Back,
            Button::Green => self.toggle_watched(),
            Button::Ok => {
                if let Some((season, e)) = self.episode() {
                    return Outcome::Play { season, episode: e.number };
                }
            }
            _ if self.grid_mode() => {
                let cols = self.columns.get().max(1);
                match b {
                    Button::Left if col % cols == 0 => return Outcome::Menu,
                    Button::Left => self.focus(row, col - 1, now),
                    Button::Right if col % cols + 1 < cols && col + 1 < count => self.focus(row, col + 1, now),
                    Button::Up if col >= cols => self.focus(row, col - cols, now),
                    Button::Up if row > 0 => {
                        let prev = self.episodes_in(row - 1);
                        let last_row_start = (prev.saturating_sub(1) / cols) * cols;
                        self.focus(row - 1, (last_row_start + col % cols).min(prev.saturating_sub(1)), now);
                    }
                    Button::Down if (col / cols + 1) * cols < count => {
                        self.focus(row, (col + cols).min(count - 1), now)
                    }
                    Button::Down if row + 1 < self.seasons() => {
                        let next = self.episodes_in(row + 1);
                        self.focus(row + 1, (col % cols).min(next.saturating_sub(1)), now);
                    }
                    _ => {}
                }
            }
            Button::Left if col > 0 => self.focus(row, col - 1, now),
            Button::Left => return Outcome::Menu,
            Button::Right if col + 1 < count => self.focus(row, col + 1, now),
            Button::Up if row > 0 => {
                let c = self.memory.get(row - 1).copied().unwrap_or(0).min(self.episodes_in(row - 1).saturating_sub(1));
                self.focus(row - 1, c, now);
            }
            Button::Down if row + 1 < self.seasons() => {
                let c = self.memory.get(row + 1).copied().unwrap_or(0).min(self.episodes_in(row + 1).saturating_sub(1));
                self.focus(row + 1, c, now);
            }
            _ => {}
        }
        Outcome::None
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        self.hits
            .borrow()
            .iter()
            .find(|([hx, hy, hw, hh], _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(_, h)| *h)
    }

    /// The pointer takes the focus once it moved enough since the last key;
    /// it does not scroll (pointer hover must not scroll on webOS).
    pub fn pointer_moved(&mut self, x: f32, y: f32) {
        match self.pointer_anchor {
            None => {
                self.pointer_anchor = Some((x, y));
                if !self.pointer_active {
                    return;
                }
            }
            Some((ax, ay)) if !self.pointer_active => {
                if (x - ax).hypot(y - ay) < crate::browse::POINTER_WAKE {
                    return;
                }
                self.pointer_active = true;
            }
            Some(_) => {}
        }
        if let Some((r, c)) = self.hit_at(x, y) {
            self.row = r;
            self.col = c;
            if let Some(m) = self.memory.get_mut(r) {
                *m = c;
            }
        }
    }

    pub fn click(&mut self, x: f32, y: f32) -> Outcome {
        let Some((r, c)) = self.hit_at(x, y) else { return Outcome::None };
        self.row = r;
        self.col = c;
        match self.episode() {
            Some((season, e)) => Outcome::Play { season, episode: e.number },
            None => Outcome::None,
        }
    }

    pub fn wheel(&mut self, notches: i32, now: f64) {
        let target = (self.scroll_y.target() - notches as f32 * 120.0).max(0.0);
        self.scroll_y.wheel_to(target, now);
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn focus_text(&self) -> String {
        format!("seasons {} {}", self.row, self.col)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn page() -> SeasonsPage {
        let d = crate::details::parse_details(crate::details::tests::SERIES.as_bytes()).unwrap();
        SeasonsPage::new(77, Some(d))
    }

    #[test]
    fn plays_and_moves_between_seasons() {
        let mut p = page();
        assert!(p.grid_mode(), "two seasons: a grid");
        p.columns.set(6);
        assert_eq!(p.press(Button::Ok, 0.0), Outcome::Play { season: 1, episode: 1 });
        p.press(Button::Right, 0.0);
        assert_eq!(p.press(Button::Ok, 0.0), Outcome::Play { season: 1, episode: 2 });
        p.press(Button::Down, 0.0);
        assert_eq!((p.row, p.col), (1, 0));
        p.press(Button::Up, 0.0);
        assert_eq!((p.row, p.col), (0, 0));
        assert_eq!(p.press(Button::Left, 0.0), Outcome::Menu);
        assert_eq!(p.press(Button::Back, 0.0), Outcome::Back);
    }

    #[test]
    fn green_marks_watched_at_once_and_undoes_a_refusal() {
        let mut p = page();
        p.press(Button::Right, 0.0);
        assert!(!p.episode().unwrap().1.finished());
        p.press(Button::Green, 0.0);
        assert!(p.episode().unwrap().1.finished());
        let t = Ticket::ToggleWatched { id: 77, season: Some(1), video: Some(2) };
        assert!(p.wanted.iter().any(|(_, w)| *w == t));
        p.answer(&t, &Err(crate::api::Failure::Http(500)));
        assert!(!p.episode().unwrap().1.finished(), "undone");
        p.press(Button::Green, 0.0);
        p.answer(&t, &Ok(Arc::new(Data::Done)));
        assert!(p.episode().unwrap().1.finished());
    }

    #[test]
    fn rows_remember_their_episode() {
        let mut d = crate::details::parse_details(crate::details::tests::SERIES.as_bytes()).unwrap();
        let mut third = d.seasons[1].clone();
        third.number = 3;
        d.seasons.push(third);
        let mut p = SeasonsPage::new(77, Some(d));
        assert!(!p.grid_mode());
        p.press(Button::Right, 0.0);
        p.press(Button::Down, 0.0);
        assert_eq!((p.row, p.col), (1, 0));
        p.press(Button::Up, 0.0);
        assert_eq!((p.row, p.col), (0, 1), "the season's last episode");
    }
}
