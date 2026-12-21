//! Drawing of the browsing screens (src/browse.rs) and the sign-in screen
//! (src/auth.rs): side menu, home rows, category grids with their filters,
//! the profile page, cards, the clock, and the frame counter over them.
//!
//! Cards are drawn in passes so the GPU switches textures as little as
//! possible: all poster backgrounds, then the posters (one texture each),
//! then every badge, rating and title from the glyph atlas in one batch.
//! The focused card comes last, over its neighbours, as in the web app.
//!
//! Approved differences drawn here (native/STATUS.md, 21 December): empty
//! cards while rows load, «+N» new episodes and a watched bar on series,
//! posters fading in, the focused card grown by 5 %, a long title of the
//! focused card scrolling after a second, the position in a grid, filters
//! with a value tinted and «Reset» after them, the clock, and the QR code
//! on the sign-in screen.

use crate::auth::{Auth, Phase};
use crate::browse::{
    self, Area, Browse, CHIP_GAP, CHIP_H, CardStyle, DROPDOWN_MIN_W, FILTERS_TOP, FocusKey, GRID_BOTTOM_PAD,
    GRID_CELL_MARGIN, GRID_PAD_X, GRID_TITLE_TOP, GRID_TOP, GridArea, MENU_ITEM_H, MENU_LIST_LEN, MENU_LIST_TOP,
    MENU_PAD, MENU_W, MENU_W_OPEN, MenuId, OPTION_H, ROW_CARD, ROW_CARDS_Y, ROW_CLIP_LEFT, ROW_H, ROW_LEFT, ROW_PITCH,
    ROW_TITLE_H, TOAST_SECONDS,
};
use crate::feed::Section;
use crate::gfx::{Color, Gfx, ImageTexture};
use crate::i18n::{self, Lang, tr, tr_with};
use crate::icons::Icon;
use crate::images::{ImageKey, Images, Source, url_hash};
use crate::kinopub::Item;
use crate::stats::FrameStats;
use crate::text::{BOLD, MEDIUM, REGULAR, Style, Text};
use crate::theme;

pub(crate) const CARD_BG: Color = theme::SURFACE;
const SKELETON_LINE: Color = theme::RAISED;
pub(crate) const RED: Color = theme::ACCENT;
pub(crate) const WHITE: Color = theme::TEXT;
const MENU_ICON: Color = theme::TEXT_3;
const MENU_FOCUS: Color = theme::RAISED;
const MENU_LINE: Color = theme::LINE;
const RATING_TEXT: Color = theme::TEXT_BODY;
pub(crate) const FILTER_LABEL: Color = theme::TEXT_2;
pub(crate) const FILTER_LABEL_FOCUSED: Color = theme::ACCENT_LABEL;
pub(crate) const FILTER_VALUE_SET: Color = theme::ACCENT_TEXT;
pub(crate) const FILTER_FOCUS_BG: Color = theme::ACCENT_SOFT;
pub(crate) const FILTER_SET_BG: Color = Color([229, 9, 20, 36]);
pub(crate) const DROPDOWN_BORDER: Color = theme::LINE;
pub(crate) const MUTED: Color = theme::TEXT_3;
pub(crate) const GREY: Color = theme::TEXT_3;
pub(crate) const SOFT: Color = theme::TEXT_2;
pub(crate) const GOOD: Color = theme::POSITIVE;
pub(crate) const GREEN: Color = theme::POSITIVE;
/// What was watched, on cards: the card's green (actors' names, «Full
/// information»), not the focus's red.
pub(crate) const PROGRESS: Color = theme::POSITIVE;
pub(crate) const YELLOW: Color = theme::ATTENTION;
pub(crate) const BADGE_BG: Color = Color([0, 0, 0, 179]);
const RATINGS_BG: Color = Color([0, 0, 0, 166]);
const SHADOW: Color = Color([0, 0, 0, 140]);
const PROGRESS_BG: Color = Color([255, 255, 255, 64]);

/// A section's content fades in this long (seconds).
pub const SECTION_FADE: f64 = 0.16;
/// The side menu widens and narrows this long.
pub const MENU_SLIDE: f64 = 0.18;

/// The focused card grows by this much, over `FOCUS_GROW` seconds.
pub const FOCUS_SCALE: f32 = 0.05;
pub const FOCUS_GROW: f64 = 0.15;
/// Posters fade in over this many seconds.
pub const FADE_IN: f32 = 0.15;
/// A cut title of the focused card starts scrolling after this delay, at
/// this speed (base units per second), and rests this long at each end.
pub const MARQUEE_DELAY: f64 = 1.0;
pub const MARQUEE_SPEED: f32 = 45.0;
pub const MARQUEE_REST: f64 = 1.2;

/// Everything drawing needs for one frame.
pub struct Painter<'a> {
    pub gfx: &'a mut Gfx,
    pub text: &'a mut Text,
    pub images: &'a mut Images,
    /// Pixels per base unit.
    pub s: f32,
    pub now: f64,
    /// Unix time, for the clock.
    pub unix: i64,
    pub lang: Lang,
    /// Clipping rectangles in effect, innermost last (pixels).
    pub clips: Vec<(i32, i32, i32, i32)>,
    /// Base units at the top covered by the test build's banner.
    pub top_inset: f32,
}

