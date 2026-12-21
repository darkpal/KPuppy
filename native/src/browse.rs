//! The browsing screens: the side menu, the home rows, the category grids
//! with their filters, and the profile page, with the web app's layout (in
//! 1920×1080 base units) and navigation. What they show comes from
//! `feed::Feed`. Independent of SDL and GL so the behaviour can be tested.
//!
//! Navigation follows the web app (src/screens/MainScreen.tsx,
//! src/components/MovieRow.tsx, src/hooks/gridNavigation.ts,
//! src/screens/CategoryScreen.tsx, src/app.tsx):
//! - in a row the focused card stays in a fixed slot and the row moves
//!   under it; the first card starts at the row's edge and the last one
//!   reaches the slot too;
//! - the focused row is centred vertically;
//! - Left from the first column and Back go to the menu, Back in the menu
//!   asks to exit;
//! - Up from a grid's top row goes to its filters, OK on a filter opens its
//!   list, a new value reloads the grid from its first card;
//! - the Magic Remote pointer moves the focus without scrolling.
//!
//! Differences the owner approved (native/STATUS.md, 21 December):
//! - the pointer takes the focus only after a deliberate move: after a key
//!   press it must travel `POINTER_WAKE` units, so the hand's tremor while
//!   pressing a button does not throw the focus to the card under it, and a
//!   wheel click then acts on the focused card;
//! - keys go on from where the pointer left the focus: Up and Down go to
//!   the card of the next row nearest on screen (the web app's column memory
//!   gives the same card when only keys were used), and a card the pointer
//!   left right of the slot moves without the row jumping;
//! - the channel rocker pages as its arrows point: down (CH−) a screen of
//!   the grid or three rows of the home screen down, up (CH+) back;
//! - filters with a value stand out, and «Reset» follows them;
//! - rows show empty cards while they load, and the keys move over them.
//!
//! One more difference: the expanded menu is drawn over the content instead
//! of pushing it aside, so rows and grids keep their layout and posters.

use std::cell::RefCell;

use crate::anim::Tween;
use crate::feed::{self, Feed, FilterKind, Filters, RATINGS, SORTS, Section};
use crate::i18n::{Lang, tr};
use crate::icons::Icon;
use crate::input::Button;
use crate::kinopub::{Item, User};
use crate::pages::{PageOut, Pages};

// Side menu (src/styles/sidemenu.css), with items 56 units high instead of
// the web app's 64, so all fourteen fit on the screen without scrolling (the
// owner's request, 21 December; the web app's list scrolls).
pub const MENU_W: f32 = 80.0;
pub const MENU_W_OPEN: f32 = 260.0;
pub const MENU_PAD: f32 = 20.0;
pub const MENU_LIST_TOP: f32 = 84.0;
pub const MENU_ITEM_H: f32 = 56.0;
pub const MENU_ITEM_GAP: f32 = 4.0;
pub const MENU_SEPARATOR: f32 = 21.0;
/// Top of the bottom block (border, padding and the profile item).
pub const MENU_BOTTOM_H: f32 = 1.0 + 8.0 + 8.0 + MENU_ITEM_H;

// Home rows (src/styles/main.css; measured on the web app's screenshots).
pub const ROW_LEFT: f32 = MENU_W + 48.0;
/// The shelf's own scroll box starts 10 px left of the first card: cards
/// scrolled past it are cut there, leaving a sliver of the previous card.
pub const ROW_CLIP_LEFT: f32 = ROW_LEFT - 10.0;
pub const ROWS_TOP: f32 = 16.0;
pub const ROW_TITLE_H: f32 = 26.0;
pub const ROW_CARDS_Y: f32 = ROW_TITLE_H + 8.0;
pub const ROW_PITCH: f32 = 455.0;
pub const ROW_H: f32 = ROW_PITCH - 12.0;
pub const CARD_STEP: f32 = 262.0;
pub const FOCUS_SLOT: f32 = 84.0;
/// Where the focused card of a row sits once the row has scrolled.
pub const SLOT_X: f32 = ROW_CLIP_LEFT + FOCUS_SLOT;
/// A card the pointer left right of the slot moves without scrolling as
/// long as it stays this far from the right edge.
pub const ROW_RIGHT_MARGIN: f32 = 48.0;
/// Rows CH+ and CH− move on the home screen.
pub const HOME_PAGE_ROWS: usize = 3;

// Category grid (src/styles/category.css, src/hooks/useGridLayout.ts).
pub const GRID_PAD_X: f32 = 24.0;
pub const GRID_TITLE_TOP: f32 = 30.0;
/// Top of the filters, below the title.
pub const FILTERS_TOP: f32 = 92.0;
/// Top of the cards with one row of filters; more rows push it down.
pub const GRID_TOP: f32 = 167.0;
pub const GRID_BOTTOM_PAD: f32 = 30.0;
pub const GRID_GAP: f32 = 32.0;
pub const GRID_CELL_MARGIN: f32 = 16.0;
pub const GRID_FOCUS_PAD: f32 = 24.0;
pub const GRID_MIN_CARD: f32 = 240.0;
/// Filter chips (category.css): height and gaps.
pub const CHIP_H: f32 = 51.0;
pub const CHIP_GAP: f32 = 12.0;
/// The filter list (category-filter-dropdown).
pub const DROPDOWN_MIN_W: f32 = 240.0;
pub const DROPDOWN_MAX_H: f32 = 360.0;
pub const OPTION_H: f32 = 50.0;

/// Base units the pointer must travel after a key press before it takes the
/// focus again: more than the tremor of a hand pressing a button on the
/// Magic Remote, less than the way to the next card.
pub const POINTER_WAKE: f32 = 36.0;
/// How long a toast stays, seconds.
pub const TOAST_SECONDS: f64 = 2.5;
/// Seconds between attempts to load what failed for lack of network.
pub const AUTO_RETRY: f64 = 10.0;

/// Size and type of a card: shelves and grids differ (src/styles/main.css,
/// src/styles/movie-card.css, src/styles/category.css).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardStyle {
    /// Outer width, 2 px borders included.
    pub width: f32,
    pub poster_w: f32,
    pub poster_h: f32,
    pub title_px: f32,
    pub title_line: f32,
    pub badge_px: f32,
    pub badge_pad_v: f32,
    pub badge_pad_h: f32,
    pub ratings_px: f32,
    pub rating_icon: f32,
    pub rating_gap: f32,
}

impl CardStyle {
    pub const BORDER: f32 = 2.0;

    /// Two title lines are always reserved: cards in a row stretch to the
    /// tallest one, and most rows have a two-line title.
    pub fn height(&self) -> f32 {
        Self::BORDER * 2.0 + self.poster_h + self.title_line * 2.0
    }
}

pub const ROW_CARD: CardStyle = CardStyle {
    width: 240.0,
    poster_w: 236.0,
    poster_h: 360.0,
    title_px: 18.0,
    title_line: 22.5,
    badge_px: 12.0,
    badge_pad_v: 2.0,
    badge_pad_h: 6.0,
    ratings_px: 15.0,
    rating_icon: 20.0,
    rating_gap: 7.0,
};

/// A grid card for a given width (the grid divides its width into columns).
pub fn grid_card(width: f32) -> CardStyle {
    let poster_w = width - 2.0 * CardStyle::BORDER;
    CardStyle {
        width,
        poster_w,
        poster_h: (poster_w * 1.5).round(),
        title_px: 20.0,
        title_line: 25.0,
        badge_px: 13.0,
        badge_pad_v: 3.0,
        badge_pad_h: 7.0,
        ratings_px: 13.0,
        rating_icon: 14.0,
        rating_gap: 8.0,
    }
}

