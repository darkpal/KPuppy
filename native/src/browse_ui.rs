//! Drawing of the browsing screens (src/browse.rs) and the sign-in screen
//! (src/auth.rs): the home screen, the catalog with its tabs and filters,
//! the profile, the menu, the clock and messages, and the frame counter
//! over them.
//!
//! What stands behind a page (a film's wide picture, its light, a poster's
//! tint) is not drawn here: [`backdrop`] tells main.rs, which keeps one
//! stage for all screens, so the picture can move from one to the next.

use crate::auth::{Auth, Phase};
use crate::browse::{
    self, Area, Browse, CHIP_GAP, CHIP_H, CardStyle, FILTERS_TOP, GRID_GAP, GRID_TOP, GridArea, Group, MENU_ITEM_H,
    MENU_W, MENU_W_OPEN, MenuId, OPTION_H, PANEL_TOP, PANEL_W, ROW_CARD, ROW_CARDS_Y, ROW_LEFT, ROW_PITCH, ROW_TITLE_H,
    SUB_H, SUB_STEP, SUB_X, TABS_H, TABS_TOP,
};
use crate::feed::Section;
use crate::gfx::{Color, Gfx, ImageTexture};
use crate::i18n::{self, Lang, tr, tr_with};
use crate::icons::Icon;
use crate::images::{ImageKey, Images, Source, url_hash};
use crate::kinopub::Item;
use crate::light::Kind;
use crate::look::{self, CardDraw, Label, alpha};
use crate::motion::{FADE, Key, LAYER, Motion, SCROLL, mix};
use crate::stage::{self, Place, Stage};
use crate::stats::FrameStats;
use crate::text::{MEDIUM, REGULAR, Style, Text, even_digits};
use crate::theme;

pub(crate) const RED: Color = theme::ACCENT;
pub(crate) const WHITE: Color = theme::TEXT;
pub(crate) const SOFT: Color = theme::TEXT_2;
const GOOD: Color = theme::POSITIVE;
const YELLOW: Color = theme::ATTENTION;
/// Posters come in over this many seconds.
pub const FADE_IN: f32 = look::FADE_IN;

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
    /// Connections to KinoPub are cut before they begin.
    pub blocked: bool,
    /// Clipping rectangles in effect, innermost last (pixels).
    pub clips: Vec<(i32, i32, i32, i32)>,
    /// Base units at the top covered by the test build's banner.
    pub top_inset: f32,
    /// Where everything that moves is now.
    pub motion: &'a mut Motion,
    /// The light and the wide picture behind the pages.
    pub stage: &'a mut Stage,
    /// 0 to 1 and back to 0 while OK goes down and up again.
    pub pressed: f32,
    /// What the focus is on was started and is not there yet: a ring turns
    /// in its place.
    pub starting: bool,
    /// It takes long: a live channel that KinoPub starts only now.
    pub starting_slow: bool,
    /// What is drawn now has the focus: a page that goes keeps its look, but
    /// not the frame of the focus.
    pub live: bool,
    /// Where the pointer is on the screen while it leads.
    pub pointer: Option<(f32, f32)>,
    /// Whose photo is where.
    pub people: &'a crate::people::People,
    /// See [`Painter::over_the_top`].
    pub top_edge: Option<(f32, f32)>,
}

impl Painter<'_> {
    /// How far everything drawn now is moved, base units.
    pub(crate) fn shift(&self) -> (f32, f32) {
        (self.gfx.shift_x / self.s, self.gfx.shift_y / self.s)
    }

    /// The pointer is over `rect` as it is drawn now.
    pub(crate) fn pointed(&self, rect: [f32; 4]) -> bool {
        let (sx, sy) = self.shift();
        let inside = |(x, y): (f32, f32)| {
            let (x, y) = (x - sx - rect[0], y - sy - rect[1]);
            x >= 0.0 && x < rect[2] && y >= 0.0 && y < rect[3]
        };
        self.live && self.pointer.is_some_and(inside)
    }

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

    /// `text` cut to `max_w`, with three dots if it was longer.
    pub(crate) fn fit(&mut self, font: usize, size: f32, text: &str, max_w: f32) -> String {
        let style = self.style(font, size);
        self.text.fit(style, text, max_w * self.s)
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

    /// What follows dissolves under the header of a page whose content
    /// starts at `top`.
    pub(crate) fn under(&mut self, top: f32) {
        let (from, to) = browse::EDGE;
        let y = top * self.s + self.gfx.shift_y;
        self.gfx.dissolve(Some((y - from * self.s, y - to * self.s)), None);
    }

    /// What follows dissolves at the left edge of the content, `x` base
    /// units from the screen's, where a row runs out of sight.
    pub(crate) fn beside(&mut self, x: f32) {
        let x = x * self.s + self.gfx.shift_x;
        self.gfx.dissolve(self.top_edge, Some((x - 62.0 * self.s, x - 16.0 * self.s)));
    }

    /// The end of [`Painter::under`] and [`Painter::beside`].
    pub(crate) fn whole(&mut self) {
        self.gfx.dissolve(self.top_edge, None);
    }

    /// Between the two calls everything dissolves towards the top of the
    /// screen, which a page without a header scrolls over.
    pub(crate) fn over_the_top(&mut self, on: bool) {
        self.top_edge = on.then_some((0.0, 64.0 * self.s));
        self.whole();
    }

    pub(crate) fn poster_key(&self, item: &Item, style: &CardStyle) -> ImageKey {
        ImageKey { id: item.id, width: self.px(style.poster_w) as u32, height: self.px(style.poster_h) as u32 }
    }

    /// The poster texture and its age if ready; otherwise asks for it.
    pub(crate) fn poster(&mut self, item: &Item, style: &CardStyle, priority: i32) -> Option<(ImageTexture, f32)> {
        if item.poster.is_empty() {
            return None;
        }
        let key = self.poster_key(item, style);
        self.images.get(key, priority, || Source::Url(item.poster.clone()))
    }

    pub(crate) fn prefetch(&mut self, item: &Item, style: &CardStyle, priority: i32) {
        if !item.poster.is_empty() {
            let key = self.poster_key(item, style);
            self.images.prefetch(key, priority, || Source::Url(item.poster.clone()));
        }
    }
}

/// What stands behind a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Backdrop {
    /// The light of a picture, over the whole screen.
    pub light: Option<stage::Picture>,
    /// A film's wide picture and its place.
    pub wide: Option<stage::Picture>,
    pub place: Place,
    /// The tone of the poster in focus, glowing from its place.
    pub tint: Option<([u8; 3], f32, f32)>,
    pub tint_strength: f32,
}

impl Default for Backdrop {
    fn default() -> Self {
        let place = Place { rect: None, soft: 1.0, alpha: 0.0 };
        Backdrop { light: None, wide: None, place, tint: None, tint_strength: 1.0 }
    }
}

/// The home screen's title in focus.
fn home_item(b: &Browse) -> Option<&Item> {
    b.feed.rows.get(b.home.row)?.items.get(b.home.col)
}

/// The place of the wide picture on the home screen.
fn home_frame(view_w: f32) -> [f32; 4] {
    let [_, y, w, h] = crate::light::HOME_FRAME;
    let k = if view_w < 1700.0 { 0.72 } else { 1.0 };
    [view_w - w * k, y, w * k, h * k]
}

/// How far the story has taken the top of the home screen, 0 to 1: it goes
/// with the rows.
fn story_room(p: &mut Painter, b: &Browse) -> f32 {
    p.motion.to(Key("story", 2, 0), if b.story_on() { 1.0 } else { 0.0 }, SCROLL).clamp(0.0, 1.0)
}

