//! Drawing of the player over the video (src/player.rs), after
//! src/styles/player.css: the title and the clock at the top, the progress
//! bar, the time and the end time, the episode buttons and the colour hints
//! at the bottom; side panels, subtitles, the prompts and cards of the
//! approved proposals. The window stays transparent wherever the video
//! should show.

use std::cell::RefCell;

use crate::browse_ui::{Painter, clock_text, draw_spinner};
use crate::details;
use crate::gfx::Color;
use crate::i18n::{tr, tr_with};
use crate::icons::Icon;
use crate::images::{ImageKey, Source, url_hash};
use crate::player::{ErrorAction, Panel, Phase, Player, Primary, Problem};
use crate::text::{BOLD, MEDIUM, REGULAR};
use crate::theme;

const WHITE: Color = theme::TEXT;
const RED: Color = theme::ACCENT;
const PAD_X: f32 = 90.0;
const PAD_Y: f32 = 60.0;
/// Side panels take a third of the screen (proposal 4).
pub const PANEL_W: f32 = 640.0;
/// The controls fade this long; a panel slides in this long (seconds).
const CONTROLS_FADE: f64 = 0.2;
const PANEL_SLIDE: f64 = 0.22;
const ITEM_H: f32 = 56.0;

/// What the pointer can reach in the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Bar,
    Primary(Primary),
    Hint(Panel),
    Item(usize),
    Season(usize),
    Resume(usize),
    Next(usize),
    Error(usize),
}

thread_local! {
    /// Pointer targets of the last frame, base units.
    pub static HITS: RefCell<Vec<([f32; 4], Hit)>> = const { RefCell::new(Vec::new()) };
}

fn hit(rect: [f32; 4], h: Hit) {
    HITS.with(|hits| hits.borrow_mut().push((rect, h)));
}