impl Painter<'_> {
    pub(crate) fn px(&self, v: f32) -> f32 {
        (v * self.s).round()
    }

    pub(crate) fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let (x0, y0) = (self.px(x), self.px(y));
        let (x1, y1) = (self.px(x + w), self.px(y + h));
        self.gfx.rect(x0, y0, x1 - x0, y1 - y0, c);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        let (x0, y0) = (self.px(x), self.px(y));
        let (x1, y1) = (self.px(x + w), self.px(y + h));
        self.gfx.round_rect(x0, y0, x1 - x0, y1 - y0, r * self.s, c);
    }

    /// `text` in at most `max_lines` lines of `max_w` base units.
    pub(crate) fn lines(&mut self, font: usize, size: f32, text: &str, max_w: f32, max_lines: usize) -> Vec<String> {
        let style = self.style(font, size);
        self.text.lines(style, text, max_w * self.s, max_lines)
    }

    /// A vertical gradient in base units.
    pub(crate) fn gradient(&mut self, x: f32, y: f32, w: f32, h: f32, top: Color, bottom: Color) {
        let (x0, y0) = (self.px(x), self.px(y));
        let (x1, y1) = (self.px(x + w), self.px(y + h));
        self.gfx.gradient(x0, y0, x1 - x0, y1 - y0, top, bottom);
    }

    /// A rounded box with a border `t` wide, painted as CSS does: the fill
    /// under the whole box, the border over it, so either may be see-through.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn bordered(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, t: f32, border: Color, fill: Color) {
        self.round_rect(x, y, w, h, r, fill);
        self.outline(x, y, w, h, r, t, border);
    }

    /// A dashed border (CSS `border: dashed`): dashes three borders long
    /// along the sides, the rounded corners whole.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dashed_outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, t: f32, c: Color) {
        let corner = r.max(t);
        for (cx, cy) in [(x, y), (x + w - corner, y), (x, y + h - corner), (x + w - corner, y + h - corner)] {
            self.clip(cx, cy, corner, corner);
            self.outline(x, y, w, h, r, t, c);
            self.unclip();
        }
        let dash = 3.0 * t;
        let along = |from: f32, to: f32| {
            // Whole dashes, spread evenly between the corners.
            let length = to - from;
            let n = ((length + dash) / (2.0 * dash)).floor().max(1.0);
            let gap = if n > 1.0 { (length - n * dash) / (n - 1.0) } else { 0.0 };
            (0..n as usize).map(move |i| from + i as f32 * (dash + gap)).collect::<Vec<f32>>()
        };
        for dx in along(x + corner + t, x + w - corner - t) {
            self.rect(dx, y, dash, t, c);
            self.rect(dx, y + h - t, dash, t, c);
        }
        for dy in along(y + corner + t, y + h - corner - t) {
            self.rect(x, dy, t, dash, c);
            self.rect(x + w - t, dy, t, dash, c);
        }
    }

    /// The border of a rounded box, `t` wide, inside it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, t: f32, c: Color) {
        let (x0, y0) = (self.px(x), self.px(y));
        let (x1, y1) = (self.px(x + w), self.px(y + h));
        self.gfx.round_outline(x0, y0, x1 - x0, y1 - y0, r * self.s, (t * self.s).max(1.0), c);
    }

    pub(crate) fn style(&self, font: usize, size: f32) -> Style {
        Style { font, px: (size * self.s).max(6.0) }
    }

    pub(crate) fn measure(&mut self, font: usize, size: f32, text: &str) -> f32 {
        let style = self.style(font, size);
        self.text.measure(style, text) / self.s
    }

    /// Text in a CSS line box of `line` height whose top is at `y`; returns
    /// the width drawn in base units.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn text_box(
        &mut self,
        font: usize,
        size: f32,
        line: f32,
        x: f32,
        y: f32,
        text: &str,
        c: Color,
        max_w: f32,
    ) -> f32 {
        let style = self.style(font, size);
        let baseline = self.px(y) + self.text.baseline_in(style, line * self.s);
        let x = self.px(x);
        self.text.draw_fit(self.gfx, style, x, baseline.round(), text, c, max_w * self.s) / self.s
    }

    /// Text centred horizontally on `cx`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn text_centred(&mut self, font: usize, size: f32, line: f32, cx: f32, y: f32, text: &str, c: Color) {
        let w = self.measure(font, size, text);
        self.text_box(font, size, line, cx - w / 2.0, y, text, c, w + 2.0);
    }

    pub(crate) fn icon(&mut self, icon: Icon, x: f32, y: f32, size: f32, c: Color) {
        let (x, y, size) = (self.px(x), self.px(y), self.px(size));
        self.text.draw_icon(self.gfx, icon, x, y, size, c);
    }

    /// Clips to a base-unit rectangle, within the clip already in effect.
    pub(crate) fn clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let (x0, y0) = (self.px(x) as i32, self.px(y) as i32);
        let (x1, y1) = (self.px(x + w) as i32, self.px(y + h) as i32);
        let mut r = (x0, y0, x1, y1);
        if let Some(&(px, py, pw, ph)) = self.clips.last() {
            r = (r.0.max(px), r.1.max(py), r.2.min(px + pw), r.3.min(py + ph));
        }
        let rect = (r.0, r.1, (r.2 - r.0).max(0), (r.3 - r.1).max(0));
        self.clips.push(rect);
        self.gfx.clip(Some(rect));
    }

    pub(crate) fn unclip(&mut self) {
        self.clips.pop();
        self.gfx.clip(self.clips.last().copied());
    }

    pub(crate) fn poster_key(&self, item: &Item, style: &CardStyle, scale: f32) -> ImageKey {
        let _ = scale;
        ImageKey { id: item.id, width: self.px(style.poster_w) as u32, height: self.px(style.poster_h) as u32 }
    }

    /// The poster texture and its age if ready; otherwise asks for it.
    pub(crate) fn poster(&mut self, item: &Item, style: &CardStyle, priority: i32) -> Option<(ImageTexture, f32)> {
        if item.poster.is_empty() {
            return None;
        }
        let key = self.poster_key(item, style, 1.0);
        self.images.get(key, priority, || Source::Url(item.poster.clone()))
    }

    pub(crate) fn prefetch(&mut self, item: &Item, style: &CardStyle, priority: i32) {
        if !item.poster.is_empty() {
            let key = self.poster_key(item, style, 1.0);
            self.images.prefetch(key, priority, || Source::Url(item.poster.clone()));
        }
    }
}

/// "4K", "HD" or nothing, as on the web card.
pub fn quality_label(quality: u16) -> Option<&'static str> {
    match quality {
        2160.. => Some("4K"),
        720..=2159 => Some("HD"),
        _ => None,
    }
}

pub fn rating_text(value: f32) -> String {
    if value > 0.0 { format!("{value:.1}") } else { "—".to_owned() }
}

pub(crate) fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t)
}

pub(crate) struct CardDraw<'a> {
    pub(crate) x: f32,
    pub(crate) y: f32,
    /// None: an empty card of a row or grid still loading.
    pub(crate) item: Option<&'a Item>,
    pub(crate) style: CardStyle,
    pub(crate) focused: bool,
    /// 1 normally; up to 1 + FOCUS_SCALE while focused.
    pub(crate) scale: f32,
    pub(crate) poster: Option<(ImageTexture, f32)>,
    /// Seconds the card has had the focus (for the scrolling title).
    pub(crate) focus_age: f64,
    /// A badge in the top right instead of new episodes' «+N» (the
    /// history's «S2E5», «I'm watching»'s «3 new»), amber when it tells
    /// what is new.
    pub(crate) badge: Option<&'a str>,
    pub(crate) badge_new: bool,
    /// No year badge (the history's series cards).
    pub(crate) hide_year: bool,
}

impl CardDraw<'_> {
    /// The poster's box, grown around its centre.
    fn poster_box(&self) -> (f32, f32, f32, f32) {
        let b = CardStyle::BORDER;
        let (w, h) = (self.style.poster_w, self.style.poster_h);
        let (cx, cy) = (self.x + b + w / 2.0, self.y + b + h / 2.0);
        let (sw, sh) = (w * self.scale, h * self.scale);
        (cx - sw / 2.0, cy - sh / 2.0, sw, sh)
    }
}

/// How much a card is grown: the focused one grows in, the one that just
/// lost the focus shrinks back.
pub(crate) fn card_scale(b: &Browse, key: FocusKey, now: f64) -> f32 {
    if key == b.focus {
        1.0 + FOCUS_SCALE * ease(((now - b.focus_since) / FOCUS_GROW) as f32)
    } else if key == b.focus_prev.0 {
        1.0 + FOCUS_SCALE * (1.0 - ease(((now - b.focus_prev.1) / FOCUS_GROW) as f32))
    } else {
        1.0
    }
}

/// Draws the current browsing page, the menu over it, the clock and the
/// toast.
pub fn draw(p: &mut Painter, b: &Browse) {
    let shift = p.px(pin_shift(b));
    p.gfx.shift_x = shift;
    // Another section: its content fades in and settles 10 px up (160 ms).
    if b.fade.get().0 != b.menu.selected {
        b.fade.set((b.menu.selected, p.now));
    }
    let v = ease(((p.now - b.fade.get().1) / SECTION_FADE) as f32);
    p.gfx.alpha = v;
    p.gfx.shift_y = 10.0 * (1.0 - v);
    match b.menu.selected {
        MenuId::Home => draw_home(p, b),
        MenuId::Profile => draw_profile(p, b),
        m if m.section().is_some() => draw_grid(p, b),
        m if crate::pages::Pages::handles(m) => {
            {
                let mut drawn = b.drawn.borrow_mut();
                drawn.retry = None;
                drawn.chips.clear();
                drawn.dropdown = None;
            }
            b.pages.draw(m, p, b.view, b.area == browse::Area::Content);
        }
        m => draw_placeholder(p, b, m),
    }
    p.gfx.alpha = 1.0;
    p.gfx.shift_y = 0.0;
    p.gfx.shift_x = 0.0;
    draw_menu(p, b);
    p.gfx.shift_x = shift;
    draw_clock(p, b.view);
    draw_toast(p, b);
    p.gfx.shift_x = 0.0;
}

/// How far right the content is drawn: beside the menu kept open
/// (pinSideMenu), whose width less the folded menu's it is.
pub fn pin_shift(b: &Browse) -> f32 {
    if b.pinned { MENU_W_OPEN - MENU_W } else { 0.0 }
}

