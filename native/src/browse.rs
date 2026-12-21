//! The browsing screens of stage 1: the side menu, the home rows and the
//! category grids, with the web app's layout (in 1920×1080 base units) and
//! navigation. Independent of SDL and GL so the behaviour can be tested.
//!
//! Navigation follows the web app (src/screens/MainScreen.tsx,
//! src/components/MovieRow.tsx, src/hooks/gridNavigation.ts,
//! src/components/VirtualGrid.tsx, src/app.tsx):
//! - in a row the focused card stays in a fixed slot and the row moves
//!   under it; the first card starts at the row's edge and the last one
//!   reaches the slot too;
//! - every row remembers its column, a new row starts at its first card;
//! - the focused row is centred vertically;
//! - Left from the first column and Back go to the menu, Back in the menu
//!   asks to exit;
//! - the Magic Remote pointer moves the focus only after it has moved since
//!   the last key press, and the content does not scroll to follow it.
//!
//! One difference: the expanded menu is drawn over the content instead of
//! pushing it aside, so rows and grids keep their layout and posters while
//! the menu is open.

use crate::anim::Tween;
use crate::catalog::{self, Item, Row, Section};
use crate::icons::Icon;
use crate::input::Button;

// Side menu (src/styles/sidemenu.css).
pub const MENU_W: f32 = 80.0;
pub const MENU_W_OPEN: f32 = 260.0;
pub const MENU_PAD: f32 = 20.0;
pub const MENU_LIST_TOP: f32 = 84.0;
pub const MENU_ITEM_H: f32 = 64.0;
pub const MENU_ITEM_GAP: f32 = 4.0;
pub const MENU_SEPARATOR: f32 = 21.0;
/// Top of the bottom block (border, padding and the profile item).
pub const MENU_BOTTOM_H: f32 = 81.0;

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

// Category grid (src/styles/category.css, src/hooks/useGridLayout.ts).
pub const GRID_PAD_X: f32 = 24.0;
pub const GRID_TITLE_TOP: f32 = 30.0;
pub const GRID_TOP: f32 = 167.0;
pub const GRID_BOTTOM_PAD: f32 = 30.0;
pub const GRID_GAP: f32 = 32.0;
pub const GRID_CELL_MARGIN: f32 = 16.0;
pub const GRID_FOCUS_PAD: f32 = 24.0;
pub const GRID_MIN_CARD: f32 = 240.0;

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

    pub fn label(self) -> &'static str {
        match self {
            MenuId::Home => "Главная",
            MenuId::Search => "Поиск",
            MenuId::History => "История",
            MenuId::Movies => "Фильмы",
            MenuId::Series => "Сериалы",
            MenuId::Concerts => "Концерты",
            MenuId::ThreeD => "3D",
            MenuId::Docs => "Документальные",
            MenuId::TvShows => "ТВ-шоу",
            MenuId::LiveTv => "Прямой эфир",
            MenuId::Collections => "Подборки",
            MenuId::Bookmarks => "Закладки",
            MenuId::Watching => "Я смотрю",
            MenuId::Settings => "Настройки",
            MenuId::Profile => "Профиль",
        }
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

    /// The stage that brings the screen, for sections not built yet.
    pub fn stage(self) -> u8 {
        match self {
            MenuId::Home | MenuId::Movies | MenuId::Series | MenuId::Concerts => 2,
            MenuId::ThreeD | MenuId::Docs | MenuId::TvShows => 2,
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
    pub rows: Vec<Row>,
    pub row: usize,
    pub col: usize,
    /// Last focused column of every row.
    pub memory: Vec<usize>,
    pub scroll_y: Tween,
    pub scroll_x: Vec<Tween>,
}

#[derive(Debug)]
pub struct Grid {
    pub section: Section,
    pub items: Vec<Item>,
    pub index: usize,
    pub scroll_y: Tween,
}

/// What a key or click asks the app to do beyond moving the focus.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    None,
    /// Back while the menu has the focus: the app asks to exit.
    BackFromMenu,
    /// OK on a card: opens the title (a later stage).
    Open(u64),
}