/// What the open page wants behind it.
pub fn backdrop(p: &mut Painter, b: &Browse) -> Backdrop {
    let shift = pin_shift(b);
    match b.menu.selected {
        MenuId::Home => {
            let Some(item) = home_item(b) else { return Backdrop::default() };
            // The frame belongs to the story. Without one, and for a title
            // that has none, there is the quiet light of the poster, which
            // is here already.
            let lit = |told: bool, item: &Item| match told && !item.wide.is_empty() {
                true => stage::light_of(&item.wide, Kind::Home),
                false => stage::light_of(&item.poster, Kind::Deep),
            };
            let told = b.story_on();
            let rect = home_frame(b.view.0);
            let (w, h) = (p.px(crate::light::HOME_FRAME[2]) as u32, p.px(crate::light::HOME_FRAME[3]) as u32);
            // Once the focus rests, the pictures it may come to next: after
            // the posters in sight.
            if p.now - b.focus_since > 0.1 {
                for (i, (told, near)) in b.home_neighbours().into_iter().enumerate() {
                    let frame = stage::wide(&near.wide, w, h).filter(|_| told);
                    for picture in [lit(told, near), frame].into_iter().flatten() {
                        p.images.prefetch(picture.key, 120 + i as i32, || picture.source.clone());
                    }
                }
            }
            Backdrop {
                light: lit(told, item),
                wide: stage::wide(&item.wide, w, h).filter(|_| told),
                place: Place {
                    rect: Some([rect[0] + shift, rect[1], rect[2], rect[3]]),
                    soft: 1.0,
                    alpha: if told { 1.0 } else { 0.0 },
                },
                ..Backdrop::default()
            }
        }
        m if m.section().is_some() => {
            let tint = b.grid().zip(b.grid_data()).and_then(|(view, data)| {
                let item = data.items.get(view.index)?;
                let (columns, style) = b.grid_layout();
                let x =
                    theme::LEFT + (view.index % columns) as f32 * (style.poster_w + GRID_GAP) + style.poster_w / 2.0;
                Some((p.images.tone(item.id)?, x + shift, 420.0))
            });
            Backdrop { tint, tint_strength: 1.35, ..Backdrop::default() }
        }
        m => {
            let tint = b.pages.tint(m, p.images).map(|(tone, x)| (tone, x + shift, 420.0));
            Backdrop { tint, tint_strength: 1.35, ..Backdrop::default() }
        }
    }
}

/// How far right the content is drawn: beside the menu kept open
/// (pinSideMenu), whose width less the rail's it is.
pub fn pin_shift(b: &Browse) -> f32 {
    if b.pinned { MENU_W_OPEN - MENU_W } else { 0.0 }
}

/// Draws the open browsing page. `cover`: how much another screen has taken
/// its place, 0 to 1; the page gives way to it.
pub fn draw(p: &mut Painter, b: &Browse, cover: f32) {
    let open = menu_open(p, b);
    let shift = p.px(pin_shift(b) + 70.0 * open.max(0.0));
    let page = b.menu.selected;
    let change = page_change(p, page, cover > 0.5);
    // The tabs stay while the pages change under them.
    let gone = (1.0 - cover * 1.5).clamp(0.0, 1.0);
    let base = p.gfx.alpha;
    if let Some(old) = p.stage.before.filter(|_| cover <= 0.0) {
        p.gfx.alpha = base * change.left;
        p.gfx.shift_x = shift + p.px(change.old_dx);
        draw_leaving(p, b, old);
    }
    p.gfx.alpha = base * change.came * gone;
    p.gfx.shift_x = shift + p.px(change.dx);
    p.gfx.shift_y = p.px(if page == MenuId::Home { 0.0 } else { 90.0 * cover });
    if page == MenuId::Home {
        p.gfx.alpha = base * change.came;
    }
    draw_page(p, b, page, cover);
    p.gfx.alpha = base * gone;
    p.gfx.shift_x = shift;
    draw_tabs(p, b);
    if page.section().is_some() {
        draw_panel(p, b);
    }
    p.gfx.alpha = base;
    p.gfx.shift_x = 0.0;
    p.gfx.shift_y = 0.0;
}

/// A person's search that was closed, going out as the card it was opened
/// from comes back (`cover`).
pub fn draw_closed_search(p: &mut Painter, b: &Browse, search: &crate::pages::SearchPage, cover: f32) {
    let base = p.gfx.alpha;
    p.gfx.shift_x = p.px(pin_shift(b));
    p.gfx.shift_y = p.px(90.0 * cover);
    p.gfx.alpha = base * (1.0 - cover * 1.5).clamp(0.0, 1.0);
    search.draw(p, b.view, false);
    p.gfx.alpha = base;
    p.gfx.shift_x = 0.0;
    p.gfx.shift_y = 0.0;
    // Below the card it is another page already.
    p.stage.page = Some(b.menu.selected);
    p.stage.before = None;
}

fn draw_page(p: &mut Painter, b: &Browse, page: MenuId, cover: f32) {
    match page {
        MenuId::Home => draw_home(p, b, cover),
        MenuId::Profile => draw_profile(p, b),
        m if m.section().is_some() => draw_grid(p, b),
        m => {
            {
                let mut drawn = b.drawn.borrow_mut();
                drawn.retry = None;
                drawn.chips.clear();
                drawn.dropdown = None;
            }
            b.pages.draw(m, p, b.view, b.area == Area::Content && !b.on_tabs);
        }
    }
}

/// The page before, on its way out: only a picture. The focus, the
/// pointer's targets and the keys' answers are the new page's.
fn draw_leaving(p: &mut Painter, b: &Browse, old: MenuId) {
    let live = std::mem::replace(&mut p.live, false);
    let drawn = b.drawn.take();
    let (went, stuck) = (b.went.take(), b.stuck.take());
    b.leaving.set(Some(old));
    draw_page(p, b, old, 0.0);
    b.leaving.set(None);
    b.drawn.replace(drawn);
    b.went.set(went);
    b.stuck.set(stuck);
    p.live = live;
}

/// How the pages stand while one gives way to another: how far right each
/// is of its place and how visible.
struct Change {
    dx: f32,
    came: f32,
    old_dx: f32,
    left: f32,
}

/// Another page: beside the last one it comes from its side and pushes it
/// out, else it comes in its place. `covered`: under a card, which nobody
/// sees.
fn page_change(p: &mut Painter, page: MenuId, covered: bool) -> Change {
    let (slide, came, side) = (Key("page", 0, 0), Key("page", 1, 0), Key("page", 2, 0));
    if p.stage.page != Some(page) {
        let old = p.stage.page.replace(page);
        let pages = page.group().pages();
        let at = |m: MenuId| pages.iter().position(|&x| x == m);
        let from = match old.and_then(at).zip(at(page)) {
            Some((a, b)) if b < a => -1.0,
            Some(_) => 1.0,
            None => 0.0,
        };
        if old.is_some() && !covered {
            p.motion.put(slide, from, LAYER);
            p.motion.put(side, from, LAYER);
            p.motion.put(came, 0.0, FADE);
            p.stage.before = old;
        }
    }
    const WAY: f32 = 120.0;
    let at = p.motion.to(slide, 0.0, LAYER);
    let from = p.motion.peek(side).unwrap_or(0.0);
    p.motion.to(side, from, LAYER);
    let came = p.motion.to(came, 1.0, FADE).clamp(0.0, 1.0);
    // The old one is gone when the new one can be made out.
    let left = (1.0 - came * 1.7).max(0.0);
    if left <= 0.0 {
        p.stage.before = None;
    }
    Change { dx: at * WAY, came, old_dx: (at - from) * WAY, left }
}

// ---------- Home ----------