fn draw_home(p: &mut Painter, b: &Browse) {
    let (view_w, view_h) = b.view;
    let now = p.now;
    {
        let mut drawn = b.drawn.borrow_mut();
        drawn.retry = None;
        drawn.chips.clear();
        drawn.dropdown = None;
    }
    if b.feed.home_failed().is_some() {
        draw_offline(p, b, MENU_W + (view_w - MENU_W) / 2.0, view_h / 2.0 - 60.0, true);
        return;
    }
    let mut cards = Vec::new();
    // Row titles do not scroll sideways; cards are cut at the shelf's edge.
    for r in b.shown_rows() {
        let row = &b.feed.rows[r];
        let y = b.row_y(r, now);
        let on_screen = y + ROW_H > 0.0 && y < view_h;
        if !on_screen && (y + ROW_H < -ROW_PITCH || y > view_h + ROW_PITCH) {
            continue;
        }
        if on_screen {
            p.text_box(
                BOLD,
                22.0,
                ROW_TITLE_H,
                ROW_LEFT,
                y,
                tr(p.lang, row.title_key),
                WHITE,
                view_w - ROW_LEFT - 48.0,
            );
        }
        let count = row.card_count();
        let sx = b.home.scroll_x[r].value(now).round();
        let first_visible = ((sx - 250.0) / browse::CARD_STEP).floor().max(0.0) as usize;
        let last_visible = ((view_w - ROW_LEFT + sx) / browse::CARD_STEP).ceil().max(0.0) as usize;
        let from = first_visible.saturating_sub(2);
        // Two empty cards after the last while the next page loads.
        let extra = if row.loading_more { 2 } else { 0 };
        let to = (last_visible + 3).min(count + extra);
        let row_distance = (r as i32 - b.home.row as i32).abs();
        for c in from..to {
            let item = row.items.get(c);
            let visible = on_screen && c >= first_visible && c <= last_visible;
            let anchor = if r == b.home.row { b.home.col } else { first_visible };
            let priority = row_distance * 100 + (c as i32 - anchor as i32).abs();
            if visible {
                let poster = item.and_then(|i| p.poster(i, &ROW_CARD, priority));
                let key = FocusKey::Home(r, c);
                let focused = b.area == Area::Content && r == b.home.row && c == b.home.col;
                cards.push(CardDraw {
                    x: b.card_x(r, c, now),
                    y: y + ROW_CARDS_Y,
                    item,
                    style: ROW_CARD,
                    focused,
                    scale: card_scale(b, key, now),
                    poster,
                    focus_age: now - b.focus_since,
                    badge: None,
                    badge_new: false,
                    hide_year: false,
                });
            } else if let Some(item) = item {
                p.prefetch(item, &ROW_CARD, 10_000 + priority);
            }
        }
    }
    p.clip(ROW_CLIP_LEFT, 0.0, view_w - ROW_CLIP_LEFT, view_h);
    draw_cards(p, &cards);
    p.unclip();
}

/// «No connection to the server» with a retry button; `retrying` adds that
/// the app tries again by itself.
fn draw_offline(p: &mut Painter, b: &Browse, cx: f32, y: f32, retrying: bool) {
    let lang = p.lang;
    p.text_centred(MEDIUM, 28.0, 36.0, cx, y, tr(lang, "noConnection"), WHITE);
    if retrying {
        p.text_centred(REGULAR, 20.0, 28.0, cx, y + 44.0, tr(lang, "retrying"), SOFT);
    }
    let label = tr(lang, "retry");
    let w = p.measure(MEDIUM, 22.0, label) + 80.0;
    let (bx, by, bh) = (cx - w / 2.0, y + 96.0, 62.0);
    let focused = b.area == Area::Content;
    if focused {
        p.bordered(bx, by, w, bh, 8.0, 2.0, WHITE, RED);
    } else {
        p.round_rect(bx, by, w, bh, 8.0, theme::RAISED);
    }
    p.text_centred(MEDIUM, 22.0, bh, cx, by, label, WHITE);
    b.drawn.borrow_mut().retry = Some([bx, by, w, bh]);
}

fn draw_grid(p: &mut Painter, b: &Browse) {
    let (Some(view), Some(data), Some(section)) = (b.grid(), b.grid_data(), b.menu.selected.section()) else { return };
    let (view_w, view_h) = b.view;
    let now = p.now;
    let lang = p.lang;
    let left = MENU_W + GRID_PAD_X;
    let title = tr(lang, section.title_key());
    let tw = p.text_box(BOLD, 32.0, 37.5, left, GRID_TITLE_TOP, title, WHITE, view_w - left - GRID_PAD_X - 220.0);
    // Where the focus is among all the titles (proposal 10).
    if data.total_items > 0 {
        let n = if view.area == GridArea::Cards { view.index + 1 } else { 0 };
        let total = i18n::group_digits(data.total_items as u64, lang);
        let counter = if n > 0 {
            tr_with(lang, "positionOf", &[("n", &i18n::group_digits(n as u64, lang)), ("total", &total)])
        } else {
            total
        };
        let style = p.style(BOLD, 32.0);
        let baseline = p.px(GRID_TITLE_TOP) + p.text.baseline_in(style, 37.5 * p.s);
        let small = p.style(REGULAR, 24.0);
        let x = p.px(left + tw + 18.0);
        p.text.draw_fit(p.gfx, small, x, baseline.round(), &counter, MUTED, 400.0 * p.s);
    }
    let grid_top = draw_filters(p, b, section, left, FILTERS_TOP, view_w - left - GRID_PAD_X);
    b.drawn.borrow_mut().grid_top = grid_top;

    let (columns, style) = b.grid_layout();
    let (_, pitch_y) = b.grid_pitch();
    let scroll = view.scroll_y.value(now).round();
    let bottom = view_h - GRID_BOTTOM_PAD;
    let count = b.grid_cards(section);
    let mut cards = Vec::new();
    if data.items.is_empty() && !data.loading {
        let cx = MENU_W + (view_w - MENU_W) / 2.0;
        match &data.failed {
            Some(_) => draw_offline(p, b, cx, grid_top + 120.0, true),
            None => {
                b.drawn.borrow_mut().retry = None;
                p.text_centred(REGULAR, 18.0, 24.0, cx, grid_top + 120.0, tr(lang, "errorNoItems"), GREY);
            }
        }
    } else {
        b.drawn.borrow_mut().retry = None;
        let first_row = ((scroll - style.height()) / pitch_y).floor().max(0.0) as usize;
        let last_row = ((scroll + bottom - grid_top) / pitch_y).ceil().max(0.0) as usize;
        let focus_row = view.index / columns;
        let from = first_row.saturating_sub(1) * columns;
        let to = ((last_row + 2) * columns).min(count);
        for i in from..to {
            let row = i / columns;
            let item = data.items.get(i);
            let priority = (row as i32 - focus_row as i32).abs() * 20 + (i as i32 - view.index as i32).abs();
            let (x, y) = b.grid_cell(view, i, now);
            if y + style.height() > grid_top && y < bottom {
                let poster = item.and_then(|item| p.poster(item, &style, priority));
                let key = FocusKey::Grid(section, i);
                let focused =
                    b.area == Area::Content && view.area == GridArea::Cards && i == view.index && item.is_some();
                cards.push(CardDraw {
                    x,
                    y,
                    item,
                    style,
                    focused,
                    scale: card_scale(b, key, now),
                    poster,
                    focus_age: now - b.focus_since,
                    badge: None,
                    badge_new: false,
                    hide_year: false,
                });
            } else if let Some(item) = item {
                p.prefetch(item, &style, 10_000 + priority);
            }
        }
    }
    // The grid scrolls under the pinned title and filters; the focused
    // card's border and shadow may spill into the grid's padding.
    p.clip(MENU_W, grid_top, view_w - MENU_W, bottom - grid_top);
    draw_cards(p, &cards);
    if data.loading_more {
        let rows = count.div_ceil(columns) as f32;
        let y = grid_top + GRID_CELL_MARGIN + rows * pitch_y - scroll;
        if y < bottom {
            let cx = MENU_W + (view_w - MENU_W) / 2.0;
            draw_spinner(p, cx - 80.0, y + 12.0, 12.0);
            p.text_box(REGULAR, 14.0, 24.0, cx - 60.0, y, tr(lang, "loadingMore"), SOFT, 300.0);
        }
    }
    p.unclip();
    draw_dropdown(p, b, section);
}

