//! Drawing of the browsing screens (src/browse.rs): side menu, home rows,
//! category grids, cards, and the frame counter drawn over them.
//!
//! Cards are drawn in passes so the GPU switches textures as little as
//! possible: all poster backgrounds, then the posters (one texture each),
//! then every badge, rating and title from the glyph atlas in one batch.
//! The focused card comes last, over its neighbours, as in the web app.

use std::path::Path;

use crate::browse::{
    self, Area, Browse, CardStyle, FOCUS_SLOT, GRID_BOTTOM_PAD, GRID_PAD_X, GRID_TITLE_TOP, GRID_TOP, MENU_ITEM_H,
    MENU_LIST_LEN, MENU_LIST_TOP, MENU_PAD, MENU_W, MENU_W_OPEN, MenuId, ROW_CARD, ROW_CARDS_Y, ROW_CLIP_LEFT, ROW_H,
    ROW_LEFT, ROW_PITCH, ROW_TITLE_H, TOAST_SECONDS,
};
use crate::catalog::{self, Item};
use crate::gfx::{Color, Gfx, ImageTexture};
use crate::icons::Icon;
use crate::images::{ImageKey, Images};
use crate::stats::FrameStats;
use crate::text::{BOLD, MEDIUM, REGULAR, Style, Text};

const CARD_BG: Color = Color::rgb(0x1f1f1f);
const RED: Color = Color::rgb(0xe50914);
const WHITE: Color = Color::rgb(0xffffff);
const MENU_ICON: Color = Color::rgb(0x888888);
const MENU_FOCUS: Color = Color::rgb(0x2a2a2a);
const MENU_LINE: Color = Color::rgb(0x2a2a2a);
const RATING_TEXT: Color = Color::rgb(0xe5e5e5);
const FILTER_LABEL: Color = Color::rgb(0xa8a8a8);
const MUTED: Color = Color::rgb(0x8c8c8c);
const GOOD: Color = Color::rgb(0x46d369);
const YELLOW: Color = Color::rgb(0xe8b020);
const BADGE_BG: Color = Color([0, 0, 0, 179]);
const RATINGS_BG: Color = Color([0, 0, 0, 166]);
const SHADOW: Color = Color([0, 0, 0, 140]);

/// Everything drawing needs for one frame.
pub struct Painter<'a> {
    pub gfx: &'a mut Gfx,
    pub text: &'a mut Text,
    pub images: &'a mut Images,
    /// Pixels per base unit.
    pub s: f32,
    pub now: f64,
    pub posters: Option<&'a Path>,
}