fn draw_home(p: &mut Painter, b: &Browse, cover: f32) {
    let (view_w, view_h) = b.view;
    let now = p.now;
    {
        let mut drawn = b.drawn.borrow_mut();
        drawn.retry = None;
        drawn.chips.clear();
        drawn.dropdown = None;
        drawn.tabs.clear();
    }
    let base = p.gfx.alpha;
    if b.feed.home_failed().is_some() {
        p.gfx.alpha = base * (1.0 - cover);
        draw_offline(p, b);
        return;
    }
    let room = story_room(p, b);
    p.gfx.alpha = base * (1.0 - cover).clamp(0.0, 1.0);
    p.gfx.shift_y = p.px(-24.0 * cover);
    draw_story(p, b, room);
    p.gfx.shift_y = 0.0;
    p.gfx.alpha = base;

    let gone = (1.0 - cover.max(0.0) * 1.5).clamp(0.0, 1.0);
    if gone <= 0.0 {
        return;
    }
    let down = (120.0 * cover).round();
    // Under the titles begun: how much is left of them.
    let begun = b.feed.rows.iter().find(|r| r.source == crate::feed::Source::Watching && r.shown());
    let left_of: Vec<Option<String>> =
        begun.map_or_else(Vec::new, |r| r.items.iter().map(|i| what_is_left(i, p.lang)).collect());
    let mut cards = Vec::new();
    let (went, stuck) = (b.went.take(), b.stuck.take());
    p.motion.nudge(stuck.0 * 300.0, stuck.1 * 260.0);
    // Rows go out behind the story, cards under the rail.
    let s = p.s;
    let left = ROW_LEFT * s + p.gfx.shift_x;
    let place = browse::PLAIN_TOP + (browse::STORY_TOP - browse::PLAIN_TOP) * room;
    let top = place - browse::ROWS_EDGE + 120.0 * cover.max(0.0);
    // The edge is soft while they run under it.
    let scroll = &b.home.scroll_y;
    let run = (scroll.value(now) - scroll.target()).abs() > 30.0;
    let soft = p.motion.to(Key("story", 3, 0), if run { 90.0 } else { 0.0 }, FADE).max(0.0);
    let fade = (top * s, (top + browse::ROWS_EDGE - 2.0 + soft) * s);
    p.gfx.dissolve(Some(fade), Some((left - 62.0 * s, left - 16.0 * s)));
    for r in b.shown_rows() {
        let row = &b.feed.rows[r];
        let y = b.row_y(r, now);
        // A row that goes up and away fades on the way.
        let shown = gone * (1.0 - (place - y - 20.0).max(0.0) / 280.0).max(0.0);
        let y = y + down;
        if y > view_h + ROW_PITCH || y < -ROW_PITCH {
            continue;
        }
        let on_screen = y < view_h && y + ROW_PITCH > top && shown > 0.0;
        let mine = r == b.home.row;
        if on_screen {
            let bright = p.motion.to(Key("row", r as u64, 0), if mine { 1.0 } else { 0.82 }, FADE);
            let c = alpha(WHITE, shown * bright);
            p.text_box(MEDIUM, 30.0, ROW_TITLE_H, ROW_LEFT, y, tr(p.lang, row.title_key), c, view_w - ROW_LEFT - 90.0);
        }
        let count = row.card_count();
        let sx = b.home.scroll_x[r].value(now).round();
        let first_visible = ((sx - 250.0) / browse::CARD_STEP).floor().max(0.0) as usize;
        let last_visible = ((view_w - ROW_LEFT + sx) / browse::CARD_STEP).ceil().max(0.0) as usize;
        // Two empty cards after the last while the next page loads.
        let extra = if row.loading_more { 2 } else { 0 };
        let to = (last_visible + 3).min(count + extra);
        let row_distance = (r as i32 - b.home.row as i32).abs();
        for c in first_visible.saturating_sub(2)..to {
            let item = row.items.get(c);
            let x = b.card_x(r, c, now);
            let anchor = if mine { b.home.col } else { first_visible };
            let priority = row_distance * 100 + (c as i32 - anchor as i32).abs();
            if on_screen && x + ROW_CARD.poster_w > ROW_LEFT - 62.0 && x < view_w {
                let poster = item.and_then(|i| p.poster(i, &ROW_CARD, priority));
                let focused = b.area == Area::Content && mine && c == b.home.col;
                let id = look::name_of("home", r as u64, c as u64);
                if focused && went != (0.0, 0.0) {
                    look::lean(p, id, went.0, went.1);
                }
                cards.push(CardDraw {
                    x,
                    y: y + ROW_CARDS_Y,
                    id,
                    item,
                    style: ROW_CARD,
                    focused: focused && cover < 0.5,
                    poster,
                    alpha: shown,
                    focus_age: now - b.focus_since,
                    note: left_of.get(c).filter(|_| !b.tells(r)).and_then(|n| n.as_deref()),
                    note_new: false,
                    below: 1.0,
                });
            } else if let Some(item) = item {
                p.prefetch(item, &ROW_CARD, 10_000 + priority);
            }
        }
    }
    look::draw_cards(p, &cards);
    p.whole();
}

/// The focused title's name, facts and plot, beside its picture. The text
/// waits until the focus has come to rest; while a row runs under a held
/// key it stays away. `room`: how much of its place is free.
fn draw_story(p: &mut Painter, b: &Browse, room: f32) {
    const WAIT: f64 = 0.11;
    let now = p.now;
    let (shown, rise) = (Key("story", 0, 0), Key("story", 1, 0));
    let story = &mut p.stage.story;
    if b.story_on() {
        let id = home_item(b).map_or(0, |i| i.id);
        if story.next != id {
            (story.next, story.since) = (id, now);
        }
    }
    if story.id != story.next && (now - story.since > WAIT || story.id == 0) {
        story.id = story.next;
        p.motion.put(shown, 0.0, FADE);
        p.motion.put(rise, 10.0, LAYER);
    }
    let (current, still) = (story.id, story.id == story.next);
    let a = p.motion.to(shown, if still { 1.0 } else { 0.0 }, FADE).clamp(0.0, 1.0);
    let rise = p.motion.to(rise, 0.0, LAYER);
    // The row that stood here goes first.
    let a = a * ((room - 0.45) / 0.55).max(0.0);
    let Some(item) = b.find_item(current).filter(|_| a > 0.004) else { return };
    let dy = rise - 24.0 * (1.0 - room);
    let lang = p.lang;
    let left = theme::LEFT;
    let room = home_frame(b.view.0)[0] - left - 24.0;
    let title = i18n::card_title(&item.title, lang);
    let mut y = 42.0 + dy;
    // A long name in two smaller lines leaves room for the plot.
    let (size, line_h) = if p.measure(REGULAR, 52.0, title) > room { (44.0, 50.0) } else { (52.0, 60.0) };
    for line in p.lines(REGULAR, size, title, room, 2) {
        p.text_box(REGULAR, size, line_h, left, y, &line, alpha(WHITE, a), room + 40.0);
        y += line_h;
    }
    y += 12.0;
    look::facts(p, item, left, y + 18.0, 29.0, &story_facts(item, lang), a);
    y += 36.0 + 8.0;
    if let Some(text) = origin(item) {
        p.text_box(REGULAR, 28.0, 38.0, left, y, &text, alpha(theme::TEXT_BODY, a), room);
        y += 38.0;
    }
    if let Some(text) = left_to_watch(item, lang) {
        y += 6.0;
        let c = alpha(theme::POSITIVE, a);
        p.icon(Icon::Clock, left, y + 3.0, 28.0, c);
        p.text_box(REGULAR, 26.0, 34.0, left + 40.0, y, &text, c, room);
        y += 34.0;
    }
    y += 12.0;
    // As many lines as there is room for above the rows.
    let free = ((browse::STORY_TOP - 8.0 + dy - y) / 38.0).max(0.0) as usize;
    for line in p.lines(REGULAR, 27.0, item.plot.trim(), room.min(900.0), free) {
        p.text_box(REGULAR, 27.0, 38.0, left, y, &line, alpha(theme::TEXT_BODY, a * 0.92), room);
        y += 38.0;
    }
}

