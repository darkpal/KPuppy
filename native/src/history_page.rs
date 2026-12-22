//! History (HistoryScreen.tsx): what was watched, newest first, by days. The
//! web app keeps series and films apart; here they stand together, and two
//! more tabs leave only the ones or the others (the owner, 22 Dec 2026).
//! Red takes a title out of the history.

use std::collections::HashSet;

use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{MenuId, TABS_H, TABS_TOP};
use crate::browse_ui::Painter;
use crate::cardgrid::{self, CardGrid, Key};
use crate::i18n::tr;
use crate::input::Button;
use crate::kinopub::{Item, local_day};
use crate::lists::{HistoryEntry, is_series_type};
use crate::pages::{PageOut, empty_note, hints_at_right, leave, retry_note};

/// Where the feed begins below the tabs.
const TOP: f32 = 142.0;
/// Titles a tab begins with, if the history has so many: four rows.
const ENOUGH: usize = 28;
/// Pages read one after another for a tab that has fewer. Going down reads
/// on.
const AT_ONCE: u32 = 10;

/// What a tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    All,
    Series,
    Films,
}

impl Part {
    /// The tab a page of the menu is.
    pub fn of(id: MenuId) -> Option<Part> {
        match id {
            MenuId::History => Some(Part::All),
            MenuId::HistorySeries => Some(Part::Series),
            MenuId::HistoryFilms => Some(Part::Films),
            _ => None,
        }
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    fn name(self) -> &'static str {
        match self {
            Part::All => "all",
            Part::Series => "series",
            Part::Films => "films",
        }
    }
}

pub struct HistoryPage {
    /// The titles of each tab, by [`Part`].
    grids: [CardGrid; 3],
    /// The tab that is open.
    part: Part,
    pub wanted: Vec<(Call, Ticket)>,
    pub stale: bool,
    requested: bool,
    failed: bool,
    /// A title stands once, where it was watched last.
    seen: HashSet<u64>,
    /// Pages read, whether there are more, and whether the next one has been
    /// asked for.
    read: u32,
    more: bool,
    asked: bool,
    in_a_row: u32,
}

impl Default for HistoryPage {
    fn default() -> Self {
        HistoryPage {
            grids: [1, 2, 3].map(CardGrid::by_day),
            part: Part::All,
            wanted: Vec::new(),
            stale: false,
            requested: false,
            failed: false,
            seen: HashSet::new(),
            read: 0,
            more: true,
            asked: false,
            in_a_row: 0,
        }
    }
}

/// A history entry as a card: a series with the episode it ended on.
fn card(e: &HistoryEntry) -> (Item, Option<String>) {
    // History cards show no progress.
    let item = Item { watched: 0.0, episodes: None, ..e.item.clone() };
    (item, e.episode.map(|(s, ep)| format!("S{s}E{ep}")))
}

impl HistoryPage {
    pub fn grid(&self, part: Part) -> &CardGrid {
        &self.grids[part as usize]
    }

    pub fn grids(&self) -> &[CardGrid] {
        &self.grids
    }

    pub fn opened(&mut self, part: Part) {
        self.part = part;
        self.in_a_row = 0;
        if !self.requested || self.stale {
            self.load();
        } else {
            self.fill();
        }
    }

    /// From its first page.
    fn load(&mut self) {
        *self = HistoryPage { part: self.part, requested: true, ..HistoryPage::default() };
        self.ask();
    }

    fn ask(&mut self) {
        if self.more && !self.asked {
            self.asked = true;
            let page = self.read + 1;
            self.wanted.push((Call::History { page }, Ticket::History { page }));
        }
        self.mark();
    }

    /// Reads on while the open tab has too few titles.
    fn fill(&mut self) {
        if self.grid(self.part).len() < ENOUGH && self.in_a_row < AT_ONCE {
            self.in_a_row += 1;
            self.ask();
        }
        self.mark();
    }