impl Painter<'_> {
    fn px(&self, v: f32) -> f32 {
        (v * self.s).round()
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let (x0, y0) = (self.px(x), self.px(y));
        let (x1, y1) = (self.px(x + w), self.px(y + h));
        self.gfx.rect(x0, y0, x1 - x0, y1 - y0, c);
    }

    #[allow(clippy::too_many_arguments)]
    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        let (x0, y0) = (self.px(x), self.px(y));
        let (x1, y1) = (self.px(x + w), self.px(y + h));
        self.gfx.round_rect(x0, y0, x1 - x0, y1 - y0, r * self.s, c);
    }

    fn style(&self, font: usize, size: f32) -> Style {
        Style { font, px: (size * self.s).max(6.0) }
    }

    fn measure(&mut self, font: usize, size: f32, text: &str) -> f32 {
        let style = self.style(font, size);
        self.text.measure(style, text) / self.s
    }

    /// Text in a CSS line box of `line` height whose top is at `y`; returns
    /// the width drawn in base units.
    #[allow(clippy::too_many_arguments)]
    fn text_box(&mut self, font: usize, size: f32, line: f32, x: f32, y: f32, text: &str, c: Color, max_w: f32) -> f32 {
        let style = self.style(font, size);
        let baseline = self.px(y) + self.text.baseline_in(style, line * self.s);
        let x = self.px(x);
        self.text.draw_fit(self.gfx, style, x, baseline.round(), text, c, max_w * self.s) / self.s
    }

    fn icon(&mut self, icon: Icon, x: f32, y: f32, size: f32, c: Color) {
        let (x, y, size) = (self.px(x), self.px(y), self.px(size));
        self.text.draw_icon(self.gfx, icon, x, y, size, c);
    }

    /// Clips to a base-unit rectangle.
    fn clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let (x0, y0) = (self.px(x), self.px(y));
        let (x1, y1) = (self.px(x + w), self.px(y + h));
        self.gfx.clip(Some((x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32)));
    }

    fn unclip(&mut self) {
        self.gfx.clip(None);
    }

    fn poster_key(&self, item: &Item, style: &CardStyle) -> ImageKey {
        ImageKey { id: item.id, width: self.px(style.poster_w) as u32, height: self.px(style.poster_h) as u32 }
    }

    /// The poster texture if ready; otherwise asks for it.
    fn poster(&mut self, item: &Item, style: &CardStyle, priority: i32) -> Option<ImageTexture> {
        let dir = self.posters?;
        let key = self.poster_key(item, style);
        self.images.get(key, priority, || dir.join(format!("{}.jpg", item.poster)))
    }

    fn prefetch(&mut self, item: &Item, style: &CardStyle, priority: i32) {
        if let Some(dir) = self.posters {
            let key = self.poster_key(item, style);
            self.images.prefetch(key, priority, || dir.join(format!("{}.jpg", item.poster)));
        }
    }
}

struct CardDraw<'a> {
    x: f32,
    y: f32,
    item: &'a Item,
    style: CardStyle,
    focused: bool,
    poster: Option<ImageTexture>,
}

/// Draws the current browsing page, the menu over it, and the toast.
pub fn draw(p: &mut Painter, b: &Browse) {
    match b.menu.selected {
        MenuId::Home => draw_home(p, b),
        m if m.section().is_some() => draw_grid(p, b),
        m => draw_placeholder(p, b, m),
    }
    draw_menu(p, b);
    draw_toast(p, b);
}

fn draw_home(p: &mut Painter, b: &Browse) {
    let (view_w, view_h) = b.view;
    let now = p.now;
    let mut cards = Vec::new();
    // Row titles do not scroll sideways; cards are cut at the shelf's edge.
    for (r, row) in b.home.rows.iter().enumerate() {
        let y = b.row_y(r, now);
        let on_screen = y + ROW_H > 0.0 && y < view_h;
        if !on_screen && (y + ROW_H < -ROW_PITCH || y > view_h + ROW_PITCH) {
            continue;
        }
        if on_screen {
            p.text_box(BOLD, 22.0, ROW_TITLE_H, ROW_LEFT, y, row.title, WHITE, view_w - ROW_LEFT - 48.0);
        }
        let sx = b.home.scroll_x[r].value(now).round();
        let first_visible = ((sx - 250.0) / browse::CARD_STEP).floor().max(0.0) as usize;
        let last_visible = ((view_w - ROW_LEFT + sx) / browse::CARD_STEP).ceil().max(0.0) as usize;
        let from = first_visible.saturating_sub(2);
        let to = (last_visible + 3).min(row.items.len());
        let row_distance = (r as i32 - b.home.row as i32).abs();
        for c in from..to {
            let item = &row.items[c];
            let visible = on_screen && c >= first_visible && c <= last_visible;
            let anchor = if r == b.home.row { b.home.col } else { first_visible };
            let priority = row_distance * 100 + (c as i32 - anchor as i32).abs();
            if visible {
                let poster = p.poster(item, &ROW_CARD, priority);
                let focused = b.area == Area::Content && r == b.home.row && c == b.home.col;
                cards.push(CardDraw {
                    x: b.card_x(r, c, now),
                    y: y + ROW_CARDS_Y,
                    item,
                    style: ROW_CARD,
                    focused,
                    poster,
                });
            } else {
                p.prefetch(item, &ROW_CARD, 10_000 + priority);
            }
        }
    }
    p.clip(ROW_CLIP_LEFT, 0.0, view_w - ROW_CLIP_LEFT, view_h);
    draw_cards(p, &cards);
    p.unclip();
    let _ = FOCUS_SLOT;
}