/// The waiting ring (the owner asked for something smooth instead of the
/// dots, 21 Dec 2026): a faint track and a red arc that turns steadily
/// while it stretches and shrinks with ease, as the web app's .spinner
/// ring turns. The arc is a row of round caps a pixel apart.
pub(crate) fn draw_spinner(p: &mut Painter, cx: f32, cy: f32, radius: f32) {
    let stroke = (radius * 0.2).clamp(3.0, 6.0);
    let (outer, half) = (radius + stroke / 2.0, stroke / 2.0);
    p.outline(cx - outer, cy - outer, 2.0 * outer, 2.0 * outer, outer, stroke, Color([255, 255, 255, 28]));
    let (tail, head) = spinner_arc(p.now);
    let n = ((head - tail) * radius).ceil().max(2.0) as usize;
    for i in 0..n {
        let a = tail + (head - tail) * i as f32 / (n - 1) as f32;
        let (x, y) = (cx + a.sin() * radius, cy - a.cos() * radius);
        p.round_rect(x - half, y - half, stroke, stroke, half, RED);
    }
}

/// The arc's ends, radians clockwise from the top: the whole turns once in
/// 1.6 s; within each 1.4 s the head runs 270° ahead (ease in and out),
/// then the tail catches up; each cycle starts where the last ended.
fn spinner_arc(now: f64) -> (f32, f32) {
    use std::f32::consts::TAU;
    const CYCLE: f64 = 1.4;
    const REACH: f32 = 0.75 * TAU;
    const MIN: f32 = 0.06 * TAU;
    let ease = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let cycles = (now / CYCLE).floor();
    let phase = ((now / CYCLE) - cycles) as f32;
    let base = (now / 1.6 * TAU as f64 % TAU as f64) as f32 + (cycles % 4.0) as f32 * REACH;
    let head = base + MIN + REACH * ease(phase * 2.0);
    let tail = base + REACH * ease(phase * 2.0 - 1.0);
    (tail, head)
}

/// The filter chips (CategoryScreen's category-filters), wrapped to the
/// width; returns the top of the cards below them.
fn draw_filters(p: &mut Painter, b: &Browse, section: Section, x0: f32, y0: f32, width: f32) -> f32 {
    let Some(view) = b.grid() else { return GRID_TOP };
    let kinds = browse::filter_kinds(section);
    let filters = &b.feed.grids[section.index()].filters;
    let chips = b.chip_count(section);
    let in_filters = b.area == Area::Content && view.area == GridArea::Filters;
    let (mut x, mut y) = (x0, y0);
    let mut rects = Vec::with_capacity(chips);
    for i in 0..chips {
        let kind = kinds.get(i).copied();
        let (label, value) = match kind {
            Some(k) => {
                let (label, value) = b.chip_text(section, k);
                (Some(format!("{label}:")), value)
            }
            None => (None, tr(p.lang, "reset").to_owned()),
        };
        let lw = label.as_ref().map_or(0.0, |l| p.measure(REGULAR, 20.0, l));
        let vw = p.measure(MEDIUM, 20.0, &value);
        let w = 2.0 + 18.0 + lw + if label.is_some() { 8.0 } else { 0.0 } + vw + 18.0 + 2.0;
        if x + w > x0 + width && x > x0 {
            x = x0;
            y += CHIP_H + CHIP_GAP;
        }
        let focused = in_filters && view.filter_focus == i;
        let set = kind.is_some_and(|k| browse::filter_set(filters, k));
        if focused {
            p.bordered(x, y, w, CHIP_H, 6.0, 2.0, RED, CARD_BG);
            p.round_rect(x + 2.0, y + 2.0, w - 4.0, CHIP_H - 4.0, 4.0, FILTER_FOCUS_BG);
        } else {
            p.round_rect(x, y, w, CHIP_H, 6.0, CARD_BG);
            if set {
                p.round_rect(x, y, w, CHIP_H, 6.0, FILTER_SET_BG);
            }
        }
        let mut tx = x + 20.0;
        if let Some(label) = &label {
            let color = if focused { FILTER_LABEL_FOCUSED } else { FILTER_LABEL };
            p.text_box(REGULAR, 20.0, 23.4, tx, y + 14.0, label, color, lw + 2.0);
            tx += lw + 8.0;
        }
        let value_color = if set && !focused { FILTER_VALUE_SET } else { WHITE };
        p.text_box(MEDIUM, 20.0, 23.4, tx, y + 14.0, &value, value_color, vw + 2.0);
        rects.push([x, y, w, CHIP_H]);
        x += w + CHIP_GAP;
    }
    let top = y + CHIP_H + (GRID_TOP - FILTERS_TOP - CHIP_H);
    b.drawn.borrow_mut().chips = rects;
    top
}

/// The open filter list (category-filter-dropdown), under its chip.
fn draw_dropdown(p: &mut Painter, b: &Browse, section: Section) {
    let Some(view) = b.grid() else { return };
    let Some(d) = &view.dropdown else {
        b.drawn.borrow_mut().dropdown = None;
        return;
    };
    let index = browse::filter_kinds(section).iter().position(|&k| k == d.kind).unwrap_or(0);
    let Some(chip) = b.drawn.borrow().chips.get(index).copied() else { return };
    let options = b.options(section, d.kind);
    let rows = b.dropdown_rows().min(options.len());
    let widest = options.iter().map(|o| p.measure(REGULAR, 20.0, o)).fold(0.0f32, f32::max) + 36.0 + 2.0;
    let w = chip[2].max(DROPDOWN_MIN_W).max(widest.min(420.0));
    let (x, y, h) = (chip[0], chip[1] + chip[3] + 4.0, rows as f32 * OPTION_H + 2.0);
    p.gfx.shadow(p.px(x), p.px(y + 6.0), p.px(w), p.px(h), 16.0 * p.s, SHADOW);
    p.bordered(x, y, w, h, 6.0, 1.0, DROPDOWN_BORDER, CARD_BG);
    for (row, i) in (d.first..d.first + rows).enumerate() {
        let Some(option) = options.get(i) else { break };
        let oy = y + 1.0 + row as f32 * OPTION_H;
        if i == d.focus {
            p.rect(x + 1.0, oy, w - 2.0, OPTION_H, RED);
        }
        p.text_box(REGULAR, 20.0, OPTION_H, x + 19.0, oy, option, WHITE, w - 38.0);
    }
    if options.len() > rows {
        // Where the visible part is in the whole list.
        let bar_h = (h - 8.0) * rows as f32 / options.len() as f32;
        let bar_y = y + 4.0 + (h - 8.0 - bar_h) * d.first as f32 / (options.len() - rows).max(1) as f32;
        p.round_rect(x + w - 6.0, bar_y, 3.0, bar_h, 1.5, Color([255, 255, 255, 90]));
    }
    b.drawn.borrow_mut().dropdown = Some([x, y + 1.0, w, rows as f32 * OPTION_H]);
}