/// The countries, then the genres: "США, Франция   Ужасы, детектив".
fn origin(item: &Item) -> Option<String> {
    let parts = [item.countries.trim().to_owned(), look::listed(item.genres.split(','), 3)];
    let parts: Vec<String> = parts.into_iter().filter(|s| !s.is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join("   "))
}

/// Year, length and quality; how many new episodes.
fn story_facts(item: &Item, lang: Lang) -> Vec<(String, Color)> {
    let plain = theme::TEXT_BODY;
    let mut out = Vec::new();
    if item.year > 0 {
        out.push((item.year.to_string(), plain));
    }
    if item.minutes > 0 {
        out.push((look::duration(item.minutes as u32, lang), plain));
    }
    if let Some(q) = look::quality(item.quality) {
        out.push((q.to_owned(), plain));
    }
    if let Some(e) = item.episodes.filter(|e| e.new > 0) {
        out.push((i18n::counted(e.new as u64, i18n::Counted::NewEpisodes, lang), theme::ATTENTION));
    }
    out
}

/// The minutes left of a film that was begun.
fn minutes_left(item: &Item) -> Option<u32> {
    let whole = item.minutes as u32 * 60;
    let begun = item.position >= 60 && item.episodes.is_none() && whole > item.position;
    begun.then(|| (whole - item.position).div_ceil(60))
}

/// "29 min left, stopped at 46:10".
fn left_to_watch(item: &Item, lang: Lang) -> Option<String> {
    let left = look::duration(minutes_left(item)?, lang);
    let at = look::clock_time(item.position);
    Some(tr_with(lang, "leftStoppedAt", &[("time", &left), ("at", &at)]))
}

/// What matters of a title that was begun: "29 min left" of a film, the
/// episode a series goes on with.
fn what_is_left(item: &Item, lang: Lang) -> Option<String> {
    match item.next {
        Some((season, episode)) => Some(i18n::episode_place(season, episode, lang)),
        None => minutes_left(item).map(|m| tr_with(lang, "remaining", &[("time", &look::duration(m, lang))])),
    }
}

// ---------- Messages ----------

/// Something did not load: what happened, what to do, and «Retry».
fn draw_offline(p: &mut Painter, b: &Browse) {
    let (title, text) = trouble(p, "noConnection", "retrying");
    let rect = draw_failure(p, title, text, b.area == Area::Content && !b.on_tabs);
    b.drawn.borrow_mut().retry = Some(rect);
}

/// What a page that did not load says, a title and a line: these, unless
/// the app knows more of it.
pub fn trouble(p: &Painter, title: &'static str, text: &'static str) -> (&'static str, &'static str) {
    if p.blocked { (tr(p.lang, "blocked"), tr(p.lang, "blockedWhy")) } else { (tr(p.lang, title), tr(p.lang, text)) }
}

/// The message in the left half of a page; returns the button's box.
pub fn draw_failure(p: &mut Painter, title: &str, text: &str, focused: bool) -> [f32; 4] {
    let x = theme::LEFT;
    p.text_box(REGULAR, 56.0, 68.0, x, 380.0, title, WHITE, 1500.0);
    let mut y = 466.0;
    for line in p.lines(REGULAR, 28.0, text, 920.0, 3) {
        p.text_box(REGULAR, 28.0, 42.0, x, y, &line, theme::TEXT_BODY, 940.0);
        y += 42.0;
    }
    let label = Label::new(tr(p.lang, "retry"));
    let w = label.width(p);
    let rect = [x, y + 40.0, w, 84.0];
    look::button(p, look::name_of("retry", 0, 0), rect, &label, look::Kind::Plain, focused, false, 1.0);
    rect
}

/// The ring that turns in the middle of a page that loads.
pub(crate) fn draw_spinner(p: &mut Painter, cx: f32, cy: f32, radius: f32) {
    look::waiting(p, cx, cy, radius, theme::TEXT_2);
}

// ---------- Tabs ----------

/// The pages of a section side by side at the top; the open one is white
/// and has a line under it.
fn draw_tabs(p: &mut Painter, b: &Browse) {
    let page = b.menu.selected;
    let group = page.group();
    if !group.tabbed() {
        b.drawn.borrow_mut().tabs.clear();
        return;
    }
    // Inside a collection or a folder its name stands there.
    let inside = b.pages.inside(page);
    let shown = crate::pages::outside(crate::pages::inside(p, page, inside));
    crate::pages::layer(p, shown, !inside, |p| draw_tab_names(p, b));
    if inside {
        b.drawn.borrow_mut().tabs.clear();
    }
}

fn draw_tab_names(p: &mut Painter, b: &Browse) {
    let page = b.menu.selected;
    let group = page.group();
    let lang = p.lang;
    let widths: Vec<f32> = group.pages().iter().map(|m| p.measure(MEDIUM, 36.0, m.label(lang))).collect();
    let room = b.view.0 - theme::LEFT - theme::RIGHT;
    let n = widths.len() as f32;
    let gap = ((room - widths.iter().sum::<f32>()) / (n - 1.0)).min(44.0);
    let mut x = theme::LEFT;
    let mut tabs = Vec::new();
    for (&m, w) in group.pages().iter().zip(widths) {
        let light = if m == page {
            1.0
        } else if b.tab_hover == Some(m) {
            0.86
        } else {
            0.56
        };
        let light = p.motion.to(Key("tab", m.index() as u64, 0), light, FADE);
        p.text_box(MEDIUM, 36.0, TABS_H, x, TABS_TOP, m.label(lang), alpha(WHITE, light), w + 2.0);
        let rect = [x - 18.0, TABS_TOP - 2.0, w + 36.0, TABS_H + 4.0];
        if m == page && b.on_tabs && b.area == Area::Content {
            look::focus_button(p, look::name_of("tab", m.index() as u64, 0), rect, theme::BUTTON_RADIUS);
        }
        if m == page {
            let on = b.on_tabs && b.area == Area::Content;
            let id = look::name_of("tabs", group.pages()[0].index() as u64, 0);
            look::tab_mark(p, id, [x, TABS_TOP + TABS_H, w], 0.0, on);
        }
        tabs.push((m, [x - gap / 2.0, TABS_TOP - 10.0, w + gap, TABS_H + 20.0]));
        x += w + gap;
    }
    b.drawn.borrow_mut().tabs = tabs;
}

// ---------- Catalog ----------

