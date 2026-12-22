//! The parts every screen is made of: posters with their strip, buttons,
//! chips, the remote's colour keys, titles, the shades under text, and the
//! one frame of the focus that flies between them.

use crate::browse::CardStyle;
use crate::browse_ui::Painter;
use crate::gfx::{Color, ImageTexture, Line};
use crate::i18n::{self, Lang};
use crate::icons::Icon;
use crate::images::{ImageKey, Source};
use crate::kinopub::Item;
use crate::motion::{Around, FADE, FOCUS, Key, LAYER, Way, mix};
use crate::stage::Poster;
use crate::text::{BOLD, MEDIUM, NARROW, NARROW_BOLD, REGULAR};
use crate::theme::{self, TEXT, TEXT_2, TEXT_BODY};

/// The focused poster is this much larger.
pub const GROW: f32 = 0.045;
/// Posters come in over this many seconds.
pub const FADE_IN: f32 = 0.18;
/// The seam between a poster and its strip: what was watched.
pub const SEAM: f32 = 8.0;
/// The strip under a poster, with the ratings.
pub const STRIP: f32 = 40.0;
/// From the strip to the title.
const CAPTION_GAP: f32 = 14.0;

/// A cut title of the focused poster starts moving after this delay, at
/// this speed (units per second), and rests this long at each end.
const MARQUEE_DELAY: f64 = 1.0;
const MARQUEE_SPEED: f32 = 45.0;
const MARQUEE_REST: f64 = 1.2;
/// It gathers speed and slows down this long, and comes back to its
/// beginning by fading out and in, this long each.
const MARQUEE_RAMP: f64 = 0.5;
const MARQUEE_FADE: f64 = 0.24;
/// A title only this much wider than its poster is shown whole: there is
/// room between the posters.
const CAPTION_SPILL: f32 = 14.0;

/// A small push that swings back: the poster leans where the focus went.
const LEAN: Way = Way { response: 0.50, damping: 0.55 };

/// A name for the motion of a thing: what it is and which one.
pub fn name_of(what: &str, a: u64, b: u64) -> u64 {
    crate::images::url_hash(what) ^ a.rotate_left(40) ^ b.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

pub fn alpha(c: Color, a: f32) -> Color {
    c.with_alpha((c.0[3] as f32 * a.clamp(0.0, 1.0)).round() as u8)
}

/// From colour `a` to `b`.
pub fn blend(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color(std::array::from_fn(|i| mix(a.0[i] as f32, b.0[i] as f32, t).round() as u8))
}

/// "7.6", or "7,6" where a comma parts the decimals; a dash without one.
pub fn rating(value: f32, lang: Lang) -> String {
    if value <= 0.0 {
        return "—".to_owned();
    }
    let text = format!("{value:.1}");
    if lang == Lang::En { text } else { text.replace('.', ",") }
}

/// "4K", "HD" or nothing.
pub fn quality(quality: u16) -> Option<&'static str> {
    match quality {
        2160.. => Some("4K"),
        720..=2159 => Some("HD"),
        _ => None,
    }
}

/// The name of a stream's quality and its lines: "4K" and "2160p". One that
/// has no name keeps its number alone.
pub fn stream_quality(q: &str, lang: Lang) -> (String, String) {
    let name = match q {
        "2160p" => "4K",
        "1080p" => "Full HD",
        "720p" => "HD",
        "480p" | "360p" => i18n::tr(lang, "qualityPlain"),
        other => other,
    };
    (name.to_owned(), if name == q { String::new() } else { q.to_owned() })
}

/// Names in a sentence: the first with its capital, the others small
/// ("Ужасы, детектив"), at most so many.
pub fn listed<'a>(names: impl Iterator<Item = &'a str>, most: usize) -> String {
    let names = names.map(str::trim).filter(|n| !n.is_empty()).take(most).enumerate();
    names.map(|(i, n)| if i == 0 { n.to_owned() } else { uncapital(n) }).collect::<Vec<_>>().join(", ")
}

/// The first letter small, unless the word is written in capitals ("3D").
pub fn uncapital(word: &str) -> String {
    let mut letters = word.chars();
    match (letters.next(), letters.clone().next()) {
        (Some(first), Some(second)) if second.is_lowercase() => first.to_lowercase().chain(letters).collect(),
        _ => word.to_owned(),
    }
}

/// "1 h 15 min", "45 min".
pub fn duration(minutes: u32, lang: Lang) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    let (hours, mins) = match lang {
        Lang::Ru => ("ч", "мин"),
        Lang::Uk => ("год", "хв"),
        Lang::De => ("Std.", "Min."),
        Lang::En => ("h", "min"),
    };
    match (h, m) {
        (0, m) => format!("{m} {mins}"),
        (h, 0) => format!("{h} {hours}"),
        (h, m) => format!("{h} {hours} {m} {mins}"),
    }
}

/// "46:10", "1:02:30".
pub fn clock_time(seconds: u32) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

// ---------- The frame of the focus ----------

/// The focus is on a picture: the red frame flies there.
pub fn focus_card(p: &mut Painter, id: u64, rect: [f32; 4], radius: f32) {
    if p.live {
        let rect = seen(p, rect);
        p.motion.focus(id, rect, radius, Around::Card);
    }
}

