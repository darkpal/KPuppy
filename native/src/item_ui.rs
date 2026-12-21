//! Drawing of the title's card and of its seasons (src/item.rs,
//! src/seasons.rs), after src/styles/item.css and seasons.css: the wide
//! banner under a dark gradient, the summary at the bottom left, the full
//! information over it, the episode cards. Each frame records where its
//! focusable parts are, for the pointer.

use crate::browse::{self, MENU_W};
use crate::browse_ui::{CardDraw, Painter, draw_cards, draw_spinner, rating_text};
use crate::details::{self, ContinueAction, Video};
use crate::gfx::Color;
use crate::i18n::tr;
use crate::icons::Icon;
use crate::images::{ImageKey, Source, url_hash};
use crate::item::{Focus, Hit, ItemPage};
use crate::seasons::{self, SeasonsPage};
use crate::text::{BOLD, MEDIUM, REGULAR};

const BG: Color = Color::rgb(0x0a0a0a);
const WHITE: Color = Color::rgb(0xffffff);
const RED: Color = Color::rgb(0xe50914);
const RED_FOCUS: Color = Color::rgb(0xff0a16);
const SECONDARY: Color = Color([74, 74, 74, 235]);
const SOFT: Color = Color::rgb(0xb3b3b3);
const LABEL: Color = Color::rgb(0x9a9a9a);
const VALUE: Color = Color::rgb(0xd2d2d2);
const PLOT: Color = Color::rgb(0xe0e0e0);
const GREEN: Color = Color::rgb(0x63c884);
const GREEN_LIGHT: Color = Color::rgb(0x91e5ad);
const PANEL: Color = Color::rgb(0x1a1a1a);
const PANEL_BORDER: Color = Color::rgb(0x444444);

/// Banner textures: keyed by their address, apart from posters.
const BANNER_KEY: u64 = 1 << 62;
const THUMB_KEY: u64 = 1 << 61;

pub const SUMMARY_LEFT: f32 = MENU_W + 56.0;

fn shade(a: f32) -> Color {
    Color([10, 10, 10, (a * 255.0) as u8])
}

/// The picture behind the card: the wide poster, cover-cropped to the
/// screen right of the menu.
/// The banner's texture: the screen right of the menu, in pixels.
pub fn banner_key(url: &str, view: (f32, f32), scale: f32) -> ImageKey {
    let px = |v: f32| (v * scale).round();
    ImageKey { id: url_hash(url) | BANNER_KEY, width: px(view.0 - MENU_W) as u32, height: px(view.1) as u32 }
}

fn draw_banner(p: &mut Painter, url: &str, view: (f32, f32), alpha: f32) -> bool {
    if url.is_empty() {
        return false;
    }
    let h = view.1;
    let key = banner_key(url, view, p.s);
    match p.images.get(key, 0, || Source::Url(url.to_owned())) {
        Some((t, age)) => {
            let fade = (age / 0.25).min(1.0) * alpha;
            let (x0, y0, x1, y1) = (p.px(MENU_W), 0.0, p.px(view.0), p.px(h));
            p.gfx.image(&t, x0, y0, x1 - x0, y1 - y0, 0.0, (255.0 * fade) as u8);
            true
        }
        None => false,
    }
}

/// The dark fade from the bottom (.item-banner::after).
fn draw_shade(p: &mut Painter, view: (f32, f32)) {
    let (x, w, h) = (MENU_W, view.0 - MENU_W, view.1);
    let stops = [(0.0, 0.0), (0.28, 0.04), (0.43, 0.16), (0.61, 0.40), (0.80, 0.72), (1.0, 0.92)];
    for pair in stops.windows(2) {
        let ((t0, a0), (t1, a1)) = (pair[0], pair[1]);
        // Bands meet on whole pixels; an overlap would show as a dark line.
        p.gradient(x, h * t0, w, h * (t1 - t0), shade(a0), shade(a1));
    }
}

/// A rating badge: coloured text on its tint.
fn rating_badge(p: &mut Painter, x: f32, y: f32, text: &str, fg: Color, bg: Color, icon: Option<Icon>) -> f32 {
    let tw = p.measure(MEDIUM, 19.0, text);
    let iw = if icon.is_some() { 24.0 } else { 0.0 };
    let w = tw + 20.0 + iw;
    p.round_rect(x, y, w, 31.0, 4.0, bg);
    if let Some(icon) = icon {
        p.icon(icon, x + 10.0, y + 6.5, 18.0, fg);
    }
    p.text_box(MEDIUM, 19.0, 31.0, x + 10.0 + iw, y, text, fg, tw + 2.0);
    w
}

fn type_label(lang: crate::i18n::Lang, kind: &str) -> String {
    let key = match kind {
        "movie" => "typeMovie",
        "serial" => "typeSeries",
        "documovie" => "typeDocumentary",
        "docuserial" => "typeDocuseries",
        "tvshow" => "typeTvShow",
        "concert" => "typeConcert",
        "3D" => "type3D",
        _ => return kind.to_owned(),
    };
    tr(lang, key).to_owned()
}

/// "1 ч 50 мин", "45 мин".
pub fn duration_text(lang: crate::i18n::Lang, minutes: u32) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    let (hs, ms) = (tr(lang, "hourShort"), tr(lang, "minuteShort"));
    match (h, m) {
        (0, m) => format!("{m} {ms}"),
        (h, 0) => format!("{h} {hs}"),
        (h, m) => format!("{h} {hs} {m} {ms}"),
    }
}