fn draw_grid(p: &mut Painter, b: &Browse) {
    let (Some(view), Some(data), Some(section)) = (b.grid(), b.grid_data(), b.page_drawn().section()) else { return };
    let (view_w, view_h) = b.view;
    let now = p.now;
    let lang = p.lang;
    let (went, stuck) = (b.went.take(), b.stuck.take());
    p.motion.nudge(stuck.0 * 300.0, stuck.1 * 260.0);
    let grid_top = draw_filters(p, b, section, theme::LEFT, FILTERS_TOP, view_w - theme::LEFT - theme::RIGHT);
    b.drawn.borrow_mut().grid_top = grid_top;
    // Where the focus is among all the titles.
    if data.total_items > 0 {
        let total = i18n::group_digits(data.total_items as u64, lang);
        let text = if view.area == GridArea::Cards && !b.on_tabs {
            let n = i18n::group_digits(view.index as u64 + 1, lang);
            tr_with(lang, "positionOf", &[("n", &n), ("total", &total)])
        } else {
            total
        };
        let w = p.measure(REGULAR, 26.0, &text);
        let x = view_w - theme::RIGHT - w;
        // Only where the filters leave it room.
        let free = b.drawn.borrow().chips.iter().all(|c| c[1] > FILTERS_TOP + 1.0 || c[0] + c[2] + 30.0 < x);
        if free {
            p.text_box(REGULAR, 26.0, CHIP_H, x, FILTERS_TOP, &even_digits(&text), theme::TEXT_2, w + 20.0);
        }
    }

    let (columns, style) = b.grid_layout();
    let (_, pitch_y) = b.grid_pitch();
    let scroll = view.scroll_y.value(now).round();
    let count = b.grid_cards(section);
    b.drawn.borrow_mut().retry = None;
    if data.items.is_empty() && !data.loading {
        match &data.failed {
            Some(_) => draw_offline(p, b),
            None => draw_empty(p, tr(lang, "errorNoItems")),
        }
        return;
    }
    // The cards of other filters give way to the new ones.
    let mut parting = b.parting.borrow_mut();
    let mut left = 0.0;
    if !parting.is_empty() {
        left = p.motion.from(Key("parting", section.index() as u64, data.version), 1.0, 0.0, FADE).clamp(0.0, 1.0);
        if left < 0.004 {
            parting.clear();
        }
    }
    let mut cards = Vec::new();
    for (item, (x, y)) in parting.iter() {
        cards.push(CardDraw {
            x: *x,
            y: *y,
            id: look::name_of("parting", section.index() as u64, item.id),
            item: Some(item),
            style,
            focused: false,
            poster: p.poster(item, &style, 0),
            alpha: left,
            focus_age: 0.0,
            note: None,
            note_new: false,
            below: 1.0,
        });
    }
    let first_row = ((scroll - style.height()) / pitch_y).floor().max(0.0) as usize;
    let last_row = ((scroll + view_h - grid_top) / pitch_y).ceil().max(0.0) as usize;
    let focus_row = view.index / columns;
    let extra = if data.loading_more { columns - count % columns } else { 0 };
    let to = ((last_row + 2) * columns).min(count + extra);
    for i in first_row.saturating_sub(1) * columns..to {
        let row = i / columns;
        let item = data.items.get(i);
        let priority = (row as i32 - focus_row as i32).abs() * 20 + (i as i32 - view.index as i32).abs();
        let (x, y) = b.grid_cell(view, i, now);
        // Rows that leave dissolve under the filters.
        if y + style.height() > grid_top - browse::EDGE.0 && y < view_h {
            let poster = item.and_then(|item| p.poster(item, &style, priority));
            let focused = b.area == Area::Content
                && view.area == GridArea::Cards
                && !b.on_tabs
                && i == view.index
                && item.is_some();
            let id = look::name_of("catalog", section.index() as u64, i as u64);
            if focused && view.dropdown.is_none() && went != (0.0, 0.0) {
                look::lean(p, id, went.0, went.1);
            }
            cards.push(CardDraw {
                x,
                y,
                id,
                item,
                style,
                focused: focused && view.dropdown.is_none(),
                poster,
                alpha: 1.0 - left,
                focus_age: now - b.focus_since,
                note: None,
                note_new: false,
                below: 1.0,
            });
        } else if let Some(item) = item {
            p.prefetch(item, &style, 10_000 + priority);
        }
    }
    p.under(grid_top);
    look::draw_cards(p, &cards);
    p.whole();
}

/// A list with nothing in it.
pub fn draw_empty(p: &mut Painter, text: &str) {
    p.text_box(REGULAR, 44.0, 56.0, theme::LEFT, 400.0, text, theme::TEXT_2, 1500.0);
}

/// A chip: its text and an icon; returns its width.
#[allow(clippy::too_many_arguments)]
pub fn chip(p: &mut Painter, id: u64, x: f32, y: f32, icon: Option<Icon>, text: &str, on: bool, focused: bool) -> f32 {
    chip_with(p, id, x, y, icon.map_or(Sign::None, Sign::Icon), text, on, focused)
}

/// What stands before a chip's text.
#[derive(Clone, Copy)]
pub enum Sign {
    None,
    Icon(Icon),
    /// The remote's colour key that does the same, by its number of dots.
    Key(usize),
}

