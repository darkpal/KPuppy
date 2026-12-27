//! Drawing of the player over the video (src/player.rs): the title and the
//! clock at the top, the bar with the time under its knob and the buttons
//! at the bottom; the choices of a panel in a list at the right, the
//! episodes in a row of frames at the bottom; subtitles, the pause and what
//! comes next. The window is see-through wherever the video should show.

use std::cell::RefCell;

use crate::browse_ui::{Painter, clock_text};
use crate::details;
use crate::gfx::Color;
use crate::i18n::{tr, tr_with};
use crate::icons::Icon;
use crate::look::{self, Frame, Kind, Label, alpha};
use crate::motion::{FADE, FOCUS, Key, LAYER, SCROLL, mix};
use crate::player::{ErrorAction, Follow, Lines, Note, Panel, Phase, Player, Primary, Problem, ROWS, Variant};
use crate::text::{BOLD, MEDIUM, REGULAR, even_digits};
use crate::theme;

const WHITE: Color = theme::TEXT;
const LEFT: f32 = theme::RIGHT;
/// The bar and what stands under it: the times, then the buttons.
const BAR_Y: f32 = 860.0;
const BAR_H: f32 = 10.0;
const TIME_Y: f32 = 886.0;
const BUTTONS_Y: f32 = 944.0;
const PLAY_SIDE: f32 = 84.0;
const TOOL_H: f32 = 72.0;
/// A panel's list: its name above, the lines, the space around them.
const LINE_H: f32 = 58.0;
const LIST_HEAD: f32 = 84.0;
const LIST_PAD: f32 = 16.0;
const LIST_BOTTOM: f32 = 44.0;
/// The row of episodes: its name at the left, then the frames.
const STRIP_X: f32 = 330.0;
const EPISODES_Y: f32 = 840.0;
const EPISODE_W: f32 = 272.0;
const EPISODE_H: f32 = 153.0;
/// The shade under everything at the bottom.
const SHADE: [(f32, f32); 5] = [(0.0, 0.0), (0.16, 0.16), (0.38, 0.50), (0.62, 0.74), (1.0, 0.86)];

/// What the pointer can reach in the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Bar,
    Primary(Primary),
    Hint(Panel),
    Item(usize),
    /// Between the lines of a list.
    List,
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

/// The share of the bar under `x`, for the pointer.
pub fn bar_share(x: f32, view: (f32, f32)) -> f64 {
    ((x - LEFT) / (view.0 - 2.0 * LEFT)).clamp(0.0, 1.0) as f64
}

/// Pictures of the interface off the TV: the title's wide frame stands in
/// for the video.
#[cfg(feature = "test-channel")]
pub fn draw_still(p: &mut Painter, pl: &Player, view: (f32, f32)) {
    if pl.poster.is_empty() {
        return;
    }
    let (w, h) = (p.px(view.0), p.px(view.1));
    if let Some(picture) = crate::stage::wide(&pl.poster, w as u32, h as u32)
        && let Some((t, _)) = p.images.get(picture.key, 0, || picture.source.clone())
    {
        p.gfx.image(&t, 0.0, 0.0, w, h, 0.0, 255);
    }
}

fn name(what: &str, i: usize) -> u64 {
    look::name_of(what, i as u64, 0)
}

/// Draws the player once its picture (or why there is none) shows.
/// `ready`: the page before it has given way to the video, so what stands
/// over the video may come.
pub fn draw(p: &mut Painter, pl: &Player, view: (f32, f32), ready: bool) {
    HITS.with(|h| h.borrow_mut().clear());
    let now = p.now;
    if let Phase::Failed(problem) = pl.phase {
        draw_error(p, pl, problem, view);
        return;
    }
    let stuck = pl.stuck.take();
    p.motion.nudge(stuck.0 * 300.0, stuck.1 * 260.0);
    let pause = pl.pause_screen(now);
    let seeking = pl.hold.is_some() || pl.seek_note.is_some_and(|(_, _, at)| now - at < crate::player::SEEK_NOTE);
    let prompt = pl.resume_prompt.is_some() || (pl.next_card.is_some() && pl.panel == Panel::None);
    let panel = pl.panel != Panel::None;
    let to = |on: bool| if on && ready { 1.0 } else { 0.0 };
    // The title comes from above, the rest from below; a held seek leaves
    // only the bar and the time.
    let titled = (pl.controls || pause || prompt || !pl.started) && !seeking;
    let top = p.motion.from(Key("player", 0, 0), 0.0, to(titled), LAYER);
    let below = (pl.controls || seeking) && pl.started && !panel && !pause && !prompt;
    let low = p.motion.from(Key("player", 1, 0), 0.0, to(below), LAYER);
    let strip = p.motion.from(Key("player", 2, 0), 0.0, to(panel), LAYER);
    let quiet = p.motion.from(Key("player", 3, 0), 0.0, to(seeking), FADE).clamp(0.0, 1.0);
    let rest = p.motion.from(Key("player", 4, 0), 0.0, to(pause), LAYER);
    let ask = p.motion.from(Key("player", 5, 0), 0.0, to(prompt), LAYER);

    // Another episode, or the same one in another quality or voice: until
    // its picture is there the title's frame stands in for it, dark.
    let waits = if pl.started { 0.0 } else { 1.0 };
    let blank = p.motion.from(Key("player", 8, 0), waits, waits, FADE).clamp(0.0, 1.0);
    if blank > 0.004 {
        draw_waiting(p, pl, view, blank);
    }
    if top > 0.004 {
        draw_top(p, pl, view, top);
    }
    if panel {
        pl.last_panel.set(pl.panel);
    }
    let frames = pl.last_panel.get() == Panel::Episodes && !pl.versions();
    let list = (strip > 0.004 && !frames).then(|| list(p, pl, pl.last_panel.get(), view));
    let row = if frames { strip } else { 0.0 };
    let under = low.max(row).max(rest).max(ask).clamp(0.0, 1.0);
    let from = p.motion.to(Key("player", 6, 0), if panel && frames { 736.0 } else { 770.0 }, LAYER);
    if under > 0.004 {
        look::shade(p, [0.0, from, view.0, view.1 - from], Color([0, 0, 0, 255]), &SHADE, under);
    }
    // While the subtitles are chosen, they stand beside the list.
    let beside = list.as_ref().filter(|l| l.panel == Panel::Subtitles).map(|l| (l.rect[0], strip.clamp(0.0, 1.0)));
    draw_cues(p, pl, view, low.max(row).max(ask).clamp(0.0, 1.0), from, beside);
    if pl.buffering && pl.started && !seeking {
        let a = look::appear(p, "buffering", 0);
        look::waiting(p, view.0 / 2.0 + 1.0, view.1 / 2.0 + 2.0, 36.0, Color([0, 0, 0, (110.0 * a) as u8]));
        look::waiting(p, view.0 / 2.0, view.1 / 2.0, 36.0, alpha(WHITE, a));
    }
    if pl.info {
        draw_info(p, pl);
    }
    let told = pl.shown_note(now).is_some() && !panel && !seeking;
    let note = p.motion.from(Key("player", 10, 0), 0.0, to(told), FADE).clamp(0.0, 1.0);
    if note > 0.004
        && let Some((said, ..)) = &pl.note
    {
        draw_note(p, pl, said, note);
    }
    if low > 0.004 {
        draw_bottom(p, pl, view, low, quiet, seeking);
    }
    if quiet > 0.004 {
        draw_seek_time(p, pl, view, quiet);
    }
    if let Some(list) = &list {
        draw_list(p, pl, list, strip, panel);
    } else if row > 0.004 {
        draw_episodes_row(p, pl, view, row, panel);
    }
    if rest > 0.004 {
        draw_rest(p, pl, view, rest);
    }
    if ask > 0.004 {
        if let Some((_, focus)) = pl.resume_prompt {
            draw_resume(p, pl, focus, ask);
        } else if let Some((at, focus)) = pl.next_card {
            draw_next(p, pl, at, focus, view, ask);
        }
    }
}