fn draw_placeholder(p: &mut Painter, b: &Browse, id: MenuId) {
    let (view_w, view_h) = b.view;
    let left = MENU_W + GRID_PAD_X;
    p.text_box(BOLD, 32.0, 37.5, left, GRID_TITLE_TOP, id.label(p.lang), WHITE, view_w - left);
    let line = tr_with(p.lang, "sectionLater", &[("n", &id.stage().to_string())]);
    let cx = MENU_W + (view_w - MENU_W) / 2.0;
    p.text_centred(REGULAR, 26.0, 32.0, cx, view_h / 2.0 - 16.0, &line, MUTED);
}

/// The profile page (src/screens/UserScreen.tsx, user.css).
fn draw_profile(p: &mut Painter, b: &Browse) {
    let lang = p.lang;
    let (view_w, view_h) = b.view;
    let left = MENU_W + 60.0;
    p.text_box(BOLD, 40.0, 48.0, left, 48.0, tr(lang, "profile"), WHITE, view_w - left);
    {
        let mut drawn = b.drawn.borrow_mut();
        drawn.logout = None;
        drawn.retry = None;
    }
    let Some(user) = &b.profile.user else {
        if b.profile.failed {
            draw_offline(p, b, MENU_W + (view_w - MENU_W) / 2.0, view_h / 2.0 - 60.0, true);
        } else {
            draw_spinner(p, MENU_W + (view_w - MENU_W) / 2.0, view_h / 2.0, 20.0);
        }
        return;
    };
    let (cx, cy, cw) = (left, 128.0, 800.0f32.min(view_w - left - 60.0));
    let ch = 40.0 + 150.0 + 40.0;
    p.round_rect(cx, cy, cw, ch, 10.0, CARD_BG);
    // Avatar: the picture, or the first letter on red.
    let (ax, ay) = (cx + 40.0, cy + 40.0);
    let avatar = (!user.avatar.is_empty()).then(|| {
        let key =
            ImageKey { id: url_hash(&user.avatar) | 1 << 63, width: p.px(150.0) as u32, height: p.px(150.0) as u32 };
        p.images.get(key, 0, || Source::Url(user.avatar.clone()))
    });
    match avatar.flatten() {
        Some((t, age)) => {
            p.round_rect(ax, ay, 150.0, 150.0, 75.0, CARD_BG);
            let alpha = (255.0 * (age / FADE_IN).min(1.0)) as u8;
            let (x0, y0, x1, y1) = (p.px(ax), p.px(ay), p.px(ax + 150.0), p.px(ay + 150.0));
            p.gfx.image(&t, x0, y0, x1 - x0, y1 - y0, 75.0 * p.s, alpha);
        }
        None => {
            p.round_rect(ax, ay, 150.0, 150.0, 75.0, RED);
            let initial: String = user.username.chars().next().map_or("?".into(), |c| c.to_uppercase().collect());
            p.text_centred(BOLD, 60.0, 150.0, ax + 75.0, ay, &initial, WHITE);
        }
    }
    let ix = ax + 150.0 + 40.0;
    let iw = cx + cw - 40.0 - ix;
    let name = if user.username.is_empty() { "Unknown" } else { &user.username };
    p.text_box(BOLD, 36.0, 44.0, ix, ay, name, WHITE, iw);
    let mut y = ay + 60.0;
    let label = tr(lang, "subscription");
    let lw = p.text_box(REGULAR, 18.0, 30.0, ix, y, label, GREY, iw);
    let (badge, fg, bg) = if user.active {
        (tr(lang, "subscriptionActive"), GREEN, theme::POSITIVE_SOFT)
    } else {
        (tr(lang, "subscriptionInactive"), RED, Color([229, 9, 20, 51]))
    };
    let badge = badge.to_uppercase();
    let bw = p.measure(BOLD, 16.0, &badge) + 28.0;
    p.round_rect(ix + lw + 12.0, y + 1.0, bw, 28.0, 14.0, bg);
    p.text_box(BOLD, 16.0, 28.0, ix + lw + 26.0, y + 1.0, &badge, fg, bw);
    if user.active {
        y += 40.0;
        let date = format_date(user.end_time as i64, lang);
        let lw = p.text_box(REGULAR, 18.0, 28.0, ix, y, tr(lang, "expires"), GREY, iw);
        p.text_box(REGULAR, 20.0, 28.0, ix + lw + 12.0, y, &date, WHITE, iw - lw);
        y += 34.0;
        let lw = p.text_box(REGULAR, 18.0, 28.0, ix, y, tr(lang, "daysLeft"), GREY, iw);
        p.text_box(REGULAR, 20.0, 28.0, ix + lw + 12.0, y, &user.days.to_string(), WHITE, iw - lw);
    }
    // Logout: the page's only button, focused whenever the page is.
    let text = tr(lang, "logout");
    let w = p.measure(MEDIUM, 22.0, text) + 80.0;
    let (bx, by, bh) = (cx, cy + ch + 40.0, 62.0);
    if b.area == Area::Content {
        p.bordered(bx, by, w, bh, 8.0, 2.0, WHITE, RED);
    } else {
        p.round_rect(bx, by, w, bh, 8.0, theme::RAISED);
    }
    p.text_centred(MEDIUM, 22.0, bh, bx + w / 2.0, by, text, WHITE);
    b.drawn.borrow_mut().logout = Some([bx, by, w, bh]);
}

/// formatUnixDate: day.month.year, or month/day/year in English.
fn format_date(unix: i64, lang: Lang) -> String {
    match crate::kinopub::local_time(unix) {
        Some((y, m, d, ..)) if lang == Lang::En => format!("{m}/{d}/{y}"),
        Some((y, m, d, ..)) => format!("{d:02}.{m:02}.{y}"),
        None => "—".to_owned(),
    }
}

pub(crate) fn draw_cards(p: &mut Painter, cards: &[CardDraw]) {
    let normal: Vec<&CardDraw> = cards.iter().filter(|c| !c.focused && c.scale <= 1.0).collect();
    card_pass(p, &normal);
    // Cards still shrinking back, then the focused one, over the others.
    let shrinking: Vec<&CardDraw> = cards.iter().filter(|c| !c.focused && c.scale > 1.0).collect();
    card_pass(p, &shrinking);
    for c in cards.iter().filter(|c| c.focused) {
        card_pass(p, &[c]);
    }
}

pub(crate) fn card_pass(p: &mut Painter, cards: &[&CardDraw]) {
    let b = CardStyle::BORDER;
    // Focused card: shadow and a red frame around the poster and its
    // caption; the caption itself stays dark (the owner's colour scheme A,
    // 21 Dec 2026: red is the focus, not a fill).
    for c in cards.iter().filter(|c| c.focused) {
        let (x, y, w, h) = c.poster_box();
        let bottom = y + h + c.style.title_line * 2.0 + b;
        let (x0, y0) = (p.px(x - b), p.px(y - b + 8.0));
        p.gfx.shadow(x0, y0, p.px(w + 2.0 * b), p.px(bottom - y + b), 14.0 * p.s, SHADOW);
        p.round_rect(x - b, y - b, w + 2.0 * b, bottom - y + b, 4.0, RED);
        p.round_rect(x, y + h - 2.0, w, bottom - b - (y + h) + 2.0, 2.0, theme::SURFACE);
    }
    for c in cards.iter().filter(|c| c.poster.is_none_or(|(_, age)| age < FADE_IN)) {
        let (x, y, w, h) = c.poster_box();
        p.round_rect(x, y, w, h, 2.0, CARD_BG);
    }
    for c in cards {
        if let Some((t, age)) = &c.poster {
            let (x, y, w, h) = c.poster_box();
            let (x0, y0) = (p.px(x), p.px(y));
            let (x1, y1) = (p.px(x + w), p.px(y + h));
            let alpha = (255.0 * (age / FADE_IN).min(1.0)) as u8;
            p.gfx.image(t, x0, y0, x1 - x0, y1 - y0, 2.0 * p.s, alpha);
        }
    }
    for c in cards {
        match c.item {
            Some(item) => card_overlays(p, c, item),
            None => {
                // An empty card: two title bars.
                let (x, y, w, h) = c.poster_box();
                let line = c.style.title_line;
                p.round_rect(x, y + h + line * 0.3, w * 0.8, line * 0.45, 3.0, SKELETON_LINE);
                p.round_rect(x, y + h + line * 1.3, w * 0.5, line * 0.45, 3.0, SKELETON_LINE);
            }
        }
    }
    for c in cards {
        let Some(item) = c.item else { continue };
        let (x, y, w, h) = c.poster_box();
        let style = p.style(BOLD, c.style.title_px);
        let title = i18n::card_title(&item.title, p.lang);
        let width = c.style.poster_w * p.s;
        let lines = p.text.lines(style, title, width, 2);
        let top = y + h;
        let cut = lines.len() == 2 && lines[1].ends_with('…');
        for (i, line) in lines.iter().enumerate() {
            let ly = top + i as f32 * c.style.title_line;
            if i == 1 && cut && c.focused && c.focus_age > MARQUEE_DELAY {
                marquee(p, c, title, &lines[0], x, ly, w);
            } else {
                p.text_box(BOLD, c.style.title_px, c.style.title_line, x, ly, line, WHITE, w + 1.0);
            }
        }
    }
}

