//! Search (SearchScreen.tsx): words typed on the on-screen keyboard, the
//! content type and where to look (anywhere, title, actor, director), 48
//! results sorted by year (yellow) or rating (blue). Two letters start a
//! search half a second after the last key, as in the web app. A search
//! for an actor or director opens over their title's card, and Back
//! returns to it.

use std::cell::Cell;

use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{GRID_PAD_X, GRID_TITLE_TOP, MENU_W};
use crate::browse_ui::{FILTER_FOCUS_BG, FILTER_LABEL, FILTER_LABEL_FOCUSED, Painter, RED, SOFT, WHITE, draw_spinner};
use crate::cardgrid::{self, CardGrid, Key};
use crate::gfx::Color;
use crate::i18n::{Lang, tr};
use crate::icons::Icon;
use crate::input::Button;
use crate::keyboard::{KeyOut, Keyboard};
use crate::lists::{ContentType, Sort, sorted};
use crate::pages::{PageOut, centred_note};
use crate::text::{MEDIUM, REGULAR};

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
const HEADER_TOP: f32 = GRID_TITLE_TOP;
const HEADER_H: f32 = 64.0;
/// .search-filter-label.
const FILTER_LABEL_PX: f32 = 19.0;

/// A filter button's width: its label and value, as .search-filter-button
/// (content-sized, at least 180 px).
fn filter_width(p: &mut Painter, label: &str, value: &str) -> f32 {
    let lw = p.measure(REGULAR, FILTER_LABEL_PX, &format!("{label}:"));
    let vw = p.measure(MEDIUM, 21.0, value);
    (18.0 + lw + 8.0 + vw + 12.0 + 16.0 + 18.0).ceil().max(180.0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Area {
    #[default]
    Query,
    Type,
    Field,
    Results,
    Retry,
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
    pub searching: bool,
    pub failed: bool,
    pub searched: bool,
    /// A search is due at this time (debounced typing).
    due: Option<f64>,
    seq: u64,
    /// Opened for an actor or director from a card: Back returns there.
    pub over_card: bool,
    /// The microphone key was pressed: the app opens the TV's keyboard.
    pub system_keyboard: bool,
    pub lang: Lang,
    pub wanted: Vec<(Call, Ticket)>,
    types_requested: bool,
    /// Layout as last drawn: results top, filter buttons, keyboard origin.
    results_top: Cell<f32>,
    buttons: Cell<[[f32; 4]; 2]>,
    /// The sort hints (year, rating), for the pointer.
    hints: Cell<[[f32; 4]; 2]>,
    /// A click on a sort hint, done by the OK that follows it.
    clicked_sort: Option<Sort>,
    keyboard_at: Cell<(f32, f32)>,
    /// The open list's options as drawn.
    options: std::cell::RefCell<Vec<[f32; 4]>>,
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
            searching: false,
            failed: false,
            searched: false,
            due: None,
            seq: 0,
            over_card: false,
            system_keyboard: false,
            lang: Lang::default(),
            wanted: Vec::new(),
            types_requested: false,
            results_top: Cell::new(300.0),
            buttons: Cell::new([[0.0; 4]; 2]),
            hints: Cell::new([[0.0; 4]; 2]),
            clicked_sort: None,
            keyboard_at: Cell::new((0.0, 0.0)),
            options: std::cell::RefCell::new(Vec::new()),
        }
    }
}

impl SearchPage {
    /// A search for a person from a card (pushPersonSearch).
    pub fn person(name: &str, field: &'static str, lang: Lang) -> SearchPage {
        let mut s = SearchPage { lang, over_card: true, ..SearchPage::default() };
        s.keyboard = Keyboard::new(lang, name, PER_PAGE_LIMIT);
        s.query = name.to_owned();
        s.field = Some(field);
        s.area = Area::Results;
        s.due = Some(0.0);
        s.opened(0.0);
        s
    }