fn draw_grid(p: &mut Painter, b: &Browse) {
    let Some(grid) = b.grid() else { return };
    let (view_w, view_h) = b.view;
    let now = p.now;
    let left = MENU_W + GRID_PAD_X;
    p.text_box(BOLD, 32.0, 37.5, left, GRID_TITLE_TOP, grid.section.title(), WHITE, view_w - left - GRID_PAD_X);
    draw_filters(p, left, 92.0, view_w - left - GRID_PAD_X);

    let (columns, style) = b.grid_layout();
    let (_, pitch_y) = b.grid_pitch();
    let scroll = grid.scroll_y.value(now).round();
    let bottom = view_h - GRID_BOTTOM_PAD;
    let first_row = ((scroll - style.height()) / pitch_y).floor().max(0.0) as usize;
    let last_row = ((scroll + bottom - GRID_TOP) / pitch_y).ceil().max(0.0) as usize;
    let focus_row = grid.index / columns;
    let mut cards = Vec::new();
    let from = first_row.saturating_sub(1) * columns;
    let to = ((last_row + 2) * columns).min(grid.items.len());
    for i in from..to {
        let row = i / columns;
        let item = &grid.items[i];
        let priority = (row as i32 - focus_row as i32).abs() * 20 + (i as i32 - grid.index as i32).abs();
        let (x, y) = b.grid_cell(grid, i, now);
        if y + style.height() > GRID_TOP && y < bottom {
            let poster = p.poster(item, &style, priority);
            let focused = b.area == Area::Content && i == grid.index;
            cards.push(CardDraw { x, y, item, style, focused, poster });
        } else {
            p.prefetch(item, &style, 10_000 + priority);
        }
    }
    // The grid scrolls under the pinned title and filters; the focused
    // card's border and shadow may spill into the grid's padding.
    p.clip(MENU_W, GRID_TOP, view_w - MENU_W, bottom - GRID_TOP);
    draw_cards(p, &cards);
    p.unclip();
}

/// The category filters (src/screens/CategoryScreen.tsx), shown with their
/// default values; they start working with KinoPub in stage 2.
fn draw_filters(p: &mut Painter, x0: f32, y: f32, width: f32) {
    let filters = [
        ("Жанр:", "Все жанры"),
        ("Страна:", "Все страны"),
        ("Сортировка:", "Новинки"),
        ("Год:", "Все годы"),
        ("Качество видео:", "Любое качество"),
    ];
    let mut x = x0;
    for (label, value) in filters {
        let lw = p.measure(REGULAR, 20.0, label);
        let vw = p.measure(MEDIUM, 20.0, value);
        let w = 2.0 + 18.0 + lw + 8.0 + vw + 18.0 + 2.0;
        if x + w > x0 + width {
            break;
        }
        p.round_rect(x, y, w, 51.0, 6.0, CARD_BG);
        p.text_box(REGULAR, 20.0, 23.4, x + 20.0, y + 14.0, label, FILTER_LABEL, lw + 2.0);
        p.text_box(MEDIUM, 20.0, 23.4, x + 20.0 + lw + 8.0, y + 14.0, value, WHITE, vw + 2.0);
        x += w + 12.0;
    }
}

fn draw_placeholder(p: &mut Painter, b: &Browse, id: MenuId) {
    let (view_w, view_h) = b.view;
    let left = MENU_W + GRID_PAD_X;
    p.text_box(BOLD, 32.0, 37.5, left, GRID_TITLE_TOP, id.label(), WHITE, view_w - left);
    let line = format!("Этот раздел появится на этапе {} (native/SPEC.md, раздел 10).", id.stage());
    let w = p.measure(REGULAR, 26.0, &line);
    let cx = MENU_W + (view_w - MENU_W) / 2.0;
    p.text_box(REGULAR, 26.0, 32.0, cx - w / 2.0, view_h / 2.0 - 16.0, &line, MUTED, w + 2.0);
}