/// Columns and card width of the grid for a content `width` (computeLayout
/// in useGridLayout.ts).
pub fn grid_layout(view_w: f32) -> (usize, f32) {
    let container = view_w - MENU_W - 2.0 * GRID_PAD_X;
    let content = (container - GRID_PAD_X - 8.0).max(0.0);
    let cell = GRID_MIN_CARD + 4.0 + GRID_GAP;
    let columns = ((content / cell).floor() as usize).max(1);
    let card = (content / columns as f32).floor() - GRID_GAP - 4.0 - 4.0;
    (columns, card)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuId {
    Home,
    Search,
    History,
    Movies,
    Series,
    Concerts,
    ThreeD,
    Docs,
    TvShows,
    LiveTv,
    Collections,
    Bookmarks,
    Watching,
    Settings,
    Profile,
}

impl MenuId {
    /// Menu order (src/components/SideMenu.tsx); the profile sits at the
    /// bottom.
    pub const ALL: [MenuId; 15] = [
        MenuId::Home,
        MenuId::Search,
        MenuId::History,
        MenuId::Movies,
        MenuId::Series,
        MenuId::Concerts,
        MenuId::ThreeD,
        MenuId::Docs,
        MenuId::TvShows,
        MenuId::LiveTv,
        MenuId::Collections,
        MenuId::Bookmarks,
        MenuId::Watching,
        MenuId::Settings,
        MenuId::Profile,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            MenuId::Home => "menuHome",
            MenuId::Search => "menuSearch",
            MenuId::History => "menuHistory",
            MenuId::Movies => "menuMovies",
            MenuId::Series => "menuSeries",
            MenuId::Concerts => "menuConcerts",
            MenuId::ThreeD => "menu3D",
            MenuId::Docs => "menuDocs",
            MenuId::TvShows => "menuTvShows",
            MenuId::LiveTv => "menuLiveTV",
            MenuId::Collections => "menuCollections",
            MenuId::Bookmarks => "menuBookmarks",
            MenuId::Watching => "menuWatching",
            MenuId::Settings => "menuSettings",
            MenuId::Profile => "menuProfile",
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        tr(lang, self.label_key())
    }

    pub fn icon(self) -> Icon {
        match self {
            MenuId::Home => Icon::Home,
            MenuId::Search => Icon::Search,
            MenuId::History => Icon::History,
            MenuId::Movies => Icon::Film,
            MenuId::Series => Icon::Tv,
            MenuId::Concerts => Icon::Concerts,
            MenuId::ThreeD => Icon::Glasses,
            MenuId::Docs => Icon::Docs,
            MenuId::TvShows => Icon::TvShows,
            MenuId::LiveTv => Icon::Live,
            MenuId::Collections => Icon::Collections,
            MenuId::Bookmarks => Icon::Bookmark,
            MenuId::Watching => Icon::Bell,
            MenuId::Settings => Icon::Settings,
            MenuId::Profile => Icon::User,
        }
    }

    /// The grid section a menu item opens, if it opens one.
    pub fn section(self) -> Option<Section> {
        match self {
            MenuId::Movies => Some(Section::Movies),
            MenuId::Series => Some(Section::Series),
            MenuId::Concerts => Some(Section::Concerts),
            MenuId::ThreeD => Some(Section::ThreeD),
            MenuId::Docs => Some(Section::Docs),
            MenuId::TvShows => Some(Section::TvShows),
            _ => None,
        }
    }

    /// Visual group breaks after History and Live TV.
    pub fn separator_after(self) -> bool {
        matches!(self, MenuId::History | MenuId::LiveTv)
    }

    pub fn index(self) -> usize {
        MenuId::ALL.iter().position(|&m| m == self).unwrap_or(0)
    }

    /// The stage that brings the screen (native/SPEC.md, section 10).
    pub fn stage(self) -> u8 {
        match self {
            MenuId::Home | MenuId::Movies | MenuId::Series | MenuId::Concerts => 2,
            MenuId::ThreeD | MenuId::Docs | MenuId::TvShows | MenuId::Profile => 2,
            _ => 5,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            MenuId::Home => "home",
            MenuId::Search => "search",
            MenuId::History => "history",
            MenuId::Movies => "movies",
            MenuId::Series => "series",
            MenuId::Concerts => "concerts",
            MenuId::ThreeD => "3d",
            MenuId::Docs => "docs",
            MenuId::TvShows => "tvshows",
            MenuId::LiveTv => "livetv",
            MenuId::Collections => "collections",
            MenuId::Bookmarks => "bookmarks",
            MenuId::Watching => "watching",
            MenuId::Settings => "settings",
            MenuId::Profile => "user",
        }
    }
}

/// Items in the scrolling list (all but the profile).
pub const MENU_LIST_LEN: usize = MenuId::ALL.len() - 1;

/// Top of menu item `i` in the list, before scrolling.
pub fn menu_item_offset(i: usize) -> f32 {
    let separators = MenuId::ALL[..i.min(MENU_LIST_LEN)].iter().filter(|m| m.separator_after()).count();
    i as f32 * (MENU_ITEM_H + MENU_ITEM_GAP) + separators as f32 * MENU_SEPARATOR
}

pub fn menu_list_height() -> f32 {
    menu_item_offset(MENU_LIST_LEN - 1) + MENU_ITEM_H
}

/// Top of the profile item at the bottom of the menu.
pub fn menu_profile_top(view_h: f32) -> f32 {
    view_h - MENU_PAD - MENU_ITEM_H
}

pub fn menu_list_bottom(view_h: f32) -> f32 {
    view_h - MENU_PAD - MENU_BOTTOM_H
}

/// Filters of a section's grid, in the web app's order.
pub fn filter_kinds(section: Section) -> Vec<FilterKind> {
    let mut kinds = vec![
        FilterKind::Genre,
        FilterKind::Country,
        FilterKind::Sort,
        FilterKind::Year,
        FilterKind::Quality,
        FilterKind::Kinopoisk,
        FilterKind::Imdb,
    ];
    if section.has_finished_filter() {
        kinds.push(FilterKind::Finished);
    }
    kinds
}

/// The filter has a value other than its default.
pub fn filter_set(filters: &Filters, kind: FilterKind) -> bool {
    match kind {
        FilterKind::Genre => filters.genre.is_some(),
        FilterKind::Country => filters.country.is_some(),
        FilterKind::Sort => filters.sort != 0,
        FilterKind::Year => filters.year.is_some(),
        FilterKind::Quality => filters.only_4k,
        FilterKind::Kinopoisk => filters.kinopoisk_from.is_some(),
        FilterKind::Imdb => filters.imdb_from.is_some(),
        FilterKind::Finished => filters.finished,
    }
}

fn rating_key(value: Option<u8>) -> &'static str {
    match value {
        Some(6) => "ratingFrom6",
        Some(7) => "ratingFrom7",
        Some(8) => "ratingFrom8",
        _ => "ratingAny",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Menu,
    Content,
}

#[derive(Debug)]
pub struct Menu {
    pub selected: MenuId,
    pub focus: usize,
    pub scroll: Tween,
    /// Item under the pointer (hover highlight).
    pub hover: Option<usize>,
}

#[derive(Debug)]
pub struct Home {
    /// Right pressed on a row's last card while its next page was loading:
    /// done when the page arrives.
    pub pending_right: bool,
    /// The focused row, an index into `feed.rows` (rows that are not shown
    /// are skipped by the keys).
    pub row: usize,
    pub col: usize,
    /// Last focused column of every row.
    pub memory: Vec<usize>,
    pub scroll_y: Tween,
    pub scroll_x: Vec<Tween>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridArea {
    Cards,
    Filters,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dropdown {
    pub kind: FilterKind,
    pub focus: usize,
    /// First option shown.
    pub first: usize,
}

/// The focus and scroll of one section's grid.
#[derive(Debug)]
pub struct GridView {
    pub index: usize,
    pub scroll_y: Tween,
    pub area: GridArea,
    /// Focused chip; the last one may be «Reset».
    pub filter_focus: usize,
    pub dropdown: Option<Dropdown>,
    /// Down pressed on the last row while the next page was loading: done
    /// when it arrives, so a held key goes on through the pages.
    pub pending_down: bool,
}

#[derive(Debug, Default)]
pub struct Profile {
    pub user: Option<User>,
    pub requested: bool,
    pub failed: bool,
}

/// What a key or click asks the app to do beyond moving the focus.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    None,
    /// Back while the menu has the focus: the app asks to exit.
    BackFromMenu,
    /// OK on a card: opens the title (a later stage).
    Open(u64),
    /// OK on «Logout» on the profile page.
    Logout,
    /// What a page of stage 5 asks for (a card, a channel, a toast…).
    Page(PageOut),
}

/// What the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    MenuItem(usize),
    /// Row (index into feed.rows) and column on the home screen.
    HomeCard(usize, usize),
    GridCard(usize),
    Chip(usize),
    DropdownOption(usize),
    Logout,
    Retry,
}

/// The card that has the focus, for the scale animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusKey {
    None,
    Home(usize, usize),
    Grid(Section, usize),
}

/// Positions the painter found while drawing, for the pointer and for the
/// grid's layout next frame: filter chips wrap to the width, so the cards'
/// top depends on the text.
#[derive(Clone, Debug)]
pub struct Drawn {
    /// Chips of the current grid: x, y, width, height.
    pub chips: Vec<[f32; 4]>,
    pub grid_top: f32,
    /// The open list: its box.
    pub dropdown: Option<[f32; 4]>,
    pub logout: Option<[f32; 4]>,
    pub retry: Option<[f32; 4]>,
}

impl Default for Drawn {
    fn default() -> Self {
        Drawn { chips: Vec::new(), grid_top: GRID_TOP, dropdown: None, logout: None, retry: None }
    }
}

#[derive(Debug)]
pub struct Browse {
    pub area: Area,
    pub menu: Menu,
    pub home: Home,
    pub grids: Vec<GridView>,
    pub feed: Feed,
    pub profile: Profile,
    pub lang: Lang,
    /// The current year, for the year filter.
    pub year: u16,
    /// The pointer moved since the last key press: hovering moves the focus.
    pub pointer_active: bool,
    /// Pointer position (base units), last seen.
    pub pointer_pos: Option<(f32, f32)>,
    /// Where the pointer was at the last key press.
    pointer_anchor: Option<(f32, f32)>,
    /// Base-unit size of the screen.
    pub view: (f32, f32),
    pub toast: Option<(String, f64)>,
    pub drawn: RefCell<Drawn>,
    /// Animations kept by the drawing: the section shown and since when
    /// (its content fades in), the menu open or not and since when (it
    /// widens and narrows).
    pub fade: std::cell::Cell<(MenuId, f64)>,
    pub menu_anim: std::cell::Cell<(bool, f64)>,
    /// Focus moves and their causes, for the journal of test builds (no
    /// titles: positions only).
    pub focus_events: Vec<String>,
    pub focus: FocusKey,
    pub focus_since: f64,
    /// The card that had the focus before, and since when it has not.
    pub focus_prev: (FocusKey, f64),
    /// Something failed for lack of network: tried again at this time.
    retry_at: f64,
    /// The profile page wants the user's details.
    pub wants_user: bool,
    /// Rows shown at the last reconcile.
    last_shown: Vec<usize>,
    /// Stage 5's pages: search, history, bookmarks and the rest.
    pub pages: Pages,
    /// The side menu stays open beside the content (pinSideMenu): the app
    /// draws the content further right, in a narrower `view`.
    pub pinned: bool,
    /// A section was chosen (in the menu or from a card's genre).
    pub chosen: bool,
}

impl Browse {
    pub fn new(now_unix: i64, lang: Lang) -> Browse {
        let feed = Feed::new(now_unix, true);
        let n = feed.rows.len();
        Browse {
            area: Area::Content,
            menu: Menu { selected: MenuId::Home, focus: 0, scroll: Tween::new(0.0), hover: None },
            home: Home {
                pending_right: false,
                row: 0,
                col: 0,
                memory: vec![0; n],
                scroll_y: Tween::new(0.0),
                scroll_x: vec![Tween::new(0.0); n],
            },
            grids: Section::ALL
                .iter()
                .map(|_| GridView {
                    pending_down: false,
                    index: 0,
                    scroll_y: Tween::new(0.0),
                    area: GridArea::Cards,
                    filter_focus: 0,
                    dropdown: None,
                })
                .collect(),
            feed,
            profile: Profile::default(),
            lang,
            year: crate::kinopub::year_of(now_unix),
            pointer_active: false,
            pointer_pos: None,
            pointer_anchor: None,
            view: (1920.0, 1080.0),
            toast: None,
            drawn: RefCell::new(Drawn::default()),
            fade: std::cell::Cell::new((MenuId::Home, f64::NEG_INFINITY)),
            menu_anim: std::cell::Cell::new((false, f64::NEG_INFINITY)),
            focus_events: Vec::new(),
            focus: FocusKey::Home(0, 0),
            focus_since: 0.0,
            focus_prev: (FocusKey::None, 0.0),
            retry_at: f64::INFINITY,
            wants_user: false,
            last_shown: Vec::new(),
            pages: Pages::default(),
            pinned: false,
            chosen: false,
        }
    }

    /// «Continue watching» on the home screen, as the settings say.
    pub fn set_continue_watching(&mut self, on: bool, now: f64) {
        let mut changed = false;
        for row in &mut self.feed.rows {
            if row.source == feed::Source::Watching && row.hidden == on {
                row.hidden = !on;
                changed = true;
            }
        }
        if changed {
            self.reconcile(now);
        }
    }

    /// The title of the focused card; cards still loading have none.
    pub fn focused_item(&self) -> Option<&Item> {
        match self.focus {
            FocusKey::Home(r, c) => self.feed.rows.get(r)?.items.get(c),
            FocusKey::Grid(s, i) => self.feed.grids.get(s.index())?.items.get(i),
            FocusKey::None => None,
        }
    }

    /// A title shown in a row or a grid, by its id.
    pub fn find_item(&self, id: u64) -> Option<&Item> {
        let rows = self.feed.rows.iter().flat_map(|r| r.items.iter());
        let grids = self.feed.grids.iter().flat_map(|g| g.items.iter());
        rows.chain(grids).find(|i| i.id == id).or_else(|| self.pages.find_item(id))
    }

    pub fn grid(&self) -> Option<&GridView> {
        let section = self.menu.selected.section()?;
        self.grids.get(section.index())
    }

    pub fn grid_data(&self) -> Option<&feed::Grid> {
        let section = self.menu.selected.section()?;
        self.feed.grids.get(section.index())
    }

    pub fn menu_open(&self) -> bool {
        self.area == Area::Menu
    }

