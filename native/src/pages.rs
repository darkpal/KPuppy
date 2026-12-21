//! Stage 5's pages of the side menu (native/SPEC.md, section 10): search,
//! history, bookmarks, collections, «I'm watching», settings and live TV,
//! as the web app's screens (src/screens/*.tsx). Each page keeps its own
//! focus and data and asks for what it needs through `wanted`; the browse
//! screen hands them keys, the pointer and the answers.

use crate::api::{Answer, Call, Ticket};
use crate::browse::{GRID_PAD_X, GRID_TITLE_TOP, MENU_W, MenuId};
use crate::browse_ui::{FILTER_FOCUS_BG, GREY, Painter, RED, WHITE, draw_spinner};
use crate::gfx::Color;
use crate::i18n::tr;
use crate::input::Button;
use crate::kinopub::Item;
use crate::text::{BOLD, MEDIUM, REGULAR};

pub use crate::bookmarks_page::BookmarksPage;
pub use crate::collections_page::CollectionsPage;
pub use crate::history_page::HistoryPage;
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

/// The page's title, as the catalog's (`.category-title`); returns where
/// the content starts below it.
pub fn title(p: &mut Painter, view_w: f32, text: &str) -> f32 {
    let right = crate::browse_ui::clock_left(p, view_w) - 24.0;
    title_to(p, text, right)
}

/// The title, cut before `right` (a toolbar beside it).
pub fn title_to(p: &mut Painter, text: &str, right: f32) -> f32 {
    let left = MENU_W + GRID_PAD_X;
    p.text_box(BOLD, 32.0, 37.5, left, GRID_TITLE_TOP + p.top_inset, text, WHITE, right - left);
    GRID_TITLE_TOP + p.top_inset + 37.5 + 18.0
}

/// A message in the middle of the content (empty lists, errors).
pub fn centred_note(p: &mut Painter, view: (f32, f32), y: f32, text: &str) {
    let cx = MENU_W + (view.0 - MENU_W) / 2.0;
    p.text_centred(REGULAR, 18.0, 24.0, cx, y, text, GREY);
}

thread_local! {
    /// The «Retry» button of the page drawn last, for the pointer.
    static RETRY_AT: std::cell::Cell<Option<[f32; 4]>> = const { std::cell::Cell::new(None) };
}

/// «Loading error» and a «Retry» button under it: OK or a click retries
/// (the page's OK retries while it failed).
pub fn retry_note(p: &mut Painter, view: (f32, f32), y: f32, focused: bool) {
    let lang = p.lang;
    centred_note(p, view, y, tr(lang, "errorLoading"));
    let label = tr(lang, "retry");
    let w = p.measure(MEDIUM, 18.0, label) + 48.0;
    let (x, by, h) = (MENU_W + (view.0 - MENU_W - w) / 2.0, y + 40.0, 48.0);
    if focused {
        p.bordered(x, by, w, h, 6.0, 2.0, RED, FILTER_FOCUS_BG);
    } else {
        p.round_rect(x, by, w, h, 6.0, Color::rgb(0x333333));
    }
    p.text_centred(MEDIUM, 18.0, h, x + w / 2.0, by, label, WHITE);
    RETRY_AT.with(|c| c.set(Some([x, by, w, h])));
}