/// "Season 2, episode 4, The old pier".
fn episode_line(pl: &Player, lang: crate::i18n::Lang) -> Option<String> {
    let (s, e, title) = pl.episode_line.as_ref()?;
    let place = crate::i18n::episode_place(*s, *e, lang);
    Some(if title.trim().is_empty() { place } else { format!("{place}, {}", title.trim()) })
}

/// The title's frame, `light` of its brightness, where there is no video.
fn draw_behind(p: &mut Painter, pl: &Player, view: (f32, f32), light: f32, a: f32) {
    p.rect(0.0, 0.0, view.0, view.1, alpha(theme::BG, a));
    let (w, h) = (p.px(view.0), p.px(view.1));
    if let Some(picture) = crate::stage::wide(&pl.poster, w as u32, h as u32)
        && let Some((t, age)) = p.images.get(picture.key, 0, || picture.source.clone())
    {
        let shown = (age / 0.3).min(1.0) * a * light;
        p.gfx.image(&t, 0.0, 0.0, w, h, 0.0, (255.0 * shown) as u8);
    }
}

/// No picture yet: the title's frame, dark, and the ring over it.
fn draw_waiting(p: &mut Painter, pl: &Player, view: (f32, f32), a: f32) {
    draw_behind(p, pl, view, 0.34, a);
    look::waiting(p, view.0 / 2.0, view.1 / 2.0, 36.0, alpha(WHITE, a));
    let line = match pl.trying() {
        Some(server) => Some((tr_with(p.lang, "serverTried", &[("a", &server.label)]), server.id)),
        None => pl.once_more().then(|| (tr(p.lang, "onceMore").to_owned(), u64::MAX)),
    };
    if let Some((text, id)) = line {
        let a = a * look::appear(p, "trying", id);
        let x = (view.0 - p.measure(REGULAR, 28.0, &text)) / 2.0;
        p.text_box(REGULAR, 28.0, 42.0, x, view.1 / 2.0 + 84.0, &text, alpha(theme::TEXT_BODY, a), view.0);
    }
}

/// The title in the app's language; a channel's name as it is.
fn shown_title(pl: &Player, lang: crate::i18n::Lang) -> &str {
    if pl.request.id == 0 { &pl.title } else { crate::i18n::card_title(&pl.title, lang) }
}

fn draw_top(p: &mut Painter, pl: &Player, view: (f32, f32), v: f32) {
    let a = v.clamp(0.0, 1.0);
    let stops = [(0.0, 0.52), (0.45, 0.32), (1.0, 0.0)];
    look::shade(p, [0.0, 0.0, view.0, 170.0], Color([0, 0, 0, 255]), &stops, a);
    let y = 50.0 - 46.0 * (1.0 - v);
    let room = view.0 - 2.0 * LEFT - 200.0;
    let white = alpha(WHITE, a);
    look::text_over(p, REGULAR, 44.0, 52.0, LEFT, y, shown_title(pl, p.lang), white, room);
    if let Some(line) = episode_line(pl, p.lang).or_else(|| pl.version.clone()) {
        look::text_over(p, REGULAR, 28.0, 36.0, LEFT, y + 56.0, &line, alpha(Color::rgb(0xf0f0f3), a), room);
    }
    if let Some(text) = clock_text(p.unix, p.lang) {
        let text = even_digits(&text);
        let w = p.measure(MEDIUM, 32.0, &text);
        look::text_over(p, MEDIUM, 32.0, 52.0, view.0 - LEFT - w, y, &text, white, w + 4.0);
    }
}

