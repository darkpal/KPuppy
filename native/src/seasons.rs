//! The seasons and episodes of a series (src/screens/SeasonsScreen.tsx):
//! the seasons are tabs, the episodes of the open one a grid of frames. OK
//! plays an episode, the green button marks it watched or not (at once on
//! screen, undone if the server refuses). The page opens on the episode to
//! go on with. Drawing is in src/item_ui.rs.

use std::cell::{Cell, RefCell};

use crate::anim::Tween;
use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{self, EDGE_PUSH};
use crate::details::{self, ContinueAction, Details, Video, WATCHED, Watching};
use crate::input::Button;
use crate::theme;

/// What the pointer can reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Tab(usize),
    Episode(usize),
    /// What the green key does.
    Mark,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    None,
    Back,
    Menu,
    Play { season: u32, episode: u32 },
}

// Layout shared with the drawing, base units.
/// The first row of frames.
pub const TOP: f32 = 236.0;
pub const GAP: f32 = 30.0;
/// The widest a frame gets; four of them side by side.
const FRAME: f32 = 400.0;
/// The number with the name, and the line under it.
const CAPTION: f32 = 78.0;
const ROW_GAP: f32 = 34.0;

pub struct SeasonsPage {
    pub id: u64,
    pub details: Option<Details>,
    pub failed: Option<String>,
    /// The season shown and the episode in focus.
    pub row: usize,
    pub col: usize,
    /// The focus is on the seasons.
    pub on_tabs: bool,
    /// The last episode focused in each season (rowColMemory).
    memory: Vec<usize>,
    pub scroll: Tween,
    pub wanted: Vec<(Call, Ticket)>,
    /// Toggles waiting for the server: season, episode, the state before.
    pending: Vec<(u32, u32, bool)>,
    /// Pointer targets of the last frame (base units).
    pub hits: RefCell<Vec<([f32; 4], Hit)>>,
    pub pointer_active: bool,
    pointer_anchor: Option<(f32, f32)>,
    /// The screen's size in base units, as last drawn.
    pub view: Cell<(f32, f32)>,
    /// The way a key moved the focus, for the frame's lean; or a key led
    /// nowhere.
    pub went: Cell<(f32, f32)>,
    pub stuck: Cell<(f32, f32)>,
}

/// How many frames stand in a row and how wide they are.
pub fn layout(view_w: f32) -> (usize, f32) {
    let room = view_w - theme::LEFT - theme::RIGHT + GAP;
    let columns = ((room / (FRAME + GAP)).round() as usize).max(1);
    (columns, (room / columns as f32 - GAP).floor())
}