/// What the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    MenuItem(usize),
    /// Row and column on the home screen.
    HomeCard(usize, usize),
    GridCard(usize),
}

#[derive(Debug)]
pub struct Browse {
    pub area: Area,
    pub menu: Menu,
    pub home: Home,
    pub grids: Vec<Grid>,
    /// The pointer moved since the last key press: hovering moves the focus.
    pub pointer_active: bool,
    /// Base-unit size of the screen.
    pub view: (f32, f32),
    pub toast: Option<(String, f64)>,
}

impl Default for Browse {
    fn default() -> Self {
        Browse::new()
    }
}

impl Browse {
    pub fn new() -> Browse {
        let rows = catalog::home_rows();
        let n = rows.len();
        Browse {
            area: Area::Content,
            menu: Menu { selected: MenuId::Home, focus: 0, scroll: Tween::new(0.0), hover: None },
            home: Home {
                rows,
                row: 0,
                col: 0,
                memory: vec![0; n],
                scroll_y: Tween::new(0.0),
                scroll_x: vec![Tween::new(0.0); n],
            },
            grids: Section::ALL
                .iter()
                .map(|&section| Grid {
                    section,
                    items: catalog::category(section),
                    index: 0,
                    scroll_y: Tween::new(0.0),
                })
                .collect(),
            pointer_active: false,
            view: (1920.0, 1080.0),
            toast: None,
        }
    }

    pub fn grid(&self) -> Option<&Grid> {
        let section = self.menu.selected.section()?;
        self.grids.get(section.index())
    }

    fn grid_mut(&mut self) -> Option<&mut Grid> {
        let section = self.menu.selected.section()?;
        self.grids.get_mut(section.index())
    }

    pub fn menu_open(&self) -> bool {
        self.area == Area::Menu
    }