/// A button of the card's row: red when focused or primary, grey
/// otherwise, with a white border when focused.
#[allow(clippy::too_many_arguments)]
fn button(
    p: &mut Painter,
    x: f32,
    y: f32,
    icon: Option<Icon>,
    label: &str,
    extra: &[(&str, Color, Color)],
    list: bool,
    focused: bool,
    primary: bool,
) -> f32 {
    const ICON: f32 = 22.0;
    const HINT: f32 = 16.0;
    let lw = p.measure(MEDIUM, 22.0, label);
    let icw = if icon.is_some() { ICON + 10.0 } else { 0.0 };
    let ew: f32 = extra.iter().map(|(t, _, _)| p.measure(BOLD, 16.0, t) + 16.0 + 10.0).sum();
    let hw = if list { HINT + 10.0 } else { 0.0 };
    let w = 56.0 + icw + lw + ew + hw;
    let bg = match (focused, primary) {
        (true, true) => RED_FOCUS,
        (true, false) | (false, true) => RED,
        (false, false) => SECONDARY,
    };
    if focused {
        p.bordered(x, y, w, 56.0, 4.0, 2.0, WHITE, bg);
    } else {
        p.round_rect(x, y, w, 56.0, 4.0, bg);
    }
    let mut cx = x + 28.0;
    if let Some(icon) = icon {
        p.icon(icon, cx, y + (56.0 - ICON) / 2.0, ICON, WHITE);
        cx += icw;
    }
    cx += p.text_box(MEDIUM, 22.0, 56.0, cx, y, label, WHITE, lw + 2.0);
    for (text, fg, bg) in extra {
        cx += 10.0;
        let tw = p.measure(BOLD, 16.0, text);
        if bg.0[3] > 0 {
            p.round_rect(cx, y + 16.0, tw + 16.0, 24.0, 4.0, *bg);
        }
        p.text_box(BOLD, 16.0, 24.0, cx + 8.0, y + 16.0, text, *fg, tw + 2.0);
        cx += tw + 16.0;
    }
    if list {
        // ▲: the button opens a list.
        p.icon(Icon::TriangleUp, cx + 10.0, y + (56.0 - HINT) / 2.0, HINT, Color([255, 255, 255, 178]));
    }
    w
}

/// Wraps chips (genres, people) into lines; returns their boxes.
#[allow(clippy::too_many_arguments)]
fn chip_layout(
    p: &mut Painter,
    texts: &[String],
    size: f32,
    pad_x: f32,
    h: f32,
    gap: f32,
    x0: f32,
    width: f32,
) -> Vec<[f32; 4]> {
    let (mut x, mut y) = (x0, 0.0);
    let mut out = Vec::new();
    for t in texts {
        let w = (p.measure(REGULAR, size, t) + 2.0 * pad_x).min(width);
        if x > x0 && x + w > x0 + width {
            x = x0;
            y += h + gap;
        }
        out.push([x, y, w, h]);
        x += w + gap;
    }
    out
}

pub fn draw_item(p: &mut Painter, page: &ItemPage, view: (f32, f32)) {
    let lang = p.lang;
    page.hits.borrow_mut().clear();
    p.rect(MENU_W, 0.0, view.0 - MENU_W, view.1, BG);
    let details = page.details.as_ref();
    let wide = details.map_or("", |d| d.wide.as_str());
    let banner = draw_banner(p, wide, view, 1.0);
    let pending = if wide.is_empty() { details.is_none() && page.failed.is_none() } else { !banner };
    if pending {
        draw_spinner(p, MENU_W + (view.0 - MENU_W) / 2.0, view.1 * 0.4, 18.0);
    }
    draw_shade(p, view);
    if page.title().is_empty() {
        // Nothing to show yet: a spinner, or why it failed.
        if let Some(why) = page.failure() {
            let text = format!("{} ({why})", tr(lang, "errorLoading"));
            let cx = MENU_W + (view.0 - MENU_W) / 2.0;
            p.text_centred(MEDIUM, 26.0, 40.0, cx, view.1 / 2.0 - 20.0, &text, RED);
        }
        return;
    }
    // The summary fades and rises 48 px while the full information slides
    // up from the bottom and fades in, and back (.item-summary,
    // .item-details-page transitions).
    let v = page.details_anim.value(p.now);
    let (alpha, shift) = (p.gfx.alpha, p.gfx.shift_y);
    if v < 1.0 {
        p.gfx.alpha = alpha * (1.0 - v / 0.7).clamp(0.0, 1.0);
        p.gfx.shift_y = shift - 48.0 * v;
        if p.gfx.alpha > 0.0 {
            draw_summary(p, page, view);
        }
    }
    if v > 0.0 {
        p.gfx.alpha = alpha * (v / 0.7).clamp(0.0, 1.0);
        p.gfx.shift_y = shift + (1.0 - v) * view.1;
        draw_full(p, page, view);
    }
    p.gfx.alpha = alpha;
    p.gfx.shift_y = shift;
    if let Some(f) = &page.folders {
        draw_folders(p, page, f, view);
    }
}