/// The focus is on a button or a line: the white frame.
pub fn focus_button(p: &mut Painter, id: u64, rect: [f32; 4], radius: f32) {
    if p.live {
        let rect = seen(p, rect);
        p.motion.focus(id, rect, radius, Around::Button);
    }
}

/// The line under the open one of several tabs, `at`: its left, the lower
/// edge of the names, its width; `dx`: how far the row of tabs has moved. It
/// slides from tab to tab; the frame of the focus takes its place.
pub fn tab_mark(p: &mut Painter, id: u64, at: [f32; 3], dx: f32, focused: bool) {
    let part = |i| Key("tab-mark", id, i);
    let x = p.motion.to(part(0), at[0], LAYER);
    let w = p.motion.to(part(1), at[2], LAYER);
    let a = p.motion.to(part(2), if focused { 0.0 } else { 1.0 }, FADE).clamp(0.0, 1.0);
    p.round_rect(x + dx, at[1] + 4.0, w, 5.0, 2.5, alpha(theme::TEXT, a));
}

/// Where a box is on the screen, without what the soft edges of the page
/// hide of it: a frame does not go over the header its poster comes from
/// under, it waits there for it.
fn seen(p: &Painter, rect: [f32; 4]) -> [f32; 4] {
    const LEAST: f32 = 56.0;
    let shift = p.shift();
    let (x, y) = (rect[0] + shift.0, rect[1] + shift.1);
    let (left, top) = p.gfx.whole();
    let (x0, y0) = (x.max(left / p.s), y.max(top / p.s));
    let (w, h) = (rect[2].min(LEAST), rect[3].min(LEAST));
    [x0, y0, (x + rect[2] - x0).max(w), (y + rect[3] - y0).max(h)]
}

/// Draws the frame where it is now; once a frame, over the page.
pub fn draw_ring(p: &mut Painter) {
    let Some(r) = p.motion.ring() else { return };
    let s = p.s;
    let [x, y, w, h] = r.rect;
    let shape = |p: &mut Painter, out: f32, t: f32, c: Color| {
        let (x, y, w, h) = (x - out, y - out, w + 2.0 * out, h + 2.0 * out);
        let c = alpha(c, r.alpha);
        p.gfx.round_outline(x * s, y * s, w * s, h * s, (r.radius + out) * s, t * s, c);
    };
    shape(p, theme::GAP_W, theme::GAP_W, theme::GAP);
    shape(p, theme::GAP_W + theme::FRAME_W, theme::FRAME_W, blend(theme::ACCENT, TEXT, r.white));
}

/// How much of the focus a thing has now, 0 to 1 and a little over: it
/// grows and shrinks with a spring.
pub fn held(p: &mut Painter, id: u64, focused: bool) -> f32 {
    p.motion.from(Key("held", id, 0), 0.0, if focused { 1.0 } else { 0.0 }, FOCUS)
}

// ---------- Posters ----------

/// A poster to be drawn, with its place and what is written under it.
pub struct CardDraw<'a> {
    pub x: f32,
    pub y: f32,
    /// Its name for the motion: the same card has the same one.
    pub id: u64,
    /// None: an empty card of a row or a grid that loads.
    pub item: Option<&'a Item>,
    pub style: CardStyle,
    pub focused: bool,
    pub poster: Option<(ImageTexture, f32)>,
    pub alpha: f32,
    /// Seconds the card has had the focus (for a long title).
    pub focus_age: f64,
    /// Under the title instead of the year and the quality.
    pub note: Option<&'a str>,
    /// The note tells what is new: amber.
    pub note_new: bool,
    /// How visible what stands under the poster is.
    pub below: f32,
}

/// Where a card's parts are in this frame.
struct Laid {
    /// The poster and its strip, grown around their middle.
    body: [f32; 4],
    poster_h: f32,
    held: f32,
}

fn lay(p: &mut Painter, c: &CardDraw) -> Laid {
    let held = held(p, c.id, c.focused);
    let (dx, dy) = leaning(p, c.id, c.focused || held > 0.01);
    let press = if c.focused { p.pressed } else { 0.0 };
    let k = 1.0 + GROW * held - 0.03 * press;
    let (w, h) = (c.style.poster_w, c.style.body());
    let body = [c.x + dx - w * (k - 1.0) / 2.0, c.y + dy - h * (k - 1.0) / 2.0, w * k, h * k];
    Laid { body, poster_h: c.style.poster_h * k, held }
}

/// The strip's colour until the poster has told its own.
const STRIP_UNKNOWN: [u8; 3] = [38, 39, 45];

/// Draws cards: one after another by parts, so that the GPU changes
/// textures as seldom as it can; the focused one last, over the others.
/// The frame of the focus goes to the focused one.
pub fn draw_cards(p: &mut Painter, cards: &[CardDraw]) {
    let laid: Vec<Laid> = cards.iter().map(|c| lay(p, c)).collect();
    let mut back: Vec<usize> = (0..cards.len()).filter(|&i| laid[i].held < 0.02 && !cards[i].focused).collect();
    pass(p, cards, &laid, &back);
    back = (0..cards.len()).filter(|&i| laid[i].held >= 0.02 && !cards[i].focused).collect();
    pass(p, cards, &laid, &back);
    for (i, c) in cards.iter().enumerate().filter(|(_, c)| c.focused) {
        pass(p, cards, &laid, &[i]);
        focus_card(p, c.id, laid[i].body, theme::POSTER_RADIUS);
        if let Some(item) = c.item.filter(|_| p.live && c.poster.is_some()) {
            hold(p, item, &c.style, &laid[i]);
        }
    }
}

