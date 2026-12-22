//! Stage 5's pages of the side menu (native/SPEC.md, section 10): search,
//! history, bookmarks, collections, «I'm watching», settings and live TV,
//! as the web app's screens (src/screens/*.tsx). Each page keeps its own
//! focus and data and asks for what it needs through `wanted`; the browse
//! screen hands them keys, the pointer and the answers.

use crate::api::{Answer, Call, Ticket};
use crate::browse::MenuId;
use crate::browse_ui::{Painter, WHITE, draw_spinner};
use crate::i18n::tr;
use crate::input::Button;
use crate::kinopub::Item;
use crate::look;
use crate::motion::{Key, LAYER};
use crate::text::REGULAR;
use crate::theme;
use crate::voice::Listener;

pub use crate::bookmarks_page::BookmarksPage;
pub use crate::collections_page::CollectionsPage;
pub use crate::history_page::{HistoryPage, Part};
pub use crate::livetv_page::LiveTvPage;
pub use crate::search_page::SearchPage;
pub use crate::settings_page::SettingsPage;
pub use crate::watching_page::WatchingPage;

/// What a key or click on a page asks of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum PageOut {
    None,
    /// The focus goes to the side menu.
    Menu,
    /// The focus goes to the tabs at the top (Up from a page's first row).
    Tabs,
    /// Leaves a page stacked over a card (a person's search).
    Back,
    /// Opens a title's card, with what the page knows of it.
    Open(Box<Item>),
    /// Plays a live channel (its address and name).
    Live {
        url: String,
        title: String,
    },
    /// A short message at the bottom.
    Toast(String),
    /// A setting of this app changed (language, quality, the menu…).
    Settings,
}

/// Top of a page's content below its title, and below tabs with a line of
/// hints.
pub const UNDER_TITLE: f32 = 150.0;
pub const UNDER_TABS: f32 = 222.0;
/// Middle of the line of hints below the tabs.
const HINTS_MID: f32 = 164.0;

/// How far open the thing a page opens from one of its tiles is: 0 the
/// tiles, 1 what is inside, a little over on its way.
pub fn inside(p: &mut Painter, page: MenuId, open: bool) -> f32 {
    let to = if open { 1.0 } else { 0.0 };
    let v = p.motion.to(Key("inside", page.index() as u64, 0), to, LAYER);
    if v != to {
        p.motion.ring_goes(LAYER);
    }
    v
}

/// How visible the tiles of a page are while something is `inside`: they
/// are gone before what is in it has come.
pub fn outside(inside: f32) -> f32 {
    (1.0 - inside * 2.2).clamp(0.0, 1.0)
}

/// Draws a part of a page `a` visible; `live`: it is the one in use, not
/// one on its way out.
pub fn layer(p: &mut Painter, a: f32, live: bool, draw: impl FnOnce(&mut Painter)) {
    let (alpha, was) = (p.gfx.alpha, p.live);
    p.gfx.alpha *= a.clamp(0.0, 1.0);
    p.live &= live;
    draw(p);
    (p.gfx.alpha, p.live) = (alpha, was);
}

/// A colour key of the remote and what it does: its number of dots, the
/// text, and whether its choice is on.
pub type Hint<'a> = (usize, &'a str, bool);

/// A page's title with a note beside it (how many titles) and the keys'
/// hints at the right; returns where the content starts below it.
pub fn heading(p: &mut Painter, view_w: f32, title: &str, note: &str, hints: &[Hint]) -> f32 {
    let right = view_w - theme::RIGHT;
    let widths: Vec<f32> = hints.iter().map(|h| look::hint_width(p, h.1, h.2) + 40.0).collect();
    let mut x = right - widths.iter().sum::<f32>() + if hints.is_empty() { 0.0 } else { 40.0 };
    let room = x - theme::LEFT - 60.0;
    for (h, w) in hints.iter().zip(widths) {
        hint_at(p, x, 86.0, h);
        x += w;
    }
    let nw = if note.is_empty() { 0.0 } else { p.measure(REGULAR, 28.0, note) + 24.0 };
    let w = p.text_box(REGULAR, 48.0, 58.0, theme::LEFT, 54.0, title, WHITE, room - nw);
    if !note.is_empty() {
        // On the title's baseline.
        p.text_box(REGULAR, 28.0, 58.0, theme::LEFT + w + 24.0, 60.0, note, theme::TEXT_2, nw + 2.0);
    }
    UNDER_TITLE
}

/// The keys' hints in a line below the tabs; returns where the content
/// starts.
pub fn hint_line(p: &mut Painter, hints: &[Hint]) -> f32 {
    let mut x = theme::LEFT;
    for h in hints {
        x += hint_at(p, x, HINTS_MID, h) + 40.0;
    }
    UNDER_TABS
}