/// The bar, the time and the buttons.
fn draw_bottom(p: &mut Painter, pl: &Player, view: (f32, f32), v: f32, quiet: f32, seeking: bool) {
    let a = v.clamp(0.0, 1.0);
    let down = 70.0 * (1.0 - v);
    let calm = a * (1.0 - quiet);
    let lang = p.lang;
    let t = pl.time(p.now);
    let d = pl.duration;
    let at = pl.hold.map_or(t, |h| h.target);
    let live = pl.request.id == 0 && d <= 0.0;
    // Nothing else while a seek is held.
    if !live {
        draw_bar(p, pl, view, t, at, a, down, quiet);
        draw_times(p, pl, view, t, a, down);
    }
    if calm <= 0.004 {
        return;
    }
    let base = p.gfx.alpha;
    p.gfx.alpha = base * calm;
    let live_ring = pl.controls && !seeking && pl.panel == Panel::None;
    // Previous, play, next.
    let mid = BUTTONS_Y + PLAY_SIDE / 2.0 + down;
    let mut x = LEFT;
    let round = |p: &mut Painter, x: f32, side: f32, which: Primary| {
        let on = live_ring && pl.primary == Some(which);
        let id = name(
            "player-button",
            match which {
                Primary::Previous => 0,
                Primary::Play => 1,
                _ => 2,
            },
        );
        let held = look::held(p, id, on || pl.hover == Some(Hit::Primary(which))).clamp(0.0, 1.0);
        let play = which == Primary::Play;
        let press = if on { p.pressed * 3.0 } else { 0.0 };
        let rect = [x + press, mid - side / 2.0 + press, side - 2.0 * press, side - 2.0 * press];
        let fill = if play { WHITE } else { look::blend(theme::RAISED, theme::RAISED_HI, held) };
        let s = p.s;
        p.gfx.round_rect(rect[0] * s, rect[1] * s, rect[2] * s, rect[3] * s, rect[2] / 2.0 * s, fill);
        let (icon, ink) = match which {
            Primary::Previous => (Icon::Previous, WHITE),
            Primary::Next => (Icon::Next, WHITE),
            _ => (if pl.playing { Icon::Pause } else { Icon::Play }, theme::ON_WHITE),
        };
        let i = if play { 44.0 } else { 34.0 };
        p.icon(icon, x + (side - i) / 2.0, mid - i / 2.0, i, ink);
        hit([x, mid - side / 2.0, side, side], Hit::Primary(which));
        if on {
            look::focus_button(p, id, rect, rect[2] / 2.0);
        }
    };
    if pl.previous.is_some() {
        round(p, x, 64.0, Primary::Previous);
        x += 64.0 + 24.0;
    }
    round(p, x, PLAY_SIDE, Primary::Play);
    x += PLAY_SIDE + 24.0;
    if pl.next.is_some() {
        round(p, x, 64.0, Primary::Next);
        x += 64.0 + 24.0;
    }
    if live {
        p.text_box(MEDIUM, 30.0, 40.0, x + 8.0, mid - 20.0, tr(lang, "menuLiveTV"), WHITE, 500.0);
    }
    // The choices, each with its colour key.
    let tools = pl.tools();
    let mut right = view.0 - LEFT;
    for panel in tools.iter().rev() {
        let text = tool_text(pl, *panel, lang);
        let label = Label::new(&text).key(dots(*panel)).size(28.0);
        let w = label.width(p).min(420.0);
        right -= w;
        let which = Primary::Tool(*panel);
        let on = live_ring && pl.primary == Some(which);
        let rect = [right, mid - TOOL_H / 2.0, w, TOOL_H];
        let id = name("player-tool", dots(*panel));
        look::button(p, id, rect, &label, Kind::Plain, on, false, 1.0);
        if pl.hover == Some(Hit::Hint(*panel)) && !on {
            p.round_rect(rect[0], rect[1], rect[2], rect[3], theme::BUTTON_RADIUS, theme::CHIP);
        }
        hit(rect, Hit::Hint(*panel));
        right -= 20.0;
    }
    p.gfx.alpha = base;
    // With the focus on the bar the frame goes around its knob: left and
    // right move it.
    if live_ring && pl.primary.is_none() && !live && d > 0.0 {
        let x = LEFT + (view.0 - 2.0 * LEFT) * (at / d).clamp(0.0, 1.0) as f32;
        let side = 28.0;
        let rect = [x - side / 2.0, BAR_Y + BAR_H / 2.0 - side / 2.0 + down, side, side];
        look::focus_button(p, name("player-knob", 0), rect, side / 2.0);
    }
}

fn dots(panel: Panel) -> usize {
    match panel {
        Panel::Quality => 1,
        Panel::Audio => 2,
        Panel::Subtitles => 3,
        _ => 4,
    }
}

/// What a button of the row says: the choice in use, short.
fn tool_text(pl: &Player, panel: Panel, lang: crate::i18n::Lang) -> String {
    let pb = &pl.playback;
    let text = match panel {
        Panel::Quality => pb.quality.as_deref().map(|q| look::stream_quality(q, lang).0),
        Panel::Audio => pb.audios.get(pl.shown_audio()).map(|a| voice_name(a, lang).0),
        Panel::Subtitles => pl.shown_subtitle().and_then(|i| pb.subtitles.get(i)).map(details::subtitle_name),
        _ => None,
    };
    text.unwrap_or_else(|| panel_name(pl, panel, lang).to_owned())
}

/// A voice's kind with its studio, and its language with the sound.
fn voice_name(a: &details::Audio, lang: crate::i18n::Lang) -> (String, String) {
    let (kind, author) = (a.kind.trim(), a.author.trim());
    let language = details::language_name(&a.lang);
    let name = match (kind.is_empty(), author.is_empty()) {
        (false, false) => format!("{kind}, {author}"),
        (false, true) => kind.to_owned(),
        (true, false) => author.to_owned(),
        (true, true) => language.clone(),
    };
    // How many channels, and the codec where it is not the usual one.
    let channels = match a.channels {
        0 => "",
        1 => tr(lang, "soundMono"),
        2 => tr(lang, "soundStereo"),
        6 => "5.1",
        8 => "7.1",
        _ => "",
    };
    let codec = a.codec.trim().to_uppercase();
    let codec = if codec == "AAC" { String::new() } else { codec };
    let sound = [channels, &codec].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
    let under = [if name == language { String::new() } else { language }, sound];
    (name, under.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", "))
}