/// The target under a point, last drawn first.
pub fn hit_at(x: f32, y: f32) -> Option<(Hit, [f32; 4])> {
    HITS.with(|hits| {
        hits.borrow()
            .iter()
            .rev()
            .find(|([hx, hy, hw, hh], _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(r, h)| (*h, *r))
    })
}

fn clock(seconds: f64) -> String {
    details::clock(seconds)
}

fn bar_geometry(view: (f32, f32)) -> (f32, f32, f32) {
    let w = view.0 - 2.0 * PAD_X;
    let controls_y = view.1 - PAD_Y - 64.0;
    let time_y = controls_y - 16.0 - 22.0;
    let bar_y = time_y - 8.0 - 48.0;
    let _ = w;
    (PAD_X, bar_y, view.0 - 2.0 * PAD_X)
}

/// The share of the bar under `x`, for the pointer.
pub fn bar_share(x: f32, view: (f32, f32)) -> f64 {
    let (bx, _, bw) = bar_geometry(view);
    ((x - bx) / bw).clamp(0.0, 1.0) as f64
}

/// Pictures of the interface off the TV: the title's wide frame stands in
/// for the video.
#[cfg(feature = "test-channel")]
pub fn draw_still(p: &mut Painter, pl: &Player, view: (f32, f32)) {
    if pl.poster.is_empty() {
        return;
    }
    let (w, h) = (p.px(view.0), p.px(view.1));
    let key = ImageKey { id: url_hash(&pl.poster) | (1 << 62), width: w as u32, height: h as u32 };
    if let Some((t, _)) = p.images.get(key, 0, || Source::Url(pl.poster.clone())) {
        p.gfx.image(&t, 0.0, 0.0, w, h, 0.0, 255);
    }
}

/// Draws the player. `unix` gives the clock and the end time.
pub fn draw(p: &mut Painter, pl: &Player, view: (f32, f32)) {
    HITS.with(|h| h.borrow_mut().clear());
    let now = p.now;
    let lang = p.lang;
    // Before the first frame: the poster, as the web player's <video poster>.
    let started = pl.started && pl.phase == Phase::Playing;
    if !started {
        p.rect(0.0, 0.0, view.0, view.1, Color([0, 0, 0, 255]));
        if !pl.poster.is_empty() {
            let key = ImageKey {
                id: url_hash(&pl.poster) | (1 << 62),
                width: p.px(view.0) as u32,
                height: p.px(view.1) as u32,
            };
            if let Some((t, age)) = p.images.get(key, 0, || Source::Url(pl.poster.clone())) {
                let a = (age / 0.25).min(1.0) * 0.55;
                let (w, h) = (p.px(view.0), p.px(view.1));
                p.gfx.image(&t, 0.0, 0.0, w, h, 0.0, (255.0 * a) as u8);
            }
        }
    }
    let pause_screen = pl.pause_screen(now);
    if pause_screen {
        draw_pause_screen(p, pl, view);
    }
    // Subtitles over the video, above the controls when they show.
    draw_cues(p, pl, view, pl.controls && !pause_screen);
    if let Phase::Failed(problem) = pl.phase {
        draw_error(p, pl, problem, view);
        return;
    }
    let seeking = draw_seek_time(p, pl, view);
    if !started || (pl.buffering && !seeking) {
        draw_spinner(p, view.0 / 2.0, view.1 / 2.0, 26.0);
    }
    if pl.info {
        draw_info(p, pl, view);
    }
    // The controls fade in and out (200 ms).
    let shown = pl.controls && !pause_screen;
    if pl.controls_anim.get().0 != shown {
        pl.controls_anim.set((shown, now));
    }
    let v = crate::browse_ui::ease(((now - pl.controls_anim.get().1) / CONTROLS_FADE) as f32);
    let alpha = if shown { v } else { 1.0 - v };
    if alpha > 0.0 {
        p.gfx.alpha = alpha;
        draw_controls(p, pl, view, now, lang);
        p.gfx.alpha = 1.0;
    }
    // A panel opened from none slides in from the right (220 ms).
    let was = pl.panel_anim.get().0;
    if was != pl.panel {
        let start = if was == Panel::None { now } else { f64::NEG_INFINITY };
        pl.panel_anim.set((pl.panel, start));
    }
    if pl.panel != Panel::None {
        let v = crate::browse_ui::ease(((now - pl.panel_anim.get().1) / PANEL_SLIDE) as f32);
        let shift = p.gfx.shift_x;
        p.gfx.shift_x = shift + p.px(PANEL_W * 0.35 * (1.0 - v));
        p.gfx.alpha = v;
        draw_panel(p, pl, view);
        p.gfx.alpha = 1.0;
        p.gfx.shift_x = shift;
    }
    if let Some((_, focus)) = pl.resume_prompt {
        draw_resume(p, pl, focus, view);
    }
    if let Some((at, focus)) = pl.next_card {
        draw_next_card(p, pl, at, focus, view);
    }
}

/// While a seek is held (and a moment after): the time large in the middle
/// of the screen, where it does not run away with the bar's thumb.
fn draw_seek_time(p: &mut Painter, pl: &Player, view: (f32, f32)) -> bool {
    let (from, at, speed, alpha) = match (pl.hold, pl.seek_note) {
        (Some(h), _) => (h.from, h.target, h.speed, 1.0),
        (None, Some((from, to, when))) if p.now - when < crate::player::SEEK_NOTE => {
            let left = crate::player::SEEK_NOTE - (p.now - when);
            (from, to, 0.0, (left / 0.25).min(1.0) as f32)
        }
        _ => return false,
    };
    let time = clock(crate::player::readable_time(at, speed));
    let delta = crate::player::readable_time(at - from, speed);
    let sub = format!("{}{}", if delta >= 0.0 { "+" } else { "−" }, clock(delta.abs()));
    // As wide as the longest time of the film, so it does not twitch.
    let w = p.measure(BOLD, 72.0, &clock(pl.duration.max(at))).max(p.measure(BOLD, 72.0, &time)) + 96.0;
    let (h, cx, cy) = (152.0, view.0 / 2.0, view.1 / 2.0);
    let before = p.gfx.alpha;
    p.gfx.alpha = before * alpha;
    p.round_rect(cx - w / 2.0, cy - h / 2.0, w, h, 16.0, Color([17, 17, 19, 217]));
    p.text_centred(BOLD, 72.0, 80.0, cx, cy - h / 2.0 + 18.0, &time, WHITE);
    p.text_centred(MEDIUM, 26.0, 32.0, cx, cy - h / 2.0 + 102.0, &sub, theme::TEXT_2);
    p.gfx.alpha = before;
    true
}

fn draw_controls(p: &mut Painter, pl: &Player, view: (f32, f32), now: f64, lang: crate::i18n::Lang) {
    // The overlay's gradients (.player-overlay).
    p.gradient(0.0, 0.0, view.0, view.1 * 0.2, Color([0, 0, 0, 178]), Color([0, 0, 0, 0]));
    p.gradient(0.0, view.1 * 0.8, view.0, view.1 * 0.2, Color([0, 0, 0, 0]), Color([0, 0, 0, 204]));
    // Title, then season and episode (proposal 2).
    let title_w = view.0 - 2.0 * PAD_X - 200.0;
    p.text_box(MEDIUM, 32.0, 40.0, PAD_X, PAD_Y, &pl.title, WHITE, title_w);
    if let Some((s, e, title)) = &pl.episode_line {
        let mut line = format!("{} {s} · {} {e}", tr(lang, "season"), tr(lang, "episode"));
        if !title.trim().is_empty() {
            line.push_str(" · ");
            line.push_str(title.trim());
        }
        p.text_box(REGULAR, 24.0, 32.0, PAD_X, PAD_Y + 46.0, &line, Color([255, 255, 255, 204]), title_w);
    }
    // The clock in the corner (proposal 1); a side panel covers that corner.
    if pl.panel == Panel::None
        && let Some(text) = clock_text(p.unix, lang)
    {
        let w = p.measure(MEDIUM, 26.0, &text) + 28.0;
        let (x, y) = (view.0 - PAD_X - w, PAD_Y - 4.0);
        p.round_rect(x, y, w, 44.0, 10.0, Color([0, 0, 0, 150]));
        p.text_box(MEDIUM, 26.0, 44.0, x + 14.0, y, &text, theme::TEXT_BODY, w);
    }
    // Progress: buffered, watched, the thumb, a held seek's target.
    let (bx, by, bw) = bar_geometry(view);
    let t = pl.time(now);
    let d = pl.duration;
    let share = |v: f64| if d > 0.0 { (v / d).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let ty = by + 18.0;
    p.round_rect(bx, ty, bw, 12.0, 6.0, Color([255, 255, 255, 77]));
    let buffered = share(t + pl.buffered);
    if buffered > 0.0 {
        p.round_rect(bx, ty, bw * buffered, 12.0, 6.0, Color([255, 255, 255, 115]));
    }
    let watched = share(t);
    if watched > 0.0 {
        p.round_rect(bx, ty, (bw * watched).max(12.0), 12.0, 6.0, RED);
    }
    let thumb = bx + bw * watched;
    p.round_rect(thumb - 9.0, ty - 3.0, 18.0, 18.0, 9.0, WHITE);
    hit([bx, by, bw, 48.0], Hit::Bar);
    // The pointer over the bar: the time there (.player-progress-preview).
    if pl.hold.is_none()
        && d > 0.0
        && let Some(hx) = pl.bar_hover
    {
        let at = bar_share(hx, view) * d;
        let x = bx + bw * share(at);
        let label = clock(at);
        let lw = p.measure(MEDIUM, 20.0, &label) + 24.0;
        let lx = (x - lw / 2.0).clamp(bx, bx + bw - lw);
        let (ly, lh) = (ty - 18.0 - 6.0 - 40.0, 40.0);
        let bubble = Color([0, 0, 0, 217]);
        p.round_rect(lx, ly, lw, lh, 6.0, bubble);
        p.text_box(MEDIUM, 20.0, lh, lx + 12.0, ly, &label, WHITE, lw);
        p.icon(Icon::TriangleDown, x - 7.0, ly + lh - 3.0, 14.0, bubble);
    }
    if let Some(h) = pl.hold {
        let x = bx + bw * share(h.target);
        p.round_rect(x - 11.0, ty - 5.0, 22.0, 22.0, 11.0, WHITE);
        p.round_rect(x - 8.0, ty - 2.0, 16.0, 16.0, 8.0, RED);
    }
    // Times: current on the left; the end time and the length on the right
    // (proposal 1).
    let time_y = by + 48.0 + 8.0;
    p.text_box(REGULAR, 18.0, 22.0, bx, time_y, &clock(t), Color([255, 255, 255, 230]), 200.0);
    let total = if d > 0.0 {
        clock(d)
    } else if pl.started {
        "LIVE".to_owned()
    } else {
        "0:00".to_owned()
    };
    let mut right = total;
    if d > 0.0
        && let Some((h, m)) = crate::player::ends_at(p.unix, d - t)
    {
        let time = format_hm(h, m, lang);
        right = format!("{} · {right}", tr_with(lang, "endsAt", &[("time", &time)]));
    }
    let rw = p.measure(REGULAR, 18.0, &right);
    p.text_box(REGULAR, 18.0, 22.0, bx + bw - rw, time_y, &right, Color([255, 255, 255, 230]), rw + 2.0);
    // Episode buttons and play/pause.
    let cy = view.1 - PAD_Y - 64.0;
    let mut x = PAD_X;
    // The remote's choice, or the button under the pointer.
    let lit = |b: Primary| pl.primary == Some(b) || pl.hover == Some(Hit::Primary(b));
    if pl.previous.is_some() {
        square_button(p, x, cy, lit(Primary::Previous), Glyph::Previous);
        hit([x, cy, 64.0, 64.0], Hit::Primary(Primary::Previous));
        x += 64.0 + 28.0;
    }
    square_button(p, x, cy, lit(Primary::Play), if pl.playing { Glyph::Pause } else { Glyph::Play });
    hit([x, cy, 64.0, 64.0], Hit::Primary(Primary::Play));
    x += 64.0 + 28.0;
    if pl.next.is_some() {
        square_button(p, x, cy, lit(Primary::Next), Glyph::Next);
        hit([x, cy, 64.0, 64.0], Hit::Primary(Primary::Next));
    }
    // Colour hints with the current choice (proposal 3), right-aligned.
    let pb = &pl.playback;
    let mut hints: Vec<(Panel, usize, String, Color, Color)> = Vec::new();
    if pb.qualities.len() > 1 {
        let q = pb.quality.clone().unwrap_or_else(|| tr(lang, "quality").to_owned());
        hints.push((Panel::Quality, 1, format!("HD {q}"), theme::KEY_RED, WHITE));
    }
    if !pb.audios.is_empty() {
        let name = pb.audios.get(pl.shown_audio()).map(short_audio).unwrap_or_default();
        let text =
            if name.is_empty() { tr(lang, "audio").to_owned() } else { format!("{}: {name}", tr(lang, "audio")) };
        hints.push((Panel::Audio, 2, text, theme::KEY_GREEN, WHITE));
    }
    if !pb.subtitles.is_empty() {
        let value = match pl.shown_subtitle().and_then(|i| pb.subtitles.get(i)) {
            Some(s) => details::subtitle_name(s),
            None => tr(lang, "subtitlesOffHint").to_owned(),
        };
        hints.push((
            Panel::Subtitles,
            3,
            format!("{}: {value}", tr(lang, "subtitles")),
            theme::KEY_YELLOW,
            Color::rgb(0x1a1a1a),
        ));
    }
    if !pl.list.is_empty() {
        let key = if pl.list.len() == 1 && pl.list[0].number == 0 { "videoVersions" } else { "episodes" };
        hints.push((Panel::Episodes, 4, tr(lang, key).to_owned(), theme::KEY_BLUE, WHITE));
    }
    let widths: Vec<f32> =
        hints.iter().map(|(_, _, t, _, _)| p.measure(MEDIUM, 26.0, t).min(420.0) + 32.0 + 38.0).collect();
    let total_w: f32 = widths.iter().sum::<f32>() + 20.0 * hints.len().saturating_sub(1) as f32;
    let mut hx = view.0 - PAD_X - total_w;
    for ((panel, dots, text, bg, fg), w) in hints.iter().zip(&widths) {
        let (hy, hh) = (cy + 8.0, 48.0);
        let active = pl.panel == *panel || pl.hover == Some(Hit::Hint(*panel));
        if active {
            // Lit: a white frame and the key's colour a sixth lighter.
            let [r, g, b, a] = bg.0;
            let up = |c: u8| c + (255 - c) / 6;
            p.bordered(hx, hy, *w, hh, 10.0, 2.0, WHITE, Color([up(r), up(g), up(b), a]));
        } else {
            p.round_rect(hx, hy, *w, hh, 10.0, *bg);
        }
        remote_dots(p, hx + 16.0, hy + 10.0, *dots, *fg);
        p.text_box(MEDIUM, 26.0, hh, hx + 16.0 + 38.0, hy, text, *fg, w - 70.0);
        hit([hx, hy, *w, hh], Hit::Hint(*panel));
        hx += w + 20.0;
    }
}

/// A voice's name for the hint: its kind and studio without the language.
fn short_audio(a: &details::Audio) -> String {
    let (kind, author) = (a.kind.trim(), a.author.trim());
    match (kind.is_empty(), author.is_empty()) {
        (false, false) => format!("{kind}, {author}"),
        (false, true) => kind.to_owned(),
        (true, false) => author.to_owned(),
        (true, true) => a.lang.to_uppercase(),
    }
}

fn format_hm(h: u32, m: u32, lang: crate::i18n::Lang) -> String {
    if lang == crate::i18n::Lang::En {
        let h12 = if h.is_multiple_of(12) { 12 } else { h % 12 };
        format!("{h12}:{m:02} {}", if h < 12 { "AM" } else { "PM" })
    } else {
        format!("{h}:{m:02}")
    }
}

/// LG remote's colour keys: one to four dots (RemoteKeyDots).
pub(crate) fn remote_dots(p: &mut Painter, x: f32, y: f32, count: usize, c: Color) {
    let d = 7.0;
    let spots: &[(f32, f32)] = match count {
        1 => &[(10.5, 10.5)],
        2 => &[(6.0, 10.5), (15.0, 10.5)],
        3 => &[(10.5, 4.0), (4.0, 17.0), (17.0, 17.0)],
        _ => &[(4.0, 4.0), (17.0, 4.0), (4.0, 17.0), (17.0, 17.0)],
    };
    for (sx, sy) in spots {
        p.round_rect(x + sx, y + sy, d, d, d / 2.0, c);
    }
}

#[derive(Clone, Copy)]
enum Glyph {
    Play,
    Pause,
    Previous,
    Next,
}

fn square_button(p: &mut Painter, x: f32, y: f32, focused: bool, glyph: Glyph) {
    if focused {
        p.bordered(x, y, 64.0, 64.0, 8.0, 2.0, Color([255, 255, 255, 115]), Color([255, 255, 255, 71]));
    } else {
        p.round_rect(x, y, 64.0, 64.0, 8.0, Color([255, 255, 255, 31]));
    }
    let (cx, cy) = (x + 32.0, y + 32.0);
    match glyph {
        Glyph::Pause => {
            p.rect(cx - 8.0, cy - 10.0, 5.0, 20.0, WHITE);
            p.rect(cx + 3.0, cy - 10.0, 5.0, 20.0, WHITE);
        }
        Glyph::Play => triangle(p, cx - 6.0, cy, 16.0, 20.0, true),
        Glyph::Next => {
            triangle(p, cx - 12.0, cy, 18.0, 26.0, true);
            p.rect(cx + 7.0, cy - 13.0, 5.0, 26.0, WHITE);
        }
        Glyph::Previous => {
            triangle(p, cx + 12.0, cy, 18.0, 26.0, false);
            p.rect(cx - 12.0, cy - 13.0, 5.0, 26.0, WHITE);
        }
    }
}

/// A filled triangle from thin strips, pointing right or left from `x`.
fn triangle(p: &mut Painter, x: f32, cy: f32, w: f32, h: f32, right: bool) {
    let steps = 12;
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let sw = w / steps as f32;
        let half = h / 2.0 * (1.0 - t0);
        let sx = if right { x + t0 * w } else { x - (t0 * w) - sw };
        p.rect(sx, cy - half, sw + 0.5, half * 2.0, WHITE);
    }
}

fn draw_cues(p: &mut Painter, pl: &Player, view: (f32, f32), raised: bool) {
    let lines = crate::player::cue_lines(pl, p.now);
    if lines.is_empty() {
        return;
    }
    let size = [36.0, 46.0, 58.0][pl.subtitle_size.min(2)];
    let line_h = size * 1.3;
    let bottom = if raised { view.1 - PAD_Y - 64.0 - 16.0 - 22.0 - 8.0 - 48.0 - 30.0 } else { view.1 - 70.0 };
    let max_w = view.0 * 0.8;
    let mut wrapped: Vec<String> = Vec::new();
    for l in &lines {
        wrapped.extend(p.lines(MEDIUM, size, l, max_w, 3));
    }
    let mut y = bottom - wrapped.len() as f32 * line_h;
    for line in &wrapped {
        let w = p.measure(MEDIUM, size, line);
        let x = (view.0 - w) / 2.0;
        if pl.subtitle_background {
            p.round_rect(x - 14.0, y, w + 28.0, line_h, 6.0, Color([0, 0, 0, 166]));
        } else {
            // An outline instead: the text in black around it.
            for (dx, dy) in
                [(-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0), (-1.5, -1.5), (1.5, 1.5), (-1.5, 1.5), (1.5, -1.5)]
            {
                p.text_box(MEDIUM, size, line_h, x + dx, y + dy, line, Color([0, 0, 0, 230]), w + 4.0);
            }
        }
        p.text_box(MEDIUM, size, line_h, x, y, line, WHITE, w + 4.0);
        y += line_h;
    }
}

fn draw_panel(p: &mut Painter, pl: &Player, view: (f32, f32)) {
    let lang = p.lang;
    let x = view.0 - PANEL_W;
    p.rect(x, 0.0, PANEL_W, view.1, Color([28, 28, 32, 240]));
    let pad = 48.0;
    let (title, items, focus, selected): (String, Vec<(String, String)>, usize, Option<usize>) = match pl.panel {
        Panel::Quality => (
            tr(lang, "quality").to_owned(),
            pl.playback.qualities.iter().map(|q| ((*q).to_owned(), String::new())).collect(),
            pl.quality_focus,
            pl.playback.qualities.iter().position(|q| Some(*q) == pl.playback.quality.as_deref()),
        ),
        Panel::Audio => (
            tr(lang, "audio").to_owned(),
            pl.playback.audios.iter().map(|a| (details::audio_name(a, true), String::new())).collect(),
            pl.audio_focus,
            Some(pl.shown_audio()),
        ),
        Panel::Subtitles => {
            let mut items = vec![(tr(lang, "subtitlesOff").to_owned(), String::new())];
            items.extend(pl.playback.subtitles.iter().enumerate().map(|(i, s)| {
                let loading = pl.cues_loading && pl.shown_subtitle() == Some(i);
                let name = details::subtitle_name(s);
                (if loading { format!("{name} ({})", tr(lang, "loading")) } else { name }, String::new())
            }));
            let sizes = ["subtitleSmall", "subtitleMedium", "subtitleLarge"];
            items.push((tr(lang, "subtitleSize").to_owned(), tr(lang, sizes[pl.subtitle_size.min(2)]).to_owned()));
            let bg = if pl.subtitle_background { tr(lang, "on") } else { tr(lang, "off") };
            items.push((tr(lang, "subtitleBackground").to_owned(), bg.to_owned()));
            let chosen = pl.shown_subtitle().map_or(0, |i| i + 1);
            (tr(lang, "subtitles").to_owned(), items, (pl.subtitle_cursor + 1).max(0) as usize, Some(chosen))
        }
        Panel::Episodes => return draw_episodes_panel(p, pl, view),
        Panel::None => return,
    };
    p.text_box(BOLD, 28.0, 36.0, x + pad, PAD_Y, &title, WHITE, PANEL_W - 2.0 * pad);
    p.rect(x + pad, PAD_Y + 52.0, PANEL_W - 2.0 * pad, 1.0, Color([255, 255, 255, 26]));
    let top = PAD_Y + 72.0;
    let visible = ((view.1 - top - PAD_Y) / (ITEM_H + 8.0)).floor() as usize;
    let first = (focus + 1).saturating_sub(visible);
    let settings_from = if pl.panel == Panel::Subtitles { items.len() - 2 } else { usize::MAX };
    for (i, (text, value)) in items.iter().enumerate().skip(first).take(visible) {
        let y = top + (i - first) as f32 * (ITEM_H + 8.0);
        let is_selected = selected == Some(i) && i < settings_from;
        let is_focused = i == focus;
        // Scheme A: red is the cursor; what is in use has a green tick.
        let bg = if is_focused { RED } else { Color([0, 0, 0, 0]) };
        if i == settings_from {
            p.rect(x + pad, y - 5.0, PANEL_W - 2.0 * pad, 1.0, Color([255, 255, 255, 26]));
        }
        p.round_rect(x + pad, y, PANEL_W - 2.0 * pad, ITEM_H, 4.0, bg);
        let color = if is_selected || is_focused { WHITE } else { Color([255, 255, 255, 204]) };
        let tick = if is_selected { 36.0 } else { 0.0 };
        p.text_box(REGULAR, 22.0, ITEM_H, x + pad + 16.0, y, text, color, PANEL_W - 2.0 * pad - 32.0 - tick);
        if is_selected {
            let c = if is_focused { WHITE } else { theme::POSITIVE };
            p.icon(Icon::Check, x + PANEL_W - pad - 16.0 - 24.0, y + (ITEM_H - 24.0) / 2.0, 24.0, c);
        }
        if !value.is_empty() {
            let w = p.measure(MEDIUM, 22.0, value);
            p.text_box(
                MEDIUM,
                22.0,
                ITEM_H,
                x + PANEL_W - pad - 16.0 - w - 24.0,
                y,
                &format!("‹ {value} ›"),
                WHITE,
                w + 40.0,
            );
        }
        hit([x + pad, y, PANEL_W - 2.0 * pad, ITEM_H], Hit::Item(i));
    }
}

fn draw_episodes_panel(p: &mut Painter, pl: &Player, view: (f32, f32)) {
    let lang = p.lang;
    let x = view.0 - PANEL_W;
    let pad = 48.0;
    let versions = pl.list.len() == 1 && pl.list[0].number == 0;
    let title = if versions { tr(lang, "videoVersions") } else { tr(lang, "episodes") };
    p.text_box(BOLD, 28.0, 36.0, x + pad, PAD_Y, title, WHITE, PANEL_W - 2.0 * pad);
    let mut y = PAD_Y + 60.0;
    let (fs, fe) = pl.episodes_focus;
    // Season chips, wrapped.
    if pl.list.len() > 1 {
        let mut cx = x + pad;
        for (i, s) in pl.list.iter().enumerate() {
            let text = format!("{} {}", tr(lang, "season"), s.number);
            let w = p.measure(MEDIUM, 18.0, &text) + 28.0;
            if cx + w > x + PANEL_W - pad {
                cx = x + pad;
                y += 44.0;
            }
            let bg = if i == fs {
                RED
            } else if pl.hover == Some(Hit::Season(i)) {
                Color([255, 255, 255, 51])
            } else {
                Color([255, 255, 255, 20])
            };
            p.round_rect(cx, y, w, 36.0, 4.0, bg);
            p.text_box(MEDIUM, 18.0, 36.0, cx + 14.0, y, &text, WHITE, w);
            hit([cx, y, w, 36.0], Hit::Season(i));
            cx += w + 8.0;
        }
        y += 52.0;
    }
    p.rect(x + pad, y, PANEL_W - 2.0 * pad, 1.0, Color([255, 255, 255, 26]));
    y += 16.0;
    let Some(season) = pl.list.get(fs) else { return };
    let row_h = 64.0;
    let visible = ((view.1 - y - PAD_Y) / (row_h + 8.0)).floor().max(1.0) as usize;
    let first = (fe + 1).saturating_sub(visible);
    let current = (pl.playback.season.unwrap_or(0), pl.playback.video);
    for (i, e) in season.entries.iter().enumerate().skip(first).take(visible) {
        let ry = y + (i - first) as f32 * (row_h + 8.0);
        let focused = i == fe;
        let is_current = (season.number, e.number) == current;
        let bg = if focused {
            RED
        } else if is_current {
            Color([255, 255, 255, 26])
        } else {
            Color([0, 0, 0, 0])
        };
        p.round_rect(x + pad, ry, PANEL_W - 2.0 * pad, row_h, 4.0, bg);
        let mark = if e.watched { 26.0 } else { 0.0 };
        if e.watched {
            let c = if focused { WHITE } else { theme::POSITIVE };
            p.icon(Icon::Check, x + pad + 16.0, ry + (row_h - 6.0 - 20.0) / 2.0, 20.0, c);
        }
        let name = if versions {
            if e.title.trim().is_empty() {
                format!("{} {}", tr(lang, "videoVersion"), e.number)
            } else {
                e.title.clone()
            }
        } else {
            let t = if e.title.trim().is_empty() {
                format!("{} {}", tr(lang, "episode"), e.number)
            } else {
                e.title.clone()
            };
            format!("{}. {t}", e.number)
        };
        let progress = e.duration > 0 && e.time > 0.0 && !e.watched;
        let length = if e.duration == 0 {
            String::new()
        } else if progress {
            format!("{} / {}", clock(e.time), clock(e.duration as f64))
        } else {
            clock(e.duration as f64)
        };
        let lw = p.measure(REGULAR, 16.0, &length);
        p.text_box(
            REGULAR,
            21.0,
            row_h - 6.0,
            x + pad + 16.0 + mark,
            ry,
            &name,
            WHITE,
            PANEL_W - 2.0 * pad - 48.0 - lw - mark,
        );
        p.text_box(
            REGULAR,
            16.0,
            row_h - 6.0,
            x + PANEL_W - pad - 16.0 - lw,
            ry,
            &length,
            Color([255, 255, 255, 178]),
            lw + 2.0,
        );
        if progress {
            let share = (e.time / e.duration as f64).clamp(0.0, 1.0) as f32;
            let (bx, bw) = (x + pad + 16.0, PANEL_W - 2.0 * pad - 32.0);
            p.rect(bx, ry + row_h - 10.0, bw, 3.0, Color([255, 255, 255, 51]));
            p.rect(bx, ry + row_h - 10.0, bw * share, 3.0, if focused { WHITE } else { RED });
        }
        hit([x + pad, ry, PANEL_W - 2.0 * pad, row_h], Hit::Item(i));
    }
}

fn draw_pause_screen(p: &mut Painter, pl: &Player, view: (f32, f32)) {
    let lang = p.lang;
    p.rect(0.0, 0.0, view.0, view.1, Color([0, 0, 0, 140]));
    p.gradient(0.0, view.1 * 0.3, view.0 * 0.7, view.1 * 0.7, Color([0, 0, 0, 0]), Color([0, 0, 0, 120]));
    let (x, w) = (PAD_X + 40.0, view.0 * 0.55);
    let mut y = view.1 * 0.38;
    for line in p.lines(BOLD, 48.0, &pl.title, w, 2) {
        p.text_box(BOLD, 48.0, 58.0, x, y, &line, WHITE, w);
        y += 58.0;
    }
    if let Some((s, e, title)) = &pl.episode_line {
        let mut line = format!("{} {s} · {} {e}", tr(lang, "season"), tr(lang, "episode"));
        if !title.trim().is_empty() {
            line.push_str(" · ");
            line.push_str(title.trim());
        }
        p.text_box(MEDIUM, 28.0, 38.0, x, y + 6.0, &line, Color([255, 255, 255, 217]), w);
        y += 50.0;
    }
    y += 12.0;
    for line in p.lines(REGULAR, 26.0, &pl.plot, w, 5) {
        p.text_box(REGULAR, 26.0, 38.0, x, y, &line, Color([255, 255, 255, 204]), w);
        y += 38.0;
    }
    if pl.duration > 0.0 {
        let left = (pl.duration - pl.time(p.now)).max(0.0);
        let minutes = (left / 60.0).ceil() as u32;
        let text = tr_with(lang, "remaining", &[("time", &crate::item_ui::duration_text(lang, minutes.max(1)))]);
        p.text_box(MEDIUM, 26.0, 38.0, x, y + 18.0, &text, theme::ACCENT_TEXT, w);
    }
}

fn draw_info(p: &mut Painter, pl: &Player, view: (f32, f32)) {
    let lang = p.lang;
    let mut lines = vec![tr(lang, "streamInfo").to_owned()];
    if let Some(v) = &pl.video_info {
        let hdr = if v.hdr.is_empty() || v.hdr.eq_ignore_ascii_case("none") {
            "SDR".to_owned()
        } else {
            v.hdr.to_uppercase()
        };
        lines.push(format!(
            "{}×{} · {} · {hdr} · {:.0} fps",
            v.width,
            v.height,
            v.codec.replace("video/x-", "").to_uppercase(),
            v.fps
        ));
    }
    lines.push(format!(
        "{} · {} · {}",
        crate::player::stream_kind(&pl.playback.url),
        pl.playback.quality.as_deref().unwrap_or("—"),
        tr_with(lang, "bufferAhead", &[("n", &format!("{:.0}", pl.buffered))])
    ));
    if !pl.playback.audios.is_empty() {
        lines.push(format!("{}: {} / {}", tr(lang, "audio"), pl.shown_audio() + 1, pl.playback.audios.len()));
    }
    let w = lines.iter().map(|l| p.measure(REGULAR, 20.0, l)).fold(0.0f32, f32::max) + 40.0;
    let (x, y) = (PAD_X, PAD_Y + 100.0);
    let h = lines.len() as f32 * 30.0 + 24.0;
    p.round_rect(x, y, w, h, 8.0, Color([0, 0, 0, 191]));
    for (i, l) in lines.iter().enumerate() {
        let font = if i == 0 { BOLD } else { REGULAR };
        p.text_box(font, 20.0, 30.0, x + 20.0, y + 12.0 + i as f32 * 30.0, l, WHITE, w - 40.0);
    }
    let _ = view;
}

fn small_button(p: &mut Painter, x: f32, y: f32, text: &str, focused: bool) -> f32 {
    let w = p.measure(MEDIUM, 22.0, text) + 48.0;
    if focused {
        p.bordered(x, y, w, 52.0, 6.0, 2.0, WHITE, RED);
    } else {
        p.round_rect(x, y, w, 52.0, 6.0, Color([255, 255, 255, 46]));
    }
    p.text_box(MEDIUM, 22.0, 52.0, x + 24.0, y, text, WHITE, w);
    w
}

/// "Continue from 41:20" or "From the start" (proposal 7).
fn draw_resume(p: &mut Painter, pl: &Player, focus: usize, view: (f32, f32)) {
    let lang = p.lang;
    let continue_text = tr_with(lang, "continueFrom", &[("time", &clock(pl.playback.start as f64))]);
    let from_start = tr(lang, "fromStart");
    let w1 = p.measure(MEDIUM, 22.0, &continue_text) + 48.0;
    let w2 = p.measure(MEDIUM, 22.0, from_start) + 48.0;
    let (x, y) = (PAD_X, view.1 - PAD_Y - 64.0 - 16.0 - 22.0 - 8.0 - 48.0 - 90.0);
    p.round_rect(x - 12.0, y - 12.0, w1 + w2 + 12.0 + 24.0, 52.0 + 24.0, 10.0, Color([0, 0, 0, 178]));
    small_button(p, x, y, &continue_text, focus == 0);
    hit([x, y, w1, 52.0], Hit::Resume(0));
    small_button(p, x + w1 + 12.0, y, from_start, focus == 1);
    hit([x + w1 + 12.0, y, w2, 52.0], Hit::Resume(1));
}

/// "Next episode in 10 s" with "Watch now" and "Cancel" (proposal 8).
fn draw_next_card(p: &mut Painter, pl: &Player, at: f64, focus: usize, view: (f32, f32)) {
    let lang = p.lang;
    let left = (crate::player::NEXT_COUNTDOWN - (p.now - at)).ceil().max(0.0) as u32;
    let (w, h) = (560.0, 170.0);
    let (x, y) = (view.0 - PAD_X - w, view.1 - PAD_Y - 64.0 - 16.0 - 22.0 - 8.0 - 48.0 - 30.0 - h);
    p.round_rect(x, y, w, h, 12.0, Color([28, 28, 32, 240]));
    let title = tr_with(lang, "nextIn", &[("n", &left.to_string())]);
    p.text_box(BOLD, 24.0, 32.0, x + 24.0, y + 20.0, &title, WHITE, w - 48.0);
    if let Some((s, e)) = pl.next {
        let name = pl
            .list
            .iter()
            .find(|l| l.number == s)
            .and_then(|l| l.entries.iter().find(|x| x.number == e))
            .map(|x| x.title.clone())
            .unwrap_or_default();
        let line = if name.trim().is_empty() { format!("S{s}E{e}") } else { format!("S{s}E{e} · {}", name.trim()) };
        p.text_box(REGULAR, 20.0, 28.0, x + 24.0, y + 56.0, &line, Color([255, 255, 255, 191]), w - 48.0);
    }
    // A bar that empties with the countdown.
    let share = (1.0 - (p.now - at) / crate::player::NEXT_COUNTDOWN).clamp(0.0, 1.0) as f32;
    p.rect(x + 24.0, y + 92.0, (w - 48.0) * share, 3.0, RED);
    let by = y + h - 24.0 - 52.0 + 8.0;
    let w1 = small_button(p, x + 24.0, by, tr(lang, "watchNow"), focus == 0);
    hit([x + 24.0, by, w1, 52.0], Hit::Next(0));
    let w2 = small_button(p, x + 24.0 + w1 + 12.0, by, tr(lang, "cancel"), focus == 1);
    hit([x + 24.0 + w1 + 12.0, by, w2, 52.0], Hit::Next(1));
}

/// What happened and what can be done, without the stream's address
/// (proposal 15).
fn draw_error(p: &mut Painter, pl: &Player, problem: Problem, view: (f32, f32)) {
    let lang = p.lang;
    p.rect(0.0, 0.0, view.0, view.1, Color([0, 0, 0, 191]));
    let reason = match problem {
        Problem::NoConnection => tr(lang, "noConnection"),
        Problem::Unplayable => tr(lang, "problemUnplayable"),
        Problem::NoStream => tr(lang, "problemNoStream"),
    };
    let (w, h) = (760.0, 260.0);
    let (x, y) = ((view.0 - w) / 2.0, (view.1 - h) / 2.0);
    p.round_rect(x, y, w, h, 12.0, theme::SURFACE);
    p.text_box(BOLD, 30.0, 40.0, x + 40.0, y + 36.0, tr(lang, "playFailed"), WHITE, w - 80.0);
    p.text_box(REGULAR, 22.0, 30.0, x + 40.0, y + 88.0, reason, theme::TEXT_2, w - 80.0);
    let mut bx = x + 40.0;
    for (i, a) in pl.error_actions(problem).iter().enumerate() {
        let text = match a {
            ErrorAction::Retry => tr(lang, "retry"),
            ErrorAction::Quality => tr(lang, "otherQuality"),
            ErrorAction::Back => tr(lang, "back"),
        };
        let bw = small_button(p, bx, y + h - 40.0 - 52.0, text, pl.error_focus == i);
        hit([bx, y + h - 40.0 - 52.0, bw, 52.0], Hit::Error(i));
        bx += bw + 16.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_maps_the_pointer_to_a_share() {
        let view = (1920.0, 1080.0);
        assert_eq!(bar_share(PAD_X, view), 0.0);
        assert_eq!(bar_share(1920.0 - PAD_X, view), 1.0);
        assert!((bar_share(960.0, view) - 0.5).abs() < 1e-6);
        assert_eq!(format_hm(22, 7, crate::i18n::Lang::Ru), "22:07");
        assert_eq!(format_hm(0, 5, crate::i18n::Lang::En), "12:05 AM");
    }
}
