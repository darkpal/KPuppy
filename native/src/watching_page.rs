//! «I'm watching» (NewEpisodesScreen.tsx): the series with new episodes,
//! «3 new» on each card, ratings filled from each title's details.

use crate::api::{Answer, Call, Data, Ticket};
use crate::browse_ui::Painter;
use crate::cardgrid::{self, CardGrid, Key};
use crate::i18n::tr;
use crate::input::Button;
use crate::pages::{PageOut, centred_note, title};

#[derive(Default)]
pub struct WatchingPage {
    pub grid: CardGrid,
    pub wanted: Vec<(Call, Ticket)>,
    requested: bool,
    /// Watching changed the list: it loads again when next opened.
    pub stale: bool,
    /// Where the cards begin, as last drawn.
    top: std::cell::Cell<f32>,
}

impl WatchingPage {
    pub fn opened(&mut self, _now: f64) {
        if !self.requested || self.stale {
            self.requested = true;
            self.stale = false;
            if self.grid.is_empty() {
                self.grid.loading = true;
            }
            self.wanted.push((Call::WatchingSerials, Ticket::WatchingPage));
        }
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, _now: f64) {
        match ticket {
            Ticket::WatchingPage => match answer.as_deref() {
                Ok(Data::Items(items)) => {
                    let list: Vec<_> =
                        items.iter().filter(|i| i.episodes.is_some_and(|e| e.new > 0)).cloned().collect();
                    let badges = list.iter().map(|i| i.episodes.map(|e| format!("{} {{new}}", e.new))).collect();
                    for item in &list {
                        if item.lacks_meta() {
                            self.wanted.push((Call::Meta(item.id), Ticket::PageMeta { id: item.id }));
                        }
                    }
                    self.grid.set(list, badges);
                }
                _ => {
                    self.grid.loading = false;
                    self.grid.failed = true;
                }
            },
            Ticket::PageMeta { id } => {
                if let Ok(Data::Details(d)) = answer.as_deref() {
                    let meta = d.meta();
                    for item in self.grid.items.iter_mut().filter(|i| i.id == *id) {
                        item.fill_meta(&meta);
                        // The page shows the count of new episodes, not
                        // the share of a film watched.
                        item.watched = 0.0;
                    }
                }
            }
            _ => {}
        }
    }

    fn columns(view: (f32, f32)) -> usize {
        cardgrid::layout(view.0, false).0
    }

    fn view_h(&self, view: (f32, f32)) -> f32 {
        cardgrid::bottom(view.1) - self.top.get().max(80.0)
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        if self.grid.failed && self.grid.is_empty() {
            return match b {
                Button::Ok => {
                    self.requested = false;
                    self.grid.failed = false;
                    self.opened(now);
                    PageOut::None
                }
                Button::Left | Button::Back => PageOut::Menu,
                _ => PageOut::None,
            };
        }
        let rows = (self.view_h(view) / cardgrid::layout(view.0, false).1.height()).round().max(1.0) as usize;
        match b {
            Button::Back => return PageOut::Menu,
            _ => match self.grid.press(b, Self::columns(view), rows, now) {
                Key::LeftEdge => return PageOut::Menu,
                Key::Open(i) => return PageOut::Open(Box::new(self.grid.items[i].clone())),
                _ => {}
            },
        }
        self.grid.follow(view.0, self.view_h(view), now);
        PageOut::None
    }

    pub fn pointer(&mut self, x: f32, y: f32, now: f64) -> bool {
        match self.grid.hit(x, y) {
            Some(pos) => {
                self.grid.focus(pos, now);
                true
            }
            None => false,
        }
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), now: f64) {
        self.grid.wheel(notches, view.0, self.view_h(view), now);
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        let top = title(p, view.0, tr(lang, "menuWatching"));
        self.top.set(top);
        if self.grid.failed && self.grid.is_empty() {
            centred_note(p, view, top + 120.0, tr(lang, "errorLoading"));
            centred_note(p, view, top + 150.0, &format!("OK — {}", tr(lang, "retry")));
            return;
        }
        if !self.grid.loading && self.grid.is_empty() {
            centred_note(p, view, top + 120.0, tr(lang, "errorNoItems"));
            return;
        }
        let now = p.now;
        let scroll = self.grid.scroll.value(now).round();
        self.grid.draw(p, view.0, top, cardgrid::bottom(view.1), scroll, has_focus, None, now);
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self) -> String {
        format!("{{\"role\":\"watching\",\"grid\":{}}}", self.grid.tree())
    }
}