#[allow(clippy::too_many_arguments)]
fn draw_bar(p: &mut Painter, pl: &Player, view: (f32, f32), t: f64, at: f64, a: f32, down: f32, quiet: f32) {
    let d = pl.duration;
    let (x, y, w) = (LEFT, BAR_Y + down, view.0 - 2.0 * LEFT);
    let share = |v: f64| if d > 0.0 { (v / d).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let r = BAR_H / 2.0;
    let light = |v: f32| Color([255, 255, 255, (255.0 * v * a) as u8]);
    let s = p.s;
    let line = |p: &mut Painter, from: f32, to: f32, r: f32, c: Color| {
        p.gfx.round_rect((x + w * from) * s, y * s, w * (to - from).max(0.0) * s, BAR_H * s, r * s, c);
    };
    line(p, 0.0, 1.0, r, light(0.26));
    line(p, 0.0, share(t + pl.buffered), r, light(0.44));
    let (now, then) = (share(t), share(at));
    line(p, 0.0, now, r, alpha(theme::ACCENT, a));
    if pl.hold.is_some() {
        line(p, now.min(then), now.max(then), 0.0, light(0.75));
    }
    let side = mix(28.0, 36.0, quiet);
    let knob = x + w * then;
    let (kx, ky) = (knob - side / 2.0, y + r - side / 2.0);
    p.gfx.round_rect(kx * s, ky * s, side * s, side * s, side / 2.0 * s, alpha(WHITE, a));
    hit([x, y - 24.0, w, 58.0], Hit::Bar);
    // The pointer over the bar: the time there.
    if pl.hold.is_none()
        && d > 0.0
        && let Some(hx) = pl.bar_hover
    {
        let there = bar_share(hx, view) * d;
        let label = even_digits(&clock(there));
        let lw = p.measure(MEDIUM, 28.0, &label) + 36.0;
        let lx = (hx - lw / 2.0).clamp(x, x + w - lw);
        p.round_rect(lx, y - 78.0, lw, 54.0, 10.0, Color([20, 21, 26, (240.0 * a) as u8]));
        p.text_box(MEDIUM, 28.0, 54.0, lx + 18.0, y - 78.0, &label, alpha(WHITE, a), lw);
        p.rect(hx - 1.5, y - 6.0, 3.0, BAR_H + 12.0, alpha(WHITE, a));
    }
}

/// The time under its place on the bar, going along with it, and at the
/// right end what is left. While a seek is held it stays where the film is:
/// the large time tells where the seek is.
fn draw_times(p: &mut Painter, pl: &Player, view: (f32, f32), t: f64, a: f32, down: f32) {
    let d = pl.duration;
    if d <= 0.0 {
        return;
    }
    let t = pl.hold.map_or(t, |h| h.from);
    let (x, w, y) = (LEFT, view.0 - 2.0 * LEFT, TIME_Y + down);
    let text = even_digits(&clock(t));
    let tw = p.measure(MEDIUM, 28.0, &text);
    let mid = p.motion.to(Key("player", 9, 0), x + w * (t / d).clamp(0.0, 1.0) as f32, SCROLL);
    let at = (mid - tw / 2.0).clamp(x, x + w - tw);
    look::text_over(p, MEDIUM, 28.0, 36.0, at, y, &text, alpha(WHITE, a), tw + 4.0);
    let left = even_digits(&format!("−{}", clock((d - t).max(0.0))));
    let lw = p.measure(MEDIUM, 28.0, &left);
    // It gives way when the time comes near.
    let gap = x + w - lw - at - tw;
    let c = alpha(theme::TEXT_BODY, a * ((gap - 20.0) / 40.0).clamp(0.0, 1.0));
    look::text_over(p, MEDIUM, 28.0, 36.0, x + w - lw, y, &left, c, lw + 4.0);
}

/// While a seek is held (and a moment after): the time, large, above the
/// bar, where it does not run away with the knob.
fn draw_seek_time(p: &mut Painter, pl: &Player, view: (f32, f32), v: f32) {
    let (at, speed) = match (pl.hold, pl.seek_note) {
        (Some(h), _) => (h.target, h.speed),
        (None, Some((_, to, _))) => (to, 0.0),
        _ => return,
    };
    let text = even_digits(&clock(crate::player::readable_time(at, speed)));
    let w = p.measure(MEDIUM, 92.0, &text);
    // It comes in a little smaller; its letters keep their size.
    let grow = p.motion.from(Key("player", 7, 0), 0.92, 1.0, FOCUS);
    let (cx, y) = (view.0 / 2.0, 724.0);
    let centre = (p.px(cx), p.px(y + 52.0));
    p.gfx.zoom(Some((grow, centre.0, centre.1)));
    for (dy, k) in [(4.0, 0.30), (2.0, 0.40)] {
        let c = Color([0, 0, 0, (255.0 * k * v) as u8]);
        p.text_box(MEDIUM, 92.0, 104.0, cx - w / 2.0, y + dy, &text, c, w + 10.0);
    }
    p.text_box(MEDIUM, 92.0, 104.0, cx - w / 2.0, y, &text, alpha(WHITE, v), w + 10.0);
    p.gfx.zoom(None);
}

/// `beside`: the left edge of a list they make room for, and how far it is
/// in.
fn draw_cues(p: &mut Painter, pl: &Player, view: (f32, f32), raised: f32, from: f32, beside: Option<(f32, f32)>) {
    let lines = crate::player::cue_lines(pl, p.now);
    if lines.is_empty() {
        return;
    }
    let size = [40.0, 50.0, 62.0][pl.subtitle_size.min(2)];
    let line_h = (size * 1.3f32).round();
    // Above whatever stands at the bottom.
    let bottom = mix(view.1 - 64.0, from + 62.0, raised);
    let (room, list) = beside.unwrap_or((view.0, 0.0));
    let max_w = if room < view.0 { room - 2.0 * LEFT } else { view.0 * 0.8 };
    let mut wrapped: Vec<String> = Vec::new();
    for l in &lines {
        wrapped.extend(p.lines(MEDIUM, size, l, max_w, 3));
    }
    let mut y = bottom - wrapped.len() as f32 * line_h;
    for line in &wrapped {
        let w = p.measure(MEDIUM, size, line);
        let x = (mix(view.0, room, list) - w) / 2.0;
        if pl.subtitle_background {
            p.round_rect(x - 16.0, y, w + 32.0, line_h, 8.0, Color([0, 0, 0, 166]));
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

// ---------- A panel's list ----------

/// One line of a list.
struct Choice {
    title: String,
    /// More about it, at the right; the value of one that turns.
    under: String,
    current: bool,
    /// Left and right change its value (the subtitles' size and ground).
    turns: bool,
}

/// A panel's lines and where they stand.
struct List {
    panel: Panel,
    choices: Vec<Choice>,
    shape: Lines,
    /// Rows in sight at a time.
    seen: usize,
    column: f32,
    rect: [f32; 4],
}

/// Room for the sign of the choice in use, at the left of every line.
const SIGN: f32 = 58.0;

fn list(p: &mut Painter, pl: &Player, panel: Panel, view: (f32, f32)) -> List {
    let choices = choices(p, pl, panel);
    let (lines, turns) = pl.lines(panel);
    let shape = Lines::of(lines);
    let seen = shape.rows.min(ROWS - turns);
    let line = |p: &mut Painter, c: &Choice| {
        let under = p.measure(REGULAR, 25.0, &c.under);
        let more = if c.turns { 30.0 + 96.0 } else { 36.0 };
        SIGN + p.measure(MEDIUM, 29.0, &c.title) + if under > 0.0 { under + more } else { 0.0 } + 22.0
    };
    let widest = choices.iter().map(|c| line(p, c)).fold(0.0, f32::max);
    let column = widest.clamp(460.0, if shape.columns() > 1 { 720.0 } else { 900.0 }).ceil();
    let w = column * shape.columns() as f32 + LIST_PAD * (shape.columns() + 1) as f32;
    let below = if turns > 0 { turns as f32 * LINE_H + 25.0 } else { 0.0 };
    let h = LIST_HEAD + seen as f32 * LINE_H + below + LIST_PAD - 4.0;
    List { panel, choices, shape, seen, column, rect: [view.0 - LEFT - w, view.1 - LIST_BOTTOM - h, w, h] }
}

/// The panel's name in the app's words.
fn panel_name(pl: &Player, panel: Panel, lang: crate::i18n::Lang) -> &'static str {
    match panel {
        Panel::Quality => tr(lang, "qualityShort"),
        Panel::Audio => tr(lang, "audio"),
        Panel::Subtitles => tr(lang, "subtitles"),
        _ if pl.versions() => tr(lang, "videoVersions"),
        _ => tr(lang, "episodes"),
    }
}

/// A list comes up from the buttons' corner; `v` of the way in.
fn draw_list(p: &mut Painter, pl: &Player, l: &List, v: f32, live: bool) {
    let a = v.clamp(0.0, 1.0);
    let base = p.gfx.alpha;
    p.gfx.alpha = base * a;
    let [x, y, w, h] = [l.rect[0], l.rect[1] + 48.0 * (1.0 - v), l.rect[2], l.rect[3]];
    p.round_rect(x - 1.0, y - 1.0, w + 2.0, h + 2.0, 21.0, Color([255, 255, 255, 30]));
    p.round_rect(x, y, w, h, 20.0, theme::SURFACE);
    if live {
        hit([x, y, w, h], Hit::List);
    }
    let focus = pl.cursor(l.panel);
    let count = l.shape.count;
    // Its key, its name, and which of how many.
    let inner = x + LIST_PAD + 16.0;
    look::key(p, inner, y + LIST_HEAD / 2.0, dots(l.panel), 1.0);
    let title = panel_name(pl, l.panel, p.lang);
    p.text_box(REGULAR, 36.0, LIST_HEAD, inner + look::KEY_W + 18.0, y, title, WHITE, w - 260.0);
    if count > 8 && focus < count {
        let place = [("n", &*(focus + 1).to_string()), ("total", &*count.to_string())];
        let text = even_digits(&tr_with(p.lang, "positionOf", &place));
        let tw = p.measure(REGULAR, 27.0, &text);
        p.text_box(REGULAR, 27.0, LIST_HEAD, x + w - LIST_PAD - 20.0 - tw, y, &text, theme::TEXT_2, tw + 4.0);
    }
    if live {
        hit([x, y, w, LIST_HEAD], Hit::Hint(l.panel));
    }
    // The rows glide when the focus leaves those in sight.
    let row = l.shape.place(focus.min(count.saturating_sub(1))).0;
    let last = l.shape.rows - l.seen;
    let edge = usize::from(l.seen > 4);
    let mut first = pl.first_row.get();
    if pl.follow != Follow::Pointer {
        first = first.min(row.saturating_sub(edge)).max((row + 1 + edge).saturating_sub(l.seen));
    }
    let first = first.min(last);
    pl.first_row.set(first);
    let key = Key("list", dots(l.panel) as u64, 0);
    if live && v < 0.2 {
        p.motion.put(key, first as f32, SCROLL);
    }
    let scroll = p.motion.to(key, first as f32, SCROLL);
    let top = y + LIST_HEAD;
    if last > 0 {
        p.clip(x, top - 8.0, w, l.seen as f32 * LINE_H + 12.0);
    }
    let mut frame = None;
    for (i, c) in l.choices.iter().enumerate().take(count) {
        let (row, column) = l.shape.place(i);
        let ly = top + (row as f32 - scroll) * LINE_H;
        if ly < top - LINE_H || ly > top + l.seen as f32 * LINE_H {
            continue;
        }
        let rect = [x + LIST_PAD + column as f32 * (l.column + LIST_PAD), ly, l.column, LINE_H - 4.0];
        let on = live && i == focus;
        frame = frame.or(draw_line(p, c, look::name_of("choice", dots(l.panel) as u64, i as u64), rect, on));
        if live && row >= first && row < first + l.seen {
            hit(rect, Hit::Item(i));
        }
    }
    if last > 0 {
        p.unclip();
    }
    // What turns stands below, across the whole list.
    let below = top + l.seen as f32 * LINE_H + 23.0;
    for (n, c) in l.choices.iter().skip(count).enumerate() {
        if n == 0 {
            p.rect(x + LIST_PAD + 16.0, below - 14.0, w - 2.0 * (LIST_PAD + 16.0), 2.0, Color([255, 255, 255, 30]));
        }
        let i = count + n;
        let rect = [x + LIST_PAD, below + n as f32 * LINE_H, w - 2.0 * LIST_PAD, LINE_H - 4.0];
        let on = live && i == focus;
        frame = frame.or(draw_line(p, c, look::name_of("choice", dots(l.panel) as u64, i as u64), rect, on));
        if live {
            hit(rect, Hit::Item(i));
        }
    }
    if let Some((id, rect)) = frame {
        look::focus_button(p, id, rect, theme::BUTTON_RADIUS);
    }
    p.gfx.alpha = base;
}

/// A line of a list; gives its box if it has the focus.
fn draw_line(p: &mut Painter, c: &Choice, id: u64, rect: [f32; 4], focused: bool) -> Option<(u64, [f32; 4])> {
    let held = look::held(p, id, focused).clamp(0.0, 1.0);
    let press = if focused { p.pressed * 2.0 } else { 0.0 };
    let [x, y, w, h] = rect;
    let body = [x + press, y + press, w - 2.0 * press, h - 2.0 * press];
    if held > 0.004 {
        p.round_rect(body[0], body[1], body[2], body[3], theme::BUTTON_RADIUS, alpha(theme::RAISED_HI, held));
    }
    if c.current {
        p.icon(Icon::Check, x + 14.0, y + (h - 32.0) / 2.0, 32.0, theme::POSITIVE);
    }
    let soft = look::blend(theme::TEXT_2, WHITE, held);
    let mut right = x + w - 22.0;
    if c.turns {
        // The value between the arrows that change it.
        p.icon(Icon::ChevronRight, right - 22.0, y + (h - 26.0) / 2.0, 26.0, soft);
        right -= 22.0 + 10.0;
        let tw = p.measure(MEDIUM, 27.0, &c.under);
        p.text_box(MEDIUM, 27.0, h, right - tw, y, &c.under, WHITE, tw + 4.0);
        right -= tw + 10.0 + 24.0;
        p.icon(Icon::ChevronLeft, right, y + (h - 26.0) / 2.0, 26.0, soft);
        right -= 20.0;
    } else if !c.under.is_empty() {
        let tw = p.measure(REGULAR, 25.0, &c.under).min(w * 0.45);
        p.text_box(REGULAR, 25.0, h, right - tw, y, &c.under, soft, tw + 4.0);
        right -= tw + 24.0;
    }
    p.text_box(MEDIUM, 29.0, h, x + SIGN, y, &c.title, WHITE, right - x - SIGN);
    focused.then_some((id, body))
}

/// The row of episodes: its name, the season, and the key that closes it at
/// the left; the frames.
fn draw_episodes_row(p: &mut Painter, pl: &Player, view: (f32, f32), v: f32, live: bool) {
    let a = v.clamp(0.0, 1.0);
    let lang = p.lang;
    let (y, h) = (EPISODES_Y, EPISODE_H);
    let down = 40.0 * (1.0 - v);
    let season = (pl.list.len() > 1).then(|| pl.list.get(pl.episodes_focus.0)).flatten();
    let block = 42.0 + 12.0 + 30.0 + if season.is_some() { 46.0 } else { 0.0 };
    let mut ty = y + (h - block) / 2.0 + down;
    look::text_over(p, MEDIUM, 34.0, 42.0, LEFT, ty, tr(lang, "episodes"), alpha(WHITE, a), STRIP_X - LEFT - 10.0);
    ty += 52.0;
    if let Some(s) = season {
        let text = crate::i18n::season_name(s.number, lang);
        let w = p.text_box(REGULAR, 28.0, 36.0, LEFT, ty, &text, alpha(WHITE, a), 180.0);
        let c = alpha(theme::TEXT_2, a);
        p.icon(Icon::ChevronUp, LEFT + w + 8.0, ty - 3.0, 22.0, c);
        p.icon(Icon::ChevronDown, LEFT + w + 8.0, ty + 17.0, 22.0, c);
        ty += 46.0;
    }
    look::key(p, LEFT, ty + 15.0, dots(Panel::Episodes), a);
    p.text_box(REGULAR, 24.0, 30.0, LEFT + 52.0, ty, tr(lang, "closes"), alpha(theme::TEXT_2, a), 160.0);
    if live {
        hit([LEFT - 20.0, y, STRIP_X - LEFT, h], Hit::Hint(Panel::Episodes));
    }
    draw_episodes(p, pl, view, a, down, live);
}

/// What a panel offers.
fn choices(p: &Painter, pl: &Player, panel: Panel) -> Vec<Choice> {
    let lang = p.lang;
    let pb = &pl.playback;
    let line = |title: String, under: String, current: bool| Choice { title, under, current, turns: false };
    match panel {
        Panel::Quality => {
            let of = |q: &&str| {
                let (name, under) = look::stream_quality(q, lang);
                line(name, under, Some(*q) == pb.quality.as_deref())
            };
            pb.qualities.iter().map(of).collect()
        }
        Panel::Audio => {
            let of = |(i, a)| {
                let (name, under) = voice_name(a, lang);
                line(name, under, i == pl.shown_audio())
            };
            pb.audios.iter().enumerate().map(of).collect()
        }
        Panel::Subtitles => {
            let mut out = vec![line(tr(lang, "subtitlesOff").to_owned(), String::new(), pl.shown_subtitle().is_none())];
            out.extend(pb.subtitles.iter().enumerate().map(|(i, s)| {
                let current = pl.shown_subtitle() == Some(i);
                let under = if current && pl.cues_loading { tr(lang, "loading").to_owned() } else { String::new() };
                line(details::subtitle_name(s), under, current)
            }));
            let turn = |name: &'static str, value: &'static str| Choice {
                title: tr(lang, name).to_owned(),
                under: tr(lang, value).to_owned(),
                current: false,
                turns: true,
            };
            let sizes = ["subtitleSmall", "subtitleMedium", "subtitleLarge"];
            out.push(turn("subtitleSize", sizes[pl.subtitle_size.min(2)]));
            out.push(turn("subtitleBackground", if pl.subtitle_background { "on" } else { "off" }));
            out
        }
        _ => {
            let current = (pb.season.unwrap_or(0), pb.video);
            let Some(s) = pl.list.get(pl.episodes_focus.0) else { return Vec::new() };
            let of = |e: &crate::player::ListEntry| {
                let name = match e.title.trim() {
                    "" => format!("{} {}", tr(lang, "videoVersion"), e.number),
                    t => t.to_owned(),
                };
                let long = if e.duration > 0 { look::duration(e.duration / 60, lang) } else { String::new() };
                line(name, long, (s.number, e.number) == current)
            };
            s.entries.iter().map(of).collect()
        }
    }
}

/// The season's episodes: a frame each, its number and name under it.
fn draw_episodes(p: &mut Painter, pl: &Player, view: (f32, f32), a: f32, down: f32, live: bool) {
    let (fs, fe) = pl.episodes_focus;
    let Some(season) = pl.list.get(fs) else { return };
    let step = EPISODE_W + 22.0;
    let room = view.0 - STRIP_X - LEFT;
    let last = (season.entries.len() as f32 * step - 22.0 - room).max(0.0);
    let (at, left) = (pl.strip.get(), fe as f32 * step);
    let to = match pl.follow {
        Follow::Place => left - 2.0 * step,
        Follow::Pointer => at,
        Follow::Sight => at.min(left).max(left + EPISODE_W - room),
    };
    let to = to.clamp(0.0, last);
    pl.strip.set(to);
    let key = Key("strip", 4, 0);
    // Another season starts at its own place, a row that opens is there.
    if p.stage.season != (0, fs) {
        p.stage.season = (0, fs);
        p.motion.put(key, to + 60.0, SCROLL);
    } else if live && a < 0.2 {
        p.motion.put(key, to, SCROLL);
    }
    let scroll = p.motion.to(key, to, SCROLL);
    let frames = pl.details.as_ref().and_then(|d| d.seasons.iter().find(|s| s.number == season.number));
    let wide = pl.details.as_ref().map_or("", |d| d.wide.as_str());
    let current = (pl.playback.season.unwrap_or(0), pl.playback.video);
    for (i, e) in season.entries.iter().enumerate() {
        let x = STRIP_X + i as f32 * step - scroll;
        let edge = ((x + 60.0 - 250.0) / 90.0).clamp(0.0, 1.0);
        if x > view.0 || edge <= 0.0 {
            continue;
        }
        let come = p.motion.from(Key("opt", 4 + fs as u64 * 16, i as u64), 0.0, 1.0, LAYER);
        let shown = a * edge * come.clamp(0.0, 1.0);
        let y = EPISODES_Y + down + 40.0 * (1.0 - come);
        let own =
            frames.and_then(|s| s.episodes.iter().find(|v| v.number == e.number)).map_or("", |v| v.thumbnail.trim());
        let on = live && i == fe;
        let id = look::name_of("player-episode", fs as u64, i as u64);
        let share = (e.duration > 0 && e.time > 0.0 && !e.watched).then(|| (e.time / e.duration as f64) as f32);
        let url = if own.is_empty() { wide } else { own };
        let frame = Frame { url, own: !own.is_empty(), number: e.number, watched: e.watched, tick: true, share };
        look::draw_frame(p, &frame, id, [x, y, EPISODE_W, EPISODE_H], on, shown);
        let playing = (season.number, e.number) == current;
        let text = match e.title.trim() {
            "" => format!("{} {}", tr(p.lang, "episode"), e.number),
            t => format!("{}. {t}", e.number),
        };
        let color = if on {
            WHITE
        } else if playing {
            theme::POSITIVE
        } else {
            Color::rgb(0xd2d2d9)
        };
        p.text_box(MEDIUM, 26.0, 34.0, x, y + EPISODE_H + 14.0, &text, alpha(color, shown), EPISODE_W);
        if live {
            hit([x, y, EPISODE_W, EPISODE_H + 48.0], Hit::Item(i));
        }
    }
}

// ---------- Pause, continue, next, errors ----------

/// Paused for a while: the picture stays open, below it the time and what
/// the episode is about.
fn draw_rest(p: &mut Painter, pl: &Player, view: (f32, f32), v: f32) {
    let a = v.clamp(0.0, 1.0);
    let lang = p.lang;
    let y = 884.0 + 40.0 * (1.0 - v);
    p.round_rect(LEFT, y, 84.0, 84.0, 42.0, alpha(WHITE, a));
    p.icon(Icon::Play, LEFT + 20.0, y + 20.0, 44.0, alpha(theme::ON_WHITE, a));
    let x = LEFT + 112.0;
    p.text_box(REGULAR, 40.0, 48.0, x, y - 3.0, tr(lang, "paused"), alpha(WHITE, a), 700.0);
    let t = pl.time(p.now);
    let w = p.text_box(BOLD, 30.0, 40.0, x, y + 47.0, &clock(t), alpha(WHITE, a), 300.0);
    if pl.duration > 0.0 {
        let left = ((pl.duration - t).max(0.0) / 60.0).ceil().max(1.0) as u32;
        let (total, left) = (clock(pl.duration), look::duration(left, lang));
        let rest = tr_with(lang, "ofTimeLeft", &[("total", &total), ("left", &left)]);
        p.text_box(REGULAR, 30.0, 40.0, x + w + 10.0, y + 47.0, &rest, alpha(theme::TEXT_BODY, a), 700.0);
    }
    let (px, pw) = (1090.0, view.0 - LEFT - 1090.0);
    let lines = p.lines(REGULAR, 28.0, &pl.plot, pw, 3);
    for (i, line) in lines.iter().enumerate() {
        let c = alpha(theme::TEXT_BODY, a);
        p.text_box(REGULAR, 28.0, 40.0, px, y - 2.0 + i as f32 * 40.0, line, c, pw + 10.0);
    }
}

/// Two buttons side by side; the pointer reaches them as `to_hit` says.
#[allow(clippy::too_many_arguments)]
fn two_buttons(
    p: &mut Painter,
    x: f32,
    y: f32,
    texts: [(&str, Option<Icon>, Kind); 2],
    focus: usize,
    a: f32,
    to_hit: fn(usize) -> Hit,
) {
    let mut x = x;
    for (i, (text, icon, kind)) in texts.into_iter().enumerate() {
        let mut label = Label::new(text);
        label.icon = icon;
        let rect = [x, y, label.width(p), 84.0];
        look::button(p, name("prompt", i), rect, &label, kind, focus == i, false, a);
        hit(rect, to_hit(i));
        x += rect[2] + 24.0;
    }
}

/// How wide the two would be.
fn two_widths(p: &mut Painter, texts: &[(&str, Option<Icon>, Kind); 2]) -> f32 {
    let one = |p: &mut Painter, t: &(&str, Option<Icon>, Kind)| Label { icon: t.1, ..Label::new(t.0) }.width(p);
    one(p, &texts[0]) + 24.0 + one(p, &texts[1])
}

/// An episode left on the way: go on, or from the start.
fn draw_resume(p: &mut Painter, pl: &Player, focus: usize, v: f32) {
    let lang = p.lang;
    let at = clock(pl.playback.start as f64);
    let go_on = tr_with(lang, "continueFrom", &[("time", &at)]);
    let texts = [(go_on.as_str(), Some(Icon::Play), Kind::Main), (tr(lang, "fromStart"), None, Kind::Plain)];
    two_buttons(p, LEFT, 920.0 + 40.0 * (1.0 - v), texts, focus, v.clamp(0.0, 1.0), Hit::Resume);
}

/// The next episode: its frame, how soon it starts, and two buttons.
fn draw_next(p: &mut Painter, pl: &Player, at: f64, focus: usize, view: (f32, f32), v: f32) {
    let a = v.clamp(0.0, 1.0);
    let lang = p.lang;
    let y = 874.0 + 40.0 * (1.0 - v);
    let gone = ((p.now - at) / crate::player::NEXT_COUNTDOWN).clamp(0.0, 1.0) as f32;
    let left = (crate::player::NEXT_COUNTDOWN - (p.now - at)).ceil().max(0.0) as u32;
    let Some((s, e)) = pl.next else { return };
    let video = pl.details.as_ref().and_then(|d| {
        let season = d.seasons.iter().find(|x| x.number == s)?;
        season.episodes.iter().find(|x| x.number == e)
    });
    let own = video.map_or("", |v| v.thumbnail.trim());
    let url = if own.is_empty() { pl.details.as_ref().map_or("", |d| d.wide.as_str()) } else { own };
    let frame = Frame { url, own: !own.is_empty(), number: e, watched: false, tick: false, share: None };
    let (w, h) = (260.0, 146.0);
    look::draw_frame(p, &frame, name("next-frame", 0), [LEFT, y, w, h], false, a);
    // The countdown runs along its lower edge.
    let px = [LEFT, y, w, h].map(|v| v * p.s);
    let r = theme::POSTER_RADIUS * p.s;
    let (top, bar) = (px[1] + px[3] - 8.0 * p.s, 8.0 * p.s);
    p.gfx.box_within(px[0], top, px[2], bar, px, r, Color([255, 255, 255, (77.0 * a) as u8]));
    p.gfx.box_within(px[0], top, px[2] * gone, bar, px, r, alpha(WHITE, a));
    let texts = [(tr(lang, "watchNow"), Some(Icon::Play), Kind::Main), (tr(lang, "watchCredits"), None, Kind::Plain)];
    let right = view.0 - LEFT - two_widths(p, &texts);
    two_buttons(p, right, y + 31.0, texts, focus, a, Hit::Next);
    let x = LEFT + w + 36.0;
    let when = even_digits(&tr_with(lang, "nextIn", &[("n", &left.to_string())]));
    p.text_box(REGULAR, 28.0, 38.0, x, y + 26.0, &when, alpha(theme::TEXT_BODY, a), right - x - 20.0);
    let title = match video.map_or("", |v| v.title.trim()) {
        "" => crate::i18n::episode_place(s, e, lang),
        t => format!("{e}. {t}"),
    };
    p.text_box(REGULAR, 44.0, 54.0, x, y + 66.0, &title, alpha(WHITE, a), right - x - 20.0);
}

/// A voice's name in a line over the film is no longer than this.
const VOICE_W: f32 = 720.0;

/// What a line over the film says: of another server that gives it, or of a
/// voice or a quality that is on its way or did not come.
fn note_text(p: &mut Painter, pl: &Player, note: &Note) -> String {
    let lang = p.lang;
    let quality = |c: &Variant| look::stream_quality(c.quality.as_deref().unwrap_or(""), lang).0;
    let (keys, c, was) = match note {
        Note::Moved { from, to } => return tr_with(lang, "serverChanged", &[("a", from), ("b", to)]),
        Note::Coming(c, was) => (["voiceComing", "qualityComing"], c, was),
        Note::Kept(c, was) => (["voiceKept", "qualityKept"], c, was),
    };
    if c.audio == was.audio {
        return tr_with(lang, keys[1], &[("a", &quality(c)), ("b", &quality(was))]);
    }
    let voice = pl.playback.audios.get(c.audio).map_or(String::new(), |a| details::audio_name(a, false));
    let voice = p.fit(REGULAR, 28.0, &voice, VOICE_W);
    tr_with(lang, keys[0], &[("a", &voice)])
}

/// Under the title, out of the way of the subtitles and of the bar.
fn draw_note(p: &mut Painter, pl: &Player, note: &Note, v: f32) {
    let text = note_text(p, pl, note);
    let lined = episode_line(pl, p.lang).is_some() || pl.version.is_some();
    let w = p.measure(REGULAR, 28.0, &text) + 56.0;
    let y = if lined { 172.0 } else { 140.0 };
    p.round_rect(LEFT, y, w, 68.0, 14.0, Color([30, 31, 38, (246.0 * v) as u8]));
    p.text_box(REGULAR, 28.0, 68.0, LEFT + 28.0, y, &text, alpha(WHITE, v), w);
}

fn draw_info(p: &mut Painter, pl: &Player) {
    let lang = p.lang;
    let mut lines = vec![tr(lang, "streamInfo").to_owned()];
    if let Some(v) = &pl.video_info {
        let hdr = if v.hdr.is_empty() || v.hdr.eq_ignore_ascii_case("none") {
            "SDR".to_owned()
        } else {
            v.hdr.to_uppercase()
        };
        let codec = v.codec.replace("video/x-", "").to_uppercase();
        lines.push(format!("{}×{}, {codec}, {hdr}, {:.0} fps", v.width, v.height, v.fps));
    }
    lines.push(format!(
        "{}, {}, {}",
        crate::player::stream_kind(&pl.playback.url),
        pl.playback.quality.as_deref().unwrap_or("—"),
        tr_with(lang, "bufferAhead", &[("n", &format!("{:.0}", pl.buffered))])
    ));
    if !pl.playback.audios.is_empty() {
        lines.push(format!("{}: {} / {}", tr(lang, "audio"), pl.shown_audio() + 1, pl.playback.audios.len()));
    }
    let w = lines.iter().map(|l| p.measure(REGULAR, 24.0, l)).fold(0.0f32, f32::max) + 56.0;
    let (x, y) = (LEFT, 190.0);
    p.round_rect(x, y, w, lines.len() as f32 * 36.0 + 36.0, 14.0, Color([10, 11, 15, 210]));
    for (i, l) in lines.iter().enumerate() {
        let (font, c) = if i == 0 { (MEDIUM, WHITE) } else { (REGULAR, theme::TEXT_BODY) };
        p.text_box(font, 24.0, 36.0, x + 28.0, y + 18.0 + i as f32 * 36.0, l, c, w - 40.0);
    }
}

/// What happened and what can be done, without the stream's address.
fn draw_error(p: &mut Painter, pl: &Player, problem: Problem, view: (f32, f32)) {
    let lang = p.lang;
    draw_behind(p, pl, view, 0.12, 1.0);
    let refused;
    let reason = match problem {
        Problem::NoConnection => crate::browse_ui::trouble(p, "noConnection", "noConnection").0,
        Problem::Unplayable => tr(lang, "problemUnplayable"),
        Problem::NoStream => tr(lang, "problemNoStream"),
        Problem::Channel => tr(lang, "problemChannel"),
        Problem::Silent => tr(lang, "problemSilent"),
        Problem::Refused(Some(status)) => {
            refused = tr_with(lang, "problemRefused", &[("n", &status.to_string())]);
            &refused
        }
        Problem::Refused(None) => tr(lang, "problemRefusedPlain"),
        Problem::Unpaid => tr(lang, "problemUnpaid"),
    };
    let hint = match problem {
        Problem::Refused(_) if pl.tried_all_servers() => Some("problemRefusedAll"),
        Problem::Silent if pl.tried_all_servers() => Some("problemSilentAll"),
        Problem::Refused(Some(403)) => Some("problemRefusedWhy"),
        Problem::Refused(_) => Some("problemRefusedLater"),
        Problem::Silent => Some("problemSilentWhy"),
        Problem::Unpaid => Some("problemUnpaidWhy"),
        Problem::NoConnection if p.blocked => Some("blockedWhy"),
        _ if pl.encrypted_on_an_old_tv(problem) => Some("problemSsl"),
        _ => None,
    };
    let mut hint = hint.map(|key| tr(lang, key).to_owned()).unwrap_or_default();
    if matches!(problem, Problem::Refused(_) | Problem::Silent) {
        // What a VPN's list of sites may lack.
        let domains = pl.video_domains().join(", ");
        if !domains.is_empty() {
            hint = format!("{hint} {}", tr_with(lang, "problemDomains", &[("a", &domains)]));
        }
        if let Some(devices) = pl.crowded() {
            hint = format!("{hint} {}", tr_with(lang, "problemDevices", &[("n", &devices.to_string())]));
        }
    }
    let x = theme::LEFT;
    p.text_box(REGULAR, 34.0, 44.0, x, 316.0, shown_title(pl, lang), theme::TEXT_2, 1500.0);
    p.text_box(REGULAR, 56.0, 68.0, x, 370.0, tr(lang, "playFailed"), WHITE, 1600.0);
    p.text_box(REGULAR, 28.0, 42.0, x, 456.0, reason, theme::TEXT_BODY, 1500.0);
    let mut bx = x;
    for (i, a) in pl.error_actions(problem).iter().enumerate() {
        let text = match a {
            ErrorAction::Retry => tr(lang, "retry"),
            ErrorAction::Quality => tr(lang, "otherQuality"),
            ErrorAction::Back => tr(lang, "back"),
        };
        let label = Label::new(text);
        let rect = [bx, 540.0, label.width(p), 84.0];
        look::button(p, name("error", i), rect, &label, Kind::Plain, pl.error_focus == i, false, 1.0);
        hit(rect, Hit::Error(i));
        bx += rect[2] + 24.0;
    }
    for (i, line) in p.lines(REGULAR, 26.0, &hint, 1180.0, 6).iter().enumerate() {
        p.text_box(REGULAR, 26.0, 38.0, x, 672.0 + i as f32 * 38.0, line, theme::TEXT_2, 1300.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_maps_the_pointer_to_a_share() {
        let view = (1920.0, 1080.0);
        assert_eq!(bar_share(LEFT, view), 0.0);
        assert_eq!(bar_share(1920.0 - LEFT, view), 1.0);
        assert!((bar_share(960.0, view) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_line_about_a_voice_with_a_long_name_fits_the_screen() {
        use crate::i18n::Lang;
        let mut text = crate::text::Text::new(&crate::fonts::ALL).unwrap();
        let style = crate::text::Style { font: REGULAR, px: 28.0 };
        for lang in Lang::ALL {
            for key in ["voiceComing", "voiceKept"] {
                let w = text.measure(style, &tr_with(lang, key, &[("a", "")])) + VOICE_W + 56.0;
                assert!(w <= 1920.0 - 2.0 * LEFT, "{key} in {lang:?}: {w}");
            }
        }
    }
}