impl Sign {
    fn width(self) -> f32 {
        match self {
            Sign::None => 0.0,
            Sign::Icon(i) => chip_icon(i) + 8.0,
            Sign::Key(_) => look::KEY_W + 14.0,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn chip_with(p: &mut Painter, id: u64, x: f32, y: f32, sign: Sign, text: &str, on: bool, focused: bool) -> f32 {
    let w = 44.0 + sign.width() + p.measure(if on { MEDIUM } else { REGULAR }, 26.0, text);
    let held = look::held(p, id, focused).clamp(0.0, 1.0);
    let fill = look::blend(if on { theme::RAISED_HI } else { theme::CHIP }, theme::RAISED_HI, held);
    p.round_rect(x, y, w, CHIP_H, theme::BUTTON_RADIUS, fill);
    let at = x + 22.0;
    let color = if on || focused { WHITE } else { theme::TEXT_BODY };
    match sign {
        Sign::Icon(icon) => {
            let side = chip_icon(icon);
            p.icon(icon, at - 2.0, y + (CHIP_H - side) / 2.0, side, color);
        }
        Sign::Key(dots) => look::key(p, at - 2.0, y + CHIP_H / 2.0, dots, 1.0),
        Sign::None => {}
    }
    p.text_box(if on { MEDIUM } else { REGULAR }, 26.0, CHIP_H, at + sign.width(), y, text, color, w);
    if focused {
        look::focus_button(p, id, [x, y, w, CHIP_H], theme::BUTTON_RADIUS);
    }
    w
}

fn chip_icon(icon: Icon) -> f32 {
    match icon {
        Icon::ImdbWord => 46.0,
        _ => 28.0,
    }
}

pub fn chip_width(p: &mut Painter, icon: Option<Icon>, text: &str, on: bool) -> f32 {
    let sign = icon.map_or(Sign::None, Sign::Icon).width();
    44.0 + sign + p.measure(if on { MEDIUM } else { REGULAR }, 26.0, text)
}

/// The order and the filters, wrapped to the width; returns the top of the
/// cards below them. A filter without a value shows its name, a set one its
/// value.
fn draw_filters(p: &mut Painter, b: &Browse, section: Section, x0: f32, y0: f32, width: f32) -> f32 {
    use crate::feed::FilterKind as F;
    let Some(view) = b.grid() else { return GRID_TOP };
    let kinds = browse::filter_kinds(section);
    let filters = &b.feed.grids[section.index()].filters;
    let chips = b.chip_count(section);
    let in_filters = b.area == Area::Content && view.area == GridArea::Filters && !b.on_tabs;
    let (mut x, mut y) = (x0, y0);
    let mut rects = Vec::with_capacity(chips);
    for i in 0..chips {
        let kind = kinds.get(i).copied();
        let set = kind.is_some_and(|k| browse::filter_set(filters, k));
        let (icon, text) = match kind {
            Some(k) => {
                let (label, value) = b.chip_text(section, k);
                match k {
                    F::Sort => (Some(Icon::Sort), value),
                    F::Kinopoisk => (Some(Icon::Kinopoisk), value),
                    F::Imdb => (Some(Icon::ImdbWord), value),
                    _ => (None, if set { value } else { label.to_owned() }),
                }
            }
            None => (None, tr(p.lang, "reset").to_owned()),
        };
        let on = set || kind == Some(F::Sort);
        let w = chip_width(p, icon, &text, on);
        if x + w > x0 + width && x > x0 {
            x = x0;
            y += CHIP_H + CHIP_GAP;
        }
        let focused = in_filters && view.filter_focus == i;
        let id = look::name_of("chip", section.index() as u64, i as u64);
        chip(p, id, x, y, icon, &text, on, focused && view.dropdown.is_none());
        rects.push([x, y, w, CHIP_H]);
        x += w + CHIP_GAP;
    }
    b.drawn.borrow_mut().chips = rects;
    y + CHIP_H + (GRID_TOP - FILTERS_TOP - CHIP_H)
}

/// A filter's list: a panel that comes in from the right.
fn draw_panel(p: &mut Painter, b: &Browse) {
    let (Some(view), Some(section)) = (b.grid(), b.menu.selected.section()) else { return };
    let open = view.dropdown.is_some();
    if let Some(d) = &view.dropdown {
        p.stage.panel = Some(d.clone());
    } else {
        b.drawn.borrow_mut().dropdown = None;
    }
    let v = p.motion.to(Key("panel", 0, 0), if open { 1.0 } else { 0.0 }, LAYER);
    if v < 0.004 {
        p.stage.panel = None;
        return;
    }
    let Some(d) = p.stage.panel.clone() else { return };
    let options = b.options(section, d.kind);
    let (title, _) = b.chip_text(section, d.kind);
    let current = b.current_option(section, d.kind);
    let rows: Vec<PanelRow> = options
        .iter()
        .enumerate()
        .map(|(i, o)| PanelRow { text: o, right: "", current: i == current, icon: None })
        .collect();
    let list = panel(p, b.view, v, title, &rows, d.focus, d.first, open);
    if open {
        b.drawn.borrow_mut().dropdown = Some(list);
    }
}

/// A line of a panel's list.
pub struct PanelRow<'a> {
    pub text: &'a str,
    /// At the right, before the tick: a number.
    pub right: &'a str,
    pub current: bool,
    pub icon: Option<Icon>,
}

/// The first line shown of a panel's list, so that the focus is in sight
/// with one more line past it.
pub fn panel_first(view_h: f32, focus: usize, count: usize, first: usize) -> usize {
    let rows = ((view_h - PANEL_TOP) / OPTION_H).floor() as usize;
    let first = if focus < first + 1 {
        focus.saturating_sub(1)
    } else if focus + 2 > first + rows {
        (focus + 2).min(count + 1).saturating_sub(rows)
    } else {
        first
    };
    first.min((count + 1).saturating_sub(rows))
}

/// A panel at the right edge with a title and a list, `v` of the way in;
/// returns the box of the list, whose lines are `OPTION_H` apart.
#[allow(clippy::too_many_arguments)]
pub fn panel(
    p: &mut Painter,
    view: (f32, f32),
    v: f32,
    title: &str,
    rows: &[PanelRow],
    focus: usize,
    first: usize,
    focused: bool,
) -> [f32; 4] {
    let shade = v.clamp(0.0, 1.0);
    p.rect(-600.0, 0.0, view.0 + 700.0, view.1, Color([6, 7, 11, (128.0 * shade) as u8]));
    let x = view.0 - PANEL_W * v;
    p.rect(x, 0.0, PANEL_W + 80.0, view.1, Color::rgb(0x0c0d13));
    let left = x + 48.0;
    let w = PANEL_W - 48.0 - 60.0;
    p.text_box(REGULAR, 44.0, 53.0, left, 60.0, title, WHITE, w);
    // The list glides when the focus leaves the lines in sight.
    let first = p.motion.to(Key("panel", 1, 0), first as f32, crate::motion::SCROLL);
    let visible = ((view.1 - PANEL_TOP) / OPTION_H).ceil() as usize + 1;
    p.clip(x, PANEL_TOP - 12.0, PANEL_W + 80.0, view.1 - PANEL_TOP + 12.0);
    let from = first.floor().max(0.0) as usize;
    let mut ring = None;
    for (i, row) in rows.iter().enumerate().skip(from).take(visible) {
        let y = PANEL_TOP + (i as f32 - first) * OPTION_H;
        let on = focused && i == focus;
        let id = look::name_of("option", i as u64, 0);
        let held = look::held(p, id, on).clamp(0.0, 1.0);
        let h = OPTION_H - 8.0;
        p.round_rect(left, y, w, h, theme::BUTTON_RADIUS, alpha(Color([255, 255, 255, 46]), held));
        let mut tx = left + 20.0;
        if let Some(icon) = row.icon {
            p.icon(icon, tx, y + (h - 34.0) / 2.0, 34.0, WHITE);
            tx += 48.0;
        }
        let mut right = left + w - 20.0;
        if row.current {
            p.icon(Icon::Check, right - 34.0, y + (h - 34.0) / 2.0, 34.0, theme::POSITIVE);
            right -= 34.0 + 14.0;
        }
        if !row.right.is_empty() {
            let rw = p.measure(REGULAR, 26.0, row.right);
            p.text_box(REGULAR, 26.0, h, right - rw, y, row.right, theme::TEXT_2, rw + 2.0);
            right -= rw + 14.0;
        }
        let font = if row.current || on { MEDIUM } else { REGULAR };
        p.text_box(font, 30.0, h, tx, y, row.text, WHITE, right - tx);
        if on {
            ring = Some((id, [left, y, w, h]));
        }
    }
    p.unclip();
    if let Some((id, rect)) = ring {
        look::focus_button(p, id, rect, theme::BUTTON_RADIUS);
    }
    // The first line's top may be above the list while it glides.
    [left, PANEL_TOP, w, view.1 - PANEL_TOP]
}

// ---------- Profile ----------

fn draw_profile(p: &mut Painter, b: &Browse) {
    let lang = p.lang;
    let left = theme::LEFT;
    p.text_box(REGULAR, 48.0, 58.0, left, 54.0, tr(lang, "profile"), WHITE, 1200.0);
    {
        let mut drawn = b.drawn.borrow_mut();
        drawn.logout = None;
        drawn.retry = None;
    }
    let Some(user) = &b.profile.user else {
        if b.profile.failed {
            draw_offline(p, b);
        } else {
            draw_spinner(p, left + 84.0, 250.0, 26.0);
        }
        return;
    };
    // The picture, or the first letter.
    let (ax, ay, side) = (left, 166.0, 168.0);
    let avatar = (!user.avatar.is_empty()).then(|| {
        let px = p.px(side) as u32;
        let key = ImageKey { id: url_hash(&user.avatar) | 1 << 63, width: px, height: px };
        p.images.get(key, 0, || Source::Url(user.avatar.clone()))
    });
    p.round_rect(ax, ay, side, side, side / 2.0, theme::RAISED);
    match avatar.flatten() {
        Some((t, age)) => {
            let a = (255.0 * (age / FADE_IN).min(1.0)) as u8;
            let s = p.s;
            p.gfx.image(&t, ax * s, ay * s, side * s, side * s, side / 2.0 * s, a);
        }
        None => {
            let initial = user.username.chars().next().unwrap_or('?').to_string();
            p.text_centred(REGULAR, 80.0, side, ax + side / 2.0, ay, &initial, WHITE);
        }
    }
    let ix = ax + side + 44.0;
    let name = if user.username.is_empty() { "Kino.watch" } else { &user.username };
    p.text_box(REGULAR, 44.0, 53.0, ix, ay + 32.0, name, WHITE, 1200.0);
    let y = ay + 92.0;
    if user.active {
        let date = format_date(user.end_time as i64, lang);
        let days = i18n::counted(user.days as u64, i18n::Counted::Days, lang);
        let text = tr_with(lang, "subscriptionUntil", &[("date", &date), ("days", &days)]);
        p.icon(Icon::Check, ix, y + 2.0, 32.0, theme::POSITIVE);
        p.text_box(REGULAR, 28.0, 36.0, ix + 42.0, y, &text, theme::POSITIVE, 1200.0);
    } else {
        p.text_box(REGULAR, 28.0, 36.0, ix, y, tr(lang, "subscriptionEnded"), theme::ATTENTION, 1200.0);
    }
    let label = Label::new(tr(lang, "logout"));
    let rect = [left, 396.0, label.width(p), 84.0];
    let focused = b.area == Area::Content;
    look::button(p, look::name_of("logout", 0, 0), rect, &label, look::Kind::Plain, focused, false, 1.0);
    b.drawn.borrow_mut().logout = Some(rect);
    let mut y = 520.0;
    for line in p.lines(REGULAR, 28.0, tr(lang, "logoutKeeps"), 820.0, 3) {
        p.text_box(REGULAR, 28.0, 42.0, left, y, &line, theme::TEXT_2, 840.0);
        y += 42.0;
    }
}

/// formatUnixDate: day.month.year, or month/day/year in English.
fn format_date(unix: i64, lang: Lang) -> String {
    match crate::kinopub::local_time(unix) {
        Some((y, m, d, ..)) if lang == Lang::En => format!("{m}/{d}/{y}"),
        Some((y, m, d, ..)) => format!("{d:02}.{m:02}.{y}"),
        None => "—".to_owned(),
    }
}

// ---------- Menu ----------

/// How far the menu is open, 0 to 1 (and a little over on its way).
pub(crate) fn menu_open(p: &mut Painter, b: &Browse) -> f32 {
    p.motion.to(Key("menu", 0, 0), if b.menu_open() { 1.0 } else { 0.0 }, LAYER)
}

/// The rail of signs, and the menu it opens into: the signs move to their
/// places in it and the names come out from behind them. `rail`: how much of
/// the rail is there (a film's card covers it).
pub(crate) fn draw_menu(p: &mut Painter, b: &Browse, rail: f32) {
    let view_h = b.view.1;
    let open = b.menu_open();
    let v = menu_open(p, b);
    let m = v.clamp(0.0, 1.0);
    if m > 0.004 {
        // The page goes dark beside the menu, before the names come.
        let ground = Color([6, 8, 14, 255]);
        let k = |a: f32| alpha(ground, a * (m * 1.7).min(1.0));
        let (s, h) = (p.s, p.px(view_h));
        let w = 1600.0 * s;
        p.gfx.rect(0.0, 0.0, w * 0.58, h, k(1.0));
        p.gfx.gradient_x(w * 0.58, 0.0, w * 0.20, h, k(1.0), k(0.72));
        p.gfx.gradient_x(w * 0.78, 0.0, w * 0.22, h, k(0.72), k(0.34));
        p.gfx.rect(w, 0.0, p.gfx.size().0 - w, h, k(0.34));
    } else if b.pinned {
        p.rect(0.0, 0.0, MENU_W_OPEN - 30.0, view_h, alpha(Color([6, 8, 14, 150]), rail));
    }
    let spread = if b.pinned { 1.0 } else { v };
    let opened = ((m - 0.25) / 0.75).max(0.0);
    let names = if b.pinned { opened.max(rail) } else { opened };
    let shown = names.max(rail);
    if shown < 0.004 {
        return;
    }
    let here = b.menu.selected.group();
    for (i, g) in Group::ALL.into_iter().enumerate() {
        let mid = g.mid(spread);
        let on = open && b.menu.focus == g;
        let id = look::name_of("menu", i as u64, 0);
        // On the rail the open section has a light box behind its sign.
        if g == here && names < 1.0 {
            let c = alpha(Color([255, 255, 255, 41]), (1.0 - names) * shown);
            p.round_rect(24.0, mid - 36.0, 72.0, 72.0, 16.0, c);
        } else if b.menu.hover == Some(g) && !open {
            p.round_rect(24.0, mid - 36.0, 72.0, 72.0, 16.0, alpha(theme::CHIP, shown));
        }
        let rect = [16.0, mid - MENU_ITEM_H / 2.0, 430.0, MENU_ITEM_H];
        let held = look::held(p, id, on && b.menu.sub.is_none()).clamp(0.0, 1.0);
        let marked = if on && b.menu.sub.is_some() { 0.45 } else { 0.0 };
        p.round_rect(rect[0], rect[1], rect[2], rect[3], 14.0, alpha(Color([255, 255, 255, 46]), held.max(marked) * m));
        let bright = if g == here || on || b.menu.hover == Some(g) { 1.0 } else { mix(0.62, 0.8, names) };
        p.icon(g.icon(), 40.0, mid - 20.0, 40.0, alpha(WHITE, bright * shown));
        if g == Group::Settings {
            // A newer version is told of there.
            let news = p.motion.to(Key("menu", 3, 0), if b.newer { 1.0 } else { 0.0 }, FADE).clamp(0.0, 1.0);
            if news > 0.004 {
                p.round_rect(73.0, mid - 25.0, 14.0, 14.0, 7.0, alpha(theme::ATTENTION, news * shown));
            }
        }
        if names > 0.0 {
            // One after another, from top to bottom.
            let turn =
                p.motion.to(Key("menu", 2, i as u64), if names > 0.02 + 0.03 * i as f32 { 0.0 } else { 1.0 }, LAYER);
            let a = (1.0 - turn).clamp(0.0, 1.0) * names * if on || g == here { 1.0 } else { 0.86 };
            let x = 104.0 - 34.0 * turn;
            let label = tr(p.lang, g.label_key());
            p.text_box(MEDIUM, 34.0, MENU_ITEM_H, x, rect[1], label, alpha(WHITE, a), 300.0);
            if g.tabbed() {
                p.icon(Icon::ChevronRight, 400.0, mid - 14.0, 28.0, alpha(WHITE, a * 0.8));
            }
        }
        if on && b.menu.sub.is_none() {
            look::focus_button(p, id, rect, 14.0);
        }
    }
    if open {
        draw_pages_list(p, b, m);
    }
}

/// The pages of the focused section, beside it.
fn draw_pages_list(p: &mut Painter, b: &Browse, m: f32) {
    let group = b.menu.focus;
    if !group.tabbed() {
        return;
    }
    let top = group.sub_top(b.view.1);
    let lang = p.lang;
    for (i, page) in group.pages().iter().enumerate() {
        // Each comes in a moment after the one above it.
        let key = Key("sub", look::name_of("sub", group.index() as u64, i as u64), 0);
        let come = p.motion.from(key, 0.0, 1.0, LAYER);
        let delay = (come * (1.0 + 0.16 * i as f32) - 0.16 * i as f32).clamp(0.0, 1.0);
        let on = b.menu.sub == Some(i);
        let y = top + i as f32 * SUB_STEP;
        let label = page.label(lang);
        let first = b.menu.sub.is_none() && *page == b.menu.target();
        let bright = if on || first { 1.0 } else { 0.78 };
        let x = SUB_X - 30.0 * (1.0 - delay);
        let font = if on || first { MEDIUM } else { REGULAR };
        p.text_box(font, 34.0, SUB_STEP, x, y, label, alpha(WHITE, delay * m * bright), 400.0);
        if on {
            let w = p.measure(MEDIUM, 34.0, label);
            let rect = [SUB_X - 24.0, y + (SUB_STEP - SUB_H) / 2.0, w + 48.0, SUB_H];
            look::focus_button(p, look::name_of("sub", group.index() as u64, i as u64), rect, theme::BUTTON_RADIUS);
        }
    }
}

/// Hours and minutes: 24-hour, or 12-hour in English.
pub fn clock_text(unix: i64, lang: Lang) -> Option<String> {
    let (_, _, _, h, m, _) = crate::kinopub::local_time(unix)?;
    Some(if lang == Lang::En {
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{h12}:{m:02} {}", if h < 12 { "AM" } else { "PM" })
    } else {
        format!("{h}:{m:02}")
    })
}

/// The clock at the top of the rail.
pub(crate) fn draw_clock(p: &mut Painter, a: f32) {
    let Some(text) = clock_text(p.unix, p.lang) else { return };
    let size = if text.len() > 5 { 24.0 } else { 28.0 };
    let text = even_digits(&text);
    let w = p.measure(MEDIUM, size, &text);
    let y = 60.0 + p.top_inset;
    look::text_over(p, MEDIUM, size, 36.0, 60.0 - w / 2.0, y, &text, alpha(WHITE, a), w + 4.0);
}

pub(crate) fn draw_toast(p: &mut Painter, b: &Browse) {
    let Some((text, at)) = &b.toast else { return };
    let age = p.now - at;
    if !(0.0..b.toast_for).contains(&age) {
        return;
    }
    let going = b.toast_for - age < 0.35;
    message(p, "toast", text, if going { 0.0 } else { 1.0 });
}

/// A short message at the bottom.
fn message(p: &mut Painter, what: &'static str, text: &str, target: f32) {
    let v = p.motion.from(Key(what, 0, 0), 0.0, target, FADE).clamp(0.0, 1.0);
    if v < 0.004 {
        return;
    }
    let tw = p.measure(REGULAR, 28.0, text);
    let (w, h) = (tw + 64.0, 72.0);
    let view = (p.gfx.size().0 / p.s, p.gfx.size().1 / p.s);
    let (x, y) = ((view.0 - w) / 2.0, view.1 - 142.0 + 30.0 * (1.0 - v));
    p.round_rect(x, y, w, h, 14.0, Color([30, 31, 38, (246.0 * v) as u8]));
    p.text_box(REGULAR, 28.0, h, x + 32.0, y, text, alpha(WHITE, v), tw + 2.0);
}

/// The "press Back again" message over the browsing screens.
pub fn draw_exit_banner(p: &mut Painter, on: bool) {
    let text = tr(p.lang, "exitAgain");
    message(p, "exit", text, if on { 1.0 } else { 0.0 });
}

// ---------- Sign-in ----------

/// The sign-in screen (AuthScreen.tsx): where to go and the code to enter
/// there at the left, the QR code of the page at the right.
pub fn draw_auth(p: &mut Painter, auth: &Auth, view: (f32, f32)) {
    if let Some(f) = &auth.form {
        stage::draw_ground(p);
        f.draw(p);
        return;
    }
    let lang = p.lang;
    let x = theme::LEFT + 40.0;
    let room = 960.0;
    stage::draw_ground(p);
    // A quiet light behind the code.
    let s = p.s;
    p.gfx.glow((view.0 - 1500.0) * s, -700.0 * s, 2100.0 * s, 1900.0 * s, Color([44, 58, 92, 150]));
    p.text_box(REGULAR, 64.0, 78.0, x, 190.0, tr(lang, "authTitle"), WHITE, room);
    if let Some(key) = auth.notice {
        p.text_box(REGULAR, 28.0, 40.0, x, 282.0, tr(lang, key), theme::ATTENTION, room + 300.0);
    }
    // What it shows comes in when it changes.
    let what = match &auth.phase {
        Phase::Starting | Phase::Done => 0,
        Phase::Offline | Phase::Failed(_) => 1,
        Phase::Code(code) => 2 + crate::images::url_hash(&code.user_code) % 1000,
    };
    p.gfx.alpha = look::appear(p, "auth", what);
    match &auth.phase {
        Phase::Starting | Phase::Done => {
            look::waiting(p, x + 24.0, 420.0, 22.0, theme::TEXT_2);
            p.text_box(REGULAR, 28.0, 40.0, x + 70.0, 400.0, tr(lang, "loading"), SOFT, room);
        }
        Phase::Offline | Phase::Failed(_) => {
            let line = if auth.phase == Phase::Offline { "noConnection" } else { "errorLoading" };
            let (title, text) = trouble(p, line, "retrying");
            p.text_box(REGULAR, 44.0, 54.0, x, 370.0, title, WHITE, room);
            let mut y = 436.0;
            for line in p.lines(REGULAR, 28.0, text, room, 4) {
                p.text_box(REGULAR, 28.0, 42.0, x, y, &line, SOFT, room);
                y += 42.0;
            }
            let label = Label::new(tr(lang, "retry"));
            let rect = [x, y + 42.0, label.width(p), 84.0];
            look::button(p, look::name_of("auth", 0, 0), rect, &label, look::Kind::Main, true, false, 1.0);
        }
        Phase::Code(code) => {
            p.text_box(REGULAR, 28.0, 40.0, x, 352.0, tr(lang, "authInstructions"), SOFT, room);
            p.text_box(MEDIUM, 44.0, 54.0, x, 394.0, tr(lang, "authVisit"), WHITE, room);
            p.text_box(REGULAR, 28.0, 40.0, x, 494.0, tr(lang, "authEnterCode"), SOFT, room);
            // The code's letters in cells of one width.
            let cell = 92.0;
            for (i, ch) in code.user_code.chars().enumerate() {
                let letter = ch.to_string();
                let left = x + i as f32 * (cell + 12.0);
                p.round_rect(left, 552.0, cell, 124.0, 14.0, theme::RAISED);
                p.text_centred(MEDIUM, 76.0, 124.0, left + cell / 2.0, 552.0, &letter, WHITE);
            }
            let mut y = 716.0;
            if auth.renewed {
                p.text_box(REGULAR, 26.0, 38.0, x, y, tr(lang, "codeRenewed"), SOFT, room);
                y += 52.0;
            }
            // Waiting for the phone, or for the connection to come back.
            let (text, color) = if auth.poll_offline {
                (format!("{}. {}", tr(lang, "noConnection"), tr(lang, "retrying")), theme::ATTENTION)
            } else {
                (tr(lang, "authWaiting").to_owned(), SOFT)
            };
            look::waiting(p, x + 16.0, y + 20.0, 15.0, color);
            p.text_box(REGULAR, 28.0, 40.0, x + 48.0, y, &text, color, room);
            if let Some(qr) = &auth.qr {
                let side = 420.0;
                let (qx, qy) = (view.0 - 200.0 - side, 270.0);
                p.round_rect(qx - 14.0, qy - 14.0, side + 28.0, side + 28.0, 24.0, WHITE);
                draw_qr(p, qr, qx, qy, side);
                for (i, line) in p.lines(REGULAR, 28.0, tr(lang, "scanCode"), side + 40.0, 2).iter().enumerate() {
                    let y = qy + side + 44.0 + i as f32 * 40.0;
                    p.text_centred(REGULAR, 28.0, 40.0, qx + side / 2.0, y, line, SOFT);
                }
            }
        }
    }
    p.gfx.alpha = 1.0;
    draw_clock(p, 1.0);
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
    fn the_clock_uses_the_language_s_format() {
        // 2026-12-21 10:05 UTC; the test machine's zone shifts the hour.
        let unix = 1_798_020_300;
        let ru = clock_text(unix, Lang::Ru).unwrap();
        assert!(ru.ends_with(":05") && !ru.contains('M'), "{ru}");
        let en = clock_text(unix, Lang::En).unwrap();
        assert!(en.ends_with("AM") || en.ends_with("PM"), "{en}");
    }
}