/// Remembers the poster in focus: a film's card grows out of it.
fn hold(p: &mut Painter, item: &Item, style: &CardStyle, l: &Laid) {
    let shift = p.shift();
    let [x, y, w, _] = l.body;
    let rect = [x + shift.0, y + shift.1, w, l.poster_h];
    let key = p.poster_key(item, style);
    match &mut p.stage.held {
        Some(h) if h.key == key => h.rect = rect,
        held => *held = Some(Poster { id: item.id, key, url: item.poster.clone(), rect }),
    }
}

fn pass(p: &mut Painter, cards: &[CardDraw], laid: &[Laid], which: &[usize]) {
    let s = p.s;
    let radius = theme::POSTER_RADIUS * s;
    let px = |r: [f32; 4]| r.map(|v| v * s);
    for &i in which {
        let (c, l) = (&cards[i], &laid[i]);
        let whole = px(l.body);
        let tone = c.item.and_then(|item| p.images.tone(item.id));
        if l.held > 0.02 && tone.is_some() {
            // The poster lights the page around it a little.
            let t = tone.unwrap_or(STRIP_UNKNOWN);
            let glow = t.map(|v| (v as f32 * 2.1).min(255.0) as u8);
            let c = Color([glow[0], glow[1], glow[2], (150.0 * l.held.min(1.0) * c.alpha) as u8]);
            let [x, y, w, h] = whole;
            p.gfx.shadow(x + 6.0 * s, y + 16.0 * s, w - 12.0 * s, h, 44.0 * s, c);
        }
        let ready = c.poster.is_some_and(|(_, age)| age >= FADE_IN);
        if !ready {
            // Empty: a wave of light goes over the cards that wait.
            let wave = ((p.now * 2.4 - (c.x + c.y * 0.6) as f64 / 420.0).sin() * 0.5 + 0.5) as f32;
            let c = Color([255, 255, 255, ((16.0 + 14.0 * wave) * c.alpha) as u8]);
            p.gfx.round_rect(whole[0], whole[1], whole[2], whole[3], radius, c);
        }
        if let Some(item) = c.item.filter(|_| c.poster.is_some() && !c.style.wide) {
            let t = p.images.tone(item.id).unwrap_or(STRIP_UNKNOWN);
            let a = (c.poster.map_or(0.0, |(_, age)| (age / FADE_IN).min(1.0)) * c.alpha * c.below * 255.0) as u8;
            let y = whole[1] + l.poster_h * s;
            // One pixel under the poster, so no gap shows while it grows.
            let color = Color([t[0], t[1], t[2], a]);
            p.gfx.box_within(whole[0], y - 1.0, whole[2], whole[1] + whole[3] - y + 1.0, whole, radius, color);
        }
    }
    for &i in which {
        let (c, l) = (&cards[i], &laid[i]);
        if let Some((t, age)) = &c.poster {
            let whole = px(l.body);
            let a = ((age / FADE_IN).min(1.0) * c.alpha * 255.0) as u8;
            let uv = [0.0, 0.0, 1.0, 1.0];
            p.gfx.image_within(t, whole[0], whole[1], whole[2], l.poster_h * s, uv, whole, radius, a);
        }
    }
    for &i in which {
        let (c, l) = (&cards[i], &laid[i]);
        match c.item {
            Some(item) => {
                if c.style.wide {
                    progress(p, c, l, item)
                } else {
                    strip(p, c, l, item)
                }
                caption(p, c, l, item);
            }
            None => {
                let y = c.y + c.style.body() + CAPTION_GAP;
                let w = c.style.poster_w;
                let bar = alpha(theme::EMPTY, 0.7 * c.alpha);
                p.round_rect(c.x, y + 5.0, w * 0.76, 18.0, 5.0, bar);
                p.round_rect(c.x, y + 37.0, w * 0.42, 16.0, 5.0, alpha(bar, 0.8));
            }
        }
    }
}

/// The share of a title that was watched.
pub fn watched(item: &Item) -> Option<f32> {
    match item.episodes.filter(|e| e.total > 0) {
        Some(e) => (e.watched > 0).then(|| (e.watched as f32 / e.total as f32).clamp(0.0, 1.0)),
        None => (item.watched > 0.0).then_some(item.watched.min(1.0)),
    }
}

/// What was watched, along the lower edge of a wide frame.
fn progress(p: &mut Painter, c: &CardDraw, l: &Laid, item: &Item) {
    let Some(share) = watched(item) else { return };
    let s = p.s;
    let whole = l.body.map(|v| v * s);
    let [x, y, w, h] = whole;
    let (top, bar, r) = (y + h - SEAM * s, SEAM * s, theme::POSTER_RADIUS * s);
    p.gfx.box_within(x, top, w, bar, whole, r, Color([255, 255, 255, (70.0 * c.alpha) as u8]));
    p.gfx.box_within(x, top, w * share, bar, whole, r, alpha(theme::POSITIVE, c.alpha));
}