    pub fn page_name(&self) -> &'static str {
        match self.menu.selected {
            MenuId::Home => "home",
            MenuId::Profile => "profile",
            m if m.section().is_some() => "grid",
            m => m.name(),
        }
    }

    // ---------- Requests and answers ----------

    /// Once a frame: asks for what the open page shows, and again for what
    /// failed for lack of network.
    pub fn update(&mut self, now: f64) {
        match self.menu.selected {
            MenuId::Home => self.feed.want_home(),
            MenuId::Profile => {
                if !self.profile.requested {
                    self.profile.requested = true;
                    self.wants_user = true;
                }
            }
            m => {
                if let Some(section) = m.section() {
                    self.feed.want_grid(section);
                }
            }
        }
        self.pages.search.tick(now);
        let offline = self.feed.rows.iter().any(|r| r.failed.is_some())
            || self.feed.grids.iter().any(|g| g.failed.is_some())
            || self.profile.failed;
        if !offline {
            self.retry_at = f64::INFINITY;
        } else if self.retry_at == f64::INFINITY {
            self.retry_at = now + AUTO_RETRY;
        } else if now >= self.retry_at {
            self.retry_at = f64::INFINITY;
            self.retry_failed();
        }
    }

    fn retry_failed(&mut self) {
        self.feed.retry(None);
        for s in Section::ALL {
            self.feed.retry(Some(s));
        }
        if self.profile.failed {
            self.profile.failed = false;
            self.profile.requested = false;
        }
    }

    /// After answers changed the feed: rows that appeared or vanished, and
    /// pages that replaced others, must not leave the focus on nothing.
    pub fn reconcile(&mut self, now: f64) {
        // Moves asked for while a page loaded.
        if std::mem::take(&mut self.home.pending_right) {
            let (row, next) = (self.home.row, self.home.col + 1);
            if next < self.feed.rows[row].items.len() {
                self.step_home(row, next, now);
            } else if self.feed.rows[row].loading_more {
                self.home.pending_right = true;
            }
        }
        if let Some(section) = self.menu.selected.section() {
            let s = section.index();
            if std::mem::take(&mut self.grids[s].pending_down) {
                let (columns, _) = self.grid_layout();
                let next = self.grids[s].index + columns;
                if next < self.feed.grids[s].items.len() {
                    self.focus_grid(next, now, true);
                } else if self.feed.grids[s].loading_more {
                    self.grids[s].pending_down = true;
                }
            }
        }
        let shown = self.shown_rows();
        for r in 0..self.feed.rows.len() {
            let len = self.feed.rows[r].card_count();
            let last = len.saturating_sub(1);
            if self.home.memory[r] > last {
                self.home.memory[r] = last;
            }
            let max = self.row_max_scroll(r);
            if self.home.scroll_x[r].target() > max {
                self.home.scroll_x[r].snap(max);
            }
        }
        if !shown.contains(&self.home.row) {
            // The nearest row shown below, else above.
            let next = shown.iter().find(|&&r| r > self.home.row).or(shown.last()).copied();
            if let Some(r) = next {
                self.home.row = r;
                self.home.col = self.home.memory[r];
            }
        }
        let last = self.row_len(self.home.row).saturating_sub(1);
        self.home.col = self.home.col.min(last);
        if shown != self.last_shown {
            self.last_shown = shown;
            let y = self.rows_scroll_for(self.home.row);
            let view = self.view.1;
            self.home.scroll_y.scroll_to(y, now, view);
        }
        for (g, data) in self.grids.iter_mut().zip(&self.feed.grids) {
            g.index = g.index.min(data.items.len().saturating_sub(1));
        }
        self.note_focus(now);
    }

    // ---------- Focus bookkeeping ----------

    fn focus_key(&self) -> FocusKey {
        if self.area != Area::Content {
            return FocusKey::None;
        }
        match self.menu.selected {
            MenuId::Home => FocusKey::Home(self.home.row, self.home.col),
            m => match (m.section(), self.grid()) {
                (Some(s), Some(g)) if g.area == GridArea::Cards => FocusKey::Grid(s, g.index),
                _ => FocusKey::None,
            },
        }
    }

    fn note_focus(&mut self, now: f64) {
        let key = self.focus_key();
        if key != self.focus {
            self.focus_prev = (self.focus, now);
            self.focus = key;
            self.focus_since = now;
        }
    }

    /// Where the focus is, for the journal: positions on screen, no titles.
    pub fn focus_text(&self) -> String {
        if self.area == Area::Menu {
            return format!("menu {}", MenuId::ALL[self.menu.focus].name());
        }
        match self.menu.selected {
            MenuId::Home => {
                let x = self.card_x_target(self.home.row, self.home.col);
                let pos = self.shown_rows().iter().position(|&r| r == self.home.row).unwrap_or(0);
                format!("home row {pos} card {} x {x:.0}", self.home.col)
            }
            MenuId::Profile => "profile logout".to_owned(),
            m => match self.grid() {
                Some(g) => match (&g.dropdown, g.area) {
                    (Some(d), _) => format!("{} list {:?} option {}", m.name(), d.kind, d.focus),
                    (None, GridArea::Filters) => format!("{} filter {}", m.name(), g.filter_focus),
                    (None, GridArea::Cards) => {
                        let (columns, _) = self.grid_layout();
                        format!(
                            "{} card {} (row {}, column {})",
                            m.name(),
                            g.index,
                            g.index / columns,
                            g.index % columns
                        )
                    }
                },
                None => format!("{} page", m.name()),
            },
        }
    }

    fn note_move(&mut self, before: &str, cause: &str, now: f64) {
        let after = self.focus_text();
        if after != before {
            self.focus_events.push(format!("{after} ← {cause}"));
        } else {
            self.focus_events.push(format!("{cause}: focus stays at {after}"));
        }
        self.note_focus(now);
    }

    // ---------- Home geometry ----------

    /// Rows on screen: loading, or with cards.
    pub fn shown_rows(&self) -> Vec<usize> {
        (0..self.feed.rows.len()).filter(|&r| self.feed.rows[r].shown()).collect()
    }

    /// Position of a row among those shown.
    fn row_slot(&self, row: usize) -> usize {
        self.feed.rows[..row.min(self.feed.rows.len())].iter().filter(|r| r.shown()).count()
    }

    pub fn row_len(&self, row: usize) -> usize {
        self.feed.rows.get(row).map_or(0, |r| r.card_count())
    }

    /// Client width of a shelf: from its scroll box to the right edge.
    pub fn shelf_width(&self) -> f32 {
        self.view.0 - ROW_CLIP_LEFT
    }

    pub fn row_max_scroll(&self, row: usize) -> f32 {
        let n = self.row_len(row) as f32;
        if n * CARD_STEP > self.shelf_width() {
            (n * CARD_STEP - (CARD_STEP + FOCUS_SLOT - 10.0)).max(0.0)
        } else {
            0.0
        }
    }

    /// Scroll offset that puts card `col` of `row` into the focus slot.
    pub fn row_scroll_for(&self, row: usize, col: usize) -> f32 {
        (10.0 + col as f32 * CARD_STEP - FOCUS_SLOT).clamp(0.0, self.row_max_scroll(row))
    }

    pub fn rows_max_scroll(&self) -> f32 {
        let n = self.shown_rows().len() as f32;
        let total = ROWS_TOP + n * ROW_PITCH - 12.0 + ROWS_TOP;
        (total - self.view.1).max(0.0)
    }

    /// Scroll that centres `row` vertically (useScrollToFocused, center).
    pub fn rows_scroll_for(&self, row: usize) -> f32 {
        let top = ROWS_TOP + self.row_slot(row) as f32 * ROW_PITCH;
        (top - (self.view.1 - ROW_H) / 2.0).clamp(0.0, self.rows_max_scroll())
    }

    /// Left edge of a card at the current scroll.
    pub fn card_x(&self, row: usize, col: usize, now: f64) -> f32 {
        let sx = self.home.scroll_x.get(row).map_or(0.0, |t| t.value(now)).round();
        ROW_LEFT + col as f32 * CARD_STEP - sx
    }

    /// Left edge of a card once its row's scroll has settled.
    pub fn card_x_target(&self, row: usize, col: usize) -> f32 {
        let sx = self.home.scroll_x.get(row).map_or(0.0, |t| t.target()).round();
        ROW_LEFT + col as f32 * CARD_STEP - sx
    }

    pub fn row_y(&self, row: usize, now: f64) -> f32 {
        ROWS_TOP + self.row_slot(row) as f32 * ROW_PITCH - self.home.scroll_y.value(now).round()
    }

    // ---------- Grid geometry ----------

    pub fn grid_layout(&self) -> (usize, CardStyle) {
        let (columns, width) = grid_layout(self.view.0);
        (columns, grid_card(width))
    }

    /// Top of the cards: below the title and the filters as last drawn.
    pub fn grid_top(&self) -> f32 {
        self.drawn.borrow().grid_top
    }

    pub fn grid_view_h(&self) -> f32 {
        self.view.1 - GRID_BOTTOM_PAD - self.grid_top()
    }

    pub fn grid_pitch(&self) -> (f32, f32) {
        let (_, card) = self.grid_layout();
        (card.width + GRID_GAP, card.height() + GRID_GAP)
    }

    /// Cards in the grid: the items, or two rows of empty cards while the
    /// first page loads.
    pub fn grid_cards(&self, section: Section) -> usize {
        let data = &self.feed.grids[section.index()];
        if data.loading && data.items.is_empty() { self.grid_layout().0 * 2 } else { data.items.len() }
    }

    pub fn grid_max_scroll(&self, section: Section) -> f32 {
        let (columns, _) = self.grid_layout();
        let rows = self.grid_cards(section).div_ceil(columns) as f32;
        (rows * self.grid_pitch().1 - self.grid_view_h()).max(0.0)
    }

    /// Scroll that keeps the focused cell visible with 24 px to spare
    /// (VirtualGrid.tsx).
    pub fn grid_scroll_for(&self, section: Section, current: f32) -> f32 {
        let (columns, card) = self.grid_layout();
        let row = (self.grids[section.index()].index / columns) as f32;
        let top = GRID_CELL_MARGIN + row * self.grid_pitch().1;
        let bottom = top + card.height();
        let view = self.grid_view_h();
        let target = if top < current + GRID_FOCUS_PAD {
            (top - GRID_FOCUS_PAD).max(0.0)
        } else if bottom > current + view - GRID_FOCUS_PAD {
            bottom - view + GRID_FOCUS_PAD
        } else {
            current
        };
        target.clamp(0.0, self.grid_max_scroll(section).max(target.min(current)))
    }

    /// Top left of grid cell `i` on screen.
    pub fn grid_cell(&self, view: &GridView, i: usize, now: f64) -> (f32, f32) {
        let (columns, _) = self.grid_layout();
        let (px, py) = self.grid_pitch();
        let x = MENU_W + GRID_PAD_X + GRID_CELL_MARGIN + (i % columns) as f32 * px;
        let y = self.grid_top() + GRID_CELL_MARGIN + (i / columns) as f32 * py - view.scroll_y.value(now).round();
        (x, y)
    }

    /// Rows of cards CH+ and CH− move: about a screen.
    pub fn grid_page_rows(&self) -> usize {
        ((self.grid_view_h() / self.grid_pitch().1).round() as usize).max(1)
    }

    // ---------- Filters ----------

    /// Chips of a grid: its filters, then «Reset» when any has a value.
    pub fn chip_count(&self, section: Section) -> usize {
        let kinds = filter_kinds(section);
        let filters = &self.feed.grids[section.index()].filters;
        kinds.len() + usize::from(kinds.iter().any(|&k| filter_set(filters, k)))
    }

    /// Label and value of a filter chip (filterDefs).
    pub fn chip_text(&self, section: Section, kind: FilterKind) -> (&'static str, String) {
        let lang = self.lang;
        let f = &self.feed.grids[section.index()].filters;
        let value = match kind {
            FilterKind::Genre => f
                .genre
                .and_then(|id| self.feed.genres.as_ref()?.iter().find(|g| g.id == id).map(|g| g.title.clone()))
                .unwrap_or_else(|| tr(lang, "allGenres").to_owned()),
            FilterKind::Country => f
                .country
                .and_then(|id| self.feed.countries.as_ref()?.iter().find(|c| c.id == id).map(|c| c.title.clone()))
                .unwrap_or_else(|| tr(lang, "allCountries").to_owned()),
            FilterKind::Sort => tr(lang, SORTS[f.sort.min(SORTS.len() - 1)].1).to_owned(),
            FilterKind::Year => f.year.map_or_else(|| tr(lang, "allYears").to_owned(), |y| y.to_string()),
            FilterKind::Quality => tr(lang, if f.only_4k { "filter4k" } else { "allQualities" }).to_owned(),
            FilterKind::Kinopoisk => tr(lang, rating_key(f.kinopoisk_from)).to_owned(),
            FilterKind::Imdb => tr(lang, rating_key(f.imdb_from)).to_owned(),
            FilterKind::Finished => tr(lang, if f.finished { "finishedOnly" } else { "finishedAny" }).to_owned(),
        };
        (tr(lang, kind.label_key()), value)
    }

    /// The choices of a filter's list (renderDropdown).
    pub fn options(&self, section: Section, kind: FilterKind) -> Vec<String> {
        let lang = self.lang;
        let t = |k: &'static str| tr(lang, k).to_owned();
        match kind {
            FilterKind::Genre => {
                let mut out = vec![t("allGenres")];
                if let Some(genres) = &self.feed.genres {
                    let wanted = section.genre_kind();
                    out.extend(genres.iter().filter(|g| g.kind == wanted).map(|g| g.title.clone()));
                }
                out
            }
            FilterKind::Country => {
                let mut out = vec![t("allCountries")];
                if let Some(countries) = &self.feed.countries {
                    out.extend(countries.iter().map(|c| c.title.clone()));
                }
                out
            }
            FilterKind::Sort => SORTS.iter().map(|(_, key)| t(key)).collect(),
            FilterKind::Year => {
                let mut out = vec![t("allYears")];
                out.extend(feed::years(self.year).into_iter().map(|y| y.to_string()));
                out
            }
            FilterKind::Quality => vec![t("allQualities"), t("filter4k")],
            FilterKind::Kinopoisk | FilterKind::Imdb => {
                let mut out = vec![t("ratingAny")];
                out.extend(RATINGS.iter().map(|&r| t(rating_key(Some(r)))));
                out
            }
            FilterKind::Finished => vec![t("finishedAny"), t("finishedOnly")],
        }
    }

    /// Option of the current value (openDropdown's initial focus).
    fn current_option(&self, section: Section, kind: FilterKind) -> usize {
        let f = &self.feed.grids[section.index()].filters;
        let pos_rating = |v: Option<u8>| v.and_then(|v| RATINGS.iter().position(|&r| r == v)).map_or(0, |p| p + 1);
        match kind {
            FilterKind::Genre => f
                .genre
                .and_then(|id| {
                    let wanted = section.genre_kind();
                    let genres = self.feed.genres.as_ref()?;
                    genres.iter().filter(|g| g.kind == wanted).position(|g| g.id == id)
                })
                .map_or(0, |p| p + 1),
            FilterKind::Country => f
                .country
                .and_then(|id| self.feed.countries.as_ref()?.iter().position(|c| c.id == id))
                .map_or(0, |p| p + 1),
            FilterKind::Sort => f.sort,
            FilterKind::Year => {
                f.year.and_then(|y| feed::years(self.year).iter().position(|&v| v == y)).map_or(0, |p| p + 1)
            }
            FilterKind::Quality => usize::from(f.only_4k),
            FilterKind::Kinopoisk => pos_rating(f.kinopoisk_from),
            FilterKind::Imdb => pos_rating(f.imdb_from),
            FilterKind::Finished => usize::from(f.finished),
        }
    }

    /// The filters with option `index` of `kind` chosen (applyDropdownSelection).
    fn with_option(&self, section: Section, kind: FilterKind, index: usize) -> Filters {
        let mut f = self.feed.grids[section.index()].filters.clone();
        let rating = |i: usize| if i == 0 { None } else { RATINGS.get(i - 1).copied() };
        match kind {
            FilterKind::Genre => {
                let wanted = section.genre_kind();
                f.genre = if index == 0 {
                    None
                } else {
                    self.feed
                        .genres
                        .as_ref()
                        .and_then(|g| g.iter().filter(|g| g.kind == wanted).nth(index - 1))
                        .map(|g| g.id)
                };
            }
            FilterKind::Country => {
                f.country = if index == 0 {
                    None
                } else {
                    self.feed.countries.as_ref().and_then(|c| c.get(index - 1)).map(|c| c.id)
                };
            }
            FilterKind::Sort => f.sort = index.min(SORTS.len() - 1),
            FilterKind::Year => f.year = if index == 0 { None } else { feed::years(self.year).get(index - 1).copied() },
            FilterKind::Quality => f.only_4k = index == 1,
            FilterKind::Kinopoisk => f.kinopoisk_from = rating(index),
            FilterKind::Imdb => f.imdb_from = rating(index),
            FilterKind::Finished => f.finished = index == 1,
        }
        f
    }

    /// New filters for the open grid: it reloads from its first card, the
    /// focus on the cards (CategoryScreen's loadItems).
    fn apply_filters(&mut self, section: Section, filters: Filters, now: f64) {
        let view = &mut self.grids[section.index()];
        view.dropdown = None;
        if filters == self.feed.grids[section.index()].filters {
            return;
        }
        view.index = 0;
        view.scroll_y.snap(0.0);
        view.area = GridArea::Cards;
        self.feed.grids[section.index()].set_filters(filters);
        self.feed.want_grid(section);
        self.note_focus(now);
    }

    /// Visible options of the open list.
    pub fn dropdown_rows(&self) -> usize {
        (DROPDOWN_MAX_H / OPTION_H).floor() as usize
    }

    // ---------- Keys ----------

    /// A remote button. Key presses take the focus back from the pointer,
    /// which must then move `POINTER_WAKE` units to take it again.
    pub fn press(&mut self, b: Button, now: f64) -> Outcome {
        // A waiting move belongs to the key that asked for it.
        self.home.pending_right &= b == Button::Right;
        for g in &mut self.grids {
            g.pending_down &= b == Button::Down;
        }
        self.pointer_active = false;
        self.pointer_anchor = self.pointer_pos;
        self.menu.hover = None;
        let before = self.focus_text();
        let outcome = match self.area {
            Area::Menu => self.press_menu(b, now),
            Area::Content => match self.menu.selected {
                MenuId::Home => self.press_home(b, now),
                MenuId::Profile => self.press_profile(b, now),
                m if m.section().is_some() => self.press_grid(b, now),
                m if Pages::handles(m) => {
                    let out = self.pages.press(m, b, self.view, self.lang, now);
                    self.page_outcome(out, now)
                }
                _ => match b {
                    Button::Left | Button::Back => {
                        self.open_menu(now);
                        Outcome::None
                    }
                    _ => Outcome::None,
                },
            },
        };
        self.note_move(&before, &format!("key {}", b.label()), now);
        outcome
    }

    /// What a page asked for: the menu is the browse screen's business, the
    /// rest the app's.
    pub fn page_outcome(&mut self, out: PageOut, now: f64) -> Outcome {
        match out {
            PageOut::None => Outcome::None,
            PageOut::Menu => {
                self.open_menu(now);
                Outcome::None
            }
            PageOut::Toast(text) => {
                self.show_toast(&text, now);
                Outcome::None
            }
            other => Outcome::Page(other),
        }
    }

    /// Moves the focus to the menu, on the current section.
    pub fn open_menu(&mut self, now: f64) {
        self.area = Area::Menu;
        self.menu.focus = self.menu.selected.index();
        self.scroll_menu_to_focus(now);
        self.note_focus(now);
    }

    fn press_menu(&mut self, b: Button, now: f64) -> Outcome {
        let last = MenuId::ALL.len() - 1;
        match b {
            Button::Up => {
                self.menu.focus = self.menu.focus.saturating_sub(1);
                self.scroll_menu_to_focus(now);
            }
            Button::Down => {
                self.menu.focus = (self.menu.focus + 1).min(last);
                self.scroll_menu_to_focus(now);
            }
            Button::Right => self.area = Area::Content,
            Button::Ok => self.select(MenuId::ALL[self.menu.focus], now),
            Button::Back => return Outcome::BackFromMenu,
            _ => {}
        }
        Outcome::None
    }

    /// Opens a section from the menu: the focus goes to its content. The
    /// home screen and the grids keep their position when left and reopened.
    pub fn select(&mut self, id: MenuId, now: f64) {
        // A page chosen from another section starts afresh, as the web
        // app's screen mounts again; chosen again, it stays as it is.
        let fresh = self.menu.selected != id;
        self.chosen = true;
        self.menu.selected = id;
        self.menu.focus = id.index();
        self.area = Area::Content;
        if id == MenuId::Profile && self.profile.user.is_none() && !self.profile.failed {
            self.profile.requested = false;
        }
        if Pages::handles(id) {
            self.pages.opened(id, fresh, self.lang, now);
        }
        self.note_focus(now);
    }

    fn scroll_menu_to_focus(&mut self, now: f64) {
        if self.menu.focus >= MENU_LIST_LEN {
            return;
        }
        let visible = menu_list_bottom(self.view.1) - MENU_LIST_TOP;
        let max = (menu_list_height() - visible).max(0.0);
        let top = menu_item_offset(self.menu.focus);
        let bottom = top + MENU_ITEM_H;
        let current = self.menu.scroll.target();
        let target = if top < current {
            top
        } else if bottom > current + visible {
            bottom - visible
        } else {
            current
        };
        self.menu.scroll.scroll_to(target.clamp(0.0, max), now, visible);
    }

    fn press_home(&mut self, b: Button, now: f64) -> Outcome {
        if self.feed.home_failed().is_some() {
            match b {
                Button::Ok => self.retry_failed(),
                Button::Left | Button::Back => self.open_menu(now),
                _ => {}
            }
            return Outcome::None;
        }
        let shown = self.shown_rows();
        let at = shown.iter().position(|&r| r == self.home.row).unwrap_or(0);
        match b {
            Button::Left => {
                if self.home.col > 0 {
                    self.step_home(self.home.row, self.home.col - 1, now);
                } else {
                    self.open_menu(now);
                }
            }
            Button::Right => {
                if self.home.col + 1 < self.row_len(self.home.row) {
                    self.step_home(self.home.row, self.home.col + 1, now);
                } else if self.feed.rows[self.home.row].loading_more {
                    self.home.pending_right = true;
                }
            }
            Button::Up | Button::Down | Button::ChannelUp | Button::ChannelDown => {
                let target = match b {
                    Button::Up => at.checked_sub(1),
                    Button::Down => Some(at + 1),
                    // The channel rocker pages: its down arrow (CH−) down,
                    // its up arrow (CH+) up, as the arrows point.
                    Button::ChannelDown => Some((at + HOME_PAGE_ROWS).min(shown.len().saturating_sub(1))),
                    _ => Some(at.saturating_sub(HOME_PAGE_ROWS)),
                };
                if let Some(&row) = target.and_then(|t| shown.get(t)).filter(|&&r| r != self.home.row) {
                    self.change_row(row, now);
                }
            }
            Button::Ok => {
                if let Some(item) = self.feed.rows.get(self.home.row).and_then(|r| r.items.get(self.home.col)) {
                    return Outcome::Open(item.id);
                }
            }
            Button::Back => self.open_menu(now),
            _ => {}
        }
        Outcome::None
    }

    /// Up or Down: the card of `row` nearest on screen to the focused one.
    /// When only keys were used, that is the card the row remembers (both sit
    /// in the slot); after the pointer, it is the card below or above.
    fn change_row(&mut self, row: usize, now: f64) {
        let x = self.card_x_target(self.home.row, self.home.col);
        let len = self.row_len(row);
        let col = (0..len)
            .min_by(|&a, &b| {
                let da = (self.card_x_target(row, a) - x).abs();
                let db = (self.card_x_target(row, b) - x).abs();
                da.total_cmp(&db)
            })
            .unwrap_or(0);
        let cx = self.card_x_target(row, col);
        let right_limit = self.view.0 - ROW_RIGHT_MARGIN - ROW_CARD.width;
        if cx < ROW_CLIP_LEFT {
            self.set_home_focus(row, col, Some(self.row_scroll_for(row, col)), now);
        } else if cx > right_limit {
            // A card the right edge cuts (the pointer left the focus out
            // there): the row slides just far enough to show it whole, so the
            // focus stays where the eye is instead of the row running to the
            // slot (seen in the owner's navigation log).
            let scroll = self.home.scroll_x[row].target();
            let target = (scroll + cx - right_limit).min(self.row_max_scroll(row));
            self.set_home_focus(row, col, Some(target), now);
        } else {
            self.set_home_focus(row, col, None, now);
        }
    }

    /// Left or Right within a row. A row whose focused card sits in the slot
    /// (or at its start) moves under it, as in the web app; a card the
    /// pointer left further right moves without the row jumping until it
    /// would leave the screen or pass the slot.
    fn step_home(&mut self, row: usize, col: usize, now: f64) {
        let current = self.card_x_target(row, self.home.col);
        if current <= SLOT_X + 1.0 {
            let x = self.row_scroll_for(row, col);
            self.set_home_focus(row, col, Some(x), now);
            return;
        }
        let x = self.card_x_target(row, col);
        let right_limit = self.view.0 - ROW_RIGHT_MARGIN - ROW_CARD.width;
        let scroll = self.home.scroll_x[row].target();
        let target = if x < SLOT_X {
            self.row_scroll_for(row, col)
        } else if x > right_limit {
            (scroll + x - right_limit).min(self.row_max_scroll(row))
        } else {
            scroll
        };
        self.set_home_focus(row, col, Some(target), now);
        if col + 3 >= self.row_len(row) {
            self.feed.want_more_row(row, col);
        }
    }

    /// Focuses a card; with `scroll_x` the row slides there. The focused row
    /// is centred vertically.
    fn set_home_focus(&mut self, row: usize, col: usize, scroll_x: Option<f32>, now: f64) {
        self.home.row = row;
        self.home.col = col;
        self.home.memory[row] = col;
        if let Some(x) = scroll_x {
            let shelf = self.shelf_width();
            self.home.scroll_x[row].scroll_to(x, now, shelf);
        }
        let y = self.rows_scroll_for(row);
        let view = self.view.1;
        self.home.scroll_y.scroll_to(y, now, view);
        self.feed.want_more_row(row, col);
        self.note_focus(now);
    }

    /// Focuses a card as the web app's keys do: the row slides it into the
    /// slot and is centred (used by tests and the control channel).
    pub fn focus_home(&mut self, row: usize, col: usize, now: f64, scroll: bool) {
        if scroll {
            let x = self.row_scroll_for(row, col);
            self.set_home_focus(row, col, Some(x), now);
        } else {
            self.home.row = row;
            self.home.col = col;
            self.home.memory[row] = col;
            self.note_focus(now);
        }
    }

    fn press_profile(&mut self, b: Button, now: f64) -> Outcome {
        match b {
            Button::Left | Button::Back => self.open_menu(now),
            Button::Ok if self.profile.failed => self.retry_failed(),
            Button::Ok => return Outcome::Logout,
            _ => {}
        }
        Outcome::None
    }

    fn press_grid(&mut self, b: Button, now: f64) -> Outcome {
        let Some(section) = self.menu.selected.section() else { return Outcome::None };
        let s = section.index();
        if self.grids[s].dropdown.is_some() {
            self.press_dropdown(section, b, now);
            return Outcome::None;
        }
        if self.grids[s].area == GridArea::Filters {
            self.press_filters(section, b, now);
            return Outcome::None;
        }
        let (columns, _) = self.grid_layout();
        let data = &self.feed.grids[s];
        let count = data.items.len();
        let index = self.grids[s].index;
        if count == 0 {
            match b {
                Button::Up => self.grids[s].area = GridArea::Filters,
                Button::Left | Button::Back => self.open_menu(now),
                Button::Ok if data.failed.is_some() => self.feed.retry(Some(section)),
                _ => {}
            }
            return Outcome::None;
        }
        let page = self.grid_page_rows() * columns;
        let next = match b {
            Button::Left if index.is_multiple_of(columns) => {
                self.open_menu(now);
                return Outcome::None;
            }
            Button::Left => index - 1,
            Button::Right => (index + 1).min(count - 1),
            Button::Up if index < columns => {
                self.grids[s].area = GridArea::Filters;
                return Outcome::None;
            }
            Button::Up => index - columns,
            Button::Down if index + columns < count => index + columns,
            Button::Down if data.loading_more => {
                self.grids[s].pending_down = true;
                return Outcome::None;
            }
            // The channel rocker's down arrow (CH−) pages down, its up
            // arrow (CH+) up; the column stays.
            Button::ChannelDown => {
                let to = index + page;
                if to < count { to } else { (count - 1) / columns * columns + index % columns }.min(count - 1)
            }
            Button::ChannelUp => index.saturating_sub(page).max(index % columns),
            Button::Ok => return Outcome::Open(data.items[index].id),
            // Back opens the menu and the grid keeps its place, as in the web
            // app. (Proposal 13, Back to the start of the grid first, was
            // withdrawn: a Back too many after a title page would lose the
            // place in a long list.)
            Button::Back => {
                self.open_menu(now);
                return Outcome::None;
            }
            _ => index,
        };
        self.focus_grid(next, now, true);
        let rows = count.div_ceil(columns);
        self.feed.want_more_grid(section, next / columns, rows);
        Outcome::None
    }

    fn press_filters(&mut self, section: Section, b: Button, now: f64) {
        let s = section.index();
        let chips = self.chip_count(section);
        let kinds = filter_kinds(section);
        let focus = self.grids[s].filter_focus.min(chips.saturating_sub(1));
        match b {
            Button::Left if focus == 0 => self.open_menu(now),
            Button::Left => self.grids[s].filter_focus = focus - 1,
            Button::Right => self.grids[s].filter_focus = (focus + 1).min(chips - 1),
            Button::Down => self.grids[s].area = GridArea::Cards,
            Button::Back => self.open_menu(now),
            Button::Ok => match kinds.get(focus) {
                Some(&kind) => self.open_dropdown(section, kind),
                None => {
                    // «Reset»: every filter back to its default.
                    self.grids[s].filter_focus = 0;
                    self.apply_filters(section, Filters::default(), now);
                }
            },
            _ => {}
        }
    }

    fn open_dropdown(&mut self, section: Section, kind: FilterKind) {
        let focus = self.current_option(section, kind);
        let rows = self.dropdown_rows();
        let first = focus.saturating_sub(rows / 2);
        let count = self.options(section, kind).len();
        let first = first.min(count.saturating_sub(rows));
        self.grids[section.index()].dropdown = Some(Dropdown { kind, focus, first });
    }

    fn press_dropdown(&mut self, section: Section, b: Button, now: f64) {
        let s = section.index();
        let Some(d) = self.grids[s].dropdown.clone() else { return };
        let count = self.options(section, d.kind).len();
        let rows = self.dropdown_rows();
        let mut d = d;
        match b {
            Button::Up => d.focus = d.focus.saturating_sub(1),
            Button::Down => d.focus = (d.focus + 1).min(count.saturating_sub(1)),
            Button::ChannelDown => d.focus = (d.focus + rows).min(count.saturating_sub(1)),
            Button::ChannelUp => d.focus = d.focus.saturating_sub(rows),
            Button::Back => {
                self.grids[s].dropdown = None;
                return;
            }
            Button::Ok => {
                let filters = self.with_option(section, d.kind, d.focus);
                self.apply_filters(section, filters, now);
                self.grids[s].dropdown = None;
                return;
            }
            _ => {}
        }
        if d.focus < d.first {
            d.first = d.focus;
        } else if d.focus >= d.first + rows {
            d.first = d.focus + 1 - rows;
        }
        self.grids[s].dropdown = Some(d);
    }

    pub fn focus_grid(&mut self, index: usize, now: f64, scroll: bool) {
        let Some(section) = self.menu.selected.section() else { return };
        let i = section.index();
        self.grids[i].index = index;
        self.grids[i].area = GridArea::Cards;
        if scroll {
            let current = self.grids[i].scroll_y.target();
            let target = self.grid_scroll_for(section, current);
            let view = self.grid_view_h();
            self.grids[i].scroll_y.scroll_to(target, now, view);
        }
        self.note_focus(now);
    }

    // ---------- Pointer ----------

    /// What is under a point (base units) at the current scroll positions.
    pub fn hit(&self, x: f32, y: f32, now: f64) -> Option<Target> {
        let menu_w = self.menu_width();
        if x < menu_w {
            if y >= menu_profile_top(self.view.1) && y < menu_profile_top(self.view.1) + MENU_ITEM_H {
                return Some(Target::MenuItem(MenuId::ALL.len() - 1));
            }
            if y < MENU_LIST_TOP || y >= menu_list_bottom(self.view.1) {
                return None;
            }
            let list_y = y - MENU_LIST_TOP + self.menu.scroll.value(now);
            return (0..MENU_LIST_LEN)
                .find(|&i| {
                    let top = menu_item_offset(i);
                    list_y >= top && list_y < top + MENU_ITEM_H
                })
                .map(Target::MenuItem);
        }
        let inside = |r: &[f32; 4]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
        {
            let drawn = self.drawn.borrow();
            if let Some(r) = drawn.retry.filter(|r| inside(r)) {
                let _ = r;
                return Some(Target::Retry);
            }
        }
        match self.menu.selected {
            MenuId::Home => {
                if x < ROW_CLIP_LEFT {
                    return None;
                }
                let row = self.shown_rows().into_iter().find(|&r| {
                    let top = self.row_y(r, now) + ROW_CARDS_Y;
                    y >= top && y < top + ROW_CARD.height()
                })?;
                let sx = self.home.scroll_x[row].value(now).round();
                let offset = x - ROW_LEFT + sx;
                if offset < 0.0 {
                    return None;
                }
                let col = (offset / CARD_STEP) as usize;
                (offset - col as f32 * CARD_STEP < ROW_CARD.width && col < self.row_len(row))
                    .then_some(Target::HomeCard(row, col))
            }
            MenuId::Profile => {
                let drawn = self.drawn.borrow();
                drawn.logout.filter(|r| inside(r)).map(|_| Target::Logout)
            }
            m if m.section().is_some() => {
                let view = self.grid()?;
                let drawn = self.drawn.borrow();
                if let (Some(d), Some(r)) = (&view.dropdown, drawn.dropdown)
                    && inside(&r)
                {
                    let i = d.first + ((y - r[1]) / OPTION_H) as usize;
                    return Some(Target::DropdownOption(i));
                }
                if let Some(i) = drawn.chips.iter().position(inside) {
                    return Some(Target::Chip(i));
                }
                drop(drawn);
                let top = self.grid_top();
                if y < top || y >= self.view.1 - GRID_BOTTOM_PAD {
                    return None;
                }
                let (columns, card) = self.grid_layout();
                let (px, py) = self.grid_pitch();
                let gx = x - (MENU_W + GRID_PAD_X + GRID_CELL_MARGIN);
                let gy = y - (top + GRID_CELL_MARGIN) + view.scroll_y.value(now).round();
                if gx < 0.0 || gy < 0.0 {
                    return None;
                }
                let (col, row) = ((gx / px) as usize, (gy / py) as usize);
                let inside = gx - col as f32 * px < card.width && gy - row as f32 * py < card.height();
                let i = row * columns + col;
                let count = self.grid_data().map_or(0, |d| d.items.len());
                (inside && col < columns && i < count).then_some(Target::GridCard(i))
            }
            _ => None,
        }
    }

    /// The pointer moved to (base units). After a key press it takes the
    /// focus only once it has moved `POINTER_WAKE` units from where it was;
    /// then hovering moves the focus to a card (without scrolling) and
    /// highlights menu items.
    pub fn pointer_moved(&mut self, x: f32, y: f32, now: f64) {
        self.pointer_pos = Some((x, y));
        if !self.pointer_active {
            if let Some((ax, ay)) = self.pointer_anchor {
                let distance = ((x - ax).powi(2) + (y - ay).powi(2)).sqrt();
                if distance < POINTER_WAKE {
                    return;
                }
            }
            self.pointer_active = true;
            self.pointer_anchor = None;
            self.focus_events.push("pointer takes over".to_owned());
        }
        self.hover(x, y, now);
    }

    /// Hover at the pointer; also called when content scrolls under a still
    /// pointer (wheel), as the browser does.
    pub fn hover(&mut self, x: f32, y: f32, now: f64) {
        if !self.pointer_active {
            return;
        }
        let before = self.focus_text();
        let target = self.hit(x, y, now);
        let page = self.menu.selected;
        if target.is_none() && Pages::handles(page) && x >= self.menu_width() && self.pages.pointer(page, x, y, now) {
            self.menu.hover = None;
            self.area = Area::Content;
            let after = self.focus_text();
            if after != before {
                self.focus_events.push(format!("{after} ← pointer"));
            }
            return;
        }
        self.menu.hover = match target {
            Some(Target::MenuItem(i)) => Some(i),
            _ => None,
        };
        match target {
            Some(Target::HomeCard(row, col))
                if (row, col) != (self.home.row, self.home.col) || self.area != Area::Content =>
            {
                self.area = Area::Content;
                self.focus_home(row, col, now, false);
            }
            Some(Target::GridCard(i))
                if self.grid().is_some_and(|g| g.index != i || g.area != GridArea::Cards || g.dropdown.is_some())
                    || self.area != Area::Content =>
            {
                self.area = Area::Content;
                if let Some(s) = self.menu.selected.section() {
                    self.grids[s.index()].dropdown = None;
                }
                self.focus_grid(i, now, false);
            }
            Some(Target::Chip(i)) => {
                self.area = Area::Content;
                if let Some(s) = self.menu.selected.section() {
                    let view = &mut self.grids[s.index()];
                    if view.dropdown.is_none() {
                        view.area = GridArea::Filters;
                        view.filter_focus = i;
                    }
                }
            }
            Some(Target::DropdownOption(i)) => {
                if let Some(s) = self.menu.selected.section()
                    && let Some(d) = &mut self.grids[s.index()].dropdown
                {
                    d.focus = i;
                }
            }
            _ => {}
        }
        let after = self.focus_text();
        if after != before {
            self.focus_events.push(format!("{after} ← pointer"));
        }
        self.note_focus(now);
    }

    /// A click (the wheel pressed while the pointer is shown). While the
    /// keys have the focus it acts on the focused element, which is the one
    /// highlighted, wherever the pointer happens to rest.
    pub fn click(&mut self, x: f32, y: f32, now: f64) -> Outcome {
        if !self.pointer_active {
            self.focus_events.push(format!("click while keys lead: OK on {}", self.focus_text()));
            return self.press(Button::Ok, now);
        }
        let before = self.focus_text();
        let page = self.menu.selected;
        let target = self.hit(x, y, now);
        if target.is_none() && Pages::handles(page) && x >= self.menu_width() {
            let outcome = if self.pages.pointer(page, x, y, now) {
                self.area = Area::Content;
                let out = self.pages.press(page, Button::Ok, self.view, self.lang, now);
                self.page_outcome(out, now)
            } else {
                Outcome::None
            };
            self.note_move(&before, "click", now);
            return outcome;
        }
        let outcome = match target {
            Some(Target::MenuItem(i)) => {
                self.select(MenuId::ALL[i], now);
                Outcome::None
            }
            Some(Target::HomeCard(row, col)) => {
                self.area = Area::Content;
                self.focus_home(row, col, now, false);
                self.feed.rows[row].items.get(col).map_or(Outcome::None, |i| Outcome::Open(i.id))
            }
            Some(Target::GridCard(i)) => {
                self.area = Area::Content;
                self.focus_grid(i, now, false);
                self.grid_data().and_then(|g| g.items.get(i)).map_or(Outcome::None, |i| Outcome::Open(i.id))
            }
            Some(Target::Chip(i)) => {
                if let Some(section) = self.menu.selected.section() {
                    let s = section.index();
                    self.area = Area::Content;
                    self.grids[s].area = GridArea::Filters;
                    self.grids[s].filter_focus = i;
                    match filter_kinds(section).get(i) {
                        Some(&kind) => {
                            let same = self.grids[s].dropdown.as_ref().is_some_and(|d| d.kind == kind);
                            if same {
                                self.grids[s].dropdown = None;
                            } else {
                                self.open_dropdown(section, kind);
                            }
                        }
                        None => {
                            self.grids[s].filter_focus = 0;
                            self.apply_filters(section, Filters::default(), now);
                        }
                    }
                }
                Outcome::None
            }
            Some(Target::DropdownOption(i)) => {
                if let Some(section) = self.menu.selected.section()
                    && let Some(d) = self.grids[section.index()].dropdown.clone()
                {
                    let filters = self.with_option(section, d.kind, i);
                    self.apply_filters(section, filters, now);
                }
                Outcome::None
            }
            Some(Target::Logout) => Outcome::Logout,
            Some(Target::Retry) => {
                self.retry_failed();
                Outcome::None
            }
            None => {
                // A click beside an open list closes it.
                if let Some(s) = self.menu.selected.section() {
                    self.grids[s.index()].dropdown = None;
                }
                Outcome::None
            }
        };
        self.note_move(&before, "click", now);
        outcome
    }

    /// Wheel notches (positive: towards the user, content moves up) over a
    /// point: the menu list, an open filter list or the content scrolls; the
    /// focus stays.
    pub fn wheel(&mut self, x: f32, notches: i32, now: f64) {
        const STEP: f32 = 100.0;
        let delta = -(notches as f32) * STEP;
        let menu_w = self.menu_width();
        if x < menu_w {
            let visible = menu_list_bottom(self.view.1) - MENU_LIST_TOP;
            let max = (menu_list_height() - visible).max(0.0);
            let to = (self.menu.scroll.target() + delta).clamp(0.0, max);
            self.menu.scroll.wheel_to(to, now);
            return;
        }
        match self.menu.selected {
            MenuId::Home => {
                let to = (self.home.scroll_y.target() + delta).clamp(0.0, self.rows_max_scroll());
                self.home.scroll_y.wheel_to(to, now);
            }
            m if Pages::handles(m) => self.pages.wheel(m, notches, self.view, now),
            m => {
                let Some(section) = m.section() else { return };
                let s = section.index();
                if let Some(d) = self.grids[s].dropdown.clone() {
                    let count = self.options(section, d.kind).len();
                    let rows = self.dropdown_rows();
                    let first = (d.first as i64 - notches as i64).clamp(0, count.saturating_sub(rows) as i64) as usize;
                    if let Some(d) = &mut self.grids[s].dropdown {
                        d.first = first;
                    }
                    return;
                }
                let to = (self.grids[s].scroll_y.target() + delta).clamp(0.0, self.grid_max_scroll(section));
                self.grids[s].scroll_y.wheel_to(to, now);
                // Near the end of what is loaded, the next page comes.
                let (columns, _) = self.grid_layout();
                let count = self.feed.grids[s].items.len();
                let last_row = ((to + self.grid_view_h()) / self.grid_pitch().1) as usize;
                self.feed.want_more_grid(section, last_row, count.div_ceil(columns));
            }
        }
    }

    /// Something is moving on screen (scenario tests wait for it to stop).
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn animating(&self, now: f64) -> bool {
        self.home.scroll_y.moving(now)
            || self.home.scroll_x.iter().any(|t| t.moving(now))
            || self.grids.iter().any(|g| g.scroll_y.moving(now))
            || self.menu.scroll.moving(now)
            || self.toast.as_ref().is_some_and(|(_, t)| now - t < TOAST_SECONDS)
            || self.pages.moving(self.menu.selected, now)
    }

    /// Text from the TV's keyboard: to the page shown, if it takes text.
    pub fn typed(&mut self, text: &str, now: f64) {
        if self.area == Area::Content {
            self.pages.typed(self.menu.selected, text, now);
        }
    }

    /// Whether the page shown has a field the TV's keyboard types into.
    pub fn wants_text(&self) -> bool {
        self.area == Area::Content && self.pages.wants_text(self.menu.selected)
    }

    /// The side menu's width now, in the content's units (kept open, it is
    /// beside the content, which starts at MENU_W in its own units).
    pub fn menu_width(&self) -> f32 {
        if self.menu_open() && !self.pinned { MENU_W_OPEN } else { MENU_W }
    }

    pub fn show_toast(&mut self, text: &str, now: f64) {
        self.toast = Some((text.to_owned(), now));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::api::{Data, Ticket};
    use crate::kinopub::{Item, Page, Pagination};
    use std::sync::Arc;

    pub fn item(id: u64) -> Item {
        Item {
            id, title: format!("Фильм {id} / Film {id}"), year: 2020, quality: 1080, imdb: 7.1, ..Item::default()
        }
    }

    /// A browse screen whose rows have arrived: the first shown row 8
    /// cards, the others 20, as the stage 1 test catalog had them.
    pub fn browse() -> Browse {
        let mut b = Browse::new(1_766_300_000, Lang::Ru);
        b.feed.want_home();
        b.feed.wanted.clear();
        let rows = b.feed.rows.len();
        for row in 0..rows {
            let n = if row == 0 { 8 } else { 20 };
            let answer = if row == 0 {
                Ok(Arc::new(Data::Items((0..n).map(|i| item(1000 + i)).collect())))
            } else {
                let items = (0..n).map(|i| item(row as u64 * 100 + i)).collect();
                Ok(Arc::new(Data::Page(Page {
                    items,
                    pagination: Pagination { current: 0, total: 1, total_items: n as u32, perpage: 20 },
                })))
            };
            b.feed.answer(&Ticket::Row { row, page: 0 }, &answer);
        }
        b.feed.wanted.clear();
        for s in Section::ALL {
            let items = (0..240).map(|i| item(10_000 * (s.index() as u64 + 1) + i)).collect();
            let page = Page { items, pagination: Pagination { current: 1, total: 1, total_items: 240, perpage: 48 } };
            b.feed.grids[s.index()].requested = true;
            b.feed.answer(&Ticket::Grid { section: s.index(), page: 1, version: 1 }, &Ok(Arc::new(Data::Page(page))));
        }
        b.reconcile(0.0);
        b
    }

    #[test]
    fn layout_matches_the_web_app() {
        let b = browse();
        // Shelf cards: 240 wide, 22 apart, the first at x 128.
        assert_eq!(b.card_x(0, 0, 0.0), 128.0);
        assert_eq!(b.card_x(0, 1, 0.0), 390.0);
        assert_eq!(ROW_CARD.height(), 409.0);
        // Grid on 1920: six columns of 253 px cards, the first at x 120.
        let (columns, card) = b.grid_layout();
        assert_eq!((columns, card.width), (6, 253.0));
        assert_eq!(card.poster_w, 249.0);
        assert_eq!(card.height(), 428.0);
        let grid = &b.grids[0];
        assert_eq!(b.grid_cell(grid, 0, 0.0), (120.0, 183.0));
        assert_eq!(b.grid_cell(grid, 1, 0.0).0, 405.0);
        assert_eq!(b.grid_cell(grid, 6, 0.0).1, 183.0 + 460.0);
        // Menu: items 68 px apart, separators after History and Live TV.
        assert_eq!(menu_item_offset(1), 60.0);
        assert_eq!(menu_item_offset(3), 3.0 * 60.0 + 21.0);
        assert_eq!(menu_profile_top(1080.0), 1004.0);
        // All fourteen items fit above the profile without scrolling.
        assert!(MENU_LIST_TOP + menu_list_height() <= menu_list_bottom(1080.0), "{}", menu_list_height());
        assert_eq!(MenuId::Movies.label(Lang::Ru), "Фильмы");
        assert_eq!(MenuId::Movies.label(Lang::Uk), "Фільми");
    }

    #[test]
    fn the_focused_card_sits_in_the_fixed_slot() {
        let mut b = browse();
        let row = 1;
        b.focus_home(row, 0, 0.0, true);
        assert_eq!(b.card_x(row, 0, 10.0), 128.0, "first card at the row's edge");
        for col in 1..10 {
            b.press(Button::Right, 30.0 + col as f64);
            assert_eq!(b.home.col, col);
            assert_eq!(b.card_x(row, col, 31.0 + col as f64), SLOT_X, "col {col}");
        }
        // A sliver of the previous card stays visible left of the slot.
        let previous = b.card_x(row, 8, 100.0) + ROW_CARD.width;
        assert!(previous > ROW_CLIP_LEFT + 50.0 && previous < SLOT_X, "{previous}");
        // The last card reaches the slot too, and Right stops there.
        let last = b.feed.rows[row].items.len() - 1;
        b.focus_home(row, last, 200.0, true);
        assert_eq!(b.card_x(row, last, 201.0), SLOT_X);
        b.press(Button::Right, 202.0);
        assert_eq!(b.home.col, last);
    }

    #[test]
    fn rows_remember_columns_and_new_rows_start_at_the_first_card() {
        let mut b = browse();
        for _ in 0..5 {
            b.press(Button::Right, 1.0);
        }
        b.press(Button::Down, 2.0);
        assert_eq!((b.home.row, b.home.col), (1, 0), "a new row starts at its first card");
        b.press(Button::Right, 3.0);
        b.press(Button::Right, 3.1);
        b.press(Button::Up, 4.0);
        // The first row has only 8 cards; it was left at column 5.
        assert_eq!((b.home.row, b.home.col), (0, 5));
        b.press(Button::Down, 5.0);
        assert_eq!((b.home.row, b.home.col), (1, 2));
        // The focused row is centred: row 1's scroll puts it mid-screen.
        let y = b.rows_scroll_for(1);
        assert_eq!(y, ROWS_TOP + ROW_PITCH - (1080.0 - ROW_H) / 2.0);
        assert_eq!(b.rows_scroll_for(0), 0.0, "the first row cannot go lower than the top");
        let last = b.feed.rows.len() - 1;
        assert_eq!(b.rows_scroll_for(last), b.rows_max_scroll());
    }

    #[test]
    fn keys_go_on_from_where_the_pointer_left_the_focus() {
        let mut b = browse();
        // The pointer rests on the fourth card of row 1 (no scrolling).
        let (x, y) = (b.card_x(1, 3, 0.0) + 100.0, b.row_y(1, 0.0) + ROW_CARDS_Y + 100.0);
        b.pointer_moved(x - 200.0, y, 0.0);
        b.pointer_moved(x, y, 0.1);
        assert_eq!((b.home.row, b.home.col), (1, 3));
        assert_eq!(b.home.scroll_x[1].target(), 0.0);
        // Down lands on the card below it, not on the next row's first card.
        b.press(Button::Down, 1.0);
        assert_eq!((b.home.row, b.home.col), (2, 3));
        assert_eq!(b.home.scroll_x[2].target(), 0.0, "the card was visible: the row stays");
        // Right moves on without the row jumping.
        b.press(Button::Right, 2.0);
        assert_eq!(b.home.col, 4);
        assert_eq!(b.home.scroll_x[2].target(), 0.0);
        // Near the right edge the row scrolls only as far as needed.
        for i in 0..3 {
            b.press(Button::Right, 3.0 + i as f64);
        }
        let right = 1920.0 - ROW_RIGHT_MARGIN - ROW_CARD.width;
        assert!(b.card_x_target(2, b.home.col) <= right);
        // Left back to the slot, then the row moves under it as usual.
        for i in 0..10 {
            b.press(Button::Left, 10.0 + i as f64);
        }
        assert_eq!(b.home.col, 0);
        assert!(b.focus_events.iter().any(|e| e.starts_with("home row 2 card 3")), "{:?}", b.focus_events);
    }

    #[test]
    fn up_from_a_card_the_edge_cuts_shows_the_card_above_where_it_is() {
        let mut b = browse();
        // The pointer rests on the seventh card of row 1, cut by the right edge.
        let (x, y) = (b.card_x(1, 6, 0.0) + 100.0, b.row_y(1, 0.0) + ROW_CARDS_Y + 100.0);
        b.pointer_moved(x - 200.0, y, 0.0);
        b.pointer_moved(x, y, 0.1);
        assert_eq!((b.home.row, b.home.col), (1, 6));
        let right = 1920.0 - ROW_RIGHT_MARGIN - ROW_CARD.width;
        assert!(b.card_x_target(1, 6) > right, "the edge cuts the card");
        // Up lands on the card above and the row slides only until it is
        // whole: no run of the row to the slot.
        b.press(Button::Up, 1.0);
        assert_eq!((b.home.row, b.home.col), (0, 6));
        assert_eq!(b.card_x_target(0, 6), right);
    }

    #[test]
    fn a_trembling_pointer_does_not_take_the_focus_and_clicks_follow_the_keys() {
        let mut b = browse();
        let (x, y) = (b.card_x(1, 3, 0.0) + 100.0, b.row_y(1, 0.0) + ROW_CARDS_Y + 100.0);
        b.pointer_moved(x - 100.0, y, 0.0);
        b.pointer_moved(x, y, 0.1);
        assert_eq!((b.home.row, b.home.col), (1, 3));
        b.press(Button::Right, 1.0);
        assert_eq!(b.home.col, 4);
        // The hand trembles while pressing: the focus stays.
        b.pointer_moved(x + 10.0, y + 8.0, 1.1);
        assert_eq!(b.home.col, 4);
        // A wheel click now acts on the focused card, not the one under the
        // pointer.
        let id = b.feed.rows[1].items[4].id;
        assert_eq!(b.click(x, y, 1.2), Outcome::Open(id));
        // A real move takes the focus back.
        b.pointer_moved(x - 262.0, y, 1.3);
        assert_eq!(b.home.col, 2);
    }

    #[test]
    fn rows_show_empty_cards_until_they_load_and_empty_rows_vanish() {
        let mut b = Browse::new(1_766_300_000, Lang::Ru);
        assert_eq!(b.shown_rows().len(), 9);
        assert_eq!(b.row_len(0), feed::SKELETON_CARDS);
        b.press(Button::Right, 1.0);
        assert_eq!(b.home.col, 1, "keys move over empty cards");
        assert_eq!(b.press(Button::Ok, 1.1), Outcome::None);
        // Continue watching comes back empty: the row vanishes and the
        // focus goes to the next one.
        b.feed.answer(&Ticket::Row { row: 0, page: 0 }, &Ok(Arc::new(Data::Items(vec![]))));
        b.reconcile(2.0);
        assert_eq!(b.shown_rows().len(), 8);
        assert_eq!(b.home.row, 1);
        assert_eq!(b.row_y(1, 10.0), ROWS_TOP);
    }

    #[test]
    fn menu_and_back_follow_the_web_app() {
        let mut b = browse();
        b.press(Button::Left, 1.0);
        assert_eq!(b.area, Area::Menu, "Left from the first card opens the menu");
        assert_eq!(b.menu.focus, 0);
        b.press(Button::Down, 2.0);
        b.press(Button::Down, 2.1);
        b.press(Button::Down, 2.2);
        assert_eq!(MenuId::ALL[b.menu.focus], MenuId::Movies);
        b.press(Button::Ok, 3.0);
        assert_eq!((b.menu.selected, b.area), (MenuId::Movies, Area::Content));
        assert_eq!(b.page_name(), "grid");
        assert_eq!(b.press(Button::Back, 4.0), Outcome::None);
        assert_eq!(b.area, Area::Menu, "Back at the top of a grid goes to the menu");
        assert_eq!(MenuId::ALL[b.menu.focus], MenuId::Movies);
        assert_eq!(b.press(Button::Back, 5.0), Outcome::BackFromMenu);
        b.press(Button::Right, 6.0);
        assert_eq!(b.area, Area::Content);
        b.open_menu(7.0);
        for _ in 0..20 {
            b.press(Button::Down, 8.0);
        }
        assert_eq!(MenuId::ALL[b.menu.focus], MenuId::Profile);
        b.press(Button::Up, 9.0);
        assert_eq!(MenuId::ALL[b.menu.focus], MenuId::Settings);
        assert_eq!(b.menu.scroll.target(), 0.0, "the whole menu fits: nothing scrolls");
    }

    #[test]
    fn grid_navigation_matches_grid_navigation_ts() {
        let mut b = browse();
        b.select(MenuId::Series, 0.0);
        let (columns, _) = b.grid_layout();
        b.press(Button::Right, 1.0);
        assert_eq!(b.grid().unwrap().index, 1);
        for _ in 0..columns {
            b.press(Button::Right, 2.0);
        }
        assert_eq!(b.grid().unwrap().index, columns + 1, "Right wraps to the next row");
        b.press(Button::Left, 3.0);
        assert_eq!(b.grid().unwrap().index, columns);
        b.press(Button::Up, 3.5);
        b.press(Button::Down, 4.0);
        assert_eq!(b.grid().unwrap().index, columns);
        b.press(Button::Left, 6.0);
        assert_eq!(b.area, Area::Menu, "Left from the first column opens the menu, it does not wrap back");
        b.area = Area::Content;
        let count = b.grid_data().unwrap().items.len();
        b.focus_grid(count - 1, 7.0, true);
        b.press(Button::Down, 8.0);
        assert_eq!(b.grid().unwrap().index, count - 1);
        // Each grid keeps its place when the user goes elsewhere and back.
        b.select(MenuId::Home, 9.0);
        b.select(MenuId::Series, 10.0);
        assert_eq!(b.grid().unwrap().index, count - 1);
        b.select(MenuId::Movies, 11.0);
        assert_eq!(b.grid().unwrap().index, 0);
    }

    #[test]
    fn back_keeps_the_grid_s_place_and_the_rocker_pages() {
        let mut b = browse();
        b.select(MenuId::Movies, 0.0);
        let (columns, _) = b.grid_layout();
        let page = b.grid_page_rows();
        assert_eq!(page, 2, "a screen is about two rows of grid cards");
        b.press(Button::Right, 1.0);
        b.press(Button::ChannelDown, 1.1);
        assert_eq!(b.grid().unwrap().index, 1 + page * columns, "CH− (down arrow) goes a screen down, same column");
        b.press(Button::ChannelDown, 1.2);
        b.press(Button::ChannelUp, 1.3);
        assert_eq!(b.grid().unwrap().index, 1 + page * columns, "CH+ (up arrow) goes back up");
        let (index, scroll) = (b.grid().unwrap().index, b.grid().unwrap().scroll_y.target());
        assert!(scroll > 0.0);
        b.press(Button::Back, 2.0);
        assert_eq!(b.area, Area::Menu, "Back opens the menu, deep in the grid too");
        b.press(Button::Right, 3.0);
        assert_eq!(
            (b.grid().unwrap().index, b.grid().unwrap().scroll_y.target()),
            (index, scroll),
            "the place is kept"
        );
        // Home: the down arrow three rows down.
        b.select(MenuId::Home, 4.0);
        b.press(Button::ChannelDown, 4.1);
        assert_eq!(b.home.row, 3);
        b.press(Button::ChannelUp, 4.2);
        assert_eq!(b.home.row, 0);
    }

    #[test]
    fn filters_open_lists_apply_values_and_reset() {
        let mut b = browse();
        b.select(MenuId::Series, 0.0);
        b.press(Button::Up, 1.0);
        assert_eq!(b.grid().unwrap().area, GridArea::Filters, "Up from the top row goes to the filters");
        let kinds = filter_kinds(Section::Series);
        assert_eq!(kinds.len(), 8, "series can be filtered to finished ones");
        assert_eq!(b.chip_count(Section::Series), 8, "no «Reset» while nothing is set");
        // Quality: OK opens the list on «Any», Down, OK picks 4K.
        for _ in 0..4 {
            b.press(Button::Right, 2.0);
        }
        b.press(Button::Ok, 3.0);
        assert_eq!(b.grid().unwrap().dropdown.as_ref().map(|d| (d.kind, d.focus)), Some((FilterKind::Quality, 0)));
        b.press(Button::Down, 3.1);
        b.press(Button::Ok, 3.2);
        let data = &b.feed.grids[Section::Series.index()];
        assert!(data.filters.only_4k && data.loading, "the grid reloads with the filter");
        assert_eq!(b.grid().unwrap().area, GridArea::Cards);
        assert!(filter_set(&data.filters, FilterKind::Quality));
        assert_eq!(b.chip_text(Section::Series, FilterKind::Quality).1, "Только 4K");
        assert_eq!(b.chip_count(Section::Series), 9, "«Reset» appears");
        // The year list starts on this year; Back closes it unchanged.
        b.press(Button::Up, 4.0);
        b.grids[Section::Series.index()].filter_focus = 3;
        b.press(Button::Ok, 4.1);
        b.press(Button::Down, 4.2);
        b.press(Button::Back, 4.3);
        assert_eq!(b.feed.grids[Section::Series.index()].filters.year, None);
        // «Reset» clears everything.
        b.grids[Section::Series.index()].filter_focus = 8;
        b.press(Button::Ok, 5.0);
        assert_eq!(b.feed.grids[Section::Series.index()].filters, Filters::default());
        assert_eq!(b.chip_count(Section::Series), 8);
        assert_eq!(b.options(Section::Series, FilterKind::Year)[1], "2025");
    }

    #[test]
    fn a_held_key_goes_on_through_the_next_page() {
        let mut b = browse();
        b.select(MenuId::Movies, 0.0);
        let s = Section::Movies.index();
        // Only the first page (48 cards, 8 rows) is there; more is loading.
        b.feed.grids[s].items.truncate(48);
        b.feed.grids[s].has_more = true;
        b.feed.grids[s].loading_more = true;
        let (columns, _) = b.grid_layout();
        b.focus_grid(columns * 7, 0.0, true);
        b.press(Button::Down, 1.0);
        assert_eq!(b.grid().unwrap().index, columns * 7, "nothing below yet");
        let more = (48..96).map(item).collect();
        let page = Page { items: more, pagination: Pagination { current: 2, total: 5, total_items: 240, perpage: 48 } };
        let version = b.feed.grids[s].version;
        b.feed.answer(&Ticket::Grid { section: s, page: 2, version }, &Ok(Arc::new(Data::Page(page))));
        b.reconcile(1.2);
        assert_eq!(b.grid().unwrap().index, columns * 8, "the Down waiting for the page is done");
        // Another key forgets a waiting move.
        b.feed.grids[s].loading_more = true;
        b.focus_grid(95, 2.0, true);
        b.press(Button::Down, 2.1);
        b.press(Button::Left, 2.2);
        assert!(!b.grid().unwrap().pending_down);
    }

    #[test]
    fn grid_scrolls_only_as_far_as_needed() {
        let mut b = browse();
        b.select(MenuId::Movies, 0.0);
        let (columns, card) = b.grid_layout();
        b.press(Button::Down, 1.0);
        let grid = b.grid().unwrap();
        let expected = GRID_CELL_MARGIN + b.grid_pitch().1 + card.height() - b.grid_view_h() + GRID_FOCUS_PAD;
        assert_eq!(grid.scroll_y.target(), expected);
        b.press(Button::Up, 2.0);
        assert_eq!(b.grid().unwrap().scroll_y.target(), 0.0);
        // A long jump snaps instead of sliding.
        b.focus_grid(columns * 20, 3.0, true);
        assert!(!b.grid().unwrap().scroll_y.moving(3.0));
    }

    #[test]
    fn pointer_hover_moves_focus_only_after_moving_and_never_scrolls() {
        let mut b = browse();
        let (x, y) = (b.card_x(0, 1, 0.0) + 100.0, b.row_y(0, 0.0) + ROW_CARDS_Y + 100.0);
        assert_eq!(b.hit(x, y, 0.0), Some(Target::HomeCard(0, 1)));
        b.hover(x, y, 0.0);
        assert_eq!(b.home.col, 0, "a still pointer does not take the focus");
        b.pointer_moved(x, y, 1.0);
        assert_eq!(b.home.col, 1);
        assert_eq!(b.home.scroll_x[0].target(), 0.0, "hover does not scroll");
        b.press(Button::Right, 2.0);
        assert!(!b.pointer_active, "a key press takes the focus back");
        assert_eq!(b.hit(b.card_x(0, 1, 3.0) + 245.0, y, 3.0), None);
        assert_eq!(b.hit(x, b.row_y(0, 3.0) + 10.0, 3.0), None);
        // A click opens the card under the pointer once the pointer leads.
        let (x, y) = (b.card_x(1, 0, 3.0) + 10.0, b.row_y(1, 3.0) + ROW_CARDS_Y + 10.0);
        b.pointer_moved(x, y, 3.0);
        let id = b.feed.rows[1].items[0].id;
        assert_eq!(b.click(x, y, 3.0), Outcome::Open(id));
        assert_eq!((b.home.row, b.home.col), (1, 0));
        b.pointer_moved(40.0, MENU_LIST_TOP + menu_item_offset(3) + 30.0, 4.0);
        assert_eq!(b.menu.hover, Some(3));
        assert_eq!(b.area, Area::Content, "hovering the menu does not open it");
        b.click(40.0, MENU_LIST_TOP + menu_item_offset(3) + 30.0, 5.0);
        assert_eq!(b.menu.selected, MenuId::Movies);
        assert_eq!(b.hit(40.0, 1010.0, 5.0), Some(Target::MenuItem(MenuId::ALL.len() - 1)));
        let grid = b.grid().unwrap();
        let (gx, gy) = b.grid_cell(grid, 7, 5.0);
        assert_eq!(b.hit(gx + 5.0, gy + 5.0, 5.0), Some(Target::GridCard(7)));
    }

    #[test]
    fn wheel_scrolls_content_and_menu_without_moving_focus() {
        let mut b = browse();
        b.wheel(800.0, -3, 0.0);
        assert_eq!(b.home.scroll_y.target(), 300.0);
        b.wheel(800.0, 10, 1.0);
        assert_eq!(b.home.scroll_y.target(), 0.0, "clamped at the top");
        assert_eq!((b.home.row, b.home.col), (0, 0));
        b.wheel(40.0, -5, 2.0);
        assert_eq!(b.menu.scroll.target(), 0.0, "the menu fits: the wheel has nothing to scroll");
        b.select(MenuId::Docs, 3.0);
        b.wheel(800.0, -1, 4.0);
        assert_eq!(b.grid().unwrap().scroll_y.target(), 100.0);
        assert_eq!(b.grid().unwrap().index, 0);
    }

    #[test]
    fn a_home_without_network_offers_to_try_again() {
        let mut b = Browse::new(1_766_300_000, Lang::Ru);
        b.update(0.0);
        let wanted: Vec<Ticket> = b.feed.wanted.drain(..).map(|(_, t)| t).collect();
        for t in wanted {
            b.feed.answer(&t, &Err(crate::api::Failure::Offline("timeout".into())));
        }
        assert!(b.feed.home_failed().is_some());
        b.update(1.0);
        b.update(1.0 + AUTO_RETRY);
        assert!(b.feed.home_failed().is_none(), "tried again by itself");
        b.update(12.0);
        assert_eq!(b.feed.wanted.len(), 9);
    }
}