    pub fn page_name(&self) -> &'static str {
        match self.menu.selected {
            MenuId::Home => "home",
            m if m.section().is_some() => "grid",
            _ => "placeholder",
        }
    }

    // ---------- Home geometry ----------

    /// Client width of a shelf: from its scroll box to the right edge.
    pub fn shelf_width(&self) -> f32 {
        self.view.0 - ROW_CLIP_LEFT
    }

    pub fn row_max_scroll(&self, row: usize) -> f32 {
        let n = self.home.rows.get(row).map_or(0, |r| r.items.len()) as f32;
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
        let total = ROWS_TOP + self.home.rows.len() as f32 * ROW_PITCH - 12.0 + ROWS_TOP;
        (total - self.view.1).max(0.0)
    }

    /// Scroll that centres `row` vertically (useScrollToFocused, center).
    pub fn rows_scroll_for(&self, row: usize) -> f32 {
        let top = ROWS_TOP + row as f32 * ROW_PITCH;
        (top - (self.view.1 - ROW_H) / 2.0).clamp(0.0, self.rows_max_scroll())
    }

    /// Left edge of a card at the current scroll.
    pub fn card_x(&self, row: usize, col: usize, now: f64) -> f32 {
        let sx = self.home.scroll_x.get(row).map_or(0.0, |t| t.value(now)).round();
        ROW_LEFT + col as f32 * CARD_STEP - sx
    }

    pub fn row_y(&self, row: usize, now: f64) -> f32 {
        ROWS_TOP + row as f32 * ROW_PITCH - self.home.scroll_y.value(now).round()
    }

    // ---------- Grid geometry ----------

    pub fn grid_layout(&self) -> (usize, CardStyle) {
        let (columns, width) = grid_layout(self.view.0);
        (columns, grid_card(width))
    }

    pub fn grid_view_h(&self) -> f32 {
        self.view.1 - GRID_BOTTOM_PAD - GRID_TOP
    }

    pub fn grid_pitch(&self) -> (f32, f32) {
        let (_, card) = self.grid_layout();
        (card.width + GRID_GAP, card.height() + GRID_GAP)
    }

    pub fn grid_max_scroll(&self, grid: &Grid) -> f32 {
        let (columns, _) = self.grid_layout();
        let rows = grid.items.len().div_ceil(columns) as f32;
        (rows * self.grid_pitch().1 - self.grid_view_h()).max(0.0)
    }

    /// Scroll that keeps the focused cell visible with 24 px to spare
    /// (VirtualGrid.tsx).
    pub fn grid_scroll_for(&self, grid: &Grid, current: f32) -> f32 {
        let (columns, card) = self.grid_layout();
        let row = (grid.index / columns) as f32;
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
        target.clamp(0.0, self.grid_max_scroll(grid).max(target.min(current)))
    }

    /// Top left of grid cell `i` on screen.
    pub fn grid_cell(&self, grid: &Grid, i: usize, now: f64) -> (f32, f32) {
        let (columns, _) = self.grid_layout();
        let (px, py) = self.grid_pitch();
        let x = MENU_W + GRID_PAD_X + GRID_CELL_MARGIN + (i % columns) as f32 * px;
        let y = GRID_TOP + GRID_CELL_MARGIN + (i / columns) as f32 * py - grid.scroll_y.value(now).round();
        (x, y)
    }

    // ---------- Keys ----------

    /// A remote button. Key presses take the focus back from the pointer.
    pub fn press(&mut self, b: Button, now: f64) -> Outcome {
        self.pointer_active = false;
        match self.area {
            Area::Menu => self.press_menu(b, now),
            Area::Content => match self.menu.selected {
                MenuId::Home => self.press_home(b, now),
                m if m.section().is_some() => self.press_grid(b, now),
                _ => match b {
                    Button::Left | Button::Back => {
                        self.open_menu(now);
                        Outcome::None
                    }
                    _ => Outcome::None,
                },
            },
        }
    }

    /// Moves the focus to the menu, on the current section.
    pub fn open_menu(&mut self, now: f64) {
        self.area = Area::Menu;
        self.menu.focus = self.menu.selected.index();
        self.scroll_menu_to_focus(now);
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
        self.menu.selected = id;
        self.menu.focus = id.index();
        self.area = Area::Content;
        let _ = now;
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
        let rows = self.home.rows.len();
        let len = |h: &Home, r: usize| h.rows.get(r).map_or(0, |row| row.items.len());
        match b {
            Button::Left => {
                if self.home.col > 0 {
                    self.focus_home(self.home.row, self.home.col - 1, now, true);
                } else {
                    self.open_menu(now);
                }
            }
            Button::Right => {
                if self.home.col + 1 < len(&self.home, self.home.row) {
                    self.focus_home(self.home.row, self.home.col + 1, now, true);
                }
            }
            Button::Up | Button::Down => {
                let row = if b == Button::Up { self.home.row.checked_sub(1) } else { Some(self.home.row + 1) };
                if let Some(row) = row.filter(|&r| r < rows) {
                    let col = self.home.memory[row].min(len(&self.home, row).saturating_sub(1));
                    self.focus_home(row, col, now, true);
                }
            }
            Button::Ok => {
                if let Some(item) = self.home.rows.get(self.home.row).and_then(|r| r.items.get(self.home.col)) {
                    return Outcome::Open(item.id);
                }
            }
            Button::Back => self.open_menu(now),
            _ => {}
        }
        Outcome::None
    }

    /// Focuses a card; `scroll` (keys) slides its row and centres it, the
    /// pointer does not scroll.
    pub fn focus_home(&mut self, row: usize, col: usize, now: f64, scroll: bool) {
        self.home.row = row;
        self.home.col = col;
        self.home.memory[row] = col;
        if scroll {
            let x = self.row_scroll_for(row, col);
            let shelf = self.shelf_width();
            self.home.scroll_x[row].scroll_to(x, now, shelf);
            let y = self.rows_scroll_for(row);
            let view = self.view.1;
            self.home.scroll_y.scroll_to(y, now, view);
        }
    }

    fn press_grid(&mut self, b: Button, now: f64) -> Outcome {
        let (columns, _) = self.grid_layout();
        let Some(grid) = self.grid() else { return Outcome::None };
        let (index, count) = (grid.index, grid.items.len());
        let next = match b {
            Button::Left if index % columns == 0 => {
                self.open_menu(now);
                return Outcome::None;
            }
            Button::Left => index - 1,
            Button::Right => (index + 1).min(count.saturating_sub(1)),
            Button::Up if index >= columns => index - columns,
            Button::Down if index + columns < count => index + columns,
            Button::Ok => return grid.items.get(index).map_or(Outcome::None, |i| Outcome::Open(i.id)),
            Button::Back => {
                self.open_menu(now);
                return Outcome::None;
            }
            _ => index,
        };
        self.focus_grid(next, now, true);
        Outcome::None
    }

    pub fn focus_grid(&mut self, index: usize, now: f64, scroll: bool) {
        let Some(section) = self.menu.selected.section() else { return };
        let i = section.index();
        self.grids[i].index = index;
        if scroll {
            let current = self.grids[i].scroll_y.target();
            let target = self.grid_scroll_for(&self.grids[i], current);
            let view = self.grid_view_h();
            self.grids[i].scroll_y.scroll_to(target, now, view);
        }
    }

    // ---------- Pointer ----------

    /// What is under a point (base units) at the current scroll positions.
    pub fn hit(&self, x: f32, y: f32, now: f64) -> Option<Target> {
        let menu_w = if self.menu_open() { MENU_W_OPEN } else { MENU_W };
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
        match self.menu.selected {
            MenuId::Home => {
                if x < ROW_CLIP_LEFT {
                    return None;
                }
                let scroll_y = self.home.scroll_y.value(now).round();
                let row_f = (y + scroll_y - ROWS_TOP) / ROW_PITCH;
                if row_f < 0.0 {
                    return None;
                }
                let row = row_f as usize;
                let row_items = self.home.rows.get(row)?.items.len();
                let cards_top = self.row_y(row, now) + ROW_CARDS_Y;
                if y < cards_top || y >= cards_top + ROW_CARD.height() {
                    return None;
                }
                let sx = self.home.scroll_x[row].value(now).round();
                let offset = x - ROW_LEFT + sx;
                if offset < 0.0 {
                    return None;
                }
                let col = (offset / CARD_STEP) as usize;
                (offset - col as f32 * CARD_STEP < ROW_CARD.width && col < row_items)
                    .then_some(Target::HomeCard(row, col))
            }
            m if m.section().is_some() => {
                let grid = self.grid()?;
                if y < GRID_TOP || y >= self.view.1 - GRID_BOTTOM_PAD {
                    return None;
                }
                let (columns, card) = self.grid_layout();
                let (px, py) = self.grid_pitch();
                let gx = x - (MENU_W + GRID_PAD_X + GRID_CELL_MARGIN);
                let gy = y - (GRID_TOP + GRID_CELL_MARGIN) + grid.scroll_y.value(now).round();
                if gx < 0.0 || gy < 0.0 {
                    return None;
                }
                let (col, row) = ((gx / px) as usize, (gy / py) as usize);
                let inside = gx - col as f32 * px < card.width && gy - row as f32 * py < card.height();
                let i = row * columns + col;
                (inside && col < columns && i < grid.items.len()).then_some(Target::GridCard(i))
            }
            _ => None,
        }
    }

    /// The pointer moved to (base units): hovering moves the focus to a card
    /// (without scrolling) and highlights menu items.
    pub fn pointer_moved(&mut self, x: f32, y: f32, now: f64) {
        self.pointer_active = true;
        self.hover(x, y, now);
    }

    /// Hover at the pointer; also called when content scrolls under a still
    /// pointer (wheel), as the browser does.
    pub fn hover(&mut self, x: f32, y: f32, now: f64) {
        if !self.pointer_active {
            return;
        }
        let target = self.hit(x, y, now);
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
            Some(Target::GridCard(i)) if self.grid().is_some_and(|g| g.index != i) || self.area != Area::Content => {
                self.area = Area::Content;
                self.focus_grid(i, now, false);
            }
            _ => {}
        }
    }

    /// A click (the wheel pressed while the pointer is shown).
    pub fn click(&mut self, x: f32, y: f32, now: f64) -> Outcome {
        match self.hit(x, y, now) {
            Some(Target::MenuItem(i)) => {
                self.select(MenuId::ALL[i], now);
                Outcome::None
            }
            Some(Target::HomeCard(row, col)) => {
                self.area = Area::Content;
                self.focus_home(row, col, now, false);
                Outcome::Open(self.home.rows[row].items[col].id)
            }
            Some(Target::GridCard(i)) => {
                self.area = Area::Content;
                self.focus_grid(i, now, false);
                self.grid().map_or(Outcome::None, |g| Outcome::Open(g.items[i].id))
            }
            None => Outcome::None,
        }
    }

    /// Wheel notches (positive: towards the user, content moves up) over a
    /// point: the menu list or the content scrolls, the focus stays.
    pub fn wheel(&mut self, x: f32, notches: i32, now: f64) {
        const STEP: f32 = 100.0;
        let delta = -(notches as f32) * STEP;
        let menu_w = if self.menu_open() { MENU_W_OPEN } else { MENU_W };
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
            m if m.section().is_some() => {
                let Some(grid) = self.grid() else { return };
                let to = (grid.scroll_y.target() + delta).clamp(0.0, self.grid_max_scroll(grid));
                if let Some(grid) = self.grid_mut() {
                    grid.scroll_y.wheel_to(to, now);
                }
            }
            _ => {}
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
    }

    pub fn show_toast(&mut self, text: &str, now: f64) {
        self.toast = Some((text.to_owned(), now));
    }
}