/// What was watched and the ratings, under the picture.
fn strip(p: &mut Painter, c: &CardDraw, l: &Laid, item: &Item) {
    let shown = c.poster.map_or(0.0, |(_, age)| (age / FADE_IN).min(1.0)).max(0.35) * c.alpha * c.below;
    let [x, y, w, h] = l.body;
    let top = y + l.poster_h;
    if let Some(share) = watched(item) {
        let s = p.s;
        p.gfx.rect(x * s, top * s, w * s, SEAM * s, Color([255, 255, 255, (56.0 * shown) as u8]));
        p.gfx.rect(x * s, top * s, w * share * s, SEAM * s, alpha(theme::POSITIVE, shown));
    }
    let size = c.style.rating_px;
    let mid = (top + SEAM + y + h) / 2.0 - 2.0;
    ratings_spread(p, item, x + 10.0, w - 21.0, mid, size, shown);
}

/// The three ratings spread over a width: IMDb at the left, Kinopoisk in
/// the middle, likes at the right.
fn ratings_spread(p: &mut Painter, item: &Item, x: f32, w: f32, mid: f32, size: f32, shown: f32) {
    let marks = marks(item, p.lang);
    let sizes = mark_sizes(size);
    let gap = (size * 0.27).round();
    let widths: Vec<f32> = marks.iter().zip(sizes).map(|(m, s)| s + gap + p.measure(NARROW_BOLD, size, &m.1)).collect();
    let space = ((w - widths.iter().sum::<f32>()) / 2.0).max(4.0);
    let mut at = x;
    for ((mark, side), width) in marks.iter().zip(sizes).zip(widths) {
        mark_at(p, mark, at, mid, side, gap, NARROW_BOLD, size, shown);
        at += width + space;
    }
}

type Mark = (Icon, String);

fn marks(item: &Item, lang: Lang) -> [Mark; 3] {
    let likes = if item.percent > 0 { format!("{}%", item.percent) } else { "—".to_owned() };
    [(Icon::ImdbWord, rating(item.imdb, lang)), (Icon::Kinopoisk, rating(item.kinopoisk, lang)), (Icon::ThumbUp, likes)]
}

/// The signs' widths beside text of a size.
pub fn mark_sizes(size: f32) -> [f32; 3] {
    let h = size * 0.92;
    [(h * 0.92 * 1.94).round(), (h * 1.04).round(), h.round()]
}

#[allow(clippy::too_many_arguments)]
fn mark_at(p: &mut Painter, m: &Mark, x: f32, mid: f32, side: f32, gap: f32, font: usize, size: f32, shown: f32) {
    let c = alpha(TEXT, shown);
    p.icon(m.0, x, mid - side / 2.0, side, c);
    let line = (size * 1.2).round();
    p.text_box(font, size, line, x + side + gap, mid - line / 2.0, &m.1, c, 200.0);
}

/// The ratings in a line, then other facts, `size` for the numbers; returns
/// the right end.
#[allow(clippy::too_many_arguments)]
pub fn facts(p: &mut Painter, item: &Item, x: f32, mid: f32, size: f32, others: &[(String, Color)], a: f32) -> f32 {
    let sizes = mark_sizes(size);
    let gap = (size * 0.27).round();
    let mut at = x;
    let rated = item.imdb > 0.0 || item.kinopoisk > 0.0 || item.percent > 0;
    if rated {
        for (mark, side) in marks(item, p.lang).iter().zip(sizes) {
            mark_at(p, mark, at, mid, side, gap, BOLD, size, a);
            at += side + gap + p.measure(BOLD, size, &mark.1) + size * 0.8;
        }
        at += size * 0.13;
    }
    let small = if size > 31.0 { 30.0 } else { 28.0 };
    for (text, color) in others.iter().filter(|o| !o.0.is_empty()) {
        let font = if *color == theme::ATTENTION { MEDIUM } else { REGULAR };
        let w = p.measure(font, small, text);
        p.text_box(font, small, 40.0, at, mid - 20.0, text, alpha(*color, a), w + 2.0);
        at += w + size * 0.93;
    }
    at
}

/// How wide [`facts`] would be.
pub fn facts_width(p: &mut Painter, item: &Item, size: f32, others: &[(String, Color)]) -> f32 {
    let base = p.gfx.alpha;
    p.gfx.alpha = 0.0;
    let w = facts(p, item, 0.0, -200.0, size, others, 0.0);
    p.gfx.alpha = base;
    w
}

