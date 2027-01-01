//! Search (SearchScreen.tsx): words typed on the on-screen keyboard, the
//! content type and where to look (anywhere, title, actor, director), 48
//! results sorted by year (yellow) or rating (blue). Two letters start a
//! search half a second after the last key, as in the web app. With the
//! focus on the results the keyboard goes away and they take the page. A
//! search for an actor or director opens over their title's card, and Back
//! returns to it. What was searched for lately stands beside the keyboard;
//! it is kept on the TV only (the owner's yes, 21 December).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{FILTERS_TOP, OPTION_H, PANEL_TOP};
use crate::browse_ui::{Painter, PanelRow, Sign, WHITE, chip, chip_width, chip_with, panel, panel_first};
use crate::cardgrid::{self, CardGrid, Key};
use crate::i18n::{self, Lang, tr, tr_with};
use crate::icons::Icon;
use crate::input::Button;
use crate::keyboard::{KeyOut, Keyboard};
use crate::lists::{ContentType, Sort, sorted};
use crate::look::{self, alpha};
use crate::motion::{FADE, Key as MotionKey, LAYER, mix};
use crate::pages::{PageOut, UNDER_TABS, heading, hints_at_right, layer, sort_hints};
use crate::text::{MEDIUM, REGULAR};
use crate::theme;
use crate::voice::{Ears, Heard, Hearing, Listener};

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Seconds after the last key before a search (the web app's 500 ms).
const DEBOUNCE: f64 = 0.5;
const PER_PAGE_LIMIT: usize = 120;
/// Where to look: None (anywhere), then as the web app lists them.
const FIELDS: [(Option<&str>, &str); 4] = [
    (None, "searchFieldAny"),
    (Some("title"), "searchFieldTitle"),
    (Some("actor"), "searchFieldActor"),
    (Some("director"), "searchFieldDirector"),
];
/// The field for the words, the keyboard under it and the results below.
const FIELD: [f32; 4] = [theme::LEFT, 56.0, 1024.0, 84.0];
const KEYBOARD_TOP: f32 = 172.0;
const FOUND_TOP: f32 = 584.0;
const RESULTS_TOP: f32 = FOUND_TOP + 58.0;
/// The list of recent searches at the keyboard's right.
const RECENT_X: f32 = 1248.0;
const RECENT_TOP: f32 = 176.0;
const RECENT_STEP: f32 = 64.0;
/// Searches kept.
const RECENT_MAX: usize = 5;

/// What was searched for lately, newest first, in the app's folder on this
/// TV. It is never sent or logged.
#[derive(Debug, Default)]
pub struct Recent {
    pub words: Vec<String>,
    dir: Option<PathBuf>,
}

impl Recent {
    const FILE: &'static str = "searches.json";

    pub fn load(dir: Option<PathBuf>) -> Recent {
        let text = dir.as_ref().and_then(|d| std::fs::read_to_string(d.join(Self::FILE)).ok());
        let mut words: Vec<String> = text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        words.truncate(RECENT_MAX);
        Recent { words, dir }
    }

    pub fn add(&mut self, word: &str) {
        let word = word.trim();
        if word.chars().count() < 2 {
            return;
        }
        self.words.retain(|w| w.to_lowercase() != word.to_lowercase());
        self.words.insert(0, word.to_owned());
        self.words.truncate(RECENT_MAX);
        self.save();
    }

    pub fn clear(&mut self) {
        self.words.clear();
        self.save();
    }

    fn save(&self) {
        let Some(dir) = &self.dir else { return };
        if self.words.is_empty() {
            let _ = std::fs::remove_file(dir.join(Self::FILE));
        } else {
            let text = serde_json::to_string(&self.words).unwrap_or_default();
            crate::app::write_private(dir, Self::FILE, text.as_bytes());
        }
    }
}

/// How long the field says that nothing was heard.
const UNHEARD_FOR: f64 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Area {
    #[default]
    Query,
    Type,
    Field,
    /// «New search», beside the filters while the results have the page.
    Again,
    Results,
    Retry,
    /// A recent search; after the last one, «Clear the list».
    Recent(usize),
}

pub struct SearchPage {
    pub query: String,
    pub field: Option<&'static str>,
    pub kind: Option<String>,
    pub types: Vec<ContentType>,
    pub keyboard: Keyboard,
    pub area: Area,
    /// An open list of the type or field filter, its focused option.
    pub dropdown: Option<usize>,
    pub grid: CardGrid,
    pub sort: Sort,
    /// The results have the whole page, the keyboard is away.
    pub wide: bool,
    pub recent: Rc<RefCell<Recent>>,
    pub searching: bool,
    pub failed: bool,
    pub searched: bool,
    /// A search is due at this time (debounced typing).
    due: Option<f64>,
    seq: u64,
    /// When a key was pressed last.
    touched: f64,
    /// Opened for an actor or director from a card: Back returns there.
    pub over_card: bool,
    /// The field is that person's, set by the card and not by the user: other
    /// words are looked for everywhere again.
    for_person: bool,
    /// The words are being spoken; why nothing came of it, and when.
    pub hearing: Option<Hearing>,
    unheard: Option<(&'static str, f64)>,
    /// They were spoken: what is found takes the focus.
    spoken: bool,
    pub ears: Option<Ears>,
    pub lang: Lang,
    pub wanted: Vec<(Call, Ticket)>,
    types_requested: bool,
    /// Layout as last drawn: results top, the filters and «New search»,
    /// recent searches, «Retry».
    results_top: Cell<f32>,
    buttons: Cell<[[f32; 4]; 3]>,
    recents: RefCell<Vec<[f32; 4]>>,
    retry: Cell<Option<[f32; 4]>>,
    /// The first line shown of the open list, and its box.
    first: usize,
    options: Cell<Option<[f32; 4]>>,
    /// The list shown last (of types, else of fields), while it goes out.
    closing: Cell<Option<(bool, usize)>>,
}

impl Default for SearchPage {
    fn default() -> Self {
        SearchPage {
            query: String::new(),
            field: None,
            kind: None,
            types: Vec::new(),
            keyboard: Keyboard::new(Lang::Ru, "", PER_PAGE_LIMIT),
            area: Area::Query,
            dropdown: None,
            grid: CardGrid::idle(),
            sort: Sort::Default,
            wide: false,
            recent: Rc::default(),
            searching: false,
            failed: false,
            searched: false,
            due: None,
            seq: 0,
            touched: 0.0,
            over_card: false,
            for_person: false,
            hearing: None,
            unheard: None,
            spoken: false,
            ears: None,
            lang: Lang::default(),
            wanted: Vec::new(),
            types_requested: false,
            results_top: Cell::new(RESULTS_TOP),
            buttons: Cell::new([[0.0; 4]; 3]),
            recents: RefCell::default(),
            retry: Cell::new(None),
            first: 0,
            options: Cell::new(None),
            closing: Cell::new(None),
        }
    }
}

impl SearchPage {
    /// A search for a person from a card (pushPersonSearch).
    pub fn person(name: &str, field: &'static str, lang: Lang) -> SearchPage {
        let mut s = SearchPage { lang, over_card: true, for_person: true, ..SearchPage::default() };
        s.keyboard = Keyboard::new(lang, name, PER_PAGE_LIMIT);
        s.query = name.to_owned();
        s.field = Some(field);
        s.area = Area::Results;
        s.wide = true;
        s.due = Some(0.0);
        s.opened(0.0);
        s
    }

    /// The page with the recent searches kept for it.
    pub fn with_recent(mut self, recent: std::rc::Rc<std::cell::RefCell<Recent>>) -> SearchPage {
        self.recent = recent;
        self
    }

    pub fn opened(&mut self, now: f64) {
        self.touched = now;
        if !self.types_requested {
            self.types_requested = true;
            self.wanted.push((Call::Types, Ticket::Types));
        }
        if self.keyboard.layouts != crate::keyboard::Layout::cycle(self.lang) && self.query.is_empty() {
            self.keyboard = Keyboard::new(self.lang, "", PER_PAGE_LIMIT);
        }
    }

    /// Sends a search that is due.
    pub fn tick(&mut self, now: f64) {
        if let Some(at) = self.due
            && now >= at
        {
            self.due = None;
            self.search();
        }
    }

    fn search(&mut self) {
        let q = self.query.trim().to_owned();
        self.failed = false;
        if q.chars().count() < 2 {
            return self.nothing();
        }
        // Numbered across pages, so an answer for a page left behind is
        // never taken for this one's.
        self.seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        self.searching = true;
        let call = Call::Search { q, field: self.field, kind: self.kind.clone() };
        self.wanted.push((call, Ticket::Search { seq: self.seq }));
    }

    /// The query or a filter changed: search again soon (at once for a
    /// filter).
    fn changed(&mut self, now: f64, debounce: bool) {
        self.due = Some(if debounce { now + DEBOUNCE } else { now });
        if self.query.trim().chars().count() < 2 {
            self.nothing();
        }
    }

    /// Too few letters to look for: no titles, and an answer still on its
    /// way brings none.
    fn nothing(&mut self) {
        self.grid.set(Vec::new(), Vec::new());
        self.searched = false;
        self.searching = false;
        self.failed = false;
        self.due = None;
        self.seq = 0;
    }

    /// The words are gone, or others have come.
    fn other_words(&mut self) {
        if std::mem::take(&mut self.for_person) {
            self.field = None;
        }
    }

    /// The red key: the words go, wherever the focus is beside them; from
    /// the results that is a new search.
    fn clear(&mut self, now: f64) {
        self.unheard = None;
        if self.wide {
            self.enter_query();
        }
        self.keyboard.text = self.query.clone();
        if self.keyboard.press(Button::Red) == KeyOut::Typed {
            self.spoken = false;
            self.query.clear();
            self.other_words();
            self.changed(now, true);
            if self.area == Area::Retry {
                self.area = Area::Query;
            }
        }
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer) {
        match ticket {
            Ticket::Types => {
                if let Ok(Data::Types(t)) = answer.as_deref() {
                    self.types = t.clone();
                } else {
                    self.types_requested = false;
                }
            }
            Ticket::Search { seq } if *seq == self.seq => {
                self.searching = false;
                match answer.as_deref() {
                    Ok(Data::Items(items)) => {
                        let mut items = items.clone();
                        items.truncate(PER_PAGE_LIMIT);
                        let keep = self.grid.index;
                        self.grid.set(items, Vec::new());
                        let order = sorted(&self.grid.items, self.sort);
                        self.grid.order = order;
                        self.grid.focus(keep.min(self.grid.len().saturating_sub(1)));
                        self.searched = true;
                        if std::mem::take(&mut self.spoken) && !self.wide && !self.grid.is_empty() {
                            self.enter_results();
                        }
                        if self.area == Area::Retry {
                            let back = if self.wide { Area::Again } else { Area::Query };
                            self.area = if self.grid.is_empty() { back } else { Area::Results };
                        }
                    }
                    _ => self.failed = true,
                }
            }
            _ => {}
        }
    }

    fn type_options(&self) -> Vec<(Option<String>, String)> {
        let mut out = vec![(None, tr(self.lang, "allTypes").to_owned())];
        out.extend(self.types.iter().map(|t| (Some(t.id.clone()), t.title.clone())));
        out
    }

    fn set_sort(&mut self, to: Sort) {
        if self.grid.is_empty() {
            return;
        }
        self.sort = self.sort.toggle(to);
        let order = sorted(&self.grid.items, self.sort);
        self.grid.reorder(order);
        self.grid.scroll.snap(0.0);
    }

    fn back(&self) -> PageOut {
        if self.over_card { PageOut::Back } else { PageOut::Menu }
    }

    /// The focus goes to the results, which take the page.
    fn enter_results(&mut self) {
        self.area = Area::Results;
        self.wide = true;
        self.grid.focus(0);
        self.grid.scroll.snap(0.0);
        if !self.over_card && !self.grid.is_empty() {
            self.recent.borrow_mut().add(&self.query);
        }
    }

    /// Back to the keyboard.
    fn enter_query(&mut self) {
        self.area = Area::Query;
        self.wide = false;
        self.grid.scroll.snap(0.0);
    }

    /// Searches again for a recent search's words.
    fn repeat(&mut self, words: String, now: f64) {
        self.keyboard.text = words.clone();
        self.query = words.clone();
        self.other_words();
        self.recent.borrow_mut().add(&words);
        self.grid.set(Vec::new(), Vec::new());
        self.changed(now, false);
        self.area = Area::Results;
        self.wide = true;
        self.searching = true;
    }

    /// The microphone key or the green one: the words are spoken.
    fn listen(&mut self) {
        if self.wide {
            self.enter_query();
        }
        self.area = Area::Query;
        self.unheard = None;
        self.hearing = Some(Hearing::default());
        self.ears = Some(Ears::Listen);
    }

    /// Why nothing was heard, for as long as the field says so.
    pub fn not_heard(&self, now: f64) -> Option<&'static str> {
        self.unheard.filter(|u| now - u.1 < UNHEARD_FOR).map(|u| u.0)
    }

    fn stop_listening(&mut self) {
        if self.hearing.take().is_some() {
            self.ears = Some(Ears::Stop);
        }
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        self.touched = now;
        if self.hearing.is_some() {
            // Whichever key: enough heard.
            self.stop_listening();
            return PageOut::None;
        }
        if b == Button::Green && self.dropdown.is_none() {
            self.listen();
            return PageOut::None;
        }
        if b == Button::Red && self.dropdown.is_none() {
            self.clear(now);
            return PageOut::None;
        }
        if matches!(b, Button::Yellow | Button::Blue) && self.dropdown.is_none() && self.area != Area::Retry {
            self.set_sort(if b == Button::Yellow { Sort::Year } else { Sort::Rating });
            return PageOut::None;
        }
        if let Some(focus) = self.dropdown {
            let count = if self.area == Area::Type { self.type_options().len() } else { FIELDS.len() };
            let to = match b {
                Button::Up => focus.saturating_sub(1),
                Button::Down => (focus + 1).min(count - 1),
                Button::Back | Button::Left => {
                    self.dropdown = None;
                    return PageOut::None;
                }
                Button::Ok => {
                    if self.area == Area::Type {
                        self.kind = self.type_options().get(focus).and_then(|o| o.0.clone());
                    } else {
                        self.field = FIELDS[focus.min(FIELDS.len() - 1)].0;
                        self.for_person = false;
                    }
                    self.dropdown = None;
                    self.changed(now, false);
                    return PageOut::None;
                }
                _ => focus,
            };
            self.first = panel_first(view.1, to, count, self.first);
            self.dropdown = Some(to);
            return PageOut::None;
        }
        match self.area {
            Area::Query => {
                if b == Button::Back {
                    return self.back();
                }
                match self.keyboard.press(b) {
                    KeyOut::Typed => {
                        // The letters show instead of why nothing was heard.
                        self.unheard = None;
                        self.spoken = false;
                        self.query = self.keyboard.text.clone();
                        if self.query.is_empty() {
                            self.other_words();
                        }
                        self.changed(now, true);
                    }
                    KeyOut::Done | KeyOut::Down => {
                        if self.failed {
                            self.area = Area::Retry;
                        } else if !self.grid.is_empty() {
                            self.enter_results();
                        }
                    }
                    KeyOut::Up => self.area = Area::Type,
                    KeyOut::Left => return PageOut::Menu,
                    KeyOut::Right if !self.recent.borrow().words.is_empty() => self.area = Area::Recent(0),
                    KeyOut::System => self.listen(),
                    KeyOut::None | KeyOut::Right => {}
                }
            }
            Area::Recent(i) => {
                let count = self.recent.borrow().words.len();
                match b {
                    Button::Back | Button::Left => self.area = Area::Query,
                    Button::Up if i == 0 => self.area = Area::Field,
                    Button::Up => self.area = Area::Recent(i - 1),
                    Button::Down if i < count => self.area = Area::Recent(i + 1),
                    Button::Down if !self.grid.is_empty() => self.enter_results(),
                    Button::Ok if i < count => {
                        let words = self.recent.borrow().words[i].clone();
                        self.repeat(words, now);
                    }
                    Button::Ok => {
                        self.recent.borrow_mut().clear();
                        self.area = Area::Query;
                    }
                    _ => {}
                }
            }
            Area::Type | Area::Field | Area::Again => match b {
                Button::Back if self.wide && !self.over_card => self.enter_query(),
                Button::Back => return self.back(),
                Button::Left if self.area == Area::Type => return PageOut::Menu,
                Button::Left if self.area == Area::Field => self.area = Area::Type,
                Button::Left => self.area = Area::Field,
                Button::Right if self.area == Area::Type => self.area = Area::Field,
                Button::Right if self.wide => self.area = Area::Again,
                Button::Down if self.wide && self.failed => self.area = Area::Retry,
                Button::Down if self.wide && !self.grid.is_empty() => self.area = Area::Results,
                Button::Down if !self.wide => self.area = Area::Query,
                Button::Ok if self.area == Area::Again => self.clear(now),
                Button::Ok => {
                    let (current, count) = if self.area == Area::Type {
                        let options = self.type_options();
                        (options.iter().position(|o| o.0 == self.kind).unwrap_or(0), options.len())
                    } else {
                        (FIELDS.iter().position(|f| f.0 == self.field).unwrap_or(0), FIELDS.len())
                    };
                    self.first = panel_first(view.1, current, count, current.saturating_sub(4));
                    self.dropdown = Some(current);
                }
                _ => {}
            },
            Area::Retry => match b {
                Button::Back | Button::Up if self.wide => self.area = Area::Type,
                Button::Back | Button::Up => self.area = Area::Query,
                Button::Down if !self.grid.is_empty() => self.enter_results(),
                Button::Ok => self.search(),
                _ => {}
            },
            Area::Results => {
                if b == Button::Back {
                    if self.over_card {
                        return PageOut::Back;
                    }
                    self.enter_query();
                    return PageOut::None;
                }
                let (columns, style) = cardgrid::layout(view.0, false);
                let view_h = cardgrid::bottom(view.1) - UNDER_TABS;
                let rows = (view_h / style.height()).round().max(1.0) as usize;
                match self.grid.press(b, columns, rows, now) {
                    Key::LeftEdge => return PageOut::Menu,
                    Key::TopEdge => self.area = if self.failed { Area::Retry } else { Area::Type },
                    Key::Open(i) => return PageOut::Open(Box::new(self.grid.items[i].clone())),
                    _ => {}
                }
                self.grid.follow(view.0, view_h, now);
            }
        }
        PageOut::None
    }

    pub fn moving(&self, now: f64) -> bool {
        self.grid.scroll.moving(now)
    }

    /// Whether the words have the focus (where the TV's keyboard types).
    pub fn wants_text(&self) -> bool {
        self.area == Area::Query && self.dropdown.is_none()
    }

    /// Text from the TV's keyboard, typed or spoken.
    pub fn typed(&mut self, text: &str, now: f64) {
        if self.wants_text() && self.keyboard.insert(text) {
            self.query = self.keyboard.text.clone();
            self.changed(now, true);
        }
    }

    pub fn pointer(&mut self, x: f32, y: f32) -> bool {
        let inside = |r: &[f32; 4]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
        if self.hearing.is_some() {
            // A click ends it, wherever.
            return true;
        }
        if self.dropdown.is_some() {
            // An option of the open list takes the highlight; a click
            // chooses it.
            let Some(r) = self.options.get().filter(|r| inside(r)) else { return false };
            let i = self.first + ((y - r[1]) / OPTION_H) as usize;
            let hit = i < (r[3] / OPTION_H).round() as usize;
            if hit {
                self.dropdown = Some(i);
            }
            return hit;
        }
        for (r, area) in self.buttons.get().iter().zip([Area::Type, Area::Field, Area::Again]) {
            if inside(r) {
                self.area = area;
                return true;
            }
        }
        if self.retry.get().is_some_and(|r| inside(&r)) {
            self.area = Area::Retry;
            return true;
        }
        if !self.wide {
            if self.keyboard.point(x, y, (theme::LEFT, KEYBOARD_TOP)) {
                self.area = Area::Query;
                return true;
            }
            let hit = self.recents.borrow().iter().position(inside);
            if let Some(i) = hit {
                self.area = Area::Recent(i);
                return true;
            }
        }
        // Cards under the pointer take the focus once the results have the
        // page: while typing they come in under the pointer.
        if self.wide
            && let Some(pos) = self.grid.hit(x, y)
        {
            self.area = Area::Results;
            self.grid.focus(pos);
            return true;
        }
        // A click on them below the keyboard brings them up.
        if !self.wide && !self.grid.is_empty() && y >= FOUND_TOP {
            self.keyboard.focus_done();
            self.area = Area::Query;
            return true;
        }
        false
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), now: f64) {
        if self.dropdown.is_none() && self.wide {
            self.grid.wheel(notches, view.0, cardgrid::bottom(view.1) - UNDER_TABS, now);
        }
    }

    /// The names of the type and the place looked in.
    fn filter_names(&self, lang: Lang) -> [String; 2] {
        let kind = self.kind.as_ref().and_then(|k| self.types.iter().find(|t| &t.id == k));
        let kind = kind.map_or_else(|| tr(lang, "allTypes").to_owned(), |t| t.title.clone());
        let field = FIELDS.iter().find(|f| f.0 == self.field).map_or("searchFieldAny", |f| f.1);
        [kind, tr(lang, field).to_owned()]
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        let now = p.now;
        // From typing (0) to the results (1): the keyboard goes up and out,
        // the results come up in its place.
        let t = p.motion.to(MotionKey("search", 0, 0), if self.wide { 1.0 } else { 0.0 }, LAYER);
        let v = t.clamp(0.0, 1.0);
        let base = p.gfx.alpha;
        let has_focus = has_focus && self.dropdown.is_none();
        let names = self.filter_names(lang);
        let mut buttons = [[0.0; 4]; 3];
        self.retry.set(None);
        let n = self.grid.len() as u64;
        let found = if self.searched || n > 0 { i18n::counted(n, i18n::Counted::Films, lang) } else { String::new() };
        if v > 0.01 {
            p.gfx.alpha = base * v;
            let note = match self.field {
                Some("actor") | Some("director") if !found.is_empty() => format!("{}, {found}", names[1]),
                _ => found.clone(),
            };
            heading(p, view.0, self.query.trim(), &note, &[]);
            layer(p, 1.0, self.wide, |p| {
                let mut x = theme::LEFT;
                let again = tr(lang, "newSearch");
                let chips = [
                    (Sign::Icon(Icon::ChevronDown), names[0].as_str(), self.kind.is_some(), Area::Type),
                    (Sign::Icon(Icon::ChevronDown), names[1].as_str(), self.field.is_some(), Area::Field),
                    (Sign::Key(1), again, false, Area::Again),
                ];
                for (i, (sign, text, on, area)) in chips.into_iter().enumerate() {
                    let id = look::name_of("search-chip", i as u64, 0);
                    let focused = has_focus && self.wide && self.area == area;
                    let w = chip_with(p, id, x, FILTERS_TOP, sign, text, on, focused);
                    if self.wide {
                        buttons[i] = [x, FILTERS_TOP, w, crate::browse::CHIP_H];
                    }
                    x += w + crate::browse::CHIP_GAP;
                }
                if !self.grid.is_empty() {
                    hints_at_right(p, view.0, FILTERS_TOP + crate::browse::CHIP_H / 2.0, &sort_hints(lang, self.sort));
                }
            });
        }
        if v < 0.99 {
            p.gfx.alpha = base * (1.0 - v * 2.0).clamp(0.0, 1.0);
            let shift = p.gfx.shift_y;
            p.gfx.shift_y = shift - p.px(90.0 * t);
            self.draw_typing(p, view, has_focus && !self.wide, &names, &mut buttons);
            p.gfx.shift_y = shift;
        }
        p.gfx.alpha = base;
        self.buttons.set(buttons);
        let top = mix(RESULTS_TOP, UNDER_TABS, t);
        self.results_top.set(top);
        let found_y = mix(FOUND_TOP, UNDER_TABS - 90.0, t);
        if self.failed {
            let y = if self.wide { 330.0 } else { FOUND_TOP };
            p.text_box(REGULAR, 32.0, 76.0, theme::LEFT, y, tr(lang, "errorLoading"), theme::TEXT_BODY, 700.0);
            let w = p.measure(REGULAR, 32.0, tr(lang, "errorLoading"));
            let label = look::Label::new(tr(lang, "retry")).size(28.0);
            let rect = [theme::LEFT + w + 32.0, y, label.width(p), 76.0];
            let on = has_focus && self.area == Area::Retry;
            look::button(p, look::name_of("retry", 1, 0), rect, &label, look::Kind::Plain, on, false, 1.0);
            self.retry.set(Some(rect));
        } else if self.searching && self.grid.is_empty() {
            look::waiting(p, theme::LEFT + 26.0, top + 26.0, 22.0, theme::TEXT_2);
        } else if self.searched && self.grid.is_empty() {
            p.text_box(REGULAR, 32.0, 44.0, theme::LEFT, top, tr(lang, "searchNoResults"), theme::TEXT_2, 1500.0);
        } else if !self.grid.is_empty() {
            if v < 0.99 {
                let text = tr_with(lang, "foundTitles", &[("n", &n.to_string())]);
                let c = alpha(theme::TEXT_BODY, (1.0 - v * 2.0).clamp(0.0, 1.0));
                p.text_box(MEDIUM, 32.0, 40.0, theme::LEFT, found_y, &text, c, 900.0);
            }
            let focus = has_focus && self.area == Area::Results;
            self.grid.draw(p, view.0, top, view.1, self.grid.scroll.value(now).round(), focus, now);
        }
        self.draw_list(p, view);
    }

    /// The words, the filters, the keyboard and the recent searches.
    fn draw_typing(
        &self,
        p: &mut Painter,
        view: (f32, f32),
        has_focus: bool,
        names: &[String; 2],
        buttons: &mut [[f32; 4]; 3],
    ) {
        let lang = p.lang;
        let [x, y, w, h] = FIELD;
        p.round_rect(x, y, w, h, theme::BUTTON_RADIUS, theme::CHIP);
        // While it listens the microphone takes the sign's place, and its
        // ring grows with the voice.
        let listens = if self.hearing.is_some() { 1.0 } else { 0.0 };
        let ears = p.motion.to(MotionKey("search", 2, 0), listens, LAYER).clamp(0.0, 1.0);
        let level = self.hearing.as_ref().map_or(0.0, |h| h.level);
        let level = p.motion.to(MotionKey("search", 3, 0), level, FADE).clamp(0.0, 1.0);
        let (mx, my) = (x + 46.0, y + h / 2.0);
        p.icon(Icon::Search, x + 26.0, y + 22.0, 40.0, alpha(theme::TEXT_2, 1.0 - ears));
        if ears > 0.01 {
            let on = self.hearing.as_ref().is_some_and(|h| h.on);
            let on = p.motion.to(MotionKey("search", 4, 0), if on { 1.0 } else { 0.35 }, FADE);
            look::microphone(p, mx, my, ears, on, level);
        }
        let tx = x + 86.0;
        // The green key does it from anywhere on the page.
        let by_voice = tr(lang, "byVoice");
        let hint_w = look::hint_width(p, by_voice, false) + 26.0;
        if self.hearing.is_none() {
            let base = p.gfx.alpha;
            p.gfx.alpha = base * (1.0 - ears);
            hints_at_right(p, x + w - 26.0 + theme::RIGHT, my, &[(2, by_voice, false)]);
            p.gfx.alpha = base;
        }
        let room = w - 86.0 - 80.0 - hint_w;
        let mut caret = tx;
        let unheard = self.not_heard(p.now);
        if let Some(hearing) = &self.hearing {
            if hearing.words.is_empty() {
                p.text_box(REGULAR, 34.0, h, tx + 10.0, y, tr(lang, "voiceSpeak"), theme::TEXT_BODY, room);
            } else {
                let shown = tail_fit(p, &hearing.words, w - 120.0);
                p.text_box(MEDIUM, 40.0, h, tx + 10.0, y, &shown, WHITE, w - 100.0);
            }
        } else if let Some(why) = unheard {
            p.text_box(REGULAR, 32.0, h, tx + 10.0, y, tr(lang, why), theme::TEXT_BODY, room + 40.0);
        } else if self.query.is_empty() {
            p.text_box(REGULAR, 34.0, h, tx + 10.0, y, tr(lang, "searchPlaceholder"), theme::TEXT_3, room);
        } else {
            // The end of a long query stays in view.
            let shown = tail_fit(p, &self.query, room);
            caret += p.text_box(MEDIUM, 40.0, h, tx, y, &shown, WHITE, room + 20.0) + 6.0;
        }
        if self.searching {
            look::waiting(p, x + w - 44.0 - hint_w, y + h / 2.0, 16.0, theme::TEXT_2);
        }
        let has_focus = has_focus && self.hearing.is_none();
        if has_focus && self.area == Area::Query && unheard.is_none() {
            // The caret breathes instead of blinking, ten times after the
            // last key: then the screen may rest.
            let since = ((p.now - self.touched) * 5.2).clamp(0.0, 20.0 * std::f64::consts::PI);
            let a = since.cos() as f32 * 0.4 + 0.6;
            p.rect(caret, y + 19.0, 4.0, 46.0, alpha(theme::ACCENT, a));
        }
        // Nothing else takes a key while it listens.
        let base = p.gfx.alpha;
        p.gfx.alpha = base * (1.0 - 0.65 * ears);
        let mut cx = x + w + 32.0;
        let sets = [self.kind.is_some(), self.field.is_some()];
        // Under one another where a line is too short for both.
        let line: f32 = names.iter().zip(sets).map(|(n, on)| chip_width(p, Some(Icon::ChevronDown), n, on)).sum();
        let stacked = cx + line + 14.0 > view.0 - 40.0;
        for (i, area) in [Area::Type, Area::Field].into_iter().enumerate() {
            let cy = if stacked { 44.0 + i as f32 * 64.0 } else { 70.0 };
            let id = look::name_of("search-chip", i as u64, 1);
            let on = has_focus && self.area == area;
            let cw = chip(p, id, cx, cy, Some(Icon::ChevronDown), &names[i], sets[i], on);
            if !self.wide {
                buttons[i] = [cx, cy, cw, crate::browse::CHIP_H];
            }
            if !stacked {
                cx += cw + crate::browse::CHIP_GAP;
            }
        }
        self.keyboard.draw(p, x, KEYBOARD_TOP, has_focus && self.area == Area::Query, lang);
        let recent = self.recent.borrow();
        let mut boxes = Vec::new();
        if !recent.words.is_empty() && !self.over_card {
            let room = view.0 - theme::RIGHT - RECENT_X;
            p.text_box(MEDIUM, 32.0, 40.0, RECENT_X, RECENT_TOP, tr(lang, "recentSearches"), theme::TEXT_BODY, room);
            let rows = recent.words.iter().map(String::as_str).chain([tr(lang, "clearRecent")]);
            for (i, word) in rows.enumerate() {
                let last = i == recent.words.len();
                let ry = RECENT_TOP + 52.0 + i as f32 * RECENT_STEP;
                let on = has_focus && self.area == Area::Recent(i);
                let id = look::name_of("recent", i as u64, 0);
                let held = look::held(p, id, on).clamp(0.0, 1.0);
                let sign = if last { 0.0 } else { 48.0 };
                let (size, color) = if last { (26.0, theme::TEXT_2) } else { (30.0, WHITE) };
                let tw = p.measure(REGULAR, size, word).min(room - sign);
                let rect = [RECENT_X - 18.0, ry + 4.0, tw + sign + 36.0, RECENT_STEP - 8.0];
                p.round_rect(rect[0], rect[1], rect[2], rect[3], 10.0, alpha(theme::RAISED_HI, held));
                if !last {
                    p.icon(Icon::Clock, RECENT_X, ry + (RECENT_STEP - 30.0) / 2.0, 30.0, theme::TEXT_3);
                }
                p.text_box(REGULAR, size, RECENT_STEP, RECENT_X + sign, ry, word, color, room - sign);
                if on {
                    look::focus_button(p, id, rect, 10.0);
                }
                boxes.push([RECENT_X - 18.0, ry, room + 18.0, RECENT_STEP]);
            }
        }
        *self.recents.borrow_mut() = boxes;
        p.gfx.alpha = base;
    }

    /// The list of types or of places to look in: a panel at the right.
    fn draw_list(&self, p: &mut Painter, view: (f32, f32)) {
        let lang = p.lang;
        let open = self.dropdown.is_some();
        if let Some(focus) = self.dropdown {
            self.closing.set(Some((self.area == Area::Type, focus)));
        } else {
            self.options.set(None);
        }
        let v = p.motion.to(MotionKey("search", 1, 0), if open { 1.0 } else { 0.0 }, LAYER);
        let Some((types, focus)) = self.closing.get().filter(|_| v > 0.004) else { return };
        let (title, options, chosen) = if types {
            let options = self.type_options();
            let chosen = options.iter().position(|o| o.0 == self.kind);
            (tr(lang, "type"), options.into_iter().map(|o| o.1).collect::<Vec<_>>(), chosen)
        } else {
            let options = FIELDS.iter().map(|f| tr(lang, f.1).to_owned()).collect();
            (tr(lang, "searchField"), options, FIELDS.iter().position(|f| f.0 == self.field))
        };
        let rows: Vec<PanelRow> = options
            .iter()
            .enumerate()
            .map(|(i, text)| PanelRow { text, right: "", current: chosen == Some(i), icon: None })
            .collect();
        let list = panel(p, view, v, title, &rows, focus, self.first, open);
        if open {
            self.options.set(Some([list[0], PANEL_TOP, list[2], rows.len() as f32 * OPTION_H]));
        }
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self) -> String {
        let area = match self.area {
            Area::Query => "query",
            Area::Type => "type",
            Area::Field => "field",
            Area::Results => "results",
            Area::Retry => "retry",
            Area::Again => "again",
            Area::Recent(_) => "recent",
        };
        format!(
            "{{\"role\":\"search\",\"area\":\"{area}\",\"hearing\":{},\"keyboard\":\"{}\",\"layout\":\"{}\",\"query_chars\":{},\"field\":\"{}\",\"type_set\":{},\"types\":{},\"dropdown\":{},\"searching\":{},\"searched\":{},\"failed\":{},\"sort\":\"{:?}\",\"over_card\":{},\"recent\":{},\"grid\":{}}}",
            self.hearing.is_some(),
            self.keyboard.focus_name(),
            self.keyboard.layouts[self.keyboard.layout].name(),
            self.query.chars().count(),
            self.field.unwrap_or("any"),
            self.kind.is_some(),
            self.types.len(),
            self.dropdown.map_or("null".to_owned(), |d| d.to_string()),
            self.searching,
            self.searched,
            self.failed,
            self.sort,
            self.over_card,
            self.recent.borrow().words.len(),
            self.grid.tree()
        )
    }
}