/// How long a toast stays, seconds.
pub const TOAST_SECONDS: f64 = 2.5;

#[cfg(test)]
mod tests {
    use super::*;

    fn browse() -> Browse {
        Browse::new()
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
        assert_eq!(menu_item_offset(1), 68.0);
        assert_eq!(menu_item_offset(3), 3.0 * 68.0 + 21.0);
        assert_eq!(MENU_LIST_TOP + menu_item_offset(0) + 32.0, 116.0);
        assert_eq!(menu_profile_top(1080.0), 996.0);
    }

    #[test]
    fn the_focused_card_sits_in_the_fixed_slot() {
        let mut b = browse();
        let row = 1;
        b.focus_home(row, 0, 0.0, true);
        assert_eq!(b.card_x(row, 0, 10.0), 128.0, "first card at the row's edge");
        b.press(Button::Down, 20.0);
        b.press(Button::Up, 21.0);
        b.focus_home(row, 0, 30.0, true);
        for col in 1..10 {
            b.press(Button::Right, 30.0 + col as f64);
            assert_eq!(b.home.col, col);
            assert_eq!(b.card_x(row, col, 31.0 + col as f64), ROW_CLIP_LEFT + FOCUS_SLOT, "col {col}");
        }
        // A sliver of the previous card stays visible left of the slot.
        let previous = b.card_x(row, 8, 100.0) + ROW_CARD.width;
        assert!(previous > ROW_CLIP_LEFT + 50.0 && previous < ROW_CLIP_LEFT + FOCUS_SLOT, "{previous}");
        // The last card reaches the slot too, and Right stops there.
        let last = b.home.rows[row].items.len() - 1;
        b.focus_home(row, last, 200.0, true);
        assert_eq!(b.card_x(row, last, 201.0), ROW_CLIP_LEFT + FOCUS_SLOT);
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
        let last = b.home.rows.len() - 1;
        assert_eq!(b.rows_scroll_for(last), b.rows_max_scroll());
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
        assert_eq!(b.area, Area::Menu, "Back goes to the menu, on the current section");
        assert_eq!(MenuId::ALL[b.menu.focus], MenuId::Movies);
        assert_eq!(b.press(Button::Back, 5.0), Outcome::BackFromMenu);
        b.press(Button::Right, 6.0);
        assert_eq!(b.area, Area::Content);
        // The menu list scrolls to show the focused item; the profile is
        // always visible at the bottom.
        b.open_menu(7.0);
        for _ in 0..20 {
            b.press(Button::Down, 8.0);
        }
        assert_eq!(MenuId::ALL[b.menu.focus], MenuId::Profile);
        b.press(Button::Up, 9.0);
        assert_eq!(MenuId::ALL[b.menu.focus], MenuId::Settings);
        assert!(b.menu.scroll.target() > 0.0);
    }