/// Where a title that runs stands `t` seconds after it was reached, of the
/// `travel` units that hide its end; and how opaque it is.
fn running(t: f64, travel: f32) -> (f32, f32) {
    let run = (travel / MARQUEE_SPEED) as f64 + MARQUEE_RAMP;
    let turn = MARQUEE_REST + run + MARQUEE_REST;
    let t = t.max(0.0) % (turn + 2.0 * MARQUEE_FADE);
    if t >= turn {
        let back = (t - turn) / MARQUEE_FADE;
        return if back < 1.0 { (travel, 1.0 - back as f32) } else { (0.0, back as f32 - 1.0) };
    }
    let t = (t - MARQUEE_REST).clamp(0.0, run);
    let speed = 1.0 / (run - MARQUEE_RAMP);
    let share = if t < MARQUEE_RAMP {
        speed * t * t / (2.0 * MARQUEE_RAMP)
    } else if t > run - MARQUEE_RAMP {
        1.0 - speed * (run - t) * (run - t) / (2.0 * MARQUEE_RAMP)
    } else {
        speed * (t - MARQUEE_RAMP / 2.0)
    };
    (travel * share.clamp(0.0, 1.0) as f32, 1.0)
}

/// The title and the line under it.
fn caption(p: &mut Painter, c: &CardDraw, l: &Laid, item: &Item) {
    let st = &c.style;
    let y = c.y + st.body() + CAPTION_GAP + 5.0 * l.held;
    let (font, small) = if st.wide { (MEDIUM, (REGULAR, 24.0, 32.0)) } else { (NARROW, (NARROW, 22.0, 28.0)) };
    let title = i18n::card_title(&item.title, p.lang);
    let w = st.poster_w;
    let shown = c.alpha * c.below;
    let color = alpha(TEXT, shown);
    let full = p.measure(font, st.title_px, title);
    if full > w + CAPTION_SPILL && c.focused && c.focus_age > MARQUEE_DELAY {
        let (along, a) = running(c.focus_age - MARQUEE_DELAY, full - w);
        // The ends dissolve where there is more of it, and it moves by
        // parts of a pixel.
        let soft = 16.0;
        let from = c.x - (soft - along).max(0.0);
        let to = c.x + w + (soft - (full - w - along)).max(0.0);
        let s = p.s;
        let whole = (along * s).floor();
        p.gfx.run(Some(Line { from: from * s, to: to * s, edge: soft * s, part: along * s - whole }));
        p.text_box(font, st.title_px, st.title_line, c.x - whole / s, y, title, alpha(color, a), full + 4.0);
        p.gfx.run(None);
    } else {
        p.text_box(font, st.title_px, st.title_line, c.x, y, title, color, w + CAPTION_SPILL);
    }
    let y = y + st.title_line;
    if let Some(note) = c.note {
        let color = if c.note_new { theme::ATTENTION } else { TEXT_2 };
        p.text_box(small.0, small.1, small.2, c.x, y, note, alpha(color, shown), w + 1.0);
        return;
    }
    let year = (item.year > 0).then(|| item.year.to_string());
    let line = [year.as_deref(), quality(item.quality)].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let at = p.text_box(small.0, small.1, small.2, c.x, y, &line, alpha(TEXT_2, shown), w + 1.0);
    if let Some(e) = item.episodes.filter(|e| e.new > 0) {
        let x = c.x + at + if line.is_empty() { 0.0 } else { 12.0 };
        let new = format!("+{}", e.new);
        p.text_box(NARROW_BOLD, 22.0, 28.0, x, y, &new, alpha(theme::ATTENTION, shown), 100.0);
    }
}

/// An episode's picture with what was watched of it.
pub struct Frame<'a> {
    /// Its own frame, or the series' picture (`own` false), which stays
    /// dark behind the episode's number.
    pub url: &'a str,
    pub own: bool,
    pub number: u32,
    pub watched: bool,
    /// A tick in the corner of a watched one.
    pub tick: bool,
    pub share: Option<f32>,
}

/// Draws an episode's frame, growing with the focus, whose own frame goes
/// around it; returns its box as drawn.
pub fn draw_frame(p: &mut Painter, f: &Frame, id: u64, rect: [f32; 4], focused: bool, a: f32) -> [f32; 4] {
    let held = held(p, id, focused);
    let (lx, ly) = leaning(p, id, focused || held > 0.01);
    let k = 1.0 + 0.035 * held - if focused { 0.025 * p.pressed } else { 0.0 };
    let [x, y, w, h] = rect;
    let body = [x + lx - w * (k - 1.0) / 2.0, y + ly - h * (k - 1.0) / 2.0, w * k, h * k];
    let s = p.s;
    let px = body.map(|v| v * s);
    let r = theme::POSTER_RADIUS * s;
    let picture = (!f.url.is_empty()).then(|| {
        let id = crate::images::url_hash(f.url) | (1 << 61);
        let key = ImageKey { id, width: p.px(w) as u32, height: p.px(h) as u32 };
        p.images.get(key, if focused { 0 } else { 2 }, || Source::Url(f.url.to_owned()))
    });
    let bright = held.clamp(0.0, 1.0);
    match picture.flatten() {
        Some((t, age)) => {
            // It dims into the dark ground under it.
            let light = if !f.own {
                0.36
            } else if f.watched {
                mix(0.5, 1.0, bright)
            } else {
                1.0
            };
            let shown = (age / FADE_IN).min(1.0) * a;
            if light < 1.0 {
                p.gfx.round_rect(px[0], px[1], px[2], px[3], r, Color([10, 11, 14, (255.0 * shown) as u8]));
            }
            p.gfx.image(&t, px[0], px[1], px[2], px[3], r, (shown * light * 255.0) as u8);
        }
        None => {
            let wave = ((p.now * 2.4 - (x + y * 0.6) as f64 / 420.0).sin() * 0.5 + 0.5) as f32;
            let c = Color([255, 255, 255, ((18.0 + 12.0 * wave) * a) as u8]);
            p.gfx.round_rect(px[0], px[1], px[2], px[3], r, c);
        }
    }
    if !f.own {
        let size = (h * 0.42).round();
        p.text_centred(REGULAR, size, h, x + w / 2.0, y, &f.number.to_string(), alpha(TEXT, a * 0.92));
    }
    if let Some(share) = f.share {
        let (top, bar) = (px[1] + px[3] - SEAM * s, SEAM * s);
        p.gfx.box_within(px[0], top, px[2], bar, px, r, Color([255, 255, 255, (77.0 * a) as u8]));
        p.gfx.box_within(px[0], top, px[2] * share.clamp(0.0, 1.0), bar, px, r, alpha(theme::POSITIVE, a));
    }
    if f.watched && f.tick {
        let (cx, cy) = (body[0] + body[2] - 50.0, body[1] + 10.0);
        p.round_rect(cx, cy, 40.0, 40.0, 20.0, Color([0, 0, 0, (160.0 * a) as u8]));
        p.icon(Icon::Check, cx + 7.0, cy + 7.0, 26.0, alpha(theme::POSITIVE, a));
    }
    if focused {
        focus_card(p, id, body, theme::POSTER_RADIUS);
    }
    body
}