impl SeasonsPage {
    pub fn new(id: u64, details: Option<Details>) -> SeasonsPage {
        let mut page = SeasonsPage {
            id,
            details: None,
            failed: None,
            row: 0,
            col: 0,
            on_tabs: false,
            memory: Vec::new(),
            scroll: Tween::new(0.0),
            wanted: Vec::new(),
            pending: Vec::new(),
            hits: RefCell::new(Vec::new()),
            pointer_active: false,
            pointer_anchor: None,
            view: Cell::new((1920.0, 1080.0)),
            went: Cell::default(),
            stuck: Cell::default(),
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
        let first = self.details.is_none();
        let n = d.seasons.len();
        self.memory.resize(n, 0);
        let on = match details::continue_action(&d.seasons) {
            Some(ContinueAction::Start { season, episode } | ContinueAction::Continue { season, episode }) => {
                Some((season, episode))
            }
            _ => None,
        };
        self.details = Some(d);
        if first && let Some((season, episode)) = on {
            self.show(season, episode);
        }
        self.row = self.row.min(n.saturating_sub(1));
        self.col = self.col.min(self.episodes_in(self.row).saturating_sub(1));
    }

    /// Puts the focus on an episode: the one to go on with, or the one the
    /// player was left at.
    pub fn show(&mut self, season: u32, episode: u32) {
        let place = self.details.as_ref().and_then(|d| {
            let row = d.seasons.iter().position(|s| s.number == season)?;
            Some((row, d.seasons[row].episodes.iter().position(|e| e.number == episode)?))
        });
        if let Some((row, col)) = place {
            (self.row, self.col, self.on_tabs) = (row, col, false);
            self.memory[row] = col;
            let to = self.scroll_for(col);
            self.scroll.snap(to);
        }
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
            status: Some(if watched { WATCHED } else { details::NOT_STARTED }),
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

    pub fn episodes_in(&self, row: usize) -> usize {
        self.details.as_ref().and_then(|d| d.seasons.get(row)).map_or(0, |s| s.episodes.len())
    }

    fn seasons(&self) -> usize {
        self.details.as_ref().map_or(0, |d| d.seasons.len())
    }

    /// From a row of frames to the next.
    pub fn pitch(&self) -> f32 {
        let (_, w) = layout(self.view.get().0);
        (w * 0.5625).round() + CAPTION + ROW_GAP
    }

    /// How far the grid is scrolled with the focus on `col`: its row stands
    /// first, but the season does not go past its end.
    fn scroll_for(&self, col: usize) -> f32 {
        let (view_w, view_h) = self.view.get();
        let columns = layout(view_w).0;
        let rows = self.episodes_in(self.row).div_ceil(columns);
        browse::scroll_for((col / columns) as f32 * self.pitch(), rows as f32 * self.pitch(), view_h - TOP)
    }

    fn focus(&mut self, col: usize, now: f64) {
        self.col = col;
        if let Some(m) = self.memory.get_mut(self.row) {
            *m = col;
        }
        self.scroll.scroll_to(self.scroll_for(col), now, self.view.get().1);
    }

    /// Another season, where it was left.
    fn open_season(&mut self, row: usize) {
        self.row = row;
        self.col = self.memory.get(row).copied().unwrap_or(0).min(self.episodes_in(row).saturating_sub(1));
        self.scroll.snap(self.scroll_for(self.col));
    }

    pub fn press(&mut self, b: Button, now: f64) -> Outcome {
        self.pointer_active = false;
        self.pointer_anchor = None;
        if self.details.is_none() {
            return if b == Button::Back { Outcome::Back } else { Outcome::None };
        }
        let was = (self.row, self.col, self.on_tabs);
        let columns = layout(self.view.get().0).0;
        let (row, col, count) = (self.row, self.col, self.episodes_in(self.row));
        match (b, self.on_tabs) {
            (Button::Back, _) => return Outcome::Back,
            (Button::ChannelDown, _) if row + 1 < self.seasons() => self.open_season(row + 1),
            (Button::ChannelUp, _) if row > 0 => self.open_season(row - 1),
            (Button::Left, true) if row == 0 => return Outcome::Menu,
            (Button::Left, true) => self.open_season(row - 1),
            (Button::Right, true) if row + 1 < self.seasons() => self.open_season(row + 1),
            (Button::Down | Button::Ok, true) if count > 0 => self.on_tabs = false,
            (_, true) => {}
            (Button::Green, _) => self.toggle_watched(),
            (Button::Ok, _) => {
                if let Some((season, e)) = self.episode() {
                    return Outcome::Play { season, episode: e.number };
                }
            }
            (Button::Left, _) if col.is_multiple_of(columns) => return Outcome::Menu,
            (Button::Left, _) => self.focus(col - 1, now),
            (Button::Right, _) if (col + 1) % columns != 0 && col + 1 < count => self.focus(col + 1, now),
            (Button::Up, _) if col >= columns => self.focus(col - columns, now),
            (Button::Up, _) if self.seasons() > 1 => {
                self.on_tabs = true;
                self.scroll.scroll_to(0.0, now, self.view.get().1);
            }
            (Button::Down, _) if (col / columns + 1) * columns < count => {
                self.focus((col + columns).min(count - 1), now)
            }
            (Button::Down, _) => self.scroll.bump(EDGE_PUSH, now),
            _ => {}
        }
        let way = match b {
            Button::Left => (-1.0, 0.0),
            Button::Right => (1.0, 0.0),
            Button::Up => (0.0, -1.0),
            Button::Down => (0.0, 1.0),
            _ => (0.0, 0.0),
        };
        if way != (0.0, 0.0) {
            if (self.row, self.col, self.on_tabs) == was { self.stuck.set(way) } else { self.went.set(way) }
        }
        Outcome::None
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        let hits = self.hits.borrow();
        let inside = |r: &[f32; 4]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
        hits.iter().find(|(r, _)| inside(r)).map(|(_, h)| *h)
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
        if let Some(Hit::Episode(col)) = self.hit_at(x, y) {
            (self.col, self.on_tabs) = (col, false);
            if let Some(m) = self.memory.get_mut(self.row) {
                *m = col;
            }
        }
    }

    pub fn click(&mut self, x: f32, y: f32) -> Outcome {
        match self.hit_at(x, y) {
            Some(Hit::Tab(row)) => {
                if row != self.row {
                    self.open_season(row);
                }
                Outcome::None
            }
            Some(Hit::Episode(col)) => {
                (self.col, self.on_tabs) = (col, false);
                match self.episode() {
                    Some((season, e)) => Outcome::Play { season, episode: e.number },
                    None => Outcome::None,
                }
            }
            Some(Hit::Mark) => {
                if !self.on_tabs {
                    self.toggle_watched();
                }
                Outcome::None
            }
            None => Outcome::None,
        }
    }

    pub fn wheel(&mut self, notches: i32, now: f64) {
        let last = self.scroll_for(self.episodes_in(self.row).saturating_sub(1));
        let target = (self.scroll.target() - notches as f32 * 120.0).clamp(0.0, last);
        self.scroll.wheel_to(target, now);
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn focus_text(&self) -> String {
        format!("seasons {} {}{}", self.row, self.col, if self.on_tabs { " tabs" } else { "" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn page() -> SeasonsPage {
        let d = details::parse_details(details::tests::SERIES.as_bytes()).unwrap();
        SeasonsPage::new(77, Some(d))
    }

    #[test]
    fn opens_on_the_episode_to_go_on_with() {
        let mut p = page();
        assert_eq!((p.row, p.col), (0, 1), "the first one not finished");
        assert_eq!(p.press(Button::Ok, 0.0), Outcome::Play { season: 1, episode: 2 });
        p.press(Button::Left, 0.0);
        assert_eq!(p.press(Button::Ok, 0.0), Outcome::Play { season: 1, episode: 1 });
        assert_eq!(p.press(Button::Left, 0.0), Outcome::Menu);
        assert_eq!(p.press(Button::Back, 0.0), Outcome::Back);
        // The player went on to the next season.
        p.show(2, 1);
        assert_eq!((p.row, p.col), (1, 0));
    }

    #[test]
    fn seasons_are_tabs_and_remember_their_episode() {
        let mut p = page();
        p.press(Button::Up, 0.0);
        assert!(p.on_tabs);
        p.press(Button::Right, 0.0);
        assert_eq!((p.row, p.col), (1, 0), "another season is shown at once");
        p.press(Button::Right, 0.0);
        assert_eq!((p.row, p.stuck.get()), (1, (1.0, 0.0)));
        p.press(Button::Left, 0.0);
        assert_eq!((p.row, p.col), (0, 1), "the season's last episode");
        assert_eq!(p.press(Button::Ok, 0.0), Outcome::None);
        assert!(!p.on_tabs, "OK goes to the episodes");
        p.press(Button::ChannelDown, 0.0);
        assert_eq!(p.row, 1);
        p.press(Button::ChannelUp, 0.0);
        assert_eq!(p.row, 0);
    }

    #[test]
    fn a_long_season_scrolls_by_rows() {
        let mut d = details::parse_details(details::tests::SERIES.as_bytes()).unwrap();
        let one = d.seasons[1].episodes[0].clone();
        d.seasons[0].episodes = (1..=22).map(|number| Video { number, ..one.clone() }).collect();
        let mut p = SeasonsPage::new(77, Some(d));
        assert_eq!(layout(1920.0), (4, 399.0));
        p.show(1, 3);
        p.press(Button::Down, 0.0);
        assert_eq!((p.col, p.scroll.target()), (6, p.pitch()));
        for _ in 0..6 {
            p.press(Button::Down, 0.0);
        }
        assert_eq!(p.col, 21, "the short last row's end");
        let end = TOP + 6.0 * p.pitch() - p.scroll.target();
        assert!((end - 1080.0).abs() < 1.0, "{end}");
    }

    #[test]
    fn green_marks_watched_at_once_and_undoes_a_refusal() {
        let mut p = page();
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
}