fn draw_cards(p: &mut Painter, cards: &[CardDraw]) {
    let normal: Vec<&CardDraw> = cards.iter().filter(|c| !c.focused).collect();
    card_pass(p, &normal);
    for c in cards.iter().filter(|c| c.focused) {
        card_pass(p, &[c]);
    }
}

fn card_pass(p: &mut Painter, cards: &[&CardDraw]) {
    // Focused card: shadow and red fill (border and caption).
    for c in cards.iter().filter(|c| c.focused) {
        let (w, h) = (c.style.width, c.style.height());
        let (x, y) = (p.px(c.x), p.px(c.y + 8.0));
        p.gfx.shadow(x, y, p.px(w), p.px(h), 14.0 * p.s, SHADOW);
        p.round_rect(c.x, c.y, w, h, 4.0, RED);
    }
    let b = CardStyle::BORDER;
    for c in cards.iter().filter(|c| c.poster.is_none()) {
        p.round_rect(c.x + b, c.y + b, c.style.poster_w, c.style.poster_h, 2.0, CARD_BG);
    }
    for c in cards {
        if let Some(t) = &c.poster {
            let (x0, y0) = (p.px(c.x + b), p.px(c.y + b));
            let (x1, y1) = (p.px(c.x + b + c.style.poster_w), p.px(c.y + b + c.style.poster_h));
            p.gfx.image(t, x0, y0, x1 - x0, y1 - y0, 2.0 * p.s, 255);
        }
    }
    for c in cards {
        card_overlays(p, c);
    }
    for c in cards {
        let style = p.style(BOLD, c.style.title_px);
        let lines = p.text.lines(style, catalog::card_title(&c.item.title), c.style.poster_w * p.s, 2);
        let top = c.y + b + c.style.poster_h;
        for (i, line) in lines.iter().enumerate() {
            let y = top + i as f32 * c.style.title_line;
            p.text_box(BOLD, c.style.title_px, c.style.title_line, c.x + b, y, line, WHITE, c.style.poster_w + 1.0);
        }
    }
}