/// How far `id` leans now.
pub fn leaning(p: &mut Painter, id: u64, live: bool) -> (f32, f32) {
    if !live {
        return (0.0, 0.0);
    }
    (p.motion.to(Key("lean", id, 0), 0.0, LEAN), p.motion.to(Key("lean", id, 1), 0.0, LEAN))
}

/// The poster of `id` leans where the focus came from (-1, 0 or 1 each way).
pub fn lean(p: &mut Painter, id: u64, dx: f32, dy: f32) {
    p.motion.push(Key("lean", id, 0), dx * 90.0, LEAN);
    p.motion.push(Key("lean", id, 1), dy * 90.0, LEAN);
}

// ---------- Buttons ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The main action, red.
    Main,
    Plain,
}

/// A button's sign and text.
pub struct Label<'a> {
    pub icon: Option<Icon>,
    pub key: Option<usize>,
    pub text: &'a str,
    pub size: f32,
}

impl<'a> Label<'a> {
    pub fn new(text: &'a str) -> Label<'a> {
        Label { icon: None, key: None, text, size: 30.0 }
    }

    /// A colour key of the remote, by its number of dots.
    pub fn key(self, dots: usize) -> Label<'a> {
        Label { key: Some(dots), ..self }
    }

    pub fn size(self, size: f32) -> Label<'a> {
        Label { size, ..self }
    }

    fn icon_side(&self) -> f32 {
        (self.size * 1.2).round()
    }

    /// The width of a button around it.
    pub fn width(&self, p: &mut Painter) -> f32 {
        let pad = if self.size < 29.0 { 26.0 } else { 34.0 };
        let text = if self.text.is_empty() { 0.0 } else { p.measure(MEDIUM, self.size, self.text) };
        let sign = match (self.icon, self.key) {
            (Some(_), _) => self.icon_side() + 14.0 - 4.0,
            (_, Some(_)) => KEY_W + 14.0 - 4.0,
            _ => 0.0,
        };
        pad * 2.0 + text + sign
    }
}

/// A button of `width` (see [`Label::width`]); the frame flies to it when it
/// has the focus. `wait` turns a ring in the sign's place.
#[allow(clippy::too_many_arguments)]
pub fn button(p: &mut Painter, id: u64, rect: [f32; 4], label: &Label, kind: Kind, focused: bool, wait: bool, a: f32) {
    button_words(p, id, rect, label, kind, focused, wait, a, 1.0);
}

/// The same, its words `words` of the way in: without them it is a sign in
/// the middle of its box.
#[allow(clippy::too_many_arguments)]
pub fn button_words(
    p: &mut Painter,
    id: u64,
    rect: [f32; 4],
    label: &Label,
    kind: Kind,
    focused: bool,
    wait: bool,
    a: f32,
    words: f32,
) {
    let press = if focused { p.pressed * 3.0 } else { 0.0 };
    let [x, y, w, h] = [rect[0] + press, rect[1] + press, rect[2] - 2.0 * press, rect[3] - 2.0 * press];
    let on = held(p, id, focused).clamp(0.0, 1.0);
    let fill = match kind {
        Kind::Main => theme::ACCENT,
        Kind::Plain => blend(theme::RAISED, theme::RAISED_HI, on),
    };
    let s = p.s;
    p.gfx.round_rect(x * s, y * s, w * s, h * s, theme::BUTTON_RADIUS * s, alpha(fill, a));
    let pad = if label.size < 29.0 { 26.0 } else { 34.0 };
    let white = alpha(TEXT, a);
    let mut at = rect[0] + pad;
    let mid = rect[1] + rect[3] / 2.0;
    if let Some(icon) = label.icon {
        let side = label.icon_side();
        at = mix(rect[0] + (rect[2] - side) / 2.0, at - 4.0, words);
        if wait {
            waiting(p, at + side / 2.0, mid, side * 0.40, white);
        } else {
            p.icon(icon, at, mid - side / 2.0, side, white);
        }
        at += side + 14.0;
    } else if let Some(dots) = label.key {
        at -= 4.0;
        key(p, at, mid, dots, a);
        at += KEY_W + 14.0;
    }
    if words >= 1.0 {
        p.text_box(MEDIUM, label.size, rect[3], at, rect[1], label.text, white, rect[0] + rect[2] - at);
    } else if words > 0.05 {
        p.clip(x, y, w - 12.0, h);
        let c = alpha(TEXT, a * words * words);
        p.text_box(MEDIUM, label.size, rect[3], at, rect[1], label.text, c, 900.0);
        p.unclip();
    }
    if focused {
        focus_button(p, id, [x, y, w, h], theme::BUTTON_RADIUS);
    }
}