/// The rest of a cut title, scrolling on the second line: it rests, moves
/// to its end, rests, and starts over (proposal 9).
#[allow(clippy::too_many_arguments)]
fn marquee(p: &mut Painter, c: &CardDraw, title: &str, first: &str, x: f32, y: f32, w: f32) {
    let rest = title.strip_prefix(first).unwrap_or(title).trim_start();
    let rest_w = p.measure(BOLD, c.style.title_px, rest);
    let travel = (rest_w - w).max(0.0);
    let run = travel as f64 / MARQUEE_SPEED as f64;
    let cycle = MARQUEE_REST + run + MARQUEE_REST;
    let t = (c.focus_age - MARQUEE_DELAY) % cycle;
    let offset = if t < MARQUEE_REST { 0.0 } else { (((t - MARQUEE_REST) * MARQUEE_SPEED as f64) as f32).min(travel) };
    p.clip(x, y, w, c.style.title_line);
    p.text_box(BOLD, c.style.title_px, c.style.title_line, x - offset.round(), y, rest, WHITE, rest_w + 4.0);
    p.unclip();
}

/// Quality and year badges, new episodes, the ratings bar and the bar of
/// watched episodes.
pub(crate) fn card_overlays(p: &mut Painter, c: &CardDraw, item: &Item) {
    let st = &c.style;
    let (px0, py0, pw, ph) = c.poster_box();
    let badge = |p: &mut Painter, x_right: Option<f32>, x: f32, y: f32, text: &str, font: usize, bg: Color| {
        let tw = p.measure(font, st.badge_px, text);
        let (w, h) = (tw + 2.0 * st.badge_pad_h, st.badge_px * 1.2 + 2.0 * st.badge_pad_v);
        let x = x_right.map_or(x, |r| r - w);
        p.round_rect(x, y, w, h, 3.0, bg);
        let fg = if bg == theme::ATTENTION { theme::ON_ATTENTION } else { WHITE };
        p.text_box(font, st.badge_px, st.badge_px * 1.2, x + st.badge_pad_h, y + st.badge_pad_v, text, fg, tw + 2.0);
        h
    };
    if let Some(q) = quality_label(item.quality) {
        badge(p, None, px0 + 8.0, py0 + 8.0, q, BOLD, BADGE_BG);
    }
    let right = px0 + pw - 8.0;
    let mut y = py0 + 8.0;
    if item.year > 0 && !c.hide_year {
        y += badge(p, Some(right), 0.0, y, &item.year.to_string(), BOLD, BADGE_BG) + 4.0;
    }
    let episodes = item.episodes.filter(|e| e.total > 0);
    if let Some(text) = c.badge {
        badge(p, Some(right), 0.0, y, text, BOLD, if c.badge_new { theme::ATTENTION } else { BADGE_BG });
    } else if let Some(e) = episodes.filter(|e| e.new > 0) {
        badge(p, Some(right), 0.0, y, &format!("+{}", e.new), BOLD, theme::ATTENTION);
    }
    // Watched episodes, or how much of a film was watched, along the bottom
    // edge (proposal 6).
    let watched = match episodes {
        Some(e) => Some((e.watched as f32 / e.total as f32).clamp(0.0, 1.0)),
        None => (item.watched > 0.0).then_some(item.watched.min(1.0)),
    };
    if let Some(share) = watched {
        p.rect(px0, py0 + ph - 4.0, pw, 4.0, PROGRESS_BG);
        p.rect(px0, py0 + ph - 4.0, (pw * share).round(), 4.0, PROGRESS);
    }
    if item.imdb <= 0.0 && item.kinopoisk <= 0.0 && item.percent == 0 {
        return;
    }
    // Ratings bar: three equal columns (left, centre, right) inside 6 px.
    let h = st.rating_icon.max(st.ratings_px) + 8.0;
    let (bx, by, bw) = (px0 + 6.0, py0 + ph - 6.0 - h - if watched.is_some() { 2.0 } else { 0.0 }, pw - 12.0);
    p.round_rect(bx, by, bw, h, 4.0, RATINGS_BG);
    let inner_w = bw - 12.0;
    let col_w = (inner_w - 8.0) / 3.0;
    let percent = if item.percent > 0 { format!("{}%", item.percent) } else { "—".to_owned() };
    let groups = [
        (Icon::Imdb, rating_text(item.imdb)),
        (Icon::Kinopoisk, rating_text(item.kinopoisk)),
        (Icon::ThumbUp, percent),
    ];
    for (i, (icon, value)) in groups.iter().enumerate() {
        let tw = p.measure(BOLD, st.ratings_px, value);
        let content = st.rating_icon + 2.0 + st.rating_gap + tw;
        let col_x = bx + 6.0 + i as f32 * (col_w + 4.0);
        let x = match i {
            0 => col_x,
            1 => col_x + (col_w - content) / 2.0,
            _ => col_x + col_w - content,
        };
        p.icon(*icon, x, by + (h - st.rating_icon) / 2.0, st.rating_icon, WHITE);
        let tx = x + st.rating_icon + 2.0 + st.rating_gap;
        p.text_box(
            BOLD,
            st.ratings_px,
            st.ratings_px,
            tx,
            by + (h - st.ratings_px) / 2.0,
            value,
            RATING_TEXT,
            tw + 2.0,
        );
    }
}

