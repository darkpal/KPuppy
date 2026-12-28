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
use crate::theme;

// The side: a rail of signs, one for each section; with the focus it opens
// into the menu, with names and, beside a section of several pages, their
// list.
pub const MENU_W: f32 = theme::RAIL;
/// The room the menu takes when it is kept open beside the content.
pub const MENU_W_OPEN: f32 = 460.0;
pub const MENU_ITEM_H: f32 = 84.0;
/// Middle of a section's sign, folded and open, by its place in the list.
pub const RAIL_FIRST: f32 = 254.0;
pub const RAIL_STEP: f32 = 86.0;
pub const MENU_FIRST: f32 = 229.0;
pub const MENU_STEP: f32 = 98.0;
/// Middle of the profile's sign, at the bottom.
pub const PROFILE_MID: f32 = 984.0;
/// The list of a section's pages beside the open menu.
pub const SUB_X: f32 = 540.0;
pub const SUB_STEP: f32 = 72.0;
pub const SUB_H: f32 = 64.0;
pub const SUB_W: f32 = 420.0;

// Home. «Continue watching» begins at the top of the screen, and a whole
// row to choose from is seen below it: its titles are known already, what
// matters of them is how much is left. The rows to discover something in
// have the picture and the story of the focused title above them (the
// owner, 22 Dec 2026).
pub const ROW_LEFT: f32 = theme::LEFT;
/// Where the row in focus stands: by itself, and below a story.
pub const PLAIN_TOP: f32 = 28.0;
pub const STORY_TOP: f32 = 340.0;
/// The wheel goes by whole rows, no more than one in this many seconds: a
/// flick of it is a few notches.
const WHEEL_PAUSE: f64 = 0.11;
pub const ROW_TITLE_H: f32 = 36.0;
pub const ROW_CARDS_Y: f32 = ROW_TITLE_H + 18.0;
pub const ROW_PITCH: f32 = 528.0;
pub const CARD_STEP: f32 = 254.0;
/// The focus runs over the first cards; from this one on the row moves.
pub const SLOT_COL: usize = 3;
pub const SLOT_X: f32 = ROW_LEFT + SLOT_COL as f32 * CARD_STEP;
/// Rows that go up dissolve so far above the focused one: their captions
/// end higher.
pub const ROWS_EDGE: f32 = 12.0;
/// A card the pointer left right of the slot moves without scrolling as
/// long as it stays this far from the right edge.
pub const ROW_RIGHT_MARGIN: f32 = theme::RIGHT;
/// Rows CH+ and CH− move on the home screen.
pub const HOME_PAGE_ROWS: usize = 3;

// Pages with a grid of posters.
/// Tabs, or the page's title, at the top.
pub const TABS_TOP: f32 = 56.0;
pub const TABS_H: f32 = 52.0;
/// Filters or the keys' hints below them.
pub const FILTERS_TOP: f32 = 135.0;
/// Top of the cards with one row of filters; more rows push it down.
pub const GRID_TOP: f32 = 222.0;
/// Between columns.
pub const GRID_GAP: f32 = 32.0;
/// Between rows, from a card's last line to the next poster.
pub const GRID_ROW_GAP: f32 = 37.0;
/// Below the last row, when the content ends on the screen.
pub const GRID_END: f32 = 44.0;
/// What scrolls dissolves this far above the first row, and is whole again
/// a little above it.
pub const EDGE: (f32, f32) = (36.0, 12.0);
/// Seconds the focus rests on a title before its text is asked for.
const STORY_AFTER: f64 = 0.25;
pub const GRID_CARD: f32 = 254.0;
/// Filter chips: height and gaps.
pub const CHIP_H: f32 = 56.0;
pub const CHIP_GAP: f32 = 14.0;
/// The panel with a filter's list, at the right.
pub const PANEL_W: f32 = 620.0;
pub const PANEL_TOP: f32 = 139.0;
pub const OPTION_H: f32 = 78.0;

/// Base units the pointer must travel after a key press before it takes the
/// focus again: more than the tremor of a hand pressing a button on the
/// Magic Remote, less than the way to the next card.
pub const POINTER_WAKE: f32 = 36.0;
/// At its end a list gives way at this speed and comes back.
pub const EDGE_PUSH: f32 = 420.0;
/// How long a toast stays, seconds; and one that holds two sentences.
pub const TOAST_SECONDS: f64 = 2.5;
pub const LONG_TOAST: f64 = 7.0;
/// Seconds between attempts to load what failed for lack of network.
pub const AUTO_RETRY: f64 = 10.0;

/// Size and type of a card: rows and grids differ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardStyle {
    pub poster_w: f32,
    pub poster_h: f32,
    pub title_px: f32,
    pub title_line: f32,
    pub rating_px: f32,
}

impl CardStyle {
    /// The poster, the strip under it, the title and the line below.
    pub fn height(&self) -> f32 {
        self.body() + 14.0 + self.title_line + 28.0
    }

    /// The poster with its strip: what the frame goes around.
    pub fn body(&self) -> f32 {
        self.poster_h + crate::look::SEAM + crate::look::STRIP
    }
}

pub const ROW_CARD: CardStyle =
    CardStyle { poster_w: 224.0, poster_h: 336.0, title_px: 24.0, title_line: 30.0, rating_px: 21.5 };

/// A grid card for a given width (the grid divides its width into columns).
pub fn grid_card(width: f32) -> CardStyle {
    CardStyle { poster_w: width, poster_h: (width * 1.5).round(), title_px: 26.0, title_line: 32.0, rating_px: 24.0 }
}

/// How far a page is scrolled for its part at `at` (from the content's top)
/// to stand first in a window `room` high. A content `whole` high does not
/// go past its end.
pub fn scroll_for(at: f32, whole: f32, room: f32) -> f32 {
    at.min(whole - room).max(0.0)
}

/// Columns and card width of the grid for a content `width`.
pub fn grid_layout(view_w: f32) -> (usize, f32) {
    let room = view_w - theme::LEFT - theme::RIGHT + GRID_GAP;
    let columns = ((room / (GRID_CARD + GRID_GAP)).round() as usize).max(1);
    (columns, (room / columns as f32).floor() - GRID_GAP)
}

/// The sections of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Home,
    Search,
    History,
    Catalog,
    Mine,
    Live,
    Settings,
    Profile,
}

impl Group {
    /// In the menu's order; the profile sits at the bottom.
    pub const ALL: [Group; 8] = [
        Group::Home,
        Group::Search,
        Group::History,
        Group::Catalog,
        Group::Mine,
        Group::Live,
        Group::Settings,
        Group::Profile,
    ];