    /// What the grids show at their ends.
    fn mark(&mut self) {
        for g in &mut self.grids {
            g.loading = self.asked && g.is_empty();
            g.loading_more = self.asked && !g.is_empty();
            g.has_more = self.more;
        }
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer) {
        match ticket {
            // One asked for before the page was opened anew does not count.
            Ticket::History { page } if self.asked && *page == self.read + 1 => {
                self.asked = false;
                if let Ok(Data::History(h)) = answer.as_deref() {
                    self.read = *page;
                    self.more = *page < h.total;
                    for e in &h.entries {
                        self.take(e);
                    }
                    self.fill();
                } else {
                    // The next key down asks again.
                    self.failed = self.read == 0;
                    self.mark();
                }
            }
            Ticket::ClearHistory { id } if answer.is_ok() => {
                for g in &mut self.grids {
                    g.remove(*id);
                }
            }
            _ => {}
        }
    }

    fn take(&mut self, e: &HistoryEntry) {
        if !self.seen.insert(e.item.id) {
            return;
        }
        let (item, badge) = card(e);
        let kind = if is_series_type(&item.kind) { Part::Series } else { Part::Films };
        // The list goes from new to old: no day comes back in it.
        let day = if e.seen > 0 { local_day(e.seen) } else { 0 };
        let last = self.grid(Part::All).last_day();
        let day = if day > 0 && last > 0 { day.min(last) } else { day };
        self.grids[kind as usize].push(item.clone(), badge.clone(), day);
        self.grids[Part::All as usize].push(item, badge, day);
    }

    pub fn press(&mut self, part: Part, b: Button, view: (f32, f32), now: f64) -> PageOut {
        if self.failed && b == Button::Ok {
            self.load();
            return PageOut::None;
        }
        let view_h = cardgrid::bottom(view.1) - TOP;
        let g = &mut self.grids[part as usize];
        let Some(focused) = g.focused().map(|i| i.id) else { return leave(b) };
        if b == Button::Red {
            self.wanted.push((Call::ClearHistory(focused), Ticket::ClearHistory { id: focused }));
            return PageOut::None;
        }
        if b == Button::Back {
            return PageOut::Menu;
        }
        let (columns, _) = cardgrid::layout(view.0, true);
        match g.press(b, columns, 2, now) {
            Key::LeftEdge => return PageOut::Menu,
            Key::TopEdge => return PageOut::Tabs,
            Key::Open(i) => return PageOut::Open(Box::new(g.items[i].clone())),
            _ => {}
        }
        g.follow(view.0, view_h, now);
        if g.wants_more(columns) {
            self.in_a_row = 0;
            self.ask();
        }
        PageOut::None
    }

    pub fn moving(&self, now: f64) -> bool {
        self.grids.iter().any(|g| g.scroll.moving(now))
    }

    pub fn pointer(&mut self, part: Part, x: f32, y: f32) -> bool {
        let g = &mut self.grids[part as usize];
        let Some(pos) = g.hit(x, y) else { return false };
        g.focus(pos);
        true
    }

    pub fn wheel(&mut self, part: Part, notches: i32, view: (f32, f32), now: f64) {
        let view_h = cardgrid::bottom(view.1) - TOP;
        let g = &mut self.grids[part as usize];
        g.wheel(notches, view.0, view_h, now);
        if g.near_end(view.0, view_h) {
            self.in_a_row = 0;
            self.ask();
        }
    }