/// The ring that turns while something loads: an arc that grows and
/// shrinks as it runs, drawn as a row of dots a pixel apart.
pub fn waiting(p: &mut Painter, cx: f32, cy: f32, radius: f32, color: Color) {
    let stroke = (radius * 0.26).clamp(3.0, 6.0);
    let half = stroke / 2.0;
    let t = p.now;
    let swing = (0.5 - 0.5 * (t * std::f64::consts::PI * 1.25).cos()) as f32;
    let length = mix(0.12, 0.62, swing) * std::f32::consts::TAU;
    let tail = (t * 300.0 % 360.0).to_radians() as f32;
    let s = p.s;
    let n = (length * radius * s).ceil().max(2.0) as usize;
    for i in 0..n {
        let angle = tail + length * i as f32 / (n - 1) as f32;
        let (x, y) = (cx + angle.sin() * radius - half, cy - angle.cos() * radius - half);
        p.gfx.round_rect(x * s, y * s, stroke * s, stroke * s, half * s, color);
    }
}

/// The picture in `body` was chosen and is being started: a ring over it.
pub fn starting(p: &mut Painter, body: [f32; 4]) {
    let (cx, cy) = (body[0] + body[2] / 2.0, body[1] + body[3] / 2.0);
    let a = appear(p, "starting", 0);
    p.round_rect(cx - 44.0, cy - 44.0, 88.0, 88.0, 44.0, Color([0, 0, 0, (165.0 * a) as u8]));
    waiting(p, cx, cy, 24.0, alpha(TEXT, a));
}

// ---------- The remote's colour keys ----------

pub const KEY_W: f32 = 40.0;
const KEY_H: f32 = 22.0;

/// A colour key as it is on the remote: a pill with its number of dots.
pub fn key(p: &mut Painter, x: f32, mid: f32, dots: usize, a: f32) {
    let color = match dots {
        1 => theme::KEY_RED,
        2 => theme::KEY_GREEN,
        3 => theme::KEY_YELLOW,
        _ => theme::KEY_BLUE,
    };
    let s = p.s;
    let y = mid - KEY_H / 2.0;
    p.gfx.round_rect((x * s).round(), (y * s).round(), KEY_W * s, KEY_H * s, KEY_H / 2.0 * s, alpha(color, a));
    let step = if dots == 2 { 10.0 } else { 8.0 - (dots == 4) as u8 as f32 };
    let first = x + KEY_W / 2.0 - step * (dots - 1) as f32 / 2.0;
    for i in 0..dots {
        let (cx, r) = (first + i as f32 * step, 2.4);
        let dot = alpha(Color::rgb(0x101014), a);
        p.gfx.round_rect((cx - r) * s, (mid - r) * s, 2.0 * r * s, 2.0 * r * s, r * s, dot);
    }
}

/// How lit a thing is that takes no focus but answers the pointer, 0 to 1.
pub fn lit(p: &mut Painter, id: u64, rect: [f32; 4]) -> f32 {
    let to = if p.pointed(rect) { 1.0 } else { 0.0 };
    p.motion.to(Key("lit", id, 0), to, FADE).clamp(0.0, 1.0)
}

/// Where the pointer reaches a key's hint of the width `w`.
pub fn hint_box(x: f32, mid: f32, w: f32) -> [f32; 4] {
    [x - 18.0, mid - 30.0, w + 36.0, 60.0]
}

/// A key and what it does, 26 units high text; returns its width.
pub fn hint(p: &mut Painter, x: f32, mid: f32, dots: usize, text: &str, on: bool, a: f32) -> f32 {
    let (font, color) = if on { (MEDIUM, TEXT) } else { (REGULAR, TEXT_BODY) };
    let w = p.measure(font, 26.0, text);
    let rect = hint_box(x, mid, KEY_W + 14.0 + w);
    let lit = lit(p, name_of("hint", crate::images::url_hash(text), dots as u64), rect);
    p.round_rect(rect[0], rect[1], rect[2], rect[3], theme::BUTTON_RADIUS, alpha(theme::CHIP, a * lit));
    let color = blend(color, TEXT, lit);
    key(p, x, mid, dots, a);
    p.text_box(font, 26.0, 40.0, x + KEY_W + 14.0, mid - 20.0, text, alpha(color, a), w + 2.0);
    KEY_W + 14.0 + w
}