/// Quality and year badges, the episode badge, and the ratings bar.
fn card_overlays(p: &mut Painter, c: &CardDraw) {
    let st = &c.style;
    let (px0, py0) = (c.x + CardStyle::BORDER, c.y + CardStyle::BORDER);
    let badge = |p: &mut Painter, x_right: Option<f32>, x: f32, y: f32, text: &str, font: usize, bg: Color| {
        let tw = p.measure(font, st.badge_px, text);
        let (w, h) = (tw + 2.0 * st.badge_pad_h, st.badge_px * 1.2 + 2.0 * st.badge_pad_v);
        let x = x_right.map_or(x, |r| r - w);
        p.round_rect(x, y, w, h, 3.0, bg);
        p.text_box(font, st.badge_px, st.badge_px * 1.2, x + st.badge_pad_h, y + st.badge_pad_v, text, WHITE, tw + 2.0);
        h
    };
    if let Some(q) = catalog::quality_label(c.item.quality) {
        badge(p, None, px0 + 8.0, py0 + 8.0, q, BOLD, BADGE_BG);
    }
    let right = px0 + st.poster_w - 8.0;
    let mut y = py0 + 8.0;
    if c.item.year > 0 {
        y += badge(p, Some(right), 0.0, y, &c.item.year.to_string(), BOLD, BADGE_BG) + 4.0;
    }
    if let Some((season, episode)) = c.item.episode {
        badge(p, Some(right), 0.0, y, &format!("S{season}E{episode}"), BOLD, RED);
    }
    let item = c.item;
    if item.imdb <= 0.0 && item.kinopoisk <= 0.0 && item.percent == 0 {
        return;
    }
    // Ratings bar: three equal columns (left, centre, right) inside 6 px.
    let h = st.rating_icon.max(st.ratings_px) + 8.0;
    let (bx, by, bw) = (px0 + 6.0, py0 + st.poster_h - 6.0 - h, st.poster_w - 12.0);
    p.round_rect(bx, by, bw, h, 4.0, RATINGS_BG);
    let inner_w = bw - 12.0;
    let col_w = (inner_w - 8.0) / 3.0;
    let percent = if item.percent > 0 { format!("{}%", item.percent) } else { "—".to_owned() };
    let groups = [
        (Icon::Imdb, catalog::rating_text(item.imdb)),
        (Icon::Kinopoisk, catalog::rating_text(item.kinopoisk)),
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

fn draw_menu(p: &mut Painter, b: &Browse) {
    let view_h = b.view.1;
    let open = b.menu_open();
    let w = if open { MENU_W_OPEN } else { MENU_W };
    // Opaque: the expanded menu covers the content instead of pushing it
    // aside (the web app's 95 % would let posters show through).
    p.rect(0.0, 0.0, w, view_h, Color([20, 20, 20, 255]));
    p.rect(w - 1.0, 0.0, 1.0, view_h, MENU_LINE);
    let logo = if open { "KPuppy" } else { "K" };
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
        menu_item(p, b, i, y, w, open);
        if MenuId::ALL[i].separator_after() {
            p.rect(16.0, y + MENU_ITEM_H + 4.0 + 10.0, w - 32.0, 1.0, MENU_LINE);
        }
    }
    p.unclip();
    let profile_top = browse::menu_profile_top(view_h);
    p.rect(0.0, profile_top - 8.0 - 8.0 - 1.0, w - 1.0, 1.0, MENU_LINE);
    menu_item(p, b, MenuId::ALL.len() - 1, profile_top, w, open);
}

fn menu_item(p: &mut Painter, b: &Browse, i: usize, y: f32, w: f32, open: bool) {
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
    p.icon(id.icon(), 3.0 + 16.0 + 6.0, y + 8.0 + 6.0, 36.0, color);
    if open {
        let x = 3.0 + 16.0 + 48.0 + 16.0;
        p.text_box(REGULAR, 18.0, MENU_ITEM_H, x, y, id.label(), WHITE, w - x - 8.0);
    }
}

fn draw_toast(p: &mut Painter, b: &Browse) {
    let Some((text, at)) = &b.toast else { return };
    let age = p.now - at;
    if !(0.0..TOAST_SECONDS).contains(&age) {
        return;
    }
    let fade = ((TOAST_SECONDS - age) / 0.4).min(1.0) as f32;
    let tw = p.measure(REGULAR, 24.0, text);
    let (w, h) = (tw + 64.0, 64.0);
    let x = MENU_W + (b.view.0 - MENU_W - w) / 2.0;
    let y = b.view.1 - 120.0;
    p.round_rect(x, y, w, h, 32.0, Color([40, 40, 40, (240.0 * fade) as u8]));
    p.text_box(REGULAR, 24.0, h, x + 32.0, y, text, WHITE.with_alpha((255.0 * fade) as u8), tw + 2.0);
}

pub const EXIT_AGAIN: &str = "Нажмите Back ещё раз, чтобы выйти";

/// The "press Back again" banner over the browsing screens.
pub fn draw_exit_banner(p: &mut Painter, view: (f32, f32)) {
    let (w, h) = (860.0, 66.0);
    let x = ((view.0 - w) / 2.0).floor();
    let y = view.1 - 130.0;
    p.round_rect(x, y, w, h, 6.0, RED);
    let tw = p.measure(MEDIUM, 26.0, EXIT_AGAIN);
    p.text_box(MEDIUM, 26.0, h, x + (w - tw) / 2.0, y, EXIT_AGAIN, WHITE, tw + 2.0);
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
        let (w, h) = (660.0, 58.0);
        let (x, y) = (view.0 - w - 16.0, top + 10.0);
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