impl Listener for SearchPage {
    fn take_ears(&mut self) -> Option<Ears> {
        self.ears.take()
    }

    fn spoken(&self) -> Lang {
        self.keyboard.spoken()
    }

    fn stop(&mut self) {
        self.stop_listening();
    }

    fn heard(&mut self, what: Heard, now: f64) {
        let Some(h) = &mut self.hearing else { return };
        match what {
            Heard::Listening => h.on = true,
            Heard::Level(level) => h.level = level,
            Heard::Words(words) => h.words = words,
            Heard::Said(words) => {
                self.hearing = None;
                self.keyboard.text = words.chars().take(PER_PAGE_LIMIT).collect();
                self.query = self.keyboard.text.clone();
                self.other_words();
                self.grid.set(Vec::new(), Vec::new());
                self.spoken = true;
                self.changed(now, false);
            }
            Heard::Nothing(why) => {
                self.hearing = None;
                self.unheard = Some((why, now));
            }
            // The TV's keyboard ends with Enter, which comes here as OK: on
            // «Done» it leaves for the results.
            Heard::Refused => {
                self.hearing = None;
                self.keyboard.focus_done();
            }
            Heard::Note(_) => {}
        }
    }
}

/// The end of `text` that fits `max_w` (the caret end of a long query).
fn tail_fit(p: &mut Painter, text: &str, max_w: f32) -> String {
    if p.measure(MEDIUM, 40.0, text) <= max_w {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    for start in 1..chars.len() {
        let s: String = std::iter::once('…').chain(chars[start..].iter().copied()).collect();
        if p.measure(MEDIUM, 40.0, &s) <= max_w {
            return s;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn the_red_key_clears_the_words_and_a_late_answer_brings_nothing_back() {
        let view = (1920.0, 1080.0);
        let mut s = SearchPage { lang: Lang::Ru, ..SearchPage::default() };
        s.opened(0.0);
        s.press(Button::Ok, view, 0.0);
        s.press(Button::Ok, view, 0.1);
        s.tick(1.0);
        let (_, ticket) = s.wanted.pop().unwrap();
        s.recent.borrow_mut().add("слова");
        s.press(Button::Red, view, 1.1);
        assert!(s.query.is_empty() && s.keyboard.text.is_empty() && !s.searching);
        let items = vec![crate::kinopub::Item { id: 1, ..Default::default() }];
        s.answer(&ticket, &Ok(Arc::new(Data::Items(items.clone()))));
        assert!(s.grid.is_empty() && !s.searched);
        // From beside the keyboard too, and from the results: a new search.
        s.press(Button::Ok, view, 2.0);
        s.press(Button::Ok, view, 2.1);
        s.area = Area::Recent(0);
        s.press(Button::Red, view, 2.2);
        assert!(s.query.is_empty() && s.area == Area::Recent(0));
        s.area = Area::Query;
        s.press(Button::Ok, view, 3.0);
        s.press(Button::Ok, view, 3.1);
        s.tick(4.0);
        let (_, ticket) = s.wanted.pop().unwrap();
        s.answer(&ticket, &Ok(Arc::new(Data::Items(items))));
        s.enter_results();
        s.press(Button::Red, view, 4.1);
        assert!(s.query.is_empty() && s.grid.is_empty() && !s.wide && s.area == Area::Query);
        assert_eq!(s.recent.borrow().words[0], "аа", "the words are among the recent ones");
        // Not from an open list, which it would leave behind.
        s.area = Area::Type;
        s.press(Button::Ok, view, 5.0);
        assert!(s.dropdown.is_some());
        s.press(Button::Red, view, 5.1);
        assert!(s.dropdown.is_some());
    }

    #[test]
    fn typing_waits_then_searches_and_old_answers_are_dropped() {
        let view = (1920.0, 1080.0);
        let mut s = SearchPage { lang: Lang::Ru, ..SearchPage::default() };
        s.opened(0.0);
        assert_eq!(s.wanted.drain(..).map(|(_, t)| t).collect::<Vec<_>>(), vec![Ticket::Types]);
        s.press(Button::Ok, view, 0.0);
        s.tick(1.0);
        assert!(s.wanted.is_empty(), "one letter: no search");
        s.press(Button::Right, view, 1.0);
        s.press(Button::Ok, view, 1.0);
        assert_eq!(s.query, "аб");
        s.tick(1.2);
        assert!(s.wanted.is_empty(), "half a second after the last key");
        s.tick(1.6);
        let (call, ticket) = s.wanted.pop().unwrap();
        assert_eq!(call, Call::Search { q: "аб".into(), field: None, kind: None });
        // Another letter before the answer: the first answer is ignored.
        s.press(Button::Ok, view, 1.7);
        s.tick(2.3);
        let (_, latest) = s.wanted.pop().unwrap();
        let items: Vec<crate::kinopub::Item> =
            (1..=5).map(|id| crate::kinopub::Item { id, year: 2000 + id as u16, ..Default::default() }).collect();
        s.answer(&ticket, &Ok(Arc::new(Data::Items(items.clone()))));
        assert!(s.grid.is_empty());
        s.answer(&latest, &Ok(Arc::new(Data::Items(items))));
        assert_eq!(s.grid.len(), 5);
        // Down past the keyboard to the results; yellow sorts by year.
        for _ in 0..5 {
            s.press(Button::Down, view, 3.0);
        }
        assert_eq!(s.area, Area::Results);
        assert!(s.wide, "the results take the page");
        assert_eq!(s.recent.borrow().words, ["абб"], "a search that found something is remembered");
        s.press(Button::Yellow, view, 3.0);
        assert_eq!(s.grid.focused().map(|i| i.id), Some(5));
        // The field filter: Up to the type, Right, OK.
        s.press(Button::Up, view, 3.0);
        assert_eq!(s.area, Area::Type);
        s.press(Button::Right, view, 3.0);
        s.press(Button::Ok, view, 3.0);
        s.press(Button::Down, view, 3.0);
        s.press(Button::Down, view, 3.0);
        s.press(Button::Ok, view, 3.0);
        assert_eq!(s.field, Some("actor"));
        s.tick(3.0);
        assert!(matches!(s.wanted.pop(), Some((Call::Search { field: Some("actor"), .. }, _))));
        // «New search» brings the keyboard back.
        s.press(Button::Right, view, 3.0);
        assert_eq!(s.area, Area::Again);
        s.press(Button::Ok, view, 3.0);
        assert_eq!((s.area, s.wide), (Area::Query, false));
    }

    #[test]
    fn recent_searches_are_kept_newest_first_and_repeat() {
        let dir = std::env::temp_dir().join(format!("kpuppy-recent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Recent::load(Some(dir.clone()));
        for w in ["one", "two", "x", " One ", "three", "four", "five", "six"] {
            r.add(w);
        }
        assert_eq!(r.words, ["six", "five", "four", "three", "One"], "no doubles, no single letters, five at most");
        let view = (1920.0, 1080.0);
        let recent = Rc::new(RefCell::new(Recent::load(Some(dir.clone()))));
        let mut s = SearchPage { lang: Lang::En, recent, ..SearchPage::default() };
        s.keyboard.col = 10;
        s.press(Button::Right, view, 0.0);
        assert_eq!(s.area, Area::Recent(0));
        s.press(Button::Down, view, 0.0);
        s.press(Button::Ok, view, 0.0);
        assert_eq!((s.query.as_str(), s.area), ("five", Area::Results));
        s.tick(0.0);
        assert!(matches!(s.wanted.pop(), Some((Call::Search { .. }, _))));
        s.press(Button::Back, view, 1.0);
        s.area = Area::Recent(5);
        s.press(Button::Ok, view, 1.0);
        assert!(s.recent.borrow().words.is_empty() && !dir.join(Recent::FILE).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_person_search_returns_to_the_card() {
        let view = (1920.0, 1080.0);
        let mut s = SearchPage::person("Анна", "director", Lang::Ru);
        s.tick(0.0);
        assert!(s.wanted.iter().any(|(c, _)| matches!(c, Call::Search { field: Some("director"), .. })));
        assert_eq!(s.press(Button::Back, view, 0.0), PageOut::Back);
    }

    #[test]
    fn a_new_search_after_a_person_s_looks_everywhere() {
        let view = (1920.0, 1080.0);
        let person = || {
            let mut s = SearchPage::person("Анна", "actor", Lang::Ru);
            // The menu's «Search»: the same results, but no way back to the card.
            s.over_card = false;
            s
        };
        // «New search», then a film's name.
        let mut s = person();
        s.press(Button::Red, view, 1.0);
        assert_eq!((s.query.as_str(), s.field), ("", None));
        s.press(Button::Ok, view, 1.1);
        s.press(Button::Ok, view, 1.2);
        s.tick(9.0);
        assert!(matches!(s.wanted.pop(), Some((Call::Search { field: None, .. }, _))));
        // Spoken words.
        let mut s = person();
        s.hearing = Some(Hearing::default());
        s.heard(Heard::Said("ночной прилив".into()), 1.0);
        assert_eq!(s.field, None);
        // A recent search.
        let mut s = person();
        s.repeat("дом".into(), 1.0);
        assert_eq!(s.field, None);
        // The name taken back letter by letter: only when none is left.
        let mut s = person();
        s.enter_query();
        s.query = "а".into();
        s.keyboard.text = "а".into();
        s.press(Button::Ok, view, 1.0);
        assert_eq!(s.field, Some("actor"), "still about somebody");
        // Chosen by hand it stays.
        let mut s = person();
        s.area = Area::Field;
        s.press(Button::Ok, view, 1.0);
        s.press(Button::Ok, view, 1.1);
        s.press(Button::Red, view, 1.2);
        assert_eq!(s.field, Some("actor"));
    }
}