pub fn hint_width(p: &mut Painter, text: &str, on: bool) -> f32 {
    KEY_W + 14.0 + p.measure(if on { MEDIUM } else { REGULAR }, 26.0, text)
}

// ---------- Shades ----------

/// A shade from top to bottom through several opacities: `stops` are
/// (share of the height, opacity).
pub fn shade(p: &mut Painter, rect: [f32; 4], color: Color, stops: &[(f32, f32)], a: f32) {
    let [x, y, w, h] = rect;
    let s = p.s;
    for pair in stops.windows(2) {
        let ((t0, a0), (t1, a1)) = (pair[0], pair[1]);
        let (y0, y1) = (((y + h * t0) * s).round(), ((y + h * t1) * s).round());
        let at = |v: f32| color.with_alpha((v * a * 255.0).round() as u8);
        p.gfx.gradient(x * s, y0, w * s, y1 - y0, at(a0), at(a1));
    }
}

/// A dark in the lower left corner of the screen: from `top` down and from
/// the left edge to `right`, softly.
pub fn shade_corner(p: &mut Painter, view: (f32, f32), top: f32, right: f32, color: Color, a: f32) {
    const NX: usize = 16;
    const NY: usize = 12;
    let s = p.s;
    let soft = |t: f32| t * t * (3.0 - 2.0 * t);
    let at = |i: usize, j: usize| {
        let across = 1.0 - soft(((i as f32 / NX as f32 - 0.5) / 0.5).max(0.0));
        let down = soft(((j as f32 / NY as f32) * 1.6).min(1.0));
        color.with_alpha((0.88 * across * down * a * 255.0).round() as u8)
    };
    let (w, h) = (right / NX as f32, (view.1 - top) / NY as f32);
    for j in 0..NY {
        for i in 0..NX {
            let (x0, x1) = (((i as f32 * w) * s).round(), (((i + 1) as f32 * w) * s).round());
            let (y0, y1) = (((top + j as f32 * h) * s).round(), ((top + (j + 1) as f32 * h) * s).round());
            let c = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            p.gfx.gradient_4(x0, y0, x1 - x0, y1 - y0, c);
        }
    }
}

/// Text over a picture: a soft dark edge keeps it readable.
#[allow(clippy::too_many_arguments)]
pub fn text_over(
    p: &mut Painter,
    font: usize,
    size: f32,
    line: f32,
    x: f32,
    y: f32,
    text: &str,
    c: Color,
    w: f32,
) -> f32 {
    let a = c.0[3] as f32 / 255.0;
    for (dx, dy, k) in [(0.0, 3.0, 0.30), (0.0, 1.5, 0.34), (1.5, 0.0, 0.16), (-1.5, 0.0, 0.16)] {
        p.text_box(font, size, line, x + dx, y + dy, text, Color([0, 0, 0, (255.0 * k * a) as u8]), w);
    }
    p.text_box(font, size, line, x, y, text, c, w)
}

/// How far a thing has come in: 0 at first, then 1.
pub fn appear(p: &mut Painter, what: &'static str, id: u64) -> f32 {
    p.motion.from(Key(what, id, 0), 0.0, 1.0, FADE).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_title_runs_without_jumps() {
        let travel = 120.0;
        let (mut last, mut far) = (running(0.0, travel), 0.0f32);
        for frame in 1..3000 {
            let now = running(frame as f64 / 60.0, travel);
            // Only out of sight does it move faster than it runs.
            let step = (now.0 - last.0).abs();
            assert!(step <= MARQUEE_SPEED / 60.0 + 0.01 || now.1.max(last.1) < 0.1, "{step} at {frame}");
            assert!((0.0..=travel).contains(&now.0));
            far = far.max(now.0);
            last = now;
        }
        assert!(far > travel - 0.01);
    }

    #[test]
    fn numbers_as_each_language_writes_them() {
        assert_eq!(rating(7.64, Lang::Ru), "7,6");
        assert_eq!(rating(7.0, Lang::En), "7.0");
        assert_eq!(rating(0.0, Lang::De), "—");
        assert_eq!(duration(75, Lang::Ru), "1 ч 15 мин");
        assert_eq!(duration(120, Lang::Uk), "2 год");
        assert_eq!(duration(45, Lang::En), "45 min");
        assert_eq!(clock_time(2770), "46:10");
        assert_eq!(clock_time(3750), "1:02:30");
    }

    #[test]
    fn qualities_have_names() {
        let ru = Lang::Ru;
        assert_eq!(stream_quality("2160p", ru), ("4K".into(), "2160p".into()));
        assert_eq!(stream_quality("1080p", ru), ("Full HD".into(), "1080p".into()));
        assert_eq!(stream_quality("1440p", ru), ("1440p".into(), String::new()));
    }

    #[test]
    fn episodes_and_films_show_what_was_watched() {
        let mut item = Item { watched: 0.4, ..Item::default() };
        assert_eq!(watched(&item), Some(0.4));
        item.episodes = Some(crate::kinopub::Episodes { total: 10, watched: 5, new: 0 });
        assert_eq!(watched(&item), Some(0.5));
        item.episodes = Some(crate::kinopub::Episodes { total: 10, watched: 0, new: 3 });
        assert_eq!(watched(&item), None);
    }
}