fn over_retry(x: f32, y: f32) -> bool {
    RETRY_AT.with(|c| c.get()).is_some_and(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
}

pub fn spinner(p: &mut Painter, view: (f32, f32), y: f32) {
    draw_spinner(p, MENU_W + (view.0 - MENU_W) / 2.0, y, 20.0);
}

/// Background, text colour and dots of the remote's colour keys
/// (.collections-hint-sort, -shuffle, -page, -top).
pub fn key_colours(dots: usize) -> (Color, Color) {
    match dots {
        1 => (Color([214, 69, 65, 242]), WHITE),
        2 => (Color([61, 154, 72, 242]), WHITE),
        3 => (Color([232, 176, 32, 245]), Color::rgb(0x1a1a1a)),
        _ => (Color([26, 127, 212, 242]), WHITE),
    }
}

/// A colour key's hint (.collections-hint): its dots and what it does;
/// a white inner border when its choice is on. Returns its width.
pub fn key_hint(p: &mut Painter, x: f32, y: f32, dots: usize, label: &str, selected: bool) -> f32 {
    let (bg, fg) = key_colours(dots);
    let w = p.measure(BOLD, 22.0, label) + 18.0 + 28.0 + 10.0 + 18.0;
    let h = 48.0;
    if selected {
        p.bordered(x, y, w, h, 10.0, 3.0, Color([255, 255, 255, 235]), bg);
    } else {
        p.round_rect(x, y, w, h, 10.0, bg);
    }
    crate::player_ui::remote_dots(p, x + 18.0, y + 13.0, dots, fg);
    p.text_box(BOLD, 22.0, h, x + 18.0 + 28.0 + 10.0, y, label, fg, w);
    w
}

/// The width of a colour key's hint.
pub fn key_hint_width(p: &mut Painter, label: &str) -> f32 {
    p.measure(BOLD, 22.0, label) + 18.0 + 28.0 + 10.0 + 18.0
}

/// The width of the sort hints.
pub fn sort_hints_width(p: &mut Painter) -> f32 {
    let lang = p.lang;
    p.measure(MEDIUM, 20.0, tr(lang, "sort"))
        + 12.0
        + key_hint_width(p, tr(lang, "sortYear"))
        + 14.0
        + key_hint_width(p, tr(lang, "sortRating"))
}

/// «Sort: [Year] [Rating]» with the yellow and blue keys (search and
/// collections); returns its width.
pub fn sort_hints(p: &mut Painter, x: f32, y: f32, sort: crate::lists::Sort) -> f32 {
    let [_, rating] = sort_hints_boxes(p, x, y, sort);
    rating[0] + rating[2] - x
}

/// The same, returning the two hints' boxes (year, rating) for the pointer.
pub fn sort_hints_boxes(p: &mut Painter, x: f32, y: f32, sort: crate::lists::Sort) -> [[f32; 4]; 2] {
    use crate::lists::Sort;
    let lang = p.lang;
    let lw = p.text_box(MEDIUM, 20.0, 48.0, x, y, tr(lang, "sort"), Color::rgb(0xa8a8a8), 200.0);
    let yx = x + lw + 12.0;
    let yw = key_hint(p, yx, y, 3, tr(lang, "sortYear"), sort == Sort::Year);
    let rx = yx + yw + 14.0;
    let rw = key_hint(p, rx, y, 4, tr(lang, "sortRating"), sort == Sort::Rating);
    [[yx, y, yw, 48.0], [rx, y, rw, 48.0]]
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
        match id {
            MenuId::Watching => self.watching.opened(now),
            MenuId::History => self.history.opened(now),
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
            MenuId::History => self.history = HistoryPage::default(),
            MenuId::Bookmarks => {
                let lang = self.bookmarks.lang;
                self.bookmarks = BookmarksPage::default();
                self.bookmarks.lang = lang;
            }
            MenuId::Collections => self.collections = CollectionsPage::default(),
            MenuId::Search => {
                let lang = self.search.lang;
                self.search = SearchPage::default();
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
        match id {
            MenuId::Watching => self.watching.press(b, view, now),
            MenuId::History => self.history.press(b, view, now),
            MenuId::Bookmarks => self.bookmarks.press(b, view, now),
            MenuId::Collections => self.collections.press(b, view, now),
            MenuId::Search => self.search.press(b, view, now),
            MenuId::Settings => self.settings.press(b, view, lang, now),
            MenuId::LiveTv => self.livetv.press(b, view, now),
            _ => PageOut::None,
        }
    }

    /// A key that was held: only arrows repeat on pages.
    pub fn draw(&self, id: MenuId, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        RETRY_AT.with(|c| c.set(None));
        match id {
            MenuId::Watching => self.watching.draw(p, view, has_focus),
            MenuId::History => self.history.draw(p, view, has_focus),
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
    pub fn pointer(&mut self, id: MenuId, x: f32, y: f32, now: f64) -> bool {
        // A failed page's «Retry»: the click's OK retries.
        if over_retry(x, y) {
            return true;
        }
        match id {
            MenuId::Watching => self.watching.pointer(x, y, now),
            MenuId::History => self.history.pointer(x, y, now),
            MenuId::Bookmarks => self.bookmarks.pointer(x, y, now),
            MenuId::Collections => self.collections.pointer(x, y, now),
            MenuId::Search => self.search.pointer(x, y, now),
            MenuId::Settings => self.settings.pointer(x, y, now),
            MenuId::LiveTv => self.livetv.pointer(x, y, now),
            _ => false,
        }
    }

    pub fn wheel(&mut self, id: MenuId, notches: i32, view: (f32, f32), now: f64) {
        match id {
            MenuId::Watching => self.watching.wheel(notches, view, now),
            MenuId::History => self.history.wheel(notches, view, now),
            MenuId::Bookmarks => self.bookmarks.wheel(notches, view, now),
            MenuId::Collections => self.collections.wheel(notches, view, now),
            MenuId::Search => self.search.wheel(notches, view, now),
            MenuId::LiveTv => self.livetv.wheel(notches, view, now),
            _ => {}
        }
    }

    /// Requests the pages want sent.
    pub fn wanted(&mut self) -> Vec<(Call, Ticket)> {
        let mut out = Vec::new();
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
        self.history.answer(ticket, answer, now);
        out.extend(self.bookmarks.answer(ticket, answer, now));
        self.collections.answer(ticket, answer, now);
        self.search.answer(ticket, answer, now);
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

    /// The microphone key was pressed on a page's keyboard.
    pub fn take_system_keyboard(&mut self) -> bool {
        std::mem::take(&mut self.search.system_keyboard) | std::mem::take(&mut self.bookmarks.system_keyboard)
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
            MenuId::History => self.history.moving(now),
            MenuId::Bookmarks => self.bookmarks.moving(now),
            MenuId::Collections => self.collections.moving(now),
            MenuId::Search => self.search.moving(now),
            MenuId::LiveTv => self.livetv.scroll.moving(now),
            _ => false,
        }
    }

    pub fn find_item(&self, id: u64) -> Option<&Item> {
        [
            &self.watching.grid,
            &self.history.series.grid,
            &self.history.movies.grid,
            &self.bookmarks.grid,
            &self.collections.grid,
            &self.search.grid,
        ]
        .into_iter()
        .flat_map(|g| g.items.iter())
        .find(|i| i.id == id)
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self, id: MenuId, lang: crate::i18n::Lang) -> String {
        match id {
            MenuId::Watching => self.watching.tree(),
            MenuId::History => self.history.tree(),
            MenuId::Bookmarks => self.bookmarks.tree(),
            MenuId::Collections => self.collections.tree(),
            MenuId::Search => self.search.tree(),
            MenuId::Settings => self.settings.tree(lang),
            MenuId::LiveTv => self.livetv.tree(),
            _ => "{}".to_owned(),
        }
    }
}