    pub fn pages(self) -> &'static [MenuId] {
        match self {
            Group::Home => &[MenuId::Home],
            Group::Search => &[MenuId::Search],
            // Not hidden among «Mine» (the owner, 22 Dec 2026).
            Group::History => &[MenuId::History, MenuId::HistorySeries, MenuId::HistoryFilms],
            Group::Catalog => &[
                MenuId::Movies,
                MenuId::Series,
                MenuId::Docs,
                MenuId::TvShows,
                MenuId::Concerts,
                MenuId::ThreeD,
                MenuId::Collections,
            ],
            Group::Mine => &[MenuId::Watching, MenuId::Bookmarks],
            Group::Live => &[MenuId::LiveTv],
            Group::Settings => &[MenuId::Settings],
            Group::Profile => &[MenuId::Profile],
        }
    }

    /// For the control channel's trees.
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn name(self) -> &'static str {
        match self {
            Group::Home => "home",
            Group::Search => "search",
            Group::History => "history",
            Group::Catalog => "catalog",
            Group::Mine => "mine",
            Group::Live => "live",
            Group::Settings => "settings",
            Group::Profile => "profile",
        }
    }

    /// Its pages are tabs at the top of each other.
    pub fn tabbed(self) -> bool {
        self.pages().len() > 1
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Group::Catalog => "menuCatalog",
            Group::Mine => "menuMine",
            Group::History => "menuHistory",
            one => one.pages()[0].label_key(),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Group::Home => Icon::Home,
            Group::Search => Icon::Search,
            Group::History => Icon::Clock,
            Group::Catalog => Icon::Catalog,
            Group::Mine => Icon::Bookmark,
            Group::Live => Icon::Live,
            Group::Settings => Icon::Settings,
            Group::Profile => Icon::User,
        }
    }

    pub fn index(self) -> usize {
        Group::ALL.iter().position(|&g| g == self).unwrap_or(0)
    }

    /// Middle of its sign: `open` 0 on the rail, 1 in the open menu.
    pub fn mid(self, open: f32) -> f32 {
        if self == Group::Profile {
            return PROFILE_MID;
        }
        let i = self.index() as f32;
        crate::motion::mix(RAIL_FIRST + i * RAIL_STEP, MENU_FIRST + i * MENU_STEP, open)
    }

    /// Top of its list of pages: it stands beside the section and goes down
    /// from it, or up where there is no room.
    pub fn sub_top(self, view_h: f32) -> f32 {
        let h = self.pages().len() as f32 * SUB_STEP;
        (self.mid(1.0) - SUB_STEP / 2.0).min(view_h - 60.0 - h)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuId {
    Home,
    Search,
    /// Everything watched, and the two tabs of it.
    History,
    HistorySeries,
    HistoryFilms,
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
    pub const ALL: [MenuId; 17] = [
        MenuId::Home,
        MenuId::Search,
        MenuId::History,
        MenuId::HistorySeries,
        MenuId::HistoryFilms,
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
            MenuId::History => "historyAll",
            MenuId::Movies | MenuId::HistoryFilms => "menuMovies",
            MenuId::Series | MenuId::HistorySeries => "menuSeries",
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

    /// The section of the menu it belongs to.
    pub fn group(self) -> Group {
        Group::ALL.into_iter().find(|g| g.pages().contains(&self)).unwrap_or(Group::Home)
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

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn index(self) -> usize {
        MenuId::ALL.iter().position(|&m| m == self).unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            MenuId::Home => "home",
            MenuId::Search => "search",
            MenuId::History => "history",
            MenuId::HistorySeries => "history-series",
            MenuId::HistoryFilms => "history-films",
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

/// Filters of a section's grid; the order of the list comes first.
pub fn filter_kinds(section: Section) -> Vec<FilterKind> {
    let mut kinds = vec![
        FilterKind::Sort,
        FilterKind::Genre,
        FilterKind::Country,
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
    /// The page that is open.
    pub selected: MenuId,
    /// The section with the focus, and a page of its list if the focus is
    /// there.
    pub focus: Group,
    pub sub: Option<usize>,
    /// The sign under the pointer.
    pub hover: Option<Group>,
}

impl Menu {
    /// The page OK opens.
    pub fn target(&self) -> MenuId {
        let pages = self.focus.pages();
        match self.sub {
            Some(i) => pages[i.min(pages.len() - 1)],
            // The section that is open stays where it was.
            None if pages.contains(&self.selected) => self.selected,
            None => pages[0],
        }
    }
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
    /// When the wheel moved the rows last.
    wheeled_at: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridArea {
    Cards,
    Filters,
}

/// Where a tab is: its page and its box.
pub type Tab = (MenuId, [f32; 4]);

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

impl GridView {
    fn new() -> GridView {
        GridView {
            index: 0,
            scroll_y: Tween::new(0.0),
            area: GridArea::Cards,
            filter_focus: 0,
            dropdown: None,
            pending_down: false,
        }
    }
}

/// A section's catalogue put aside for a genre opened from a card.
#[derive(Debug)]
pub struct KeptGrid {
    /// The section's page in the menu.
    pub page: MenuId,
    section: Section,
    grid: crate::feed::Grid,
    view: GridView,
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
    /// A section of the menu, or its sign on the rail.
    Menu(Group),
    /// A page in the focused section's list.
    Sub(usize),
    /// A tab at the top of the page.
    Tab(MenuId),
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
    pub tabs: Vec<Tab>,
    pub grid_top: f32,
    /// The open list: its box.
    pub dropdown: Option<[f32; 4]>,
    pub logout: Option<[f32; 4]>,
    pub retry: Option<[f32; 4]>,
}

impl Default for Drawn {
    fn default() -> Self {
        let chips = Vec::new();
        Drawn { chips, tabs: Vec::new(), grid_top: GRID_TOP, dropdown: None, logout: None, retry: None }
    }
}

#[derive(Debug)]
pub struct Browse {
    pub area: Area,
    /// The focus is on the tabs at the top of the page.
    pub on_tabs: bool,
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
    pub toast_for: f64,
    /// There is a newer version (src/newest.rs): a dot at the settings.
    pub newer: bool,
    pub drawn: RefCell<Drawn>,
    /// Focus moves and their causes, for the journal of test builds (no
    /// titles: positions only).
    pub focus_events: Vec<String>,
    pub focus: FocusKey,
    pub focus_since: f64,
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
    /// A section was chosen in the menu.
    pub chosen: bool,
    /// The catalogue that a genre of a card has opened: Back from it leads
    /// to the card.
    pub over_card: Option<MenuId>,
    /// For the drawing: the way the focus just went, and a key that led
    /// nowhere (its direction); taken when drawn.
    pub went: std::cell::Cell<(f32, f32)>,
    pub stuck: std::cell::Cell<(f32, f32)>,
    /// While a page on its way out is being drawn: which one.
    pub leaving: std::cell::Cell<Option<MenuId>>,
    /// The tab under the pointer.
    pub tab_hover: Option<MenuId>,
    /// The cards of a grid that give way to those of its new filters, and
    /// their places; the drawing drops them when they are gone.
    pub parting: RefCell<Vec<(Item, (f32, f32))>>,
}

impl Browse {
    pub fn new(now_unix: i64, lang: Lang) -> Browse {
        let feed = Feed::new(now_unix, true);
        let n = feed.rows.len();
        Browse {
            area: Area::Content,
            on_tabs: false,
            menu: Menu { selected: MenuId::Home, focus: Group::Home, sub: None, hover: None },
            home: Home {
                pending_right: false,
                row: 0,
                col: 0,
                memory: vec![0; n],
                scroll_y: Tween::new(0.0),
                scroll_x: vec![Tween::new(0.0); n],
                wheeled_at: f64::NEG_INFINITY,
            },
            grids: Section::ALL.iter().map(|_| GridView::new()).collect(),
            feed,
            profile: Profile::default(),
            lang,
            year: crate::kinopub::year_of(now_unix),
            pointer_active: false,
            pointer_pos: None,
            pointer_anchor: None,
            view: (1920.0, 1080.0),
            toast: None,
            toast_for: TOAST_SECONDS,
            newer: false,
            drawn: RefCell::new(Drawn::default()),
            focus_events: Vec::new(),
            focus: FocusKey::Home(0, 0),
            focus_since: 0.0,
            retry_at: f64::INFINITY,
            wants_user: false,
            last_shown: Vec::new(),
            pages: Pages::default(),
            pinned: false,
            chosen: false,
            over_card: None,
            went: std::cell::Cell::default(),
            stuck: std::cell::Cell::default(),
            leaving: std::cell::Cell::default(),
            parting: RefCell::default(),
            tab_hover: None,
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

    /// The page being drawn: the selected one, or the one before it on its
    /// way out.
    pub fn page_drawn(&self) -> MenuId {
        self.leaving.get().unwrap_or(self.menu.selected)
    }

    pub fn grid(&self) -> Option<&GridView> {
        let section = self.page_drawn().section()?;
        self.grids.get(section.index())
    }

    pub fn grid_data(&self) -> Option<&feed::Grid> {
        let section = self.page_drawn().section()?;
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
            MenuId::Home => {
                self.feed.want_home();
                // The text beside the picture, once the focus has come to
                // rest on a title that has none yet.
                if now - self.focus_since > STORY_AFTER
                    && let Some(id) = self.focused_item().map(|i| i.id)
                {
                    self.feed.want_story(id);
                }
            }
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
        let offline = self.feed.details_missed()
            || self.feed.rows.iter().any(|r| r.failed.is_some())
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
            // The row in focus glides from where it stood to its place.
            let row = self.home.row;
            if let Some(y) = self.top_in(&self.last_shown, row) {
                let moved = self.top_in(&shown, row).unwrap_or(y) - y;
                self.home.scroll_y.snap(self.home.scroll_y.value(now) + moved);
            }
            self.last_shown = shown;
            let y = self.rows_scroll_for(row);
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
        if self.area != Area::Content || self.on_tabs {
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
            self.focus = key;
            self.focus_since = now;
        }
    }

    /// Where the focus is, for the journal: positions on screen, no titles.
    pub fn focus_text(&self) -> String {
        if self.area == Area::Menu {
            return match self.menu.sub {
                Some(i) => format!("menu {:?} page {i}", self.menu.focus).to_lowercase(),
                None => format!("menu {:?}", self.menu.focus).to_lowercase(),
            };
        }
        if self.on_tabs {
            return format!("tab {}", self.menu.selected.name());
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
    pub fn row_slot(&self, row: usize) -> usize {
        self.feed.rows[..row.min(self.feed.rows.len())].iter().filter(|r| r.shown()).count()
    }

    pub fn row_len(&self, row: usize) -> usize {
        self.feed.rows.get(row).map_or(0, |r| r.card_count())
    }

    /// The width a row scrolls by at most in one glide.
    pub fn shelf_width(&self) -> f32 {
        self.view.0 - ROW_LEFT
    }

    /// The last card ends at the right margin.
    pub fn row_max_scroll(&self, row: usize) -> f32 {
        let width = self.row_len(row) as f32 * CARD_STEP - (CARD_STEP - ROW_CARD.poster_w);
        (width - (self.view.0 - ROW_LEFT - ROW_RIGHT_MARGIN)).max(0.0)
    }

    /// Scroll offset with the focus on card `col` of `row`: the focus runs
    /// over the first cards, then the row runs under it.
    pub fn row_scroll_for(&self, row: usize, col: usize) -> f32 {
        ((col as f32 - SLOT_COL as f32) * CARD_STEP).clamp(0.0, self.row_max_scroll(row))
    }

    /// The titles of a row have their story told above it: of all rows but
    /// «Continue watching».
    pub fn tells(&self, row: usize) -> bool {
        self.feed.rows.get(row).is_some_and(|r| r.source != crate::feed::Source::Watching)
    }

    fn top_of(&self, row: usize) -> f32 {
        if self.tells(row) { STORY_TOP } else { PLAIN_TOP }
    }

    /// Where the first row stands with nothing scrolled.
    fn rows_start(&self) -> f32 {
        self.feed.rows.iter().position(|r| r.shown()).map_or(STORY_TOP, |r| self.top_of(r))
    }

    /// Where a row stands with nothing scrolled, had these rows been shown.
    fn top_in(&self, shown: &[usize], row: usize) -> Option<f32> {
        let at = shown.iter().position(|&r| r == row)?;
        Some(self.top_of(shown[0]) + at as f32 * ROW_PITCH)
    }

    /// The scroll with `row` in its place.
    pub fn rows_scroll_for(&self, row: usize) -> f32 {
        self.rows_start() + self.row_slot(row) as f32 * ROW_PITCH - self.top_of(row)
    }

    /// The focused title's story is told now. Not while the pointer is on
    /// the second row and the first still stands above it.
    pub fn story_on(&self) -> bool {
        let first_gone =
            self.rows_start() == STORY_TOP || self.home.scroll_y.target() > (PLAIN_TOP + ROW_PITCH - STORY_TOP) / 2.0;
        self.tells(self.home.row) && first_gone
    }

    /// Where the rows begin to be seen.
    pub fn rows_edge(&self) -> f32 {
        if self.story_on() { STORY_TOP - ROWS_EDGE } else { PLAIN_TOP - ROWS_EDGE }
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
        self.rows_start() + self.row_slot(row) as f32 * ROW_PITCH - self.home.scroll_y.value(now).round()
    }

    /// Top of a row once the rows have stopped.
    pub fn row_y_target(&self, row: usize) -> f32 {
        self.rows_start() + self.row_slot(row) as f32 * ROW_PITCH - self.home.scroll_y.target().round()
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
        self.view.1 - self.grid_top()
    }

    pub fn grid_pitch(&self) -> (f32, f32) {
        let (_, card) = self.grid_layout();
        (card.poster_w + GRID_GAP, card.height() + GRID_ROW_GAP)
    }

    /// Cards in the grid: the items, or two rows of empty cards while the
    /// first page loads.
    pub fn grid_cards(&self, section: Section) -> usize {
        let data = &self.feed.grids[section.index()];
        if data.loading && data.items.is_empty() { self.grid_layout().0 * 2 } else { data.items.len() }
    }

    pub fn grid_max_scroll(&self, section: Section) -> f32 {
        self.grid_scroll_at(section, usize::MAX >> 20)
    }

    /// The focused row stands below the filters; the last one, once all are
    /// there, ends at the bottom of the screen.
    pub fn grid_scroll_for(&self, section: Section) -> f32 {
        self.grid_scroll_at(section, self.grids[section.index()].index / self.grid_layout().0)
    }

    fn grid_scroll_at(&self, section: Section, row: usize) -> f32 {
        let (columns, _) = self.grid_layout();
        let pitch = self.grid_pitch().1;
        let rows = self.grid_cards(section).div_ceil(columns);
        let more = self.feed.grids[section.index()].has_more;
        let at = row.min(rows.saturating_sub(1)) as f32 * pitch;
        let whole = rows as f32 * pitch - GRID_ROW_GAP + GRID_END + if more { pitch } else { 0.0 };
        scroll_for(at, whole, self.view.1 - self.grid_top())
    }

    /// Top left of grid cell `i` on screen.
    pub fn grid_cell(&self, view: &GridView, i: usize, now: f64) -> (f32, f32) {
        let (columns, _) = self.grid_layout();
        let (px, py) = self.grid_pitch();
        let x = theme::LEFT + (i % columns) as f32 * px;
        let y = self.grid_top() + (i / columns) as f32 * py - view.scroll_y.value(now).round();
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
    pub fn current_option(&self, section: Section, kind: FilterKind) -> usize {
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
        self.grids[section.index()].dropdown = None;
        if filters == self.feed.grids[section.index()].filters {
            return;
        }
        *self.parting.borrow_mut() = self.cards_in_sight(section, now);
        let view = &mut self.grids[section.index()];
        view.index = 0;
        view.scroll_y.snap(0.0);
        view.area = GridArea::Cards;
        self.feed.grids[section.index()].set_filters(filters);
        self.feed.want_grid(section);
        self.note_focus(now);
    }

    fn cards_in_sight(&self, section: Section, now: f64) -> Vec<(Item, (f32, f32))> {
        let (view, pitch) = (&self.grids[section.index()], self.grid_pitch().1);
        let items = self.feed.grids[section.index()].items.iter().enumerate();
        let placed = items.map(|(i, item)| (item, self.grid_cell(view, i, now)));
        let seen = placed.filter(|(_, (_, y))| y + pitch > self.grid_top() && *y < self.view.1);
        seen.map(|(item, place)| (item.clone(), place)).collect()
    }

    /// Visible options of the open list.
    pub fn dropdown_rows(&self) -> usize {
        ((self.view.1 - PANEL_TOP) / OPTION_H).floor() as usize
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
        self.tab_hover = None;
        let before = self.focus_text();
        let outcome = match self.area {
            Area::Menu => self.press_menu(b, now),
            Area::Content
                if b == Button::Back
                    && self.over_card == Some(self.menu.selected)
                    && self.grid().is_none_or(|g| g.dropdown.is_none()) =>
            {
                Outcome::Page(PageOut::Back)
            }
            Area::Content if self.on_tabs => self.press_tabs(b, now),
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
        let way = match b {
            Button::Left => (-1.0, 0.0),
            Button::Right => (1.0, 0.0),
            Button::Up => (0.0, -1.0),
            Button::Down => (0.0, 1.0),
            _ => (0.0, 0.0),
        };
        // Pages of their own answer their keys themselves.
        let own = Pages::handles(self.menu.selected) && self.area == Area::Content && !self.on_tabs;
        if way != (0.0, 0.0) && !own {
            if self.focus_text() == before { self.stuck.set(way) } else { self.went.set(way) }
        }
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
            PageOut::Tabs => {
                self.enter_tabs(now);
                Outcome::None
            }
            PageOut::Toast(text) => {
                self.show_toast(&text, now);
                Outcome::None
            }
            other => Outcome::Page(other),
        }
    }

    /// Moves the focus to the menu, on the section that is open.
    pub fn open_menu(&mut self, now: f64) {
        self.area = Area::Menu;
        self.menu.focus = self.menu.selected.group();
        self.menu.sub = None;
        self.note_focus(now);
    }

    fn press_menu(&mut self, b: Button, now: f64) -> Outcome {
        let at = self.menu.focus.index();
        let pages = self.menu.focus.pages().len();
        match (b, self.menu.sub) {
            (Button::Up, Some(i)) => self.menu.sub = Some(i.saturating_sub(1)),
            (Button::Down, Some(i)) => self.menu.sub = Some((i + 1).min(pages - 1)),
            (Button::Left | Button::Back, Some(_)) => self.menu.sub = None,
            (Button::Up, None) => self.menu.focus = Group::ALL[at.saturating_sub(1)],
            (Button::Down, None) => self.menu.focus = Group::ALL[(at + 1).min(Group::ALL.len() - 1)],
            (Button::Right, None) if pages > 1 => {
                // The list opens on the page shown, else on its first.
                let selected = self.menu.selected;
                self.menu.sub = Some(self.menu.focus.pages().iter().position(|&m| m == selected).unwrap_or(0));
            }
            // On to the right is the page that was left, as it was.
            (Button::Right, _) => {
                self.menu.sub = None;
                self.area = Area::Content;
            }
            (Button::Ok, _) => self.select(self.menu.target(), now),
            (Button::Back, None) => return Outcome::BackFromMenu,
            _ => {}
        }
        Outcome::None
    }

    /// The focus goes to the tabs, on the page that is open.
    fn enter_tabs(&mut self, now: f64) {
        if self.menu.selected.group().tabbed() {
            self.on_tabs = true;
            self.note_focus(now);
        }
    }

    /// The tabs: a step to a neighbour opens its page at once.
    fn press_tabs(&mut self, b: Button, now: f64) -> Outcome {
        let pages = self.menu.selected.group().pages();
        let at = pages.iter().position(|&m| m == self.menu.selected).unwrap_or(0);
        match b {
            Button::Left if at == 0 => self.open_menu(now),
            Button::Left => self.show_tab(pages[at - 1], now),
            Button::Right if at + 1 < pages.len() => self.show_tab(pages[at + 1], now),
            Button::Down | Button::Ok => {
                self.on_tabs = false;
                self.note_focus(now);
            }
            Button::Back => self.open_menu(now),
            _ => {}
        }
        Outcome::None
    }

    fn show_tab(&mut self, page: MenuId, now: f64) {
        self.select(page, now);
        self.on_tabs = true;
        self.note_focus(now);
    }

    /// Opens a section from the menu: the focus goes to its content. The
    /// home screen and the grids keep their position when left and reopened.
    pub fn select(&mut self, id: MenuId, now: f64) {
        // A page chosen from another section starts afresh, as the web
        // app's screen mounts again; chosen again, it stays as it is. The
        // tabs of the history are one page.
        let history = |m: MenuId| m.group() == Group::History;
        let fresh = self.menu.selected != id && !(history(self.menu.selected) && history(id));
        self.chosen = true;
        self.menu.selected = id;
        self.menu.focus = id.group();
        self.menu.sub = None;
        self.area = Area::Content;
        self.on_tabs = false;
        if fresh && let Some(section) = id.section() {
            // Where it was left, but on its cards, not on a filter.
            self.grids[section.index()].area = GridArea::Cards;
        }
        if id == MenuId::Profile && self.profile.user.is_none() && !self.profile.failed {
            self.profile.requested = false;
        }
        if Pages::handles(id) {
            self.pages.opened(id, fresh, self.lang, now);
        }
        self.note_focus(now);
    }

    /// The catalogue of `page` with one genre, from its start, in place of
    /// what was there, which is returned.
    pub fn open_genre(&mut self, page: MenuId, genre: u64, now: f64) -> Option<KeptGrid> {
        let section = page.section()?;
        let i = section.index();
        let mut grid = crate::feed::Grid::new(section);
        grid.version = self.feed.grids[i].version + 1;
        grid.filters.genre = Some(genre);
        let grid = std::mem::replace(&mut self.feed.grids[i], grid);
        let view = std::mem::replace(&mut self.grids[i], GridView::new());
        self.parting.borrow_mut().clear();
        self.select(page, now);
        // Not in the menu: the cards wait for Back.
        self.chosen = false;
        Some(KeptGrid { page, section, grid, view })
    }

    /// The catalogue as it was before [`Browse::open_genre`].
    pub fn put_back(&mut self, kept: KeptGrid) {
        let i = kept.section.index();
        let mut grid = kept.grid;
        // Answers on their way for either are not for it any more: what it
        // still waited for is asked for again.
        grid.version = self.feed.grids[i].version + 1;
        grid.requested &= !grid.loading;
        grid.loading_more = false;
        self.feed.grids[i] = grid;
        self.grids[i] = GridView { pending_down: false, dropdown: None, ..kept.view };
        self.parting.borrow_mut().clear();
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
                } else {
                    self.home.scroll_x[self.home.row].bump(EDGE_PUSH, now);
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
                } else {
                    let down = matches!(b, Button::Down | Button::ChannelDown);
                    self.home.scroll_y.bump(if down { EDGE_PUSH } else { -EDGE_PUSH }, now);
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

    /// The card of another row that Up or Down leads to.
    fn col_beside(&self, row: usize) -> usize {
        let x = self.card_x_target(self.home.row, self.home.col);
        let away = |col: usize| (self.card_x_target(row, col) - x).abs();
        (0..self.row_len(row)).min_by(|&a, &b| away(a).total_cmp(&away(b))).unwrap_or(0)
    }

    /// The titles one key away from the focused one on the home screen, and
    /// the one after the next, each with whether its story is told there:
    /// their pictures are fetched ahead.
    pub fn home_neighbours(&self) -> Vec<(bool, &Item)> {
        let (row, col) = (self.home.row, self.home.col);
        let shown = self.shown_rows();
        let at = shown.iter().position(|&r| r == row).unwrap_or(0);
        let mut near = vec![(row, Some(col + 1)), (row, Some(col + 2)), (row, col.checked_sub(1))];
        for r in [shown.get(at + 1), at.checked_sub(1).and_then(|i| shown.get(i))].into_iter().flatten() {
            near.push((*r, Some(self.col_beside(*r))));
        }
        near.into_iter().filter_map(|(r, c)| Some((self.tells(r), self.feed.rows.get(r)?.items.get(c?)?))).collect()
    }

    /// Up or Down: the card of `row` nearest on screen to the focused one.
    /// When only keys were used, that is the card the row remembers (both sit
    /// in the slot); after the pointer, it is the card below or above.
    fn change_row(&mut self, row: usize, now: f64) {
        let col = self.col_beside(row);
        let cx = self.card_x_target(row, col);
        let right_limit = self.view.0 - ROW_RIGHT_MARGIN - ROW_CARD.poster_w;
        if cx < ROW_LEFT {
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
        let right_limit = self.view.0 - ROW_RIGHT_MARGIN - ROW_CARD.poster_w;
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
                // (nothing to go to)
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
            // The last row is shorter: Down goes to its last card.
            Button::Down if index / columns < (count - 1) / columns => count - 1,
            Button::Down => {
                self.grids[s].scroll_y.bump(EDGE_PUSH, now);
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
            Button::Up => self.enter_tabs(now),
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
        let count = self.options(section, kind).len();
        let first = crate::browse_ui::panel_first(self.view.1, focus, count, focus.saturating_sub(4));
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
            Button::Back | Button::Left => {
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
        d.first = crate::browse_ui::panel_first(self.view.1, d.focus, count, d.first);
        self.grids[s].dropdown = Some(d);
    }

    pub fn focus_grid(&mut self, index: usize, now: f64, scroll: bool) {
        let Some(section) = self.menu.selected.section() else { return };
        let i = section.index();
        self.grids[i].index = index;
        self.grids[i].area = GridArea::Cards;
        if scroll {
            let target = self.grid_scroll_for(section);
            let view = self.grid_view_h();
            self.grids[i].scroll_y.scroll_to(target, now, view);
        }
        self.note_focus(now);
    }

    // ---------- Pointer ----------

    /// What is under a point (base units) at the current scroll positions.
    pub fn hit(&self, x: f32, y: f32, now: f64) -> Option<Target> {
        let open = self.menu_open() || self.pinned;
        if x < self.menu_width() {
            if self.menu_open() && x >= SUB_X - 24.0 - self.menu_shift() {
                let top = self.menu.focus.sub_top(self.view.1);
                let i = ((y - top) / SUB_STEP).floor();
                let pages = self.menu.focus.pages().len();
                return (pages > 1 && i >= 0.0 && i < pages as f32 && x < SUB_X + SUB_W - self.menu_shift())
                    .then_some(Target::Sub(i as usize));
            }
            let (spread, half) = if open { (1.0, MENU_ITEM_H / 2.0) } else { (0.0, RAIL_STEP / 2.0) };
            return Group::ALL.into_iter().find(|g| (y - g.mid(spread)).abs() < half).map(Target::Menu);
        }
        if self.menu_open() {
            // The page beside the open menu waits; a click there closes it.
            return None;
        }
        let inside = |r: &[f32; 4]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
        {
            let drawn = self.drawn.borrow();
            if let Some(r) = drawn.retry.filter(|r| inside(r)) {
                let _ = r;
                return Some(Target::Retry);
            }
            if let Some((page, _)) = drawn.tabs.iter().find(|(_, r)| inside(r)) {
                return Some(Target::Tab(*page));
            }
        }
        match self.menu.selected {
            MenuId::Home => {
                if y < self.rows_edge() + ROWS_EDGE {
                    return None;
                }
                // Where the rows come to: those that run by under the
                // pointer do not take the focus.
                let row = self.shown_rows().into_iter().find(|&r| {
                    let top = self.row_y_target(r) + ROW_CARDS_Y;
                    y >= top && y < top + ROW_CARD.height()
                })?;
                let sx = self.home.scroll_x[row].value(now).round();
                let offset = x - ROW_LEFT + sx;
                if offset < 0.0 {
                    return None;
                }
                let col = (offset / CARD_STEP) as usize;
                (offset - col as f32 * CARD_STEP < ROW_CARD.poster_w && col < self.row_len(row))
                    .then_some(Target::HomeCard(row, col))
            }
            MenuId::Profile => {
                let drawn = self.drawn.borrow();
                drawn.logout.filter(|r| inside(r)).map(|_| Target::Logout)
            }
            m if m.section().is_some() => {
                let view = self.grid()?;
                let drawn = self.drawn.borrow();
                if let (Some(d), Some(r)) = (&view.dropdown, drawn.dropdown) {
                    // The panel is over the page: nothing else answers.
                    let i = d.first + ((y - r[1]).max(0.0) / OPTION_H) as usize;
                    let count = m.section().map_or(0, |s| self.options(s, d.kind).len());
                    return (inside(&r) && i < count).then_some(Target::DropdownOption(i));
                }
                if let Some(i) = drawn.chips.iter().position(inside) {
                    return Some(Target::Chip(i));
                }
                drop(drawn);
                let top = self.grid_top();
                if y < top - 10.0 {
                    return None;
                }
                let (columns, card) = self.grid_layout();
                let (px, py) = self.grid_pitch();
                let gx = x - theme::LEFT;
                let gy = y - top + view.scroll_y.value(now).round();
                if gx < 0.0 || gy < 0.0 {
                    return None;
                }
                let (col, row) = ((gx / px) as usize, (gy / py) as usize);
                let inside = gx - (col as f32) * px < card.poster_w && gy - (row as f32) * py < card.height();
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
        let beside = target.is_none() && x >= self.menu_width() && !self.menu_open();
        if beside && Pages::handles(page) && self.pages.pointer(page, x, y) {
            self.menu.hover = None;
            self.tab_hover = None;
            self.area = Area::Content;
            self.on_tabs = false;
            let after = self.focus_text();
            if after != before {
                self.focus_events.push(format!("{after} ← pointer"));
            }
            return;
        }
        self.menu.hover = match target {
            Some(Target::Menu(g)) => Some(g),
            _ => None,
        };
        self.tab_hover = match target {
            Some(Target::Tab(page)) => Some(page),
            _ => None,
        };
        if matches!(target, Some(Target::HomeCard(..) | Target::GridCard(_) | Target::Chip(_))) {
            self.on_tabs = false;
        }
        match target {
            // In the open menu the focus goes with the pointer.
            Some(Target::Menu(g)) if self.menu_open() && (g != self.menu.focus || self.menu.sub.is_some()) => {
                self.menu.focus = g;
                self.menu.sub = None;
            }
            Some(Target::Sub(i)) => self.menu.sub = Some(i),
            Some(Target::HomeCard(row, col))
                if (row, col) != (self.home.row, self.home.col) || self.area != Area::Content =>
            {
                self.area = Area::Content;
                self.focus_home(row, col, now, false);
            }
            Some(Target::GridCard(i))
                if self.grid().is_some_and(|g| g.index != i || g.area != GridArea::Cards)
                    || self.area != Area::Content =>
            {
                self.area = Area::Content;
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
        if target.is_none() && self.menu_open() {
            if x >= self.menu_width() {
                self.area = Area::Content;
            }
            self.note_move(&before, "click beside the menu", now);
            return Outcome::None;
        }
        if target.is_none() && Pages::handles(page) && x >= self.menu_width() {
            let outcome = if let Some(key) = self.pages.key_at(x, y) {
                // A colour key's hint: the click presses the key.
                let out = self.pages.press(page, key, self.view, self.lang, now);
                self.page_outcome(out, now)
            } else if self.pages.pointer(page, x, y) {
                self.area = Area::Content;
                self.on_tabs = false;
                let out = self.pages.press(page, Button::Ok, self.view, self.lang, now);
                self.page_outcome(out, now)
            } else if self.pages.beside(page, x, y, self.view.0) {
                // Beside an open list or dialog: it closes.
                let out = self.pages.press(page, Button::Back, self.view, self.lang, now);
                self.page_outcome(out, now)
            } else {
                Outcome::None
            };
            self.note_move(&before, "click", now);
            return outcome;
        }
        let outcome = match target {
            Some(Target::Menu(g)) => {
                self.menu.focus = g;
                self.menu.sub = None;
                self.select(self.menu.target(), now);
                Outcome::None
            }
            Some(Target::Sub(i)) => {
                self.menu.sub = Some(i);
                self.select(self.menu.target(), now);
                Outcome::None
            }
            Some(Target::Tab(page)) => {
                self.select(page, now);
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
        if x < self.menu_width() || self.menu_open() {
            return;
        }
        match self.menu.selected {
            MenuId::Home => {
                if now - self.home.wheeled_at >= WHEEL_PAUSE {
                    self.home.wheeled_at = now;
                    self.wheel_home(notches < 0, now);
                }
            }
            m if Pages::handles(m) => self.pages.wheel(m, notches, self.view, now),
            m => {
                let Some(section) = m.section() else { return };
                let s = section.index();
                if let Some(d) = self.grids[s].dropdown.clone() {
                    let count = self.options(section, d.kind).len();
                    let rows = self.dropdown_rows();
                    let last = (count + 1).saturating_sub(rows) as i64;
                    let first = (d.first as i64 - notches as i64).clamp(0, last) as usize;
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

    /// The home screen goes a row on: every row has its place on it. The
    /// focus goes with it, to the card under the pointer or nearest to it.
    fn wheel_home(&mut self, down: bool, now: f64) {
        let shown = self.shown_rows();
        // The row that stands in its place; the pointer may have taken the
        // focus to the one below.
        let at = self.home.scroll_y.target();
        let away = |i: &usize| (self.rows_scroll_for(shown[*i]) - at).abs();
        let Some(here) = (0..shown.len()).min_by(|a, b| away(a).total_cmp(&away(b))) else { return };
        let next = if down { Some(here + 1) } else { here.checked_sub(1) };
        let Some(&row) = next.and_then(|i| shown.get(i)) else {
            self.home.scroll_y.bump(if down { EDGE_PUSH } else { -EDGE_PUSH }, now);
            return;
        };
        let Some((x, _)) = self.pointer_pos.filter(|_| self.pointer_active) else {
            self.change_row(row, now);
            return;
        };
        let away = |col: usize| (self.card_x_target(row, col) + ROW_CARD.poster_w / 2.0 - x).abs();
        let col = (0..self.row_len(row)).min_by(|&a, &b| away(a).total_cmp(&away(b))).unwrap_or(0);
        self.set_home_focus(row, col, None, now);
    }

    /// Something is moving on screen (scenario tests wait for it to stop).
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn animating(&self, now: f64) -> bool {
        self.home.scroll_y.moving(now)
            || self.home.scroll_x.iter().any(|t| t.moving(now))
            || self.grids.iter().any(|g| g.scroll_y.moving(now))
            || self.toast.as_ref().is_some_and(|(_, t)| now - t < self.toast_for)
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
        match self.menu_open() {
            true if self.menu.focus.tabbed() => SUB_X + SUB_W - self.menu_shift(),
            true => MENU_W_OPEN - self.menu_shift(),
            false => MENU_W,
        }
    }

    /// How far right the content stands because the menu is kept open.
    fn menu_shift(&self) -> f32 {
        if self.pinned { MENU_W_OPEN - MENU_W } else { 0.0 }
    }

    pub fn show_toast(&mut self, text: &str, now: f64) {
        (self.toast, self.toast_for) = (Some((text.to_owned(), now)), TOAST_SECONDS);
    }

    pub fn show_long_toast(&mut self, text: &str, now: f64) {
        (self.toast, self.toast_for) = (Some((text.to_owned(), now)), LONG_TOAST);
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
    fn everything_starts_at_one_left_edge() {
        let b = browse();
        // A row: posters 224 wide, 30 apart, seven of them whole.
        assert_eq!((b.card_x(0, 0, 0.0), b.card_x(0, 1, 0.0)), (144.0, 398.0));
        assert!(b.card_x(0, 6, 0.0) + ROW_CARD.poster_w <= 1920.0 - 20.0);
        // «Continue watching» stands at the top, and the next row is on the
        // screen whole, with the names of its titles.
        assert_eq!(b.row_y(0, 0.0), PLAIN_TOP);
        let next = b.row_y(1, 0.0) + ROW_CARDS_Y;
        assert!(next > PLAIN_TOP + ROW_CARDS_Y + ROW_CARD.height(), "{next}");
        assert!(next + ROW_CARD.height() <= 1080.0, "{next}");
        // Further down a story is told above the row in focus, and the
        // posters of the next one are seen.
        let mut b = b;
        b.focus_home(1, 0, 0.0, true);
        assert_eq!(b.row_y(1, 9.0), STORY_TOP);
        assert!(b.row_y(2, 9.0) + ROW_CARDS_Y + 150.0 <= 1080.0);
        // A grid on 1920: six columns from the same edge to the margin.
        let (columns, card) = b.grid_layout();
        assert_eq!((columns, card.poster_w, card.poster_h), (6, 254.0, 381.0));
        let grid = &b.grids[0];
        assert_eq!(b.grid_cell(grid, 0, 0.0), (144.0, 222.0));
        let right = b.grid_cell(grid, 5, 0.0).0 + card.poster_w;
        assert!((right - (1920.0 - theme::RIGHT)).abs() < 3.0, "{right}");
        assert_eq!(b.grid_cell(grid, 6, 0.0).1, 222.0 + b.grid_pitch().1);
        assert_eq!(MenuId::Movies.label(Lang::Ru), "Фильмы");
        assert_eq!(MenuId::Movies.label(Lang::Uk), "Фільми");
    }

    #[test]
    fn a_click_beside_an_open_list_closes_it() {
        let mut b = browse();
        b.select(MenuId::Search, 0.0);
        b.pointer_active = true;
        b.pages.search.dropdown = Some(1);
        b.click(1700.0, 900.0, 1.0);
        assert_eq!(b.pages.search.dropdown, Some(1), "below its lines nothing happens");
        b.click(700.0, 100.0, 2.0);
        assert_eq!(b.pages.search.dropdown, None);
        assert_eq!(b.area, Area::Content);
        b.select(MenuId::Settings, 3.0);
        b.pages.settings.dropdown = Some((crate::settings_page::Row::Quality, 0));
        b.click(700.0, 600.0, 4.0);
        assert_eq!(b.pages.settings.dropdown, None);
    }

    #[test]
    fn every_page_is_in_one_section_of_the_menu() {
        for m in MenuId::ALL {
            let homes = Group::ALL.iter().filter(|g| g.pages().contains(&m)).count();
            assert_eq!(homes, 1, "{}", m.name());
        }
        // Lists of pages stay on the screen, and signs go down in order.
        for pair in Group::ALL.windows(2) {
            for open in [0.0, 1.0] {
                assert!(pair[0].mid(open) + 80.0 < pair[1].mid(open), "{pair:?}");
            }
        }
        for g in Group::ALL {
            let bottom = g.sub_top(1080.0) + g.pages().len() as f32 * SUB_STEP;
            assert!(g.sub_top(1080.0) > 0.0 && bottom <= 1080.0, "{g:?}");
        }
    }

    #[test]
    fn a_row_stands_until_the_fourth_poster_and_then_runs_under_the_focus() {
        let mut b = browse();
        let row = 1;
        b.focus_home(row, 0, 0.0, true);
        for col in 1..10 {
            b.press(Button::Right, 30.0 + col as f64);
            assert_eq!(b.home.col, col);
            let x = b.card_x(row, col, 31.0 + col as f64);
            assert_eq!(x, if col < SLOT_COL { 144.0 + col as f32 * CARD_STEP } else { SLOT_X }, "col {col}");
        }
        // The posters before it stay in sight.
        assert_eq!(b.card_x(row, 6, 100.0), ROW_LEFT);
        // The last one is whole at the right margin, and Right stops there.
        let last = b.feed.rows[row].items.len() - 1;
        b.focus_home(row, last, 200.0, true);
        let right = b.card_x(row, last, 201.0) + ROW_CARD.poster_w;
        assert!(right <= 1920.0 - ROW_RIGHT_MARGIN + 1.0 && right > 1500.0, "{right}");
        b.stuck.take();
        b.press(Button::Right, 202.0);
        assert_eq!((b.home.col, b.stuck.get()), (last, (1.0, 0.0)), "the frame answers a key that leads nowhere");
    }

    #[test]
    fn rows_remember_their_place_and_the_focus_goes_straight_down() {
        let mut b = browse();
        for _ in 0..5 {
            b.press(Button::Right, 1.0);
        }
        let x = b.card_x_target(0, 5);
        b.press(Button::Down, 2.0);
        // This row of eight ends one step after the slot.
        assert_eq!((b.home.row, b.home.col), (1, 4), "the poster below the one that had the focus");
        assert!((b.card_x_target(1, 4) - x).abs() < CARD_STEP / 2.0);
        b.press(Button::Right, 3.0);
        b.press(Button::Up, 4.0);
        assert_eq!((b.home.row, b.home.col), (0, 6), "the first row stands where it was left");
        b.press(Button::Down, 5.0);
        assert_eq!((b.home.row, b.home.col), (1, 5));
        // «Continue watching» stands at the top, every other row below the
        // story of its title.
        for row in 0..b.feed.rows.len() {
            b.focus_home(row, 0, 10.0, true);
            let y = if row == 0 { PLAIN_TOP } else { STORY_TOP };
            assert_eq!((b.row_y(row, 20.0), b.story_on()), (y, row > 0));
        }
    }

    #[test]
    fn keys_go_on_from_where_the_pointer_left_the_focus() {
        let mut b = browse();
        // The pointer rests on the fifth card of row 1 (no scrolling).
        let (x, y) = (b.card_x(1, 4, 0.0) + 100.0, b.row_y(1, 0.0) + ROW_CARDS_Y + 100.0);
        b.pointer_moved(x - 200.0, y, 0.0);
        b.pointer_moved(x, y, 0.1);
        assert_eq!((b.home.row, b.home.col), (1, 4));
        assert_eq!(b.home.scroll_x[1].target(), 0.0);
        // Down lands on the card below it, not on the next row's first card.
        b.press(Button::Down, 1.0);
        assert_eq!((b.home.row, b.home.col), (2, 4));
        assert_eq!(b.home.scroll_x[2].target(), 0.0, "the card was visible: the row stays");
        // Right moves on without the row jumping.
        b.press(Button::Right, 2.0);
        assert_eq!(b.home.col, 5);
        assert_eq!(b.home.scroll_x[2].target(), 0.0);
        // Near the right edge the row scrolls only as far as needed.
        for i in 0..4 {
            b.press(Button::Right, 3.0 + i as f64);
        }
        let right = 1920.0 - ROW_RIGHT_MARGIN - ROW_CARD.poster_w;
        assert!(b.card_x_target(2, b.home.col) <= right);
        // Left back to the slot, then the row moves under it as usual.
        for i in 0..10 {
            b.press(Button::Left, 10.0 + i as f64);
        }
        assert_eq!(b.home.col, 0);
        assert!(b.focus_events.iter().any(|e| e.starts_with("home row 2 card 4")), "{:?}", b.focus_events);
    }

    #[test]
    fn up_from_a_card_the_edge_cuts_shows_the_card_above_where_it_is() {
        let mut b = browse();
        // The pointer rests on the seventh card of row 1, cut by the right edge.
        let (x, y) = (b.card_x(1, 6, 0.0) + 60.0, b.row_y(1, 0.0) + ROW_CARDS_Y + 100.0);
        b.pointer_moved(x - 200.0, y, 0.0);
        b.pointer_moved(x, y, 0.1);
        assert_eq!((b.home.row, b.home.col), (1, 6));
        let right = 1920.0 - ROW_RIGHT_MARGIN - ROW_CARD.poster_w;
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
        // A real move takes the focus back: the row has gone a card on.
        b.pointer_moved(x - CARD_STEP, y, 1.5);
        assert_eq!((b.home.row, b.home.col), (1, 3));
    }

    #[test]
    fn rows_show_empty_cards_until_they_load_and_empty_rows_vanish() {
        let mut b = Browse::new(1_766_300_000, Lang::Ru);
        b.reconcile(0.0);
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
        // It goes there from where it stood, and its story is told.
        assert_eq!(b.row_y(1, 2.0), PLAIN_TOP + ROW_PITCH);
        assert_eq!((b.row_y(1, 10.0), b.story_on()), (STORY_TOP, true));
    }

    #[test]
    fn the_menu_opens_sections_and_their_pages() {
        let mut b = browse();
        b.press(Button::Left, 1.0);
        assert_eq!(b.area, Area::Menu, "Left from the first card opens the menu");
        assert_eq!(b.menu.focus, Group::Home);
        b.press(Button::Down, 2.0);
        b.press(Button::Down, 2.0);
        assert_eq!((b.menu.focus, b.menu.target()), (Group::History, MenuId::History));
        b.press(Button::Down, 2.1);
        assert_eq!((b.menu.focus, b.menu.target()), (Group::Catalog, MenuId::Movies));
        // Right goes into the list of its pages, Left out of it.
        b.press(Button::Right, 2.2);
        b.press(Button::Down, 2.3);
        assert_eq!((b.menu.sub, b.menu.target()), (Some(1), MenuId::Series));
        b.press(Button::Left, 2.4);
        assert_eq!((b.menu.sub, b.menu.target()), (None, MenuId::Movies));
        b.press(Button::Ok, 3.0);
        assert_eq!((b.menu.selected, b.area), (MenuId::Movies, Area::Content));
        assert_eq!(b.page_name(), "grid");
        assert_eq!(b.press(Button::Back, 4.0), Outcome::None);
        assert_eq!(b.area, Area::Menu, "Back at the top of a grid goes to the menu");
        assert_eq!(b.menu.focus, Group::Catalog);
        assert_eq!(b.press(Button::Back, 5.0), Outcome::BackFromMenu);
        b.open_menu(6.0);
        b.press(Button::Down, 6.1);
        b.press(Button::Down, 6.2);
        assert_eq!(b.menu.focus, Group::Live);
        b.press(Button::Right, 6.3);
        assert_eq!(b.area, Area::Content, "a section of one page: Right goes back to the content");
        // Through the list of pages to the page that was left, unchanged.
        b.open_menu(6.4);
        for button in [Button::Right, Button::Down, Button::Right] {
            b.press(button, 6.5);
        }
        assert_eq!((b.area, b.menu.sub, b.menu.selected), (Area::Content, None, MenuId::Movies));
        b.open_menu(7.0);
        for _ in 0..20 {
            b.press(Button::Down, 8.0);
        }
        assert_eq!(b.menu.focus, Group::Profile);
        b.press(Button::Up, 9.0);
        assert_eq!(b.menu.focus, Group::Settings);
    }

    #[test]
    fn tabs_open_the_neighbour_at_once() {
        let mut b = browse();
        b.select(MenuId::Movies, 0.0);
        b.press(Button::Up, 1.0);
        assert_eq!(b.grid().unwrap().area, GridArea::Filters);
        b.press(Button::Up, 1.1);
        assert!(b.on_tabs);
        b.press(Button::Right, 1.2);
        assert_eq!((b.menu.selected, b.on_tabs), (MenuId::Series, true));
        b.press(Button::Down, 1.3);
        assert!(!b.on_tabs);
        b.press(Button::Up, 1.4);
        b.press(Button::Up, 1.5);
        b.press(Button::Left, 1.6);
        b.press(Button::Left, 1.7);
        assert_eq!((b.menu.selected, b.area), (MenuId::Movies, Area::Menu), "Left from the first tab: the menu");
        // The section opens where it was left.
        b.select(MenuId::Docs, 2.0);
        b.open_menu(2.1);
        assert_eq!(b.menu.target(), MenuId::Docs);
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
        b.select(MenuId::Movies, 1.1);
        b.select(MenuId::Series, 1.2);
        assert_eq!(b.grid().unwrap().area, GridArea::Cards, "opened again: on its cards");
        b.press(Button::Up, 1.3);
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
    fn the_focused_row_of_a_grid_stands_below_the_filters() {
        let mut b = browse();
        b.select(MenuId::Movies, 0.0);
        let (columns, _) = b.grid_layout();
        let y = |b: &Browse, now: f64| b.grid_cell(b.grid().unwrap(), b.grid().unwrap().index, now).1;
        b.press(Button::Down, 1.0);
        assert_eq!(y(&b, 5.0), GRID_TOP);
        b.press(Button::Up, 6.0);
        assert_eq!((y(&b, 9.0), b.grid().unwrap().scroll_y.target()), (GRID_TOP, 0.0));
        // A long jump comes in from a screen before the place, in the same
        // time as a short one.
        b.focus_grid(columns * 20, 10.0, true);
        let far = y(&b, 10.0) - GRID_TOP;
        assert!(far > 100.0 && far < 1080.0, "{far}");
        // The last row ends above the bottom of the screen.
        let count = b.grid_data().unwrap().items.len();
        b.focus_grid(count - 1, 20.0, true);
        let end = y(&b, 30.0) + b.grid_layout().1.height();
        assert!((end - (1080.0 - GRID_END)).abs() < 1.0, "{end}");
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
        assert_eq!(b.hit(b.card_x(0, 1, 3.0) + 250.0, y, 3.0), None, "between two posters");
        assert_eq!(b.hit(x, b.row_y(0, 3.0) + 10.0, 3.0), None);
        // A click opens the card under the pointer once the pointer leads.
        let (x, y) = (b.card_x(1, 0, 3.0) + 10.0, b.row_y(1, 3.0) + ROW_CARDS_Y + 10.0);
        b.pointer_moved(x, y, 3.0);
        let id = b.feed.rows[1].items[0].id;
        assert_eq!(b.click(x, y, 3.0), Outcome::Open(id));
        assert_eq!((b.home.row, b.home.col), (1, 0));
        b.pointer_moved(60.0, Group::Catalog.mid(0.0), 4.0);
        assert_eq!(b.menu.hover, Some(Group::Catalog));
        assert_eq!(b.area, Area::Content, "hovering the rail does not open the menu");
        b.click(60.0, Group::Catalog.mid(0.0), 5.0);
        assert_eq!(b.menu.selected, MenuId::Movies);
        assert_eq!(b.hit(60.0, PROFILE_MID, 5.0), Some(Target::Menu(Group::Profile)));
        let grid = b.grid().unwrap();
        let (gx, gy) = b.grid_cell(grid, 7, 5.0);
        assert_eq!(b.hit(gx + 5.0, gy + 5.0, 5.0), Some(Target::GridCard(7)));
    }

    #[test]
    fn the_wheel_goes_by_rows_on_the_home_screen_and_scrolls_a_grid() {
        let mut b = browse();
        b.press(Button::Right, 0.0);
        b.wheel(800.0, -3, 1.0);
        assert_eq!((b.home.row, b.home.col), (1, 1), "a row on, as the key goes");
        assert_eq!(b.row_y(1, 9.0), STORY_TOP);
        b.wheel(800.0, -1, 1.05);
        assert_eq!(b.home.row, 1, "a flick is a few notches");
        b.wheel(800.0, -1, 1.2);
        assert_eq!(b.home.row, 2);
        b.wheel(800.0, 10, 2.0);
        b.wheel(800.0, 1, 3.0);
        b.wheel(800.0, 1, 4.0);
        assert_eq!((b.home.row, b.home.scroll_y.target()), (0, 0.0), "no further than the first");
        b.select(MenuId::Docs, 5.0);
        b.wheel(800.0, -1, 6.0);
        assert_eq!(b.grid().unwrap().scroll_y.target(), 100.0);
        assert_eq!(b.grid().unwrap().index, 0, "the focus stays");
    }

    #[test]
    fn a_story_is_told_where_there_is_room_for_it() {
        let mut b = browse();
        assert!(!b.story_on(), "nothing to tell about what was begun");
        // The pointer on the second row: the first still stands above it.
        let (x, y) = (b.card_x(1, 2, 0.0) + 100.0, b.row_y(1, 0.0) + ROW_CARDS_Y + 100.0);
        b.pointer_moved(x - 200.0, y, 0.0);
        b.pointer_moved(x, y, 0.1);
        assert_eq!((b.home.row, b.home.col, b.story_on()), (1, 2, false));
        // The wheel brings the row to its place; the card under the pointer
        // there is in focus at once.
        b.wheel(x, -1, 1.0);
        assert_eq!((b.home.row, b.home.col, b.story_on()), (1, 2, true));
        b.hover(x, y, 1.02);
        assert_eq!((b.home.row, b.home.col), (1, 2));
        assert_eq!(b.hit(x, STORY_TOP - 40.0, 9.0), None, "the row above is not there");
        b.wheel(x, 1, 2.0);
        assert_eq!((b.home.row, b.home.col, b.story_on()), (0, 2, false));
        // Without «Continue watching» the first row has its story.
        b.feed.rows[0].hidden = true;
        b.reconcile(3.0);
        assert_eq!((b.home.row, b.row_y(1, 9.0), b.story_on()), (1, STORY_TOP, true));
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