fn draw_summary(p: &mut Painter, page: &ItemPage, view: (f32, f32)) {
    let lang = p.lang;
    let x0 = SUMMARY_LEFT;
    let width = (view.0 - MENU_W - 112.0).min(1120.0);
    let d = page.details.as_ref();
    let preview = page.preview.as_ref();
    let item = d.map(|d| &d.item).or(preview);
    let Some(item) = item else { return };

    // Measure top-down, then place the block on the bottom edge.
    let title_lines = p.lines(BOLD, 44.0, &item.title, width, 2);
    let title_h = title_lines.len() as f32 * 52.8;
    let genres: Vec<String> = page.genres().iter().map(|g| g.title.clone()).collect();
    let genre_boxes = chip_layout(p, &genres, 19.0, 10.0, 31.0, 6.0, x0, width);
    let genres_h = genre_boxes.last().map_or(0.0, |b| b[1] + b[3] + 10.0);
    let countries = d.map(|d| d.countries.iter().take(3).cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let directors: Vec<String> = d.map(|d| d.directors.iter().take(3).cloned().collect()).unwrap_or_default();
    let cast: Vec<String> = page.cast().to_vec();
    let topline = !countries.is_empty() || !directors.is_empty();
    let cast_label = format!("{}:", tr(lang, "cast"));
    let cast_label_w = p.measure(REGULAR, 20.0, &cast_label) + 6.0;
    let cast_boxes = chip_layout(p, &cast, 20.0, 6.0, 28.0, 2.0, x0 + cast_label_w, width - cast_label_w);
    let details_h = if topline { 31.0 } else { 0.0 } + cast_boxes.last().map_or(0.0, |b| b[1] + b[3] + 5.0) + 7.0;
    let plot = d.map(|d| d.plot.as_str()).unwrap_or("");
    let plot_lines = if plot.is_empty() { Vec::new() } else { p.lines(REGULAR, 25.0, plot, width, 3) };
    let plot_h = if plot_lines.is_empty() { 0.0 } else { plot_lines.len() as f32 * 35.0 + 6.0 };
    let total = title_h + 8.0 + 31.0 + 10.0 + genres_h + details_h + 56.0 + 8.0 + plot_h + 36.0;
    let mut y = view.1 - 24.0 - total;

    // Contrast behind the text only (.item-summary::before: inset -200px
    // -90px -24px -32px around the summary).
    let (sx0, sy0) = (p.px(x0 - 32.0), p.px(y - 200.0));
    let (sx1, sy1) = (p.px(x0 + width + 90.0), p.px(view.1));
    p.gfx.summary_scrim(sx0, sy0, sx1 - sx0, sy1 - sy0);

    for line in &title_lines {
        p.text_box(BOLD, 44.0, 52.8, x0, y, line, WHITE, width);
        y += 52.8;
    }
    y += 8.0;
    // Year, ratings, length, type.
    let mut x = x0;
    if item.year > 0 {
        x += p.text_box(REGULAR, 23.0, 31.0, x, y, &item.year.to_string(), WHITE, 120.0) + 16.0;
    }
    if item.kinopoisk > 0.0 {
        let text = format!("KP {}", rating_text(item.kinopoisk));
        x += rating_badge(p, x, y, &text, Color::rgb(0xff6600), Color([255, 102, 0, 51]), None) + 10.0;
    }
    if item.imdb > 0.0 {
        let text = format!("IMDb {}", rating_text(item.imdb));
        x += rating_badge(p, x, y, &text, Color::rgb(0xf5c518), Color([245, 197, 24, 51]), None) + 10.0;
    }
    if item.percent > 0 {
        let text = format!("{}%", item.percent);
        x += rating_badge(p, x, y, &text, GREEN_LIGHT, Color([99, 200, 132, 46]), Some(Icon::ThumbUp)) + 10.0;
    }
    let version = page.versions().iter().find(|v| v.number == page.version);
    if let Some(minutes) = d.and_then(|d| d.duration_minutes(version)) {
        x += p.text_box(REGULAR, 21.0, 31.0, x, y, &duration_text(lang, minutes), SOFT, 300.0) + 12.0;
    }
    let kind = type_label(lang, &item.kind).to_uppercase();
    if !kind.is_empty() {
        let tw = p.measure(REGULAR, 17.0, &kind);
        p.bordered(x, y + 1.0, tw + 16.0, 29.0, 4.0, 1.0, SOFT, Color([10, 10, 10, 0]));
        p.text_box(REGULAR, 17.0, 29.0, x + 8.0, y + 1.0, &kind, SOFT, tw + 2.0);
    }
    y += 31.0 + 10.0;
    // Genres.
    for (i, (g, b)) in genres.iter().zip(&genre_boxes).enumerate() {
        let focused = page.focus == Focus::Genres && page.meta_focus == i;
        let (bx, by) = (b[0], y + b[1]);
        if focused {
            p.round_rect(bx, by, b[2], b[3], 8.0, GREEN);
            p.text_box(REGULAR, 19.0, b[3], bx + 10.0, by, g, Color::rgb(0x07120b), b[2]);
        } else {
            p.bordered(bx, by, b[2], b[3], 8.0, 2.0, Color([255, 255, 255, 89]), Color([0, 0, 0, 0]));
            p.text_box(REGULAR, 19.0, b[3], bx + 10.0, by, g, Color::rgb(0xe8e8e8), b[2]);
        }
        page.hits.borrow_mut().push(([bx, by, b[2], b[3]], Hit::Genre(i)));
    }
    y += genres_h;
    // Country | director, then the cast.
    if topline {
        let mut x = x0;
        if !countries.is_empty() {
            let label = format!("{}:", tr(lang, "country"));
            x += p.text_box(REGULAR, 20.0, 26.0, x, y, &label, LABEL, 200.0) + 6.0;
            x += p.text_box(REGULAR, 20.0, 26.0, x, y, &countries, VALUE, width / 2.0) + 22.0;
            if !directors.is_empty() {
                p.rect(x, y + 2.0, 1.0, 22.0, Color([255, 255, 255, 46]));
                x += 23.0;
            }
        }
        if !directors.is_empty() {
            let label = format!("{}:", tr(lang, "director"));
            x += p.text_box(REGULAR, 20.0, 26.0, x, y, &label, LABEL, 200.0) + 6.0;
            for (i, name) in directors.iter().enumerate() {
                let w = p.text_box(REGULAR, 20.0, 26.0, x + 6.0, y, name, GREEN, x0 + width - x);
                page.hits.borrow_mut().push(([x, y, w + 12.0, 26.0], Hit::Director(i)));
                x += w + 18.0;
            }
        }
        y += 31.0;
    }
    if !cast.is_empty() {
        p.text_box(REGULAR, 20.0, 28.0, x0, y, &cast_label, LABEL, cast_label_w);
        for (i, (name, b)) in cast.iter().zip(&cast_boxes).enumerate() {
            let (bx, by) = (b[0], y + b[1]);
            let focused = page.focus == Focus::Cast && page.meta_focus == i;
            if focused {
                p.round_rect(bx, by, b[2], b[3], 8.0, Color([99, 200, 132, 41]));
                p.rect(bx + 4.0, by + b[3] - 2.0, b[2] - 8.0, 2.0, GREEN);
            }
            let color = if focused { GREEN_LIGHT } else { GREEN };
            p.text_box(REGULAR, 20.0, b[3], bx + 6.0, by, name, color, b[2]);
            page.hits.borrow_mut().push(([bx, by, b[2], b[3]], Hit::Cast(i)));
        }
        y += cast_boxes.last().map_or(0.0, |b| b[1] + b[3] + 5.0);
    }
    y += 7.0;
    draw_actions(p, page, x0, y, view);
    y += 56.0 + 8.0;
    for line in &plot_lines {
        p.text_box(REGULAR, 25.0, 35.0, x0, y, line, PLOT, width);
        y += 35.0;
    }
    if !plot_lines.is_empty() {
        y += 6.0;
    }
    // "Full information".
    if d.is_some() {
        let text = tr(lang, "fullInfo");
        let tw = p.measure(REGULAR, 18.0, text);
        let (w, h) = (tw + 28.0 + 22.0, 34.0);
        p.round_rect(x0, y, w, h, h / 2.0, Color([99, 200, 132, 133]));
        p.round_rect(x0 + 1.0, y + 1.0, w - 2.0, h - 2.0, h / 2.0 - 1.0, Color([3, 18, 11, 230]));
        p.icon(Icon::ChevronDown, x0 + 11.0, y + h / 2.0 - 9.0, 18.0, GREEN);
        p.text_box(REGULAR, 18.0, h, x0 + 36.0, y, text, Color([255, 255, 255, 235]), tw + 2.0);
        page.hits.borrow_mut().push(([x0, y, w, h], Hit::OpenDetails));
    }
}

fn draw_actions(p: &mut Painter, page: &ItemPage, x0: f32, y: f32, view: (f32, f32)) {
    let lang = p.lang;
    let series = page.has_seasons();
    let focus = page.focus;
    let mut x = x0;
    // Play: what it does, the quality and ▲ for the list.
    let label = match page.continue_action() {
        Some(ContinueAction::Completed) => tr(lang, "allWatched").to_owned(),
        Some(ContinueAction::Start { season, episode }) => {
            format!("{} · S{season}E{episode}", tr(lang, "startWatching"))
        }
        Some(ContinueAction::Continue { season, episode }) => {
            format!("{} · S{season}E{episode}", tr(lang, "menuContinue"))
        }
        None => tr(lang, "play").to_owned(),
    };
    let qualities = page.qualities();
    let mut extra: Vec<(&str, Color, Color)> = Vec::new();
    if !series && let Some(q) = &page.quality {
        extra.push((q.as_str(), WHITE, Color([0, 0, 0, 89])));
    }
    let list = !series && qualities.len() > 1;
    let play_focused = matches!(focus, Focus::Play | Focus::QualitySelect);
    let w = button(p, x, y, Some(Icon::Play), &label, &extra, list, play_focused, true);
    page.hits.borrow_mut().push(([x, y, w, 56.0], Hit::Button(Focus::Play)));
    if !series && qualities.len() > 1 {
        // The ▲ at the button's end opens the quality list.
        page.hits.borrow_mut().push(([x + w - 64.0, y, 64.0, 56.0], Hit::QualityHint));
    }
    let play_box = [x, y, w];
    x += w + 12.0;
    let mut version_box = None;
    let versions = page.versions();
    if versions.len() > 1
        && let Some(v) = versions.iter().find(|v| v.number == page.version)
    {
        let label = details::version_label(v, tr(lang, "videoVersion"));
        let focused = matches!(focus, Focus::Version | Focus::VersionSelect);
        let w = button(p, x, y, None, &label, &[], true, focused, false);
        page.hits.borrow_mut().push(([x, y, w, 56.0], Hit::Button(Focus::Version)));
        version_box = Some([x, y, w]);
        x += w + 12.0;
    }
    if series {
        let n = page.details.as_ref().map_or(0, |d| d.seasons.len());
        let label = if n > 0 { format!("{} ({n})", tr(lang, "seasons")) } else { tr(lang, "seasons").to_owned() };
        let w = button(p, x, y, Some(Icon::Lines), &label, &[], false, focus == Focus::Seasons, false);
        page.hits.borrow_mut().push(([x, y, w, 56.0], Hit::Button(Focus::Seasons)));
        x += w + 12.0;
        let (icon, label) = if page.in_watchlist {
            (Icon::Minus, tr(lang, "removeFromWatchlist"))
        } else {
            (Icon::Plus, tr(lang, "addToWatchlist"))
        };
        let w = button(p, x, y, Some(icon), label, &[], false, focus == Focus::Watching, false);
        page.hits.borrow_mut().push(([x, y, w, 56.0], Hit::Button(Focus::Watching)));
        x += w + 12.0;
    }
    let w = button(p, x, y, Some(Icon::Star), tr(lang, "addToBookmarks"), &[], false, focus == Focus::Watchlist, false);
    page.hits.borrow_mut().push(([x, y, w, 56.0], Hit::Button(Focus::Watchlist)));
    x += w + 12.0;
    if page.details.as_ref().is_some_and(|d| !d.trailer.is_empty()) {
        let w =
            button(p, x, y, Some(Icon::PlayOutline), tr(lang, "trailer"), &[], false, focus == Focus::Trailer, false);
        page.hits.borrow_mut().push(([x, y, w, 56.0], Hit::Button(Focus::Trailer)));
    }
    // An open list over the buttons.
    if focus == Focus::QualitySelect && !series {
        let options: Vec<String> = qualities.iter().map(|q| (*q).to_owned()).collect();
        let selected = qualities.iter().position(|q| Some(*q) == page.quality.as_deref());
        draw_dropdown(p, page, play_box, &options, &[], selected, view);
    } else if focus == Focus::VersionSelect
        && let Some(b) = version_box
    {
        let options: Vec<String> =
            versions.iter().map(|v| details::version_label(v, tr(lang, "videoVersion"))).collect();
        let metas: Vec<String> = versions.iter().map(|v| version_length(lang, v)).collect();
        let selected = versions.iter().position(|v| v.number == page.version);
        draw_dropdown(p, page, b, &options, &metas, selected, view);
    }
}

fn version_length(lang: crate::i18n::Lang, v: &Video) -> String {
    if v.duration == 0 {
        return String::new();
    }
    duration_text(lang, v.duration / 60)
}

/// A list opened from a button, above it (.item-dropdown).
fn draw_dropdown(
    p: &mut Painter,
    page: &ItemPage,
    at: [f32; 3],
    options: &[String],
    metas: &[String],
    selected: Option<usize>,
    view: (f32, f32),
) {
    page.hits.borrow_mut().push(([0.0, 0.0, view.0, view.1], Hit::Backdrop));
    let row = 48.0;
    let widest = options.iter().map(|o| p.measure(MEDIUM, 20.0, o)).fold(0.0f32, f32::max);
    let meta_w = metas.iter().map(|m| p.measure(REGULAR, 16.0, m)).fold(0.0f32, f32::max);
    let w = (widest + if meta_w > 0.0 { meta_w + 24.0 } else { 0.0 } + 48.0).max(200.0).max(at[2]);
    let h = options.len() as f32 * row + 16.0;
    let (x, y) = (at[0], at[1] - 8.0 - h);
    p.gfx.shadow(p.px(x), p.px(y + 4.0), p.px(w), p.px(h), p.px(20.0), Color([0, 0, 0, 204]));
    p.bordered(x, y, w, h, 4.0, 2.0, PANEL_BORDER, PANEL);
    for (i, o) in options.iter().enumerate() {
        let ry = y + 8.0 + i as f32 * row;
        let focused = page.dropdown == i;
        if focused {
            p.rect(x + 2.0, ry, w - 4.0, row, RED);
        }
        let color = if Some(i) == selected && !focused { Color::rgb(0xff6b72) } else { WHITE };
        p.text_box(MEDIUM, 20.0, row, x + 20.0, ry, o, color, w - 40.0);
        if let Some(m) = metas.get(i).filter(|m| !m.is_empty()) {
            let mw = p.measure(REGULAR, 16.0, m);
            p.text_box(REGULAR, 16.0, row, x + w - 20.0 - mw, ry, m, Color([255, 255, 255, 170]), mw + 2.0);
        }
        page.hits.borrow_mut().push(([x, ry, w, row], Hit::Option(i)));
    }
}

/// The full information page: description, people, voices, subtitles and
/// similar titles; it scrolls.
fn draw_full(p: &mut Painter, page: &ItemPage, view: (f32, f32)) {
    let lang = p.lang;
    let Some(d) = page.details.as_ref() else { return };
    let (x0, top) = (SUMMARY_LEFT, 74.0);
    let width = view.0 - MENU_W - 112.0;
    // Background (.item-details-page).
    let h = view.1;
    p.gradient(MENU_W, 0.0, view.0 - MENU_W, h * 0.18, Color([8, 8, 8, 20]), Color([8, 8, 8, 148]));
    p.gradient(MENU_W, h * 0.18, view.0 - MENU_W, h * 0.20, Color([8, 8, 8, 148]), Color([8, 8, 8, 235]));
    p.gradient(MENU_W, h * 0.38, view.0 - MENU_W, h * 0.62, Color([8, 8, 8, 235]), Color([8, 8, 8, 250]));
    let scroll = page.scroll.get().round();
    let mut y = top - scroll;
    p.clip(MENU_W, 0.0, view.0 - MENU_W, view.1);
    // "Back to the description".
    let text = tr(lang, "backToSummary");
    let tw = p.measure(REGULAR, 18.0, text);
    let (bw, bh) = (tw + 50.0, 34.0);
    p.round_rect(x0, y, bw, bh, bh / 2.0, Color([99, 200, 132, 133]));
    p.round_rect(x0 + 1.0, y + 1.0, bw - 2.0, bh - 2.0, bh / 2.0 - 1.0, Color([3, 18, 11, 230]));
    p.icon(Icon::ChevronUp, x0 + 11.0, y + bh / 2.0 - 9.0, 18.0, GREEN);
    p.text_box(REGULAR, 18.0, bh, x0 + 36.0, y, text, WHITE, tw + 2.0);
    page.hits.borrow_mut().push(([x0, y, bw, bh], Hit::CloseDetails));
    y += bh + 16.0;
    // Left: the title and the description.
    let left_w = (width - 56.0) * 0.6;
    let right_x = x0 + left_w + 56.0;
    let right_w = (width - left_w - 56.0).min(width * 0.42);
    let mut ly = y;
    for line in p.lines(BOLD, 36.0, &d.item.title, left_w, 3) {
        p.text_box(BOLD, 36.0, 43.2, x0, ly, &line, WHITE, left_w);
        ly += 43.2;
    }
    ly += 20.0;
    if !d.plot.is_empty() {
        p.text_box(MEDIUM, 22.0, 30.0, x0, ly, tr(lang, "synopsis"), GREEN, left_w);
        ly += 38.0;
        for line in p.lines(REGULAR, 26.0, &d.plot, left_w, 60) {
            p.text_box(REGULAR, 26.0, 39.0, x0, ly, &line, PLOT, left_w);
            ly += 39.0;
        }
    }
    // Right: country, director, cast, voices, subtitles.
    let mut ry = y;
    let label = |p: &mut Painter, text: &str, x: f32, y: f32| {
        p.text_box(MEDIUM, 23.0, 30.0, x, y, &format!("{text}:"), Color::rgb(0xe2e2e2), 300.0) + 8.0
    };
    let countries = d.countries.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    if !countries.is_empty() {
        let lw = label(p, tr(lang, "country"), right_x, ry);
        for line in p.lines(REGULAR, 23.0, &countries, right_w - lw, 3) {
            p.text_box(REGULAR, 23.0, 30.0, right_x + lw, ry, &line, VALUE, right_w - lw);
            ry += 30.0;
        }
        ry += 14.0;
    }
    if !d.directors.is_empty() {
        let lw = label(p, tr(lang, "director"), right_x, ry);
        let names: Vec<String> = d.directors.iter().take(3).cloned().collect();
        let boxes = chip_layout(p, &names, 22.0, 6.0, 30.0, 9.0, right_x + lw, right_w - lw);
        for (i, (n, b)) in names.iter().zip(&boxes).enumerate() {
            p.text_box(REGULAR, 22.0, 30.0, b[0] + 6.0, ry + b[1], n, GREEN, b[2]);
            page.hits.borrow_mut().push(([b[0], ry + b[1], b[2], b[3]], Hit::Director(i)));
        }
        ry += boxes.last().map_or(30.0, |b| b[1] + b[3]) + 18.0;
    }
    let cast = page.cast();
    if !cast.is_empty() {
        let lw = label(p, tr(lang, "cast"), right_x, ry);
        let boxes = chip_layout(p, cast, 22.0, 6.0, 30.0, 6.0, right_x + lw, right_w - lw);
        for (i, (n, b)) in cast.iter().zip(&boxes).enumerate() {
            let (bx, by) = (b[0], ry + b[1]);
            let focused = page.focus == Focus::Cast && page.meta_focus == i;
            if focused {
                p.round_rect(bx, by, b[2], b[3], 8.0, Color([99, 200, 132, 41]));
                p.rect(bx + 4.0, by + b[3] - 2.0, b[2] - 8.0, 2.0, GREEN);
            }
            p.text_box(REGULAR, 22.0, 30.0, bx + 6.0, by, n, if focused { GREEN_LIGHT } else { GREEN }, b[2]);
            page.hits.borrow_mut().push(([bx, by, b[2], b[3]], Hit::Cast(i)));
        }
        ry += boxes.last().map_or(30.0, |b| b[1] + b[3]) + 18.0;
    }
    if let Some(v) = page.video() {
        if !v.audios.is_empty() {
            let lw = label(p, tr(lang, "audio"), right_x, ry);
            let shown = v.audios.len().min(6);
            for (i, a) in v.audios.iter().take(6).enumerate() {
                let name = details::audio_name(a, true);
                let w = p.text_box(REGULAR, 23.0, 30.0, right_x + lw, ry, &name, PLOT, right_w - lw - 60.0);
                if i + 1 == shown && v.audios.len() > shown {
                    let more = format!("+{}", v.audios.len() - shown);
                    let mw = p.measure(BOLD, 19.0, &more) + 16.0;
                    p.round_rect(right_x + lw + w + 8.0, ry + 3.0, mw, 24.0, 12.0, Color([99, 200, 132, 46]));
                    p.text_box(BOLD, 19.0, 24.0, right_x + lw + w + 16.0, ry + 3.0, &more, GREEN_LIGHT, mw);
                }
                ry += 36.0;
            }
            ry += 12.0;
        }
        if !v.subtitles.is_empty() {
            let lw = label(p, tr(lang, "subtitles"), right_x, ry);
            for line in p.lines(REGULAR, 23.0, &details::summarize_subtitles(&v.subtitles), right_w - lw, 4) {
                p.text_box(REGULAR, 23.0, 30.0, right_x + lw, ry, &line, VALUE, right_w - lw);
                ry += 30.0;
            }
            ry += 18.0;
        }
    }
    y = ly.max(ry) + 22.0;
    // Similar titles.
    if !page.similar.is_empty() {
        p.text_box(BOLD, 26.0, 34.0, x0, y, tr(lang, "similar"), WHITE, width);
        y += 50.0;
        let gap = 32.0;
        let cols = (((width + gap) / (200.0 + gap)).floor() as usize).max(1);
        let card_w = (width - (cols - 1) as f32 * gap) / cols as f32;
        let style = browse::grid_card(card_w);
        let pitch_y = style.height() + gap;
        let mut cards = Vec::new();
        for (i, item) in page.similar.iter().enumerate() {
            let (cx, cy) = (x0 + (i % cols) as f32 * (card_w + gap), y + (i / cols) as f32 * pitch_y);
            if cy > view.1 || cy + style.height() < 0.0 {
                continue;
            }
            let focused = page.focus == Focus::Similar && page.similar_focus == i;
            let poster = p.poster(item, &style, if focused { 0 } else { 1 });
            cards.push(CardDraw {
                x: cx,
                y: cy,
                item: Some(item),
                style,
                focused,
                scale: if focused { 1.0 + crate::browse_ui::FOCUS_SCALE } else { 1.0 },
                poster,
                focus_age: 0.0,
                badge: None,
                hide_year: false,
            });
            page.hits.borrow_mut().push(([cx, cy, card_w, style.height()], Hit::Similar(i)));
        }
        draw_cards(p, &cards);
        let rows = page.similar.len().div_ceil(cols);
        y += rows as f32 * pitch_y;
        // The focused card stays on screen.
        if page.focus == Focus::Similar {
            let row = page.similar_focus / cols;
            let card_top = y - rows as f32 * pitch_y + row as f32 * pitch_y;
            let below = card_top + style.height() + 24.0 - view.1;
            let above = 24.0 - card_top;
            let wanted = if below > 0.0 {
                scroll + below
            } else if above > 0.0 {
                (scroll - above).max(0.0)
            } else {
                scroll
            };
            page.scroll.set(wanted);
        }
        // Columns for the page's arrows.
        page.similar_columns.set(cols);
    }
    p.unclip();
    // The drawing keeps the scroll in range (the content's height is known
    // only here).
    let content = y + scroll + 32.0;
    let max = (content - view.1).max(0.0);
    page.scroll_max.set(max);
    if page.scroll.get() > max {
        page.scroll.set(max);
    }
}

fn draw_folders(p: &mut Painter, page: &ItemPage, f: &crate::item::Folders, view: (f32, f32)) {
    let lang = p.lang;
    page.hits.borrow_mut().push(([0.0, 0.0, view.0, view.1], Hit::Backdrop));
    p.rect(0.0, 0.0, view.0, view.1, Color([0, 0, 0, 178]));
    let (w, row) = (600.0, 60.0);
    let list_h = if f.list.is_empty() { 60.0 } else { f.list.len().min(8) as f32 * row };
    let h = 32.0 + 40.0 + 24.0 + list_h + 32.0;
    let (x, y) = ((view.0 - w) / 2.0, (view.1 - h) / 2.0);
    p.round_rect(x, y, w, h, 12.0, PANEL);
    p.text_box(BOLD, 28.0, 40.0, x + 32.0, y + 32.0, tr(lang, "addToBookmarks"), WHITE, w - 64.0);
    let top = y + 32.0 + 40.0 + 24.0;
    if f.list.is_empty() {
        p.text_box(REGULAR, 22.0, 60.0, x + 32.0, top, tr(lang, "errorNoItems"), SOFT, w - 64.0);
        return;
    }
    // Eight lines at most, scrolled to the focus.
    let first = f.focus.saturating_sub(7);
    for (i, folder) in f.list.iter().enumerate().skip(first).take(8) {
        let ry = top + (i - first) as f32 * row;
        let focused = f.focus == i;
        if focused {
            p.round_rect(x + 16.0, ry, w - 32.0, row - 4.0, 8.0, RED);
        }
        let count = folder.count.to_string();
        let cw = p.measure(REGULAR, 20.0, &count);
        let marked = f.marked.contains(&folder.id);
        let name_w = w - 64.0 - cw - if marked { 40.0 } else { 0.0 } - 16.0;
        p.text_box(MEDIUM, 22.0, row - 4.0, x + 32.0, ry, &folder.title, WHITE, name_w);
        if marked {
            let color = if focused { WHITE } else { Color::rgb(0x46d369) };
            p.icon(Icon::Check, x + w - 32.0 - cw - 34.0, ry + (row - 4.0 - 24.0) / 2.0, 24.0, color);
        }
        p.text_box(
            REGULAR,
            20.0,
            row - 4.0,
            x + w - 32.0 - cw,
            ry,
            &count,
            if focused { WHITE } else { SOFT },
            cw + 2.0,
        );
        page.hits.borrow_mut().push(([x + 16.0, ry, w - 32.0, row - 4.0], Hit::Folder(i)));
    }
    if page.folders_busy {
        draw_spinner(p, x + w - 40.0, y + 52.0, 10.0);
    }
}

// ---------- Seasons ----------

/// An episode card: thumbnail (or the series' poster, or the number),
/// length, the watched mark, "Episode N" and its title.
#[allow(clippy::too_many_arguments)]
fn episode_card(p: &mut Painter, e: &Video, poster: &str, x: f32, y: f32, w: f32, thumb_h: f32, focused: bool) {
    let lang = p.lang;
    let watched = e.finished();
    p.round_rect(x, y, w, thumb_h, 4.0, Color::rgb(0x1f1f1f));
    let url = if e.thumbnail.trim().is_empty() { poster } else { e.thumbnail.trim() };
    let mut drawn = false;
    if !url.is_empty() {
        let key = ImageKey { id: url_hash(url) | THUMB_KEY, width: p.px(w) as u32, height: p.px(thumb_h) as u32 };
        if let Some((t, age)) = p.images.get(key, if focused { 0 } else { 1 }, || Source::Url(url.to_owned())) {
            let alpha = (age / crate::browse_ui::FADE_IN).min(1.0) * if watched { 0.6 } else { 1.0 };
            let (x0, y0, x1, y1) = (p.px(x), p.px(y), p.px(x + w), p.px(y + thumb_h));
            p.gfx.image(&t, x0, y0, x1 - x0, y1 - y0, 4.0 * p.s, (255.0 * alpha) as u8);
            drawn = true;
        }
    }
    if !drawn {
        p.gradient(x, y, w, thumb_h, Color::rgb(0x2a2a2a), Color::rgb(0x1a1a1a));
        p.text_centred(BOLD, 48.0, thumb_h, x + w / 2.0, y, &e.number.to_string(), Color::rgb(0x333333));
    }
    if e.duration > 0 {
        let text = format!("{} {}", e.duration / 60, tr(lang, "minuteShort"));
        let tw = p.measure(REGULAR, 18.0, &text);
        let (bx, by) = (x + w - 8.0 - tw - 12.0, y + thumb_h - 8.0 - 26.0);
        p.round_rect(bx, by, tw + 12.0, 26.0, 2.0, Color([0, 0, 0, 204]));
        p.text_box(REGULAR, 18.0, 26.0, bx + 6.0, by, &text, WHITE, tw + 2.0);
    }
    if watched {
        p.round_rect(x + w - 8.0 - 24.0, y + 8.0, 24.0, 24.0, 12.0, Color::rgb(0x46d369));
        p.icon(Icon::Check, x + w - 8.0 - 20.0, y + 12.0, 16.0, Color::rgb(0x000000));
    }
    if focused {
        p.gfx.frame(p.px(x - 3.0), p.px(y - 3.0), p.px(w + 6.0), p.px(thumb_h + 6.0), p.px(3.0), RED);
    }
    let number = format!("{} {}", tr(lang, "episode"), e.number);
    p.text_box(REGULAR, 18.0, 22.0, x + 4.0, y + thumb_h + 12.0, &number, Color::rgb(0x808080), w - 8.0);
    let title = if e.title.trim().is_empty() { number.clone() } else { e.title.clone() };
    p.text_box(MEDIUM, 22.0, 28.0, x + 4.0, y + thumb_h + 38.0, &title, WHITE, w - 8.0);
}

pub fn draw_seasons(p: &mut Painter, page: &SeasonsPage, view: (f32, f32)) {
    let lang = p.lang;
    page.hits.borrow_mut().clear();
    p.rect(MENU_W, 0.0, view.0 - MENU_W, view.1, Color::rgb(0x141414));
    let x0 = MENU_W + seasons::PAD_X;
    let Some(d) = page.details.as_ref() else {
        match &page.failed {
            Some(why) => {
                let text = format!("{} ({why})", tr(lang, "errorLoading"));
                p.text_centred(MEDIUM, 24.0, 40.0, MENU_W + (view.0 - MENU_W) / 2.0, view.1 / 2.0 - 20.0, &text, RED);
            }
            None => draw_spinner(p, MENU_W + (view.0 - MENU_W) / 2.0, view.1 / 2.0, 18.0),
        }
        return;
    };
    if d.seasons.is_empty() {
        p.text_centred(
            REGULAR,
            18.0,
            30.0,
            MENU_W + (view.0 - MENU_W) / 2.0,
            view.1 / 2.0,
            tr(lang, "noSeasonsAvailable"),
            Color::rgb(0x808080),
        );
        return;
    }
    // Header: title, seasons, the green button's hint.
    let y = seasons::TOP + p.top_inset;
    let n = d.seasons.len();
    let subtitle = if page.grid_mode() && n == 1 {
        format!("{} {}", tr(lang, "season"), d.seasons[0].number)
    } else {
        format!("{n} {}", if n > 1 { tr(lang, "seasons") } else { tr(lang, "season") })
    };
    let title_w = p.text_box(BOLD, 32.0, 40.0, x0, y, &d.item.title, WHITE, view.0 - x0 - 520.0);
    let sub_w = p.text_box(REGULAR, 22.0, 30.0, x0, y + 48.0, &subtitle, Color::rgb(0x808080), 600.0);
    let watched = page.episode().is_some_and(|(_, e)| e.finished());
    let label = if watched { tr(lang, "markUnwatched") } else { tr(lang, "markWatched") };
    let lw = p.measure(MEDIUM, 22.0, label);
    let (bx, by, bw, bh) = (x0 + title_w.max(sub_w) + 24.0, y + 14.0, lw + 36.0 + 38.0, 48.0);
    p.round_rect(bx, by, bw, bh, 10.0, Color([61, 154, 72, 242]));
    for i in 0..2 {
        p.round_rect(bx + 18.0 + 6.0 + i as f32 * 12.0, by + bh / 2.0 - 3.5, 7.0, 7.0, 3.5, WHITE);
    }
    p.text_box(MEDIUM, 22.0, bh, bx + 18.0 + 38.0, by, label, WHITE, lw + 2.0);

    let top = y + seasons::HEADER_H;
    let view_h = view.1 - top;
    p.clip(MENU_W, top - 6.0, view.0 - MENU_W, view_h + 6.0);
    let scroll = page.scroll_y.value(p.now).round();
    let poster = d.medium.as_str();
    if page.grid_mode() {
        let (cols, w) = browse::grid_layout(view.0);
        let thumb = w * 0.5625;
        let pitch_x = w + browse::GRID_GAP;
        for (r, s) in d.seasons.iter().enumerate() {
            let (sy, _) = page.grid_cell_y(r, 0);
            if n > 1 {
                let ty = top + sy - seasons::GRID_SECTION_H - scroll;
                p.text_box(
                    BOLD,
                    26.0,
                    40.0,
                    x0,
                    ty + 4.0,
                    &format!("{} {}", tr(lang, "season"), s.number),
                    WHITE,
                    600.0,
                );
            }
            for (c, e) in s.episodes.iter().enumerate() {
                let (cy, h) = page.grid_cell_y(r, c);
                let (ex, ey) = (x0 + (c % cols.max(1)) as f32 * pitch_x, top + cy - scroll);
                if ey > view.1 || ey + h < top - 40.0 {
                    continue;
                }
                let focused = page.row == r && page.col == c;
                episode_card(p, e, poster, ex, ey, w, thumb, focused);
                page.hits.borrow_mut().push(([ex, ey, w, h], (r, c)));
            }
        }
        page.columns.set(cols);
        page.view.set(view);
    } else {
        for (r, s) in d.seasons.iter().enumerate() {
            let ry = top + r as f32 * seasons::ROW_H - scroll;
            if ry > view.1 || ry + seasons::ROW_H < top {
                continue;
            }
            p.text_box(BOLD, 26.0, 31.0, x0, ry, &format!("{} {}", tr(lang, "season"), s.number), WHITE, 600.0);
            let sx = page.scroll_x.get(r).map_or(0.0, |t| t.value(p.now)).round();
            let cy = ry + seasons::ROW_TITLE_H;
            for (c, e) in s.episodes.iter().enumerate() {
                let ex = x0 + c as f32 * (seasons::ROW_CARD_W + seasons::ROW_GAP) - sx;
                if ex > view.0 || ex + seasons::ROW_CARD_W < MENU_W {
                    continue;
                }
                let focused = page.row == r && page.col == c;
                episode_card(p, e, poster, ex, cy, seasons::ROW_CARD_W, seasons::ROW_THUMB_H, focused);
                let h = seasons::ROW_THUMB_H + seasons::INFO_H;
                page.hits.borrow_mut().push(([ex, cy, seasons::ROW_CARD_W, h], (r, c)));
            }
        }
        page.columns.set(1);
        page.view.set(view);
    }
    p.unclip();
}

/// The card's tree for the test channel: positions and states only.
#[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
pub fn item_tree(page: &ItemPage) -> String {
    format!(
        "{{\"role\":\"card\",\"loaded\":{},\"failed\":{},\"focus\":\"{}\",\"index\":{},\"series\":{},\"versions\":{},\"qualities\":{},\"quality\":{},\"expanded\":{},\"similar\":{},\"in_watchlist\":{},\"folders\":{},\"continue\":{},\"imdb_below_5\":{}}}",
        page.details.is_some(),
        page.failed.is_some(),
        page.focus.name(),
        match page.focus {
            Focus::Genres | Focus::Cast => page.meta_focus,
            Focus::Similar => page.similar_focus,
            Focus::QualitySelect | Focus::VersionSelect => page.dropdown,
            _ => 0,
        },
        page.has_seasons(),
        page.versions().len(),
        page.qualities().len(),
        page.quality.as_ref().map_or("null".to_owned(), |q| format!("\"{q}\"")),
        page.expanded,
        page.similar.len(),
        page.in_watchlist,
        page.folders.as_ref().map_or("null".to_owned(), |f| f.list.len().to_string()),
        match page.continue_action() {
            Some(ContinueAction::Start { season, episode }) => format!("\"start S{season}E{episode}\""),
            Some(ContinueAction::Continue { season, episode }) => format!("\"continue S{season}E{episode}\""),
            Some(ContinueAction::Completed) => "\"completed\"".to_owned(),
            None => "null".to_owned(),
        },
        {
            // The owner allows tests on the real account only on these.
            let imdb = page.details.as_ref().map(|d| d.item.imdb).or(page.preview.as_ref().map(|i| i.imdb));
            imdb.is_some_and(|r| r > 0.0 && r < 5.0)
        }
    )
}

#[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
pub fn seasons_tree(page: &SeasonsPage) -> String {
    let d = page.details.as_ref();
    format!(
        "{{\"role\":\"seasons\",\"loaded\":{},\"seasons\":{},\"grid\":{},\"row\":{},\"column\":{},\"episodes_in_row\":{},\"watched\":{}}}",
        d.is_some(),
        d.map_or(0, |d| d.seasons.len()),
        page.grid_mode(),
        page.row,
        page.col,
        d.and_then(|d| d.seasons.get(page.row)).map_or(0, |s| s.episodes.len()),
        page.episode().is_some_and(|(_, e)| e.finished())
    )
}

/// Pieces of the full information the tests can check without drawing.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn durations_read_as_on_the_web_card() {
        assert_eq!(duration_text(Lang::Ru, 110), "1 ч 50 мин");
        assert_eq!(duration_text(Lang::Ru, 45), "45 мин");
        assert_eq!(duration_text(Lang::Ru, 120), "2 ч");
        assert_eq!(type_label(Lang::Ru, "movie"), "Фильм");
        assert_eq!(type_label(Lang::Ru, "unknown"), "unknown");
    }
}
