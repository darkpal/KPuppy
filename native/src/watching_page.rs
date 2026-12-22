//! «I'm watching» (NewEpisodesScreen.tsx): the series with new episodes,
//! «3 new» on each card, ratings filled from each title's details.

use crate::api::{Answer, Call, Data, Ticket};
use crate::browse_ui::Painter;
use crate::cardgrid::{self, CardGrid, Key};
use crate::i18n::tr;
use crate::input::Button;
use crate::pages::{PageOut, UNDER_TITLE, empty_note, retry_note};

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
                    let mut list: Vec<_> =
                        items.iter().filter(|i| i.episodes.is_some_and(|e| e.new > 0)).cloned().collect();
                    // Read again, the list keeps what its cards told.
                    for item in &mut list {
                        if let Some(old) = self.grid.items.iter().find(|old| old.id == item.id) {
                            item.fill_meta(&old.meta());
                        }
                    }
                    let badges = list.iter().map(|i| i.episodes.map(|e| format!("{} {{new}}", e.new))).collect();
                    for item in &list {
                        if item.lacks_meta() {
                            self.wanted.push((Call::Meta(item.id), Ticket::PageMeta { id: item.id }));
                        }
                    }
                    self.grid.badges_new = true;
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
                } else {
                    // Asked for again when the page is next opened.
                    self.stale = true;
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
                _ => crate::pages::leave(b),
            };
        }
        let rows = (self.view_h(view) / cardgrid::layout(view.0, false).1.height()).round().max(1.0) as usize;
        match b {
            Button::Back => return PageOut::Menu,
            _ => match self.grid.press(b, Self::columns(view), rows, now) {
                Key::LeftEdge => return PageOut::Menu,
                Key::TopEdge => return PageOut::Tabs,
                Key::Open(i) => return PageOut::Open(Box::new(self.grid.items[i].clone())),
                _ => {}
            },
        }
        self.grid.follow(view.0, self.view_h(view), now);
        PageOut::None
    }

    pub fn pointer(&mut self, x: f32, y: f32) -> bool {
        match self.grid.hit(x, y) {
            Some(pos) => {
                self.grid.focus(pos);
                true
            }
            None => false,
        }
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), now: f64) {
        self.grid.wheel(notches, view.0, self.view_h(view), now);
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let top = UNDER_TITLE;
        self.top.set(top);
        if self.grid.failed && self.grid.is_empty() {
            retry_note(p, has_focus);
            return;
        }
        if !self.grid.loading && self.grid.is_empty() {
            empty_note(p, tr(p.lang, "nothingNew"));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Failure;
    use crate::kinopub::{Episodes, Item};
    use std::sync::Arc;

    #[test]
    fn a_list_read_again_keeps_the_ratings() {
        let series = |id| Item { id, episodes: Some(Episodes { total: 10, watched: 3, new: 2 }), ..Item::default() };
        let list = Ok(Arc::new(Data::Items(vec![series(1), series(2)])));
        let mut page = WatchingPage::default();
        page.opened(0.0);
        page.answer(&Ticket::WatchingPage, &list, 0.1);
        assert_eq!(page.wanted.len(), 3, "the list and the details of both");
        let item = Item { imdb: 7.1, year: 2024, quality: 1080, ..Item::default() };
        let details = crate::details::Details { item, ..Default::default() };
        page.answer(&Ticket::PageMeta { id: 1 }, &Ok(Arc::new(Data::Details(Box::new(details)))), 0.2);
        page.answer(&Ticket::PageMeta { id: 2 }, &Err(Failure::Offline("timeout".into())), 0.3);
        page.wanted.clear();
        page.opened(1.0);
        page.answer(&Ticket::WatchingPage, &list, 1.1);
        assert_eq!((page.grid.items[0].year, page.grid.items[0].imdb), (2024, 7.1));
        let asked: Vec<&Ticket> = page.wanted.iter().map(|(_, t)| t).collect();
        assert_eq!(asked, [&Ticket::WatchingPage, &Ticket::PageMeta { id: 2 }]);
    }
}