    pub fn opened(&mut self, _now: f64) {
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
            self.grid.set(Vec::new(), Vec::new());
            self.searched = false;
            self.searching = false;
            return;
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
            self.grid.set(Vec::new(), Vec::new());
            self.searched = false;
        }
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, now: f64) {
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
                        self.grid.focus(keep.min(self.grid.len().saturating_sub(1)), now);
                        self.searched = true;
                        if self.area == Area::Retry {
                            self.area = if self.grid.is_empty() { Area::Query } else { Area::Results };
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

    fn set_sort(&mut self, to: Sort, now: f64) {
        if self.grid.is_empty() {
            return;
        }
        self.sort = self.sort.toggle(to);
        let order = sorted(&self.grid.items, self.sort);
        self.grid.reorder(order, now);
        self.grid.scroll.snap(0.0);
    }

    fn back(&self) -> PageOut {
        if self.over_card { PageOut::Back } else { PageOut::Menu }
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        if b == Button::Ok
            && let Some(sort) = self.clicked_sort.take()
        {
            self.set_sort(sort, now);
            return PageOut::None;
        }
        if matches!(b, Button::Yellow | Button::Blue) && self.dropdown.is_none() && self.area != Area::Retry {
            self.set_sort(if b == Button::Yellow { Sort::Year } else { Sort::Rating }, now);
            return PageOut::None;
        }
        if let Some(focus) = self.dropdown {
            let count = if self.area == Area::Type { self.type_options().len() } else { FIELDS.len() };
            match b {
                Button::Up => self.dropdown = Some(focus.saturating_sub(1)),
                Button::Down => self.dropdown = Some((focus + 1).min(count - 1)),
                Button::Back => self.dropdown = None,
                Button::Ok => {
                    if self.area == Area::Type {
                        self.kind = self.type_options().get(focus).and_then(|o| o.0.clone());
                    } else {
                        self.field = FIELDS[focus.min(FIELDS.len() - 1)].0;
                    }
                    self.dropdown = None;
                    self.changed(now, false);
                }
                _ => {}
            }
            return PageOut::None;
        }
        match self.area {
            Area::Query => {
                if b == Button::Back {
                    return self.back();
                }
                match self.keyboard.press(b) {
                    KeyOut::Typed => {
                        self.query = self.keyboard.text.clone();
                        self.changed(now, true);
                    }
                    KeyOut::Done | KeyOut::Down => {
                        if self.failed {
                            self.area = Area::Retry;
                        } else if !self.grid.is_empty() {
                            self.area = Area::Results;
                            self.grid.focus(0, now);
                            self.grid.touch(now);
                            self.grid.scroll.snap(0.0);
                        }
                    }
                    KeyOut::Up => self.area = Area::Type,
                    KeyOut::Left => return PageOut::Menu,
                    KeyOut::System => {
                        // The TV's keyboard ends with Enter, which comes here
                        // as OK: on «Done» it leaves for the results.
                        self.system_keyboard = true;
                        self.keyboard.focus_done();
                    }
                    KeyOut::None => {}
                }
            }
            Area::Type | Area::Field => match b {
                Button::Back => return self.back(),
                Button::Left if self.area == Area::Type => return PageOut::Menu,
                Button::Left => self.area = Area::Type,
                Button::Right => self.area = Area::Field,
                Button::Down => self.area = Area::Query,
                Button::Ok => {
                    let current = if self.area == Area::Type {
                        self.type_options().iter().position(|o| o.0 == self.kind).unwrap_or(0)
                    } else {
                        FIELDS.iter().position(|f| f.0 == self.field).unwrap_or(0)
                    };
                    self.dropdown = Some(current);
                }
                _ => {}
            },
            Area::Retry => match b {
                Button::Back => self.area = Area::Query,
                Button::Up => self.area = Area::Query,
                Button::Down if !self.grid.is_empty() => self.area = Area::Results,
                Button::Ok => self.search(),
                _ => {}
            },
            Area::Results => {
                if b == Button::Back {
                    if self.over_card {
                        return PageOut::Back;
                    }
                    self.area = Area::Query;
                    return PageOut::None;
                }
                let (columns, style) = cardgrid::layout(view.0, false);
                let view_h = cardgrid::bottom(view.1) - self.results_top.get();
                let rows = (view_h / style.height()).round().max(1.0) as usize;
                match self.grid.press(b, columns, rows, now) {
                    Key::LeftEdge => return PageOut::Menu,
                    Key::TopEdge => self.area = if self.failed { Area::Retry } else { Area::Query },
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

    pub fn pointer(&mut self, x: f32, y: f32, now: f64) -> bool {
        let inside = |r: [f32; 4]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
        if self.dropdown.is_some() {
            // An option of the open list takes the highlight; a click
            // chooses it.
            let hit = self.options.borrow().iter().position(|r| inside(*r));
            if let Some(i) = hit {
                self.dropdown = Some(i);
            }
            return hit.is_some();
        }
        self.clicked_sort = None;
        let [year, rating] = self.hints.get();
        if !self.grid.is_empty() && (inside(year) || inside(rating)) {
            self.clicked_sort = Some(if inside(year) { Sort::Year } else { Sort::Rating });
            return true;
        }
        let [type_box, field_box] = self.buttons.get();
        if inside(type_box) {
            self.area = Area::Type;
            return true;
        }
        if inside(field_box) {
            self.area = Area::Field;
            return true;
        }
        if self.area == Area::Query && self.keyboard.point(x, y, self.keyboard_at.get()) {
            return true;
        }
        // Cards under the pointer take the focus, but not while typing:
        // results come in under the pointer (the web app keeps the IME).
        if self.area != Area::Query
            && let Some(pos) = self.grid.hit(x, y)
        {
            self.area = Area::Results;
            self.grid.focus(pos, now);
            return true;
        }
        false
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), now: f64) {
        let view_h = cardgrid::bottom(view.1) - self.results_top.get();
        self.grid.wheel(notches, view.0, view_h, now);
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        let now = p.now;
        let left = MENU_W + GRID_PAD_X;
        let y0 = HEADER_TOP + p.top_inset;
        // The search icon, the query, the type and the field.
        p.icon(Icon::Search, left, y0 + (HEADER_H - 28.0) / 2.0, 28.0, Color::rgb(0x808080));
        let type_name = self
            .kind
            .as_ref()
            .and_then(|k| self.types.iter().find(|t| &t.id == k))
            .map_or_else(|| tr(lang, "allTypes").to_owned(), |t| t.title.clone());
        let field_name = tr(lang, FIELDS.iter().find(|f| f.0 == self.field).map_or("searchFieldAny", |f| f.1));
        let filters =
            [(tr(lang, "type"), type_name.as_str(), Area::Type), (tr(lang, "searchField"), field_name, Area::Field)];
        // One row as .search-header: the query takes what the filters, the
        // sort (with results) and the clock in the corner leave.
        let widths = filters.map(|(label, value, _)| filter_width(p, label, value));
        let sort_w = if self.grid.is_empty() { 0.0 } else { 24.0 + crate::pages::sort_hints_width(p) };
        let qx = left + 28.0 + 20.0;
        let right = crate::browse_ui::clock_left(p, view.0) - 24.0;
        let qw = (right - (widths[0] + 20.0 + widths[1]) - sort_w - 24.0 - qx).max(260.0);
        let query_focus = has_focus && self.area == Area::Query;
        if query_focus {
            p.bordered(qx, y0, qw, HEADER_H, 6.0, 2.0, RED, Color::rgb(0x3a3a3a));
        } else {
            p.round_rect(qx, y0, qw, HEADER_H, 6.0, Color::rgb(0x333333));
        }
        let mut tx = qx + 24.0;
        let badge = match self.field {
            Some("actor") => Some("A"),
            Some("director") => Some("D"),
            Some("title") => Some("Aa"),
            _ => None,
        };
        if let Some(b) = badge {
            tx += p.text_box(REGULAR, 16.0, HEADER_H, tx, y0, b, Color::rgb(0xaaaaaa), 40.0) + 12.0;
        }
        let loading_w = if self.searching && !self.grid.is_empty() {
            let t = tr(lang, "loading");
            let w = p.measure(REGULAR, 18.0, t);
            p.text_box(REGULAR, 18.0, HEADER_H, qx + qw - 20.0 - w, y0, t, SOFT, w + 2.0);
            w + 24.0
        } else {
            0.0
        };
        let room = qx + qw - 24.0 - loading_w - tx;
        if self.query.is_empty() {
            p.text_box(MEDIUM, 28.0, HEADER_H, tx, y0, tr(lang, "searchPlaceholder"), Color::rgb(0x777777), room);
        } else {
            // The end of a long query stays in view.
            let shown = tail_fit(p, &self.query, room - 16.0);
            let w = p.text_box(MEDIUM, 28.0, HEADER_H, tx, y0, &shown, WHITE, room);
            if query_focus && (now * 2.0) as i64 % 2 == 0 {
                p.rect(tx + w + 2.0, y0 + 14.0, 2.0, HEADER_H - 28.0, WHITE);
            }
        }
        if query_focus && self.query.is_empty() && (now * 2.0) as i64 % 2 == 0 {
            p.rect(tx, y0 + 14.0, 2.0, HEADER_H - 28.0, WHITE);
        }
        let mut bx = qx + qw + 24.0;
        let mut boxes = [[0.0; 4]; 2];
        for (i, (label, value, area)) in filters.into_iter().enumerate() {
            let focused = has_focus && self.area == area;
            let w = widths[i];
            if focused {
                p.bordered(bx, y0, w, HEADER_H, 6.0, 2.0, RED, FILTER_FOCUS_BG);
            } else {
                p.round_rect(bx, y0, w, HEADER_H, 6.0, Color::rgb(0x333333));
            }
            let lw = p.text_box(
                REGULAR,
                FILTER_LABEL_PX,
                HEADER_H,
                bx + 18.0,
                y0,
                &format!("{label}:"),
                if focused { FILTER_LABEL_FOCUSED } else { FILTER_LABEL },
                160.0,
            );
            p.text_box(MEDIUM, 21.0, HEADER_H, bx + 18.0 + lw + 8.0, y0, value, WHITE, w - lw - 70.0);
            let open = self.dropdown.is_some() && self.area == area;
            let arrow = if focused { RED } else { Color::rgb(0x808080) };
            p.icon(if open { Icon::TriangleUp } else { Icon::TriangleDown }, bx + w - 34.0, y0 + 22.0, 16.0, arrow);
            boxes[i] = [bx, y0, w, HEADER_H];
            bx += w + 20.0;
        }
        self.buttons.set(boxes);
        // The sort hints end the row when there are results (.search-sort).
        if !self.grid.is_empty() {
            let sx = bx - 20.0 + 24.0;
            let hy = y0 + (HEADER_H - 48.0) / 2.0;
            self.hints.set(crate::pages::sort_hints_boxes(p, sx, hy, self.sort));
        } else {
            self.hints.set([[0.0; 4]; 2]);
        }
        let mut y = y0 + HEADER_H + 24.0;
        if self.failed {
            let lw = p.text_box(REGULAR, 18.0, 48.0, qx, y, tr(lang, "errorLoading"), SOFT, 400.0);
            let label = tr(lang, "retry");
            let rw = p.measure(MEDIUM, 18.0, label) + 36.0;
            let focused = has_focus && self.area == Area::Retry;
            if focused {
                p.bordered(qx + lw + 20.0, y, rw, 48.0, 6.0, 2.0, RED, FILTER_FOCUS_BG);
            } else {
                p.round_rect(qx + lw + 20.0, y, rw, 48.0, 6.0, Color::rgb(0x333333));
            }
            p.text_centred(MEDIUM, 18.0, 48.0, qx + lw + 20.0 + rw / 2.0, y, label, WHITE);
            y += 48.0 + 16.0;
        }
        // The keyboard while the query has the focus.
        if self.area == Area::Query {
            self.keyboard_at.set((qx, y));
            self.keyboard.draw(p, qx, y, has_focus, lang);
            y += crate::keyboard::Keyboard::size().1 + 24.0;
        }
        self.results_top.set(y);
        let bottom = cardgrid::bottom(view.1);
        if self.searching && self.grid.is_empty() {
            draw_spinner(p, MENU_W + (view.0 - MENU_W) / 2.0, (y + bottom) / 2.0, 20.0);
        } else if !self.searching && !self.failed && self.searched && self.grid.is_empty() {
            centred_note(p, view, y + 60.0, tr(lang, "searchNoResults"));
        } else if !self.searched && !self.searching && self.query.trim().chars().count() < 2 && self.area != Area::Query
        {
            centred_note(p, view, y + 60.0, tr(lang, "searchHint"));
        } else if !self.grid.is_empty() && y < bottom {
            let focus = has_focus && self.area == Area::Results;
            self.grid.draw(p, view.0, y, bottom, self.grid.scroll.value(now).round(), focus, None, now);
        }
        if let Some(focus) = self.dropdown {
            let options: Vec<String> = if self.area == Area::Type {
                self.type_options().into_iter().map(|o| o.1).collect()
            } else {
                FIELDS.iter().map(|f| tr(lang, f.1).to_owned()).collect()
            };
            let selected = if self.area == Area::Type {
                self.type_options().iter().position(|o| o.0 == self.kind)
            } else {
                FIELDS.iter().position(|f| f.0 == self.field)
            };
            let b = if self.area == Area::Type { boxes[0] } else { boxes[1] };
            *self.options.borrow_mut() = draw_list(p, b[0], b[1] + b[3] + 4.0, b[2], &options, focus, selected, view.1);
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
        };
        format!(
            "{{\"role\":\"search\",\"area\":\"{area}\",\"keyboard\":\"{}\",\"layout\":\"{}\",\"query_chars\":{},\"field\":\"{}\",\"type_set\":{},\"types\":{},\"dropdown\":{},\"searching\":{},\"searched\":{},\"failed\":{},\"sort\":\"{:?}\",\"over_card\":{},\"grid\":{}}}",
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
            self.grid.tree()
        )
    }
}

/// The end of `text` that fits `max_w` (the caret end of a long query).
fn tail_fit(p: &mut Painter, text: &str, max_w: f32) -> String {
    if p.measure(MEDIUM, 28.0, text) <= max_w {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    for start in 1..chars.len() {
        let s: String = std::iter::once('…').chain(chars[start..].iter().copied()).collect();
        if p.measure(MEDIUM, 28.0, &s) <= max_w {
            return s;
        }
    }
    String::new()
}

/// A filter's list under its button (.search-filter-dropdown): as wide as
/// the button, long names on two lines, at most 360 high and scrolled to
/// the highlighted option; the chosen one in pink.
#[allow(clippy::too_many_arguments)]
pub fn draw_list(
    p: &mut Painter,
    x: f32,
    y: f32,
    w: f32,
    options: &[String],
    focus: usize,
    selected: Option<usize>,
    view_h: f32,
) -> Vec<[f32; 4]> {
    const LINE: f32 = 23.5;
    let lines: Vec<Vec<String>> = options.iter().map(|o| p.lines(REGULAR, 20.0, o, w - 36.0, 2)).collect();
    let heights: Vec<f32> = lines.iter().map(|l| 28.0 + l.len().max(1) as f32 * LINE).collect();
    let total: f32 = heights.iter().sum();
    let h = total.min(360.0).min(view_h - 20.0 - y);
    let focus_top: f32 = heights[..focus.min(heights.len())].iter().sum();
    let focus_h = heights.get(focus).copied().unwrap_or(0.0);
    let scroll = (focus_top + focus_h - h).max(0.0).min(total - h).max(0.0);
    p.gfx.shadow(p.px(x), p.px(y + 4.0), p.px(w), p.px(h), p.px(12.0), Color([0, 0, 0, 128]));
    p.round_rect(x, y, w, h, 6.0, Color::rgb(0x2a2a2a));
    p.clip(x, y, w, h);
    let mut oy = y - scroll;
    let mut boxes = Vec::new();
    for (i, option) in lines.iter().enumerate() {
        let oh = heights[i];
        // Options out of the box cannot be pointed at.
        let top = oy.max(y);
        boxes.push([x, top, w, (oy + oh).min(y + h) - top]);
        if oy + oh > y && oy < y + h {
            let focused = i == focus;
            if focused {
                p.rect(x, oy, w, oh, RED);
            }
            let colour = if selected == Some(i) && !focused { Color::rgb(0xff8a90) } else { WHITE };
            for (n, line) in option.iter().enumerate() {
                p.text_box(REGULAR, 20.0, LINE, x + 18.0, oy + 14.0 + n as f32 * LINE, line, colour, w - 36.0);
            }
        }
        oy += oh;
    }
    p.unclip();
    boxes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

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
        s.answer(&ticket, &Ok(Arc::new(Data::Items(items.clone()))), 2.4);
        assert!(s.grid.is_empty());
        s.answer(&latest, &Ok(Arc::new(Data::Items(items))), 2.5);
        assert_eq!(s.grid.len(), 5);
        // Down past the keyboard to the results; yellow sorts by year.
        for _ in 0..5 {
            s.press(Button::Down, view, 3.0);
        }
        assert_eq!(s.area, Area::Results);
        s.press(Button::Yellow, view, 3.0);
        assert_eq!(s.grid.focused().map(|i| i.id), Some(5));
        // The field filter: Up to the query, Up to the type, Right, OK.
        s.press(Button::Up, view, 3.0);
        assert_eq!(s.area, Area::Query);
        s.keyboard.row = 0;
        s.press(Button::Up, view, 3.0);
        s.press(Button::Right, view, 3.0);
        s.press(Button::Ok, view, 3.0);
        s.press(Button::Down, view, 3.0);
        s.press(Button::Down, view, 3.0);
        s.press(Button::Ok, view, 3.0);
        assert_eq!(s.field, Some("actor"));
        s.tick(3.0);
        assert!(matches!(s.wanted.pop(), Some((Call::Search { field: Some("actor"), .. }, _))));
    }

    #[test]
    fn a_person_search_returns_to_the_card() {
        let view = (1920.0, 1080.0);
        let mut s = SearchPage::person("Анна", "director", Lang::Ru);
        s.tick(0.0);
        assert!(s.wanted.iter().any(|(c, _)| matches!(c, Call::Search { field: Some("director"), .. })));
        assert_eq!(s.press(Button::Back, view, 0.0), PageOut::Back);
    }
}