    #[test]
    fn grid_navigation_matches_grid_navigation_ts() {
        let mut b = browse();
        b.select(MenuId::Series, 0.0);
        let (columns, _) = b.grid_layout();
        b.press(Button::Up, 1.0);
        assert_eq!(b.grid().unwrap().index, 0, "top row: Up goes nowhere");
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
        // Down at the bottom row stays.
        b.area = Area::Content;
        let count = b.grid().unwrap().items.len();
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
    fn grid_scrolls_only_as_far_as_needed() {
        let mut b = browse();
        b.select(MenuId::Movies, 0.0);
        let (columns, card) = b.grid_layout();
        b.press(Button::Down, 1.0);
        let grid = b.grid().unwrap();
        let expected = GRID_CELL_MARGIN + b.grid_pitch().1 + card.height() - b.grid_view_h() + GRID_FOCUS_PAD;
        assert_eq!(grid.scroll_y.target(), expected);
        // Back up: the first row shows from its top padding.
        b.press(Button::Up, 2.0);
        assert_eq!(b.grid().unwrap().scroll_y.target(), 0.0);
        // A long jump snaps instead of sliding.
        b.focus_grid(columns * 20, 3.0, true);
        assert!(!b.grid().unwrap().scroll_y.moving(3.0));
    }

    #[test]
    fn pointer_hover_moves_focus_only_after_moving_and_never_scrolls() {
        let mut b = browse();
        // Over the second card of the first row.
        let (x, y) = (b.card_x(0, 1, 0.0) + 100.0, b.row_y(0, 0.0) + ROW_CARDS_Y + 100.0);
        assert_eq!(b.hit(x, y, 0.0), Some(Target::HomeCard(0, 1)));
        b.hover(x, y, 0.0);
        assert_eq!(b.home.col, 0, "a still pointer does not take the focus");
        b.pointer_moved(x, y, 1.0);
        assert_eq!(b.home.col, 1);
        assert_eq!(b.home.scroll_x[0].target(), 0.0, "hover does not scroll");
        b.press(Button::Right, 2.0);
        assert!(!b.pointer_active, "a key press takes the focus back");
        // Between cards and above the cards there is nothing.
        assert_eq!(b.hit(b.card_x(0, 1, 3.0) + 245.0, y, 3.0), None);
        assert_eq!(b.hit(x, b.row_y(0, 3.0) + 10.0, 3.0), None);
        // A click opens the card under the pointer.
        let (x, y) = (b.card_x(1, 0, 3.0) + 10.0, b.row_y(1, 3.0) + ROW_CARDS_Y + 10.0);
        let id = b.home.rows[1].items[0].id;
        assert_eq!(b.click(x, y, 3.0), Outcome::Open(id));
        assert_eq!((b.home.row, b.home.col), (1, 0));
        // Menu items: hover highlights, click selects.
        b.pointer_moved(40.0, MENU_LIST_TOP + menu_item_offset(3) + 30.0, 4.0);
        assert_eq!(b.menu.hover, Some(3));
        assert_eq!(b.area, Area::Content, "hovering the menu does not open it");
        b.click(40.0, MENU_LIST_TOP + menu_item_offset(3) + 30.0, 5.0);
        assert_eq!(b.menu.selected, MenuId::Movies);
        assert_eq!(b.hit(40.0, 1000.0, 5.0), Some(Target::MenuItem(MenuId::ALL.len() - 1)));
        // Grid cells.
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
        assert!(b.menu.scroll.target() > 0.0);
        b.select(MenuId::Docs, 3.0);
        b.wheel(800.0, -1, 4.0);
        assert_eq!(b.grid().unwrap().scroll_y.target(), 100.0);
        assert_eq!(b.grid().unwrap().index, 0);
    }
}