/// Hints that end at the right margin.
pub fn hints_at_right(p: &mut Painter, view_w: f32, mid: f32, hints: &[Hint]) {
    let mut x = view_w - theme::RIGHT;
    for h in hints.iter().rev() {
        x -= look::hint_width(p, h.1, h.2);
        hint_at(p, x, mid, h);
        x -= 36.0;
    }
}

/// A hint, which a click presses too.
fn hint_at(p: &mut Painter, x: f32, mid: f32, h: &Hint) -> f32 {
    let w = look::hint(p, x, mid, h.0, h.1, h.2, 1.0);
    if p.live {
        HINTS_AT.with(|c| c.borrow_mut().push((look::hint_box(x, mid, w), h.0)));
    }
    w
}

/// The two orders of a list of titles, on the yellow and the blue key.
pub fn sort_hints(lang: crate::i18n::Lang, sort: crate::lists::Sort) -> [Hint<'static>; 2] {
    use crate::lists::Sort;
    [(3, tr(lang, "byYear"), sort == Sort::Year), (4, tr(lang, "byRating"), sort == Sort::Rating)]
}

thread_local! {
    /// The «Retry» button of the page drawn last, for the pointer.
    static RETRY_AT: std::cell::Cell<Option<[f32; 4]>> = const { std::cell::Cell::new(None) };
    /// The colour keys' hints drawn last, with their numbers of dots.
    static HINTS_AT: std::cell::RefCell<Vec<([f32; 4], usize)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A list with nothing in it.
pub fn empty_note(p: &mut Painter, text: &str) {
    crate::browse_ui::draw_empty(p, text);
}

/// Something did not load: what to do and a «Retry» button; OK or a click
/// retries (the page's OK retries while it failed).
pub fn retry_note(p: &mut Painter, focused: bool) {
    let lang = p.lang;
    let rect = crate::browse_ui::draw_failure(p, tr(lang, "errorLoading"), tr(lang, "loadingFailedHint"), focused);
    RETRY_AT.with(|c| c.set(Some(rect)));
}

/// Keys while a page has nothing to focus: out of it.
pub fn leave(b: Button) -> PageOut {
    match b {
        Button::Left | Button::Back => PageOut::Menu,
        Button::Up => PageOut::Tabs,
        _ => PageOut::None,
    }
}

fn over(r: &[f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

fn over_retry(x: f32, y: f32) -> bool {
    RETRY_AT.with(|c| c.get()).is_some_and(|r| over(&r, x, y))
}

/// The ring that turns while a page loads, where its content will be.
pub fn spinner(p: &mut Painter) {
    draw_spinner(p, theme::LEFT + 40.0, 330.0, 26.0);
}

/// The pages and their data.
#[derive(Default)]
pub struct Pages {
    pub watching: WatchingPage,
    pub history: HistoryPage,
    pub bookmarks: BookmarksPage,
    pub collections: CollectionsPage,
    pub search: SearchPage,
    pub settings: SettingsPage,
    pub livetv: LiveTvPage,
}

impl std::fmt::Debug for Pages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pages")
    }
}

impl Pages {
    pub fn handles(id: MenuId) -> bool {
        matches!(
            id,
            MenuId::Watching
                | MenuId::History
                | MenuId::HistorySeries
                | MenuId::HistoryFilms
                | MenuId::Bookmarks
                | MenuId::Collections
                | MenuId::Search
                | MenuId::Settings
                | MenuId::LiveTv
        )
    }

    /// The page was chosen in the menu: it loads what it lacks. `fresh`:
    /// coming from another section, it starts from its beginning (the web
    /// app mounts the screen again; the answers come from the cache).
    pub fn opened(&mut self, id: MenuId, fresh: bool, lang: crate::i18n::Lang, now: f64) {
        if fresh {
            self.reset(id);
        }
        self.bookmarks.lang = lang;
        self.search.lang = lang;
        if let Some(part) = Part::of(id) {
            self.history.opened(part);
        }
        match id {
            MenuId::Watching => self.watching.opened(now),
            MenuId::Bookmarks => self.bookmarks.opened(now),
            MenuId::Collections => self.collections.opened(now),
            MenuId::Search => self.search.opened(now),
            MenuId::Settings => self.settings.opened(now),
            MenuId::LiveTv => self.livetv.opened(now),
            _ => {}
        }
    }

    fn reset(&mut self, id: MenuId) {
        match id {
            MenuId::Watching => self.watching = WatchingPage::default(),
            MenuId::History | MenuId::HistorySeries | MenuId::HistoryFilms => self.history = HistoryPage::default(),
            MenuId::Bookmarks => {
                let lang = self.bookmarks.lang;
                self.bookmarks = BookmarksPage::default();
                self.bookmarks.lang = lang;
            }
            MenuId::Collections => self.collections = CollectionsPage::default(),
            MenuId::Search => {
                let (lang, recent) = (self.search.lang, self.search.recent.clone());
                self.search = SearchPage::default().with_recent(recent);
                self.search.lang = lang;
            }
            MenuId::Settings => {
                let local = std::mem::take(&mut self.settings.local);
                let dir = self.settings.dir.take();
                self.settings = SettingsPage::default();
                self.settings.local = local;
                self.settings.dir = dir;
            }
            MenuId::LiveTv => self.livetv = LiveTvPage::default(),
            _ => {}
        }
    }

    pub fn press(&mut self, id: MenuId, b: Button, view: (f32, f32), lang: crate::i18n::Lang, now: f64) -> PageOut {
        self.bookmarks.lang = lang;
        self.search.lang = lang;
        if let Some(part) = Part::of(id) {
            return self.history.press(part, b, view, now);
        }
        match id {
            MenuId::Watching => self.watching.press(b, view, now),
            MenuId::Bookmarks => self.bookmarks.press(b, view, now),
            MenuId::Collections => self.collections.press(b, view, now),
            MenuId::Search => self.search.press(b, view, now),
            MenuId::Settings => self.settings.press(b, view, lang, now),
            MenuId::LiveTv => self.livetv.press(b, view, now),
            _ => PageOut::None,
        }
    }

    /// The page shows something opened from it (a collection, a folder):
    /// its title stands in the tabs' place.
    pub fn inside(&self, id: MenuId) -> bool {
        match id {
            MenuId::Collections => self.collections.open.is_some(),
            MenuId::Bookmarks => self.bookmarks.open.is_some(),
            _ => false,
        }
    }

    /// A list or a dialog is open and the point is beside it: a click there
    /// closes it (the owner, 22 Dec 2026).
    pub fn beside(&self, id: MenuId, x: f32, y: f32, view_w: f32) -> bool {
        let panel = x < view_w - crate::browse::PANEL_W;
        match id {
            MenuId::Search => self.search.dropdown.is_some() && panel,
            MenuId::Settings => self.settings.dropdown.is_some() && panel,
            MenuId::Bookmarks => self.bookmarks.beside_dialog(x, y),
            _ => false,
        }
    }

    /// The colour key whose hint is under the pointer.
    pub fn key_at(&self, x: f32, y: f32) -> Option<Button> {
        let dots = HINTS_AT.with(|c| c.borrow().iter().find(|(r, _)| over(r, x, y)).map(|h| h.1))?;
        Some([Button::Red, Button::Green, Button::Yellow, Button::Blue][dots.clamp(1, 4) - 1])
    }

    /// The page drawn last has a use for the blue key.
    pub fn has_blue(id: MenuId) -> bool {
        Pages::handles(id) && HINTS_AT.with(|c| c.borrow().iter().any(|h| h.1 == 4))
    }

    pub fn draw(&self, id: MenuId, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        if p.live {
            RETRY_AT.with(|c| c.set(None));
            HINTS_AT.with(|c| c.borrow_mut().clear());
        }
        if let Some(part) = Part::of(id) {
            self.history.draw(part, p, view, has_focus);
        }
        match id {
            MenuId::Watching => self.watching.draw(p, view, has_focus),
            MenuId::Bookmarks => self.bookmarks.draw(p, view, has_focus),
            MenuId::Collections => self.collections.draw(p, view, has_focus),
            MenuId::Search => self.search.draw(p, view, has_focus),
            MenuId::Settings => self.settings.draw(p, view, has_focus),
            MenuId::LiveTv => self.livetv.draw(p, view, has_focus),
            _ => {}
        }
    }

    /// The pointer moved over a page: the card or row under it takes the
    /// focus. Returns whether it is over something that can be chosen.
    pub fn pointer(&mut self, id: MenuId, x: f32, y: f32) -> bool {
        // A failed page's «Retry»: the click's OK retries.
        if over_retry(x, y) {
            return true;
        }
        if let Some(part) = Part::of(id) {
            return self.history.pointer(part, x, y);
        }
        match id {
            MenuId::Watching => self.watching.pointer(x, y),
            MenuId::Bookmarks => self.bookmarks.pointer(x, y),
            MenuId::Collections => self.collections.pointer(x, y),
            MenuId::Search => self.search.pointer(x, y),
            MenuId::Settings => self.settings.pointer(x, y),
            MenuId::LiveTv => self.livetv.pointer(x, y),
            _ => false,
        }
    }

    pub fn wheel(&mut self, id: MenuId, notches: i32, view: (f32, f32), now: f64) {
        if let Some(part) = Part::of(id) {
            self.history.wheel(part, notches, view, now);
        }
        match id {
            MenuId::Watching => self.watching.wheel(notches, view, now),
            MenuId::Bookmarks => self.bookmarks.wheel(notches, view, now),
            MenuId::Collections => self.collections.wheel(notches, view, now),
            MenuId::Search => self.search.wheel(notches, view, now),
            MenuId::LiveTv => self.livetv.wheel(notches, view, now),
            MenuId::Settings => self.settings.wheel(notches, view, self.search.lang, now),
            _ => {}
        }
    }

    /// Requests the pages want sent.
    pub fn wanted(&mut self) -> Vec<(Call, Ticket)> {
        let mut out = Vec::new();
        self.collections.want_ahead();
        self.bookmarks.want_covers();
        out.append(&mut self.watching.wanted);
        out.append(&mut self.history.wanted);
        out.append(&mut self.bookmarks.wanted);
        out.append(&mut self.collections.wanted);
        out.append(&mut self.search.wanted);
        out.append(&mut self.settings.wanted);
        out.append(&mut self.livetv.wanted);
        out
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, now: f64) -> Vec<PageOut> {
        let mut out = Vec::new();
        self.watching.answer(ticket, answer, now);
        self.history.answer(ticket, answer);
        out.extend(self.bookmarks.answer(ticket, answer, now));
        self.collections.answer(ticket, answer, now);
        self.search.answer(ticket, answer);
        out.extend(self.settings.answer(ticket, answer, now));
        self.livetv.answer(ticket, answer, now);
        out
    }

    /// Whether the page shown has a text field taking text (the TV's
    /// keyboard stays open only then).
    pub fn wants_text(&self, id: MenuId) -> bool {
        match id {
            MenuId::Search => self.search.wants_text(),
            MenuId::Bookmarks => self.bookmarks.wants_text(),
            _ => false,
        }
    }

    /// Text from the TV's keyboard for the page shown.
    pub fn typed(&mut self, id: MenuId, text: &str, now: f64) {
        match id {
            MenuId::Search => self.search.typed(text, now),
            MenuId::Bookmarks => self.bookmarks.typed(text),
            _ => {}
        }
    }

    /// The pages that can be spoken to.
    pub fn listeners(&mut self) -> [(MenuId, &mut dyn Listener); 2] {
        [(MenuId::Search, &mut self.search), (MenuId::Bookmarks, &mut self.bookmarks)]
    }

    /// What was shown has changed on the server (after watching): lists
    /// built from it load again when next opened.
    pub fn stale(&mut self) {
        self.watching.stale = true;
        self.history.stale = true;
    }

    pub fn moving(&self, id: MenuId, now: f64) -> bool {
        match id {
            MenuId::Watching => self.watching.grid.scroll.moving(now),
            MenuId::History | MenuId::HistorySeries | MenuId::HistoryFilms => self.history.moving(now),
            MenuId::Bookmarks => self.bookmarks.moving(now),
            MenuId::Collections => self.collections.moving(now),
            MenuId::Search => self.search.moving(now),
            MenuId::LiveTv => self.livetv.scroll.moving(now),
            MenuId::Settings => self.settings.moving(now),
            _ => false,
        }
    }

    /// The tone of the poster in focus and where it stands, for the light
    /// of the page.
    pub fn tint(&self, id: MenuId, images: &crate::images::Images) -> Option<([u8; 3], f32)> {
        let grid = match id {
            MenuId::Watching => &self.watching.grid,
            MenuId::History | MenuId::HistorySeries | MenuId::HistoryFilms => self.history.grid(Part::of(id)?),
            MenuId::Bookmarks => return self.bookmarks.tint(images),
            MenuId::Collections => return self.collections.tint(images),
            MenuId::Search => &self.search.grid,
            _ => return None,
        };
        Some((images.tone(grid.focused()?.id)?, grid.focus_x()))
    }

    pub fn find_item(&self, id: u64) -> Option<&Item> {
        [&self.watching.grid, &self.bookmarks.grid, &self.collections.grid, &self.search.grid]
            .into_iter()
            .chain(self.history.grids())
            .flat_map(|g| g.items.iter())
            .find(|i| i.id == id)
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self, id: MenuId, lang: crate::i18n::Lang) -> String {
        if let Some(part) = Part::of(id) {
            return self.history.tree(part);
        }
        match id {
            MenuId::Watching => self.watching.tree(),
            MenuId::Bookmarks => self.bookmarks.tree(),
            MenuId::Collections => self.collections.tree(),
            MenuId::Search => self.search.tree(),
            MenuId::Settings => self.settings.tree(lang),
            MenuId::LiveTv => self.livetv.tree(),
            _ => "{}".to_owned(),
        }
    }
}