pub(crate) fn draw_menu(p: &mut Painter, b: &Browse) {
    let view_h = b.view.1;
    let open = b.menu_open();
    // Opening and closing, it widens and narrows (180 ms) and its labels
    // fade; kept open (pinSideMenu), it shows its labels with or without
    // the focus.
    if b.menu_anim.get().0 != open {
        b.menu_anim.set((open, p.now));
    }
    let v = ease(((p.now - b.menu_anim.get().1) / MENU_SLIDE) as f32);
    let openness = if b.pinned {
        1.0
    } else if open {
        v
    } else {
        1.0 - v
    };
    let labels = openness;
    let w = MENU_W + (MENU_W_OPEN - MENU_W) * openness;
    // Opaque: the expanded menu covers the content instead of pushing it
    // aside (the web app's 95 % would let posters show through).
    p.rect(0.0, 0.0, w, view_h, theme::SURFACE);
    p.rect(w - 1.0, 0.0, 1.0, view_h, MENU_LINE);
    let logo = if labels > 0.5 { "KPuppy" } else { "K" };
    let lw = p.measure(BOLD, 20.0, logo);
    p.text_box(BOLD, 20.0, 23.4, (w - lw) / 2.0, MENU_PAD + 10.0, logo, RED, lw + 2.0);

    let list_bottom = browse::menu_list_bottom(view_h);
    let scroll = b.menu.scroll.value(p.now).round();
    p.clip(0.0, MENU_LIST_TOP, w, list_bottom - MENU_LIST_TOP);
    for i in 0..MENU_LIST_LEN {
        let y = MENU_LIST_TOP + browse::menu_item_offset(i) - scroll;
        if y + MENU_ITEM_H < MENU_LIST_TOP || y > list_bottom {
            continue;
        }
        menu_item(p, b, i, y, w, open, labels);
        if MenuId::ALL[i].separator_after() {
            p.rect(16.0, y + MENU_ITEM_H + 4.0 + 10.0, w - 32.0, 1.0, MENU_LINE);
        }
    }
    p.unclip();
    let profile_top = browse::menu_profile_top(view_h);
    p.rect(0.0, profile_top - 8.0 - 8.0 - 1.0, w - 1.0, 1.0, MENU_LINE);
    menu_item(p, b, MenuId::ALL.len() - 1, profile_top, w, open, labels);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn menu_item(p: &mut Painter, b: &Browse, i: usize, y: f32, w: f32, open: bool, labels: f32) {
    let id = MenuId::ALL[i];
    let focused = open && b.menu.focus == i;
    let selected = b.menu.selected == id;
    if focused {
        p.rect(0.0, y, w - 1.0, MENU_ITEM_H, MENU_FOCUS);
    } else if selected {
        p.rect(0.0, y, w - 1.0, MENU_ITEM_H, Color([255, 255, 255, 13]));
    }
    if b.pointer_active && b.menu.hover == Some(i) && !focused {
        p.rect(0.0, y, w - 1.0, MENU_ITEM_H, Color([255, 255, 255, 26]));
    }
    if selected {
        p.rect(0.0, y, 3.0, MENU_ITEM_H, RED);
    }
    let color = if focused || selected { WHITE } else { MENU_ICON };
    p.icon(id.icon(), 3.0 + 16.0 + 6.0, y + (MENU_ITEM_H - 36.0) / 2.0, 36.0, color);
    if labels > 0.0 {
        let x = 3.0 + 16.0 + 48.0 + 16.0;
        let c = WHITE.with_alpha((255.0 * labels) as u8);
        p.text_box(REGULAR, 18.0, MENU_ITEM_H, x, y, id.label(p.lang), c, (w - x - 8.0).max(0.0));
    }
}

/// Hours and minutes in the top right corner (proposal 17): 24-hour, or
/// 12-hour in English.
pub fn clock_text(unix: i64, lang: Lang) -> Option<String> {
    let (_, _, _, h, m, _) = crate::kinopub::local_time(unix)?;
    Some(if lang == Lang::En {
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{h12}:{m:02} {}", if h < 12 { "AM" } else { "PM" })
    } else {
        format!("{h}:{m:02}")
    })
}

/// Where the clock in the top right corner begins: what sits at the top of
/// a page ends before it.
pub(crate) fn clock_left(p: &mut Painter, view_w: f32) -> f32 {
    match clock_text(p.unix, p.lang) {
        Some(text) => view_w - 24.0 - (p.measure(MEDIUM, 26.0, &text) + 28.0),
        None => view_w - 24.0,
    }
}

pub(crate) fn draw_clock(p: &mut Painter, view: (f32, f32)) {
    let Some(text) = clock_text(p.unix, p.lang) else { return };
    let w = p.measure(MEDIUM, 26.0, &text) + 28.0;
    let (x, y) = (view.0 - 24.0 - w, 16.0 + p.top_inset);
    p.round_rect(x, y, w, 44.0, 10.0, Color([0, 0, 0, 150]));
    p.text_box(MEDIUM, 26.0, 44.0, x + 14.0, y, &text, RATING_TEXT, w);
}

pub(crate) fn draw_toast(p: &mut Painter, b: &Browse) {
    let Some((text, at)) = &b.toast else { return };
    let age = p.now - at;
    if !(0.0..TOAST_SECONDS).contains(&age) {
        return;
    }
    // In: fades and rises 16 px (200 ms); out: fades (400 ms).
    let rise = ease((age / 0.2) as f32);
    let fade = (((TOAST_SECONDS - age) / 0.4).min(1.0) as f32).min(rise);
    let tw = p.measure(REGULAR, 24.0, text);
    let (w, h) = (tw + 64.0, 64.0);
    let x = MENU_W + (b.view.0 - MENU_W - w) / 2.0;
    let y = b.view.1 - 120.0 + 16.0 * (1.0 - rise);
    p.round_rect(x, y, w, h, 32.0, Color([40, 40, 40, (240.0 * fade) as u8]));
    p.text_box(REGULAR, 24.0, h, x + 32.0, y, text, WHITE.with_alpha((255.0 * fade) as u8), tw + 2.0);
}

/// The "press Back again" banner over the browsing screens.
pub fn draw_exit_banner(p: &mut Painter, view: (f32, f32)) {
    let text = tr(p.lang, "exitAgain");
    let tw = p.measure(MEDIUM, 26.0, text);
    let (w, h) = ((tw + 120.0).max(860.0), 66.0);
    let x = ((view.0 - w) / 2.0).floor();
    let y = view.1 - 130.0;
    p.round_rect(x, y, w, h, 6.0, RED);
    p.text_box(MEDIUM, 26.0, h, x + (w - tw) / 2.0, y, text, WHITE, tw + 2.0);
}

// ---------- Sign-in ----------

/// The sign-in screen (AuthScreen.tsx, auth.css), with the QR code of the
/// sign-in page beside the code.
pub fn draw_auth(p: &mut Painter, auth: &Auth, view: (f32, f32)) {
    let lang = p.lang;
    let qr_side = 260.0;
    let (pad_x, pad_y) = (80.0, 60.0);
    let text_w = 460.0;
    let has_qr = auth.qr.is_some() && matches!(auth.phase, Phase::Code(_));
    let card_w = pad_x + text_w + if has_qr { 60.0 + qr_side } else { 0.0 } + pad_x;
    let card_h = 560.0;
    let (cx, cy) = (((view.0 - card_w) / 2.0).round(), ((view.1 - card_h) / 2.0).round());
    p.round_rect(cx, cy, card_w, card_h, 10.0, CARD_BG);
    let (x, mut y) = (cx + pad_x, cy + pad_y);
    p.text_box(BOLD, 32.0, 38.0, x, y, tr(lang, "authTitle"), WHITE, text_w);
    y += 38.0;
    if let Some(key) = auth.notice {
        p.text_box(REGULAR, 20.0, 28.0, x, y + 6.0, tr(lang, key), RED, text_w + 300.0);
    }
    y += 40.0;
    match &auth.phase {
        Phase::Starting | Phase::Done => {
            draw_spinner(p, x + 14.0, y + 40.0, 14.0);
            p.text_box(REGULAR, 24.0, 34.0, x + 44.0, y + 23.0, tr(lang, "loading"), SOFT, text_w);
        }
        Phase::Offline | Phase::Failed(_) => {
            let line = if auth.phase == Phase::Offline { "noConnection" } else { "errorLoading" };
            p.text_box(MEDIUM, 26.0, 34.0, x, y, tr(lang, line), WHITE, text_w);
            p.text_box(REGULAR, 20.0, 28.0, x, y + 44.0, tr(lang, "retrying"), SOFT, text_w);
            let label = tr(lang, "retry");
            let w = p.measure(MEDIUM, 22.0, label) + 80.0;
            p.bordered(x, y + 100.0, w, 62.0, 8.0, 2.0, WHITE, RED);
            p.text_centred(MEDIUM, 22.0, 62.0, x + w / 2.0, y + 100.0, label, WHITE);
        }
        Phase::Code(code) => {
            p.text_box(REGULAR, 24.0, 34.0, x, y, tr(lang, "authInstructions"), SOFT, text_w);
            y += 34.0;
            p.text_box(MEDIUM, 28.0, 39.0, x, y, tr(lang, "authVisit"), WHITE, text_w);
            y += 39.0 + 32.0;
            p.text_box(REGULAR, 24.0, 34.0, x, y, tr(lang, "authEnterCode"), SOFT, text_w);
            y += 34.0;
            // The code in fixed-width cells (monospace 64/700, spacing 12).
            let cell = 50.0;
            for (i, ch) in code.user_code.chars().enumerate() {
                let s = ch.to_string();
                let w = p.measure(BOLD, 64.0, &s);
                p.text_box(BOLD, 64.0, 77.0, x + i as f32 * cell + (cell - 12.0 - w) / 2.0, y, &s, WHITE, w + 2.0);
            }
            y += 77.0;
            p.round_rect(x, y, 280.0, 4.0, 2.0, RED);
            y += 4.0;
            if auth.renewed {
                p.text_box(REGULAR, 18.0, 26.0, x, y + 8.0, tr(lang, "codeRenewed"), SOFT, text_w);
            }
            y += 40.0;
            // Waiting: a pulsing dot, or no connection while polling fails.
            let pulse = 0.55 + 0.45 * ((p.now * std::f64::consts::TAU / 1.5).sin() as f32 * 0.5 + 0.5);
            let (dot, text, color) = if auth.poll_offline {
                (YELLOW, format!("{} · {}", tr(lang, "noConnection"), tr(lang, "retrying")), YELLOW)
            } else {
                (RED.with_alpha((255.0 * pulse) as u8), tr(lang, "authWaiting").to_owned(), SOFT)
            };
            p.round_rect(x, y + 9.0, 8.0, 8.0, 4.0, dot);
            p.text_box(REGULAR, 18.0, 26.0, x + 20.0, y, &text, color, text_w + 200.0);
            if let (true, Some(qr)) = (has_qr, &auth.qr) {
                let qx = cx + pad_x + text_w + 60.0;
                let qy = cy + pad_y + 38.0 + 40.0;
                draw_qr(p, qr, qx, qy, qr_side);
                let lines = {
                    let style = p.style(REGULAR, 18.0);
                    p.text.lines(style, tr(lang, "scanCode"), qr_side * p.s, 2)
                };
                for (i, line) in lines.iter().enumerate() {
                    p.text_centred(
                        REGULAR,
                        18.0,
                        24.0,
                        qx + qr_side / 2.0,
                        qy + qr_side + 14.0 + i as f32 * 24.0,
                        line,
                        SOFT,
                    );
                }
            }
        }
    }
    draw_clock(p, view);
}

/// A QR code on white with its quiet zone, whole pixels per module.
fn draw_qr(p: &mut Painter, qr: &crate::auth::Qr, x: f32, y: f32, side: f32) {
    let modules = qr.width + 8;
    let module_px = ((side * p.s) / modules as f32).floor().max(1.0);
    let size_px = module_px * modules as f32;
    let (x0, y0) = (p.px(x) + ((side * p.s - size_px) / 2.0).floor(), p.px(y) + ((side * p.s - size_px) / 2.0).floor());
    p.gfx.rect(x0, y0, size_px, size_px, WHITE);
    let black = Color::rgb(0x000000);
    for row in 0..qr.width {
        let mut col = 0;
        while col < qr.width {
            if !qr.is_dark(col, row) {
                col += 1;
                continue;
            }
            // A run of dark modules as one rectangle.
            let start = col;
            while col < qr.width && qr.is_dark(col, row) {
                col += 1;
            }
            let rx = x0 + (start + 4) as f32 * module_px;
            let ry = y0 + (row + 4) as f32 * module_px;
            p.gfx.rect(rx, ry, (col - start) as f32 * module_px, module_px, black);
        }
    }
}

/// The frame counter over the screens: what the diagnostics screen shows,
/// while scrolling. Its text changes four times a second at most.
#[derive(Default)]
pub struct Hud {
    line: String,
    textures: String,
    smooth: bool,
    updated: f64,
}

impl Hud {
    pub fn update(&mut self, stats: &FrameStats, images: &Images, now: f64) {
        if now - self.updated < 0.25 && !self.line.is_empty() {
            return;
        }
        self.updated = now;
        let expected = stats.presented_ms().unwrap_or(1000.0 / 60.0);
        self.line = match (stats.frame_ms(now, 2.0), stats.work_ms(now, 2.0)) {
            (Some((avg, max)), Some((work, _))) => {
                let hz = stats.presented_hz().map_or("?".to_owned(), |h| format!("{h:.0}"));
                format!(
                    "{:.0} из {hz} кадр/с · кадр {avg:.1} мс (макс. {max:.0}, работа {work:.1}) · пропусков {} за 10 с, {} всего (от ТВ {})",
                    stats.fps(now),
                    stats.long_recent(),
                    stats.long_frames,
                    stats.held_frames
                )
            }
            _ => "измеряю…".to_owned(),
        };
        let st = &images.stats;
        let waiting = st.queued + st.busy + st.pending;
        self.textures = if waiting > 0 {
            format!("постеры {:.0} МБ · ждут {waiting}", st.bytes as f64 / (1024.0 * 1024.0))
        } else {
            format!("постеры {:.0} МБ", st.bytes as f64 / (1024.0 * 1024.0))
        };
        self.smooth = stats.long_recent() == 0 && stats.frame_ms(now, 2.0).is_some_and(|(avg, _)| avg < expected * 1.2);
    }

    pub fn draw(&self, p: &mut Painter, stats: &FrameStats, view: (f32, f32), top: f32) {
        // Bottom right: the clock, the filters and the first row stay clear.
        let _ = top;
        let (w, h) = (800.0, 58.0);
        let (x, y) = (view.0 - w - 16.0, view.1 - h - 16.0);
        p.round_rect(x, y, w, h, 8.0, Color([0, 0, 0, 200]));
        let color = if self.smooth { GOOD } else { YELLOW };
        p.text_box(MEDIUM, 16.0, 22.0, x + 12.0, y + 5.0, &self.line, color, w - 24.0);
        // Last 120 frame times, a bar each, red when a vsync was missed; the
        // faint line is one presentation interval.
        let expected = stats.presented_ms().unwrap_or(1000.0 / 60.0);
        let (gx, gy, gh) = (x + 12.0, y + 31.0, 20.0);
        p.rect(gx, gy + gh * 0.5, 120.0 * 4.0, 1.0, Color([255, 255, 255, 50]));
        for (i, ms) in stats.last_intervals(120).enumerate() {
            let bar = (ms / expected * gh * 0.5).clamp(1.0, gh);
            let c = if ms > expected * 1.5 { RED } else { Color([255, 255, 255, 150]) };
            p.rect(gx + i as f32 * 4.0, gy + gh - bar, 3.0, bar, c);
        }
        p.text_box(REGULAR, 15.0, 20.0, gx + 120.0 * 4.0 + 12.0, gy, &self.textures, WHITE, w - 12.0 - 480.0 - 24.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_follow_the_web_card() {
        assert_eq!(quality_label(2160), Some("4K"));
        assert_eq!(quality_label(1080), Some("HD"));
        assert_eq!(quality_label(720), Some("HD"));
        assert_eq!(quality_label(480), None);
        assert_eq!(rating_text(7.0), "7.0");
        assert_eq!(rating_text(0.0), "—");
    }

    #[test]
    fn the_clock_uses_the_language_s_format() {
        // 2026-12-21 10:05 UTC; the test machine's zone shifts the hour.
        let unix = 1_798_020_300;
        let ru = clock_text(unix, Lang::Ru).unwrap();
        assert!(ru.ends_with(":05") && !ru.contains('M'), "{ru}");
        let en = clock_text(unix, Lang::En).unwrap();
        assert!(en.ends_with("AM") || en.ends_with("PM"), "{en}");
    }
}