    pub fn draw(&self, part: Part, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let (lang, now) = (p.lang, p.now);
        if self.failed {
            retry_note(p, has_focus);
            return;
        }
        let g = self.grid(part);
        if !g.loading && g.is_empty() {
            empty_note(p, tr(lang, "errorNoItems"));
            return;
        }
        if !g.is_empty() {
            hints_at_right(p, view.0, TABS_TOP + TABS_H / 2.0, &[(1, tr(lang, "removeFromHistory"), false)]);
        }
        g.draw(p, view.0, TOP, cardgrid::bottom(view.1), g.scroll.value(now).round(), has_focus, now);
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self, part: Part) -> String {
        let g = self.grid(part);
        format!(
            "{{\"role\":\"history\",\"part\":\"{}\",\"loading\":{},\"failed\":{},\"pages\":{},\"more\":{},\"days\":{},\"series\":{},\"films\":{},\"grid\":{}}}",
            part.name(),
            g.loading,
            self.failed,
            self.read,
            self.more,
            g.days_shown(),
            self.grid(Part::Series).len(),
            self.grid(Part::Films).len(),
            g.tree()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const VIEW: (f32, f32) = (1920.0, 1080.0);

    /// `ago`: days before 22 Dec 2026.
    fn entry(id: u64, kind: &str, ep: Option<(u32, u32)>, ago: i64) -> HistoryEntry {
        let item = Item { id, kind: kind.into(), ..Item::default() };
        HistoryEntry { item, episode: ep, seen: 1_797_940_800 - ago * 86_400 }
    }

    fn page(entries: Vec<HistoryEntry>, total: u32) -> Answer {
        Ok(Arc::new(Data::History(crate::lists::HistoryPage { entries, total })))
    }

    fn asked(h: &mut HistoryPage) -> Vec<Ticket> {
        h.wanted.drain(..).map(|(_, t)| t).collect()
    }

    fn ids(g: &CardGrid) -> Vec<u64> {
        g.items.iter().map(|i| i.id).collect()
    }

    #[test]
    fn series_and_films_stand_together_and_each_in_its_tab() {
        let mut h = HistoryPage::default();
        h.opened(Part::All);
        assert_eq!(asked(&mut h), [Ticket::History { page: 1 }]);
        assert!(h.grid(Part::All).loading, "empty cards meanwhile");
        let first = vec![
            entry(1, "serial", Some((2, 5)), 0),
            entry(2, "movie", None, 0),
            entry(1, "serial", Some((2, 4)), 1),
            entry(3, "docuserial", Some((1, 1)), 1),
            entry(4, "movie", None, 3),
        ];
        h.answer(&Ticket::History { page: 1 }, &page(first, 3));
        assert_eq!(ids(h.grid(Part::All)), [1, 2, 3, 4], "a title once, where it was watched last");
        assert_eq!((ids(h.grid(Part::Series)), ids(h.grid(Part::Films))), (vec![1, 3], vec![2, 4]));
        assert_eq!(h.grid(Part::All).badges[0].as_deref(), Some("S2E5"));
        assert_eq!(h.grid(Part::All).days_shown(), 3, "today, yesterday and three days ago");
        // Too few for the page: the next one, until there are none.
        assert_eq!(asked(&mut h), [Ticket::History { page: 2 }]);
        h.answer(&Ticket::History { page: 7 }, &page(vec![entry(90, "movie", None, 9)], 9));
        assert_eq!(h.grid(Part::All).len(), 4, "an answer nobody waits for");
        h.answer(&Ticket::History { page: 2 }, &page((10..40).map(|i| entry(i, "movie", None, 5)).collect(), 3));
        assert_eq!((h.grid(Part::All).len(), asked(&mut h)), (34, vec![]), "enough");
        // The series are still too few.
        h.opened(Part::Series);
        assert_eq!(asked(&mut h), [Ticket::History { page: 3 }]);
        h.answer(&Ticket::History { page: 3 }, &page(vec![entry(50, "tvshow", Some((1, 2)), 30)], 3));
        assert_eq!((h.grid(Part::Series).len(), asked(&mut h)), (3, vec![]), "that was all");
        assert!(!h.grid(Part::Series).loading && !h.grid(Part::Series).loading_more);
    }

    #[test]
    fn red_takes_a_title_out_and_keys_lead_out_of_the_page() {
        let mut h = HistoryPage::default();
        h.opened(Part::All);
        let entries = vec![entry(1, "serial", Some((1, 1)), 0), entry(2, "movie", None, 1)];
        h.answer(&Ticket::History { page: 1 }, &page(entries, 1));
        h.wanted.clear();
        assert!(matches!(h.press(Part::All, Button::Up, VIEW, 0.0), PageOut::Tabs));
        assert!(matches!(h.press(Part::All, Button::Left, VIEW, 0.0), PageOut::Menu));
        assert!(matches!(h.press(Part::All, Button::Back, VIEW, 0.0), PageOut::Menu));
        assert!(matches!(h.press(Part::Films, Button::Ok, VIEW, 0.0), PageOut::Open(i) if i.id == 2));
        h.press(Part::All, Button::Red, VIEW, 0.0);
        let (call, ticket) = h.wanted.pop().unwrap();
        assert_eq!(call, Call::ClearHistory(1));
        h.answer(&ticket, &Ok(Arc::new(Data::Done)));
        assert_eq!((ids(h.grid(Part::All)), h.grid(Part::Series).len()), (vec![2], 0), "from every tab");
        assert_eq!(h.grid(Part::All).days_shown(), 1, "and its day with it");
    }

    #[test]
    fn going_down_reads_on_and_a_lost_answer_is_asked_for_again() {
        let mut h = HistoryPage::default();
        h.opened(Part::All);
        let films = |ids: std::ops::Range<u64>| ids.map(|i| entry(i, "movie", None, 2)).collect::<Vec<_>>();
        h.answer(&Ticket::History { page: 1 }, &page(films(0..35), 9));
        h.wanted.clear();
        assert!(!h.asked);
        for _ in 0..3 {
            h.press(Part::All, Button::Down, VIEW, 0.0);
        }
        assert_eq!(asked(&mut h), [Ticket::History { page: 2 }]);
        assert!(h.grid(Part::All).loading_more);
        h.answer(&Ticket::History { page: 2 }, &Err(crate::api::Failure::Offline("timeout".into())));
        assert!(!h.failed && !h.grid(Part::All).loading_more);
        h.press(Part::All, Button::Down, VIEW, 0.0);
        assert_eq!(asked(&mut h), [Ticket::History { page: 2 }]);
        // A tab without a title does not read the whole history at a go.
        h.answer(&Ticket::History { page: 2 }, &page(films(40..60), 99));
        h.opened(Part::Series);
        let mut read = 0;
        while let Some(Ticket::History { page: n }) = asked(&mut h).pop() {
            read += 1;
            h.answer(&Ticket::History { page: n }, &page(films(0..3), 99));
        }
        assert_eq!(read, AT_ONCE);
        assert!(!h.grid(Part::Series).loading, "it says that there is nothing");
        // Watched something: anew, on the same tab.
        h.stale = true;
        h.opened(Part::Films);
        assert_eq!(asked(&mut h), [Ticket::History { page: 1 }]);
        h.answer(&Ticket::History { page: 1 }, &Err(crate::api::Failure::Offline("timeout".into())));
        assert!(h.failed);
        h.press(Part::Films, Button::Ok, VIEW, 0.0);
        assert_eq!(asked(&mut h), [Ticket::History { page: 1 }], "«Retry»");
    }

    #[test]
    fn days_do_not_come_back_and_an_unknown_one_has_no_name() {
        let mut h = HistoryPage::default();
        h.opened(Part::All);
        let mut unknown = entry(3, "movie", None, 0);
        unknown.seen = 0;
        let entries = vec![entry(1, "movie", None, 4), entry(2, "movie", None, 1), unknown, entry(4, "movie", None, 8)];
        h.answer(&Ticket::History { page: 1 }, &page(entries, 1));
        assert_eq!(h.grid(Part::All).days_shown(), 2);
    }
}
