//! Drawing of a title's card, of its full information and of its episodes
//! (src/item.rs, src/seasons.rs). The three are one place: the film's frame
//! fills the screen, what is written stands in its lower third; «More» and
//! «All episodes» let the frame go, the title travels to the top and the
//! rest comes in below it. Each frame records where its focusable parts
//! are, for the pointer.

use crate::browse::{CARD_STEP, ROW_CARD};
use crate::browse_ui::{self, Backdrop, Painter, PanelRow};
use crate::details::{self, ContinueAction, Video};
use crate::gfx::Color;
use crate::i18n::{self, Counted, Lang, tr, tr_with};
use crate::icons::Icon;
use crate::images::{ImageKey, Source};
use crate::item::{Focus, Hit, ItemPage};
use crate::light::{Kind as Lamp, POSTER_FRAME};
use crate::look::{self, CardDraw, Frame, Kind, Label, alpha};
use crate::motion::{FADE, Key, LAYER, SCROLL, mix};
use crate::people::{From, Photo};
use crate::seasons::{self, SeasonsPage};
use crate::stage::{self, KeptPanel, Place};
use crate::text::{MEDIUM, REGULAR};
use crate::theme;

const LEFT: f32 = theme::LEFT;
const WHITE: Color = theme::TEXT;

// The card, as the owner drew it on 22 Dec 2026: the title, the facts and
// the buttons at the left, the plot at the right down to the screen's edge,
// at the bottom the sign of what Down leads to.
const TITLE: (f32, f32) = (56.0, 66.0);
const BUTTONS_Y: f32 = 886.0;
const BUTTON_H: f32 = 80.0;
const FACTS_MID: f32 = 836.0;
const TITLE_Y: f32 = FACTS_MID - 28.0 - TITLE.1;
/// The plot: its place, its width, its lines.
const PLOT: [f32; 3] = [1176.0, 782.0, 654.0];
const PLOT_LINE: f32 = 38.0;
const PLOT_LINES: usize = 7;
/// What stands at the left of the plot.
const SIDE_W: f32 = PLOT[0] - LEFT - 36.0;
const BELOW_Y: f32 = 988.0;
/// The dark under the text: from this height down.
const SHADE_Y: f32 = 610.0;
const SHADE: [(f32, f32); 6] = [(0.0, 0.0), (0.14, 0.12), (0.29, 0.45), (0.43, 0.76), (0.58, 0.90), (1.0, 0.95)];

/// The title of the pages that open over the card.
const TOP_TITLE: (f32, f32) = (48.0, 58.0);
const TOP_TITLE_Y: f32 = 56.0;
/// The parts of a card come in one after another, this far apart.
const FIRST_PART: f64 = 0.06;
const NEXT_PART: f64 = 0.045;

// The full information.
const TEXT_Y: f32 = 158.0;
const PLOT_W: f32 = 860.0;
/// The facts at the right: their names, then what they are.
const FACTS_X: f32 = 1108.0;
const FACT_X: f32 = 1280.0;
const FACT_LINE: f32 = 38.0;
/// The people, in one row above the similar titles: what they did, a round
/// portrait, the name in two lines.
const PEOPLE_Y: f32 = 440.0;
const PEOPLE_H: f32 = 302.0;
const FACE: f32 = 144.0;
const FACE_Y: f32 = 50.0;
const PERSON_W: f32 = 178.0;
const PERSON_STEP: f32 = 188.0;
/// How many of them, and of the similar titles, are in sight at first.
const PEOPLE_AHEAD: usize = 10;
const SIMILAR_AHEAD: usize = 7;
/// The genres at the end of the page.
const GENRE_H: f32 = 56.0;

/// The picture for the whole screen.
fn frame_of(page: &ItemPage, view: (f32, f32), s: f32) -> Option<stage::Picture> {
    stage::wide(page.wide(), (view.0 * s).round() as u32, (view.1 * s).round() as u32)
}

/// The key and the source of a card's wide picture, to load it ahead.
pub fn wide_picture(url: &str, view: (f32, f32), s: f32) -> Option<stage::Picture> {
    stage::wide(url, (view.0 * s).round() as u32, (view.1 * s).round() as u32)
}

/// The largest poster known of a title.
fn poster_of(page: &ItemPage) -> &str {
    let d = page.details.as_ref();
    let big = d.map_or("", |d| if d.big.is_empty() { d.medium.as_str() } else { d.big.as_str() });
    if big.is_empty() { page.item().map_or("", |i| i.poster.as_str()) } else { big }
}

/// What stands behind a card; `open`: its episodes or the full information
/// cover it.
pub fn backdrop(p: &mut Painter, page: &ItemPage, open: bool, view: (f32, f32)) -> Backdrop {
    let wide = frame_of(page, view, p.s);
    let light = match &wide {
        Some(_) => stage::light_of(page.wide(), Lamp::Deep),
        None => stage::light_of(poster_of(page), if open { Lamp::Deep } else { Lamp::Poster }),
    };
    let place = Place {
        rect: Some([0.0, 0.0, view.0, view.1]),
        soft: 0.0,
        alpha: if wide.is_some() && !open { 1.0 } else { 0.0 },
    };
    Backdrop { light, wide, place, ..Backdrop::default() }
}

/// The parts of the title's line, from how far it is on its way up.
struct Way {
    /// 0: the card; 1: the title is at the top, a page is open under it.
    up: f32,
    /// How visible the card's own parts still are.
    rest: f32,
}

/// Draws a card with what is open over it. `live`: it has the focus.
pub fn draw(p: &mut Painter, page: &ItemPage, episodes: Option<(&SeasonsPage, bool)>, live: bool, view: (f32, f32)) {
    let id = page.serial;
    page.hits.borrow_mut().clear();
    let on = |v: bool| if v { 1.0 } else { 0.0 };
    let more = p.motion.to(Key("card", id, 0), on(page.expanded), LAYER);
    let listed = p.motion.to(Key("card", id, 1), on(episodes.is_some_and(|e| e.1)), LAYER);
    let up = more.max(listed);
    let way = Way { up, rest: (1.0 - up * 2.4).clamp(0.0, 1.0) };
    let Some(item) = page.item().cloned() else {
        draw_unknown(p, page, view);
        return;
    };
    if live {
        let stuck = page.stuck.take();
        p.motion.nudge(stuck.0 * 300.0, stuck.1 * 260.0);
    }
    // Its parts come in one after another.
    let age = p.now - page.opened_at;
    let part = |p: &mut Painter, i: u64| {
        let due = age > FIRST_PART + NEXT_PART * i as f64;
        p.motion.from(Key("card-in", id, i), 0.0, on(due), LAYER)
    };
    let come: [f32; 5] = std::array::from_fn(|i| part(p, i as u64));
    let down = |v: f32| 60.0 * (1.0 - v) - 150.0 * up;
    let base = p.gfx.alpha;

    if way.rest > 0.0 {
        // Without a wide frame the poster stands at the right instead.
        if page.wide().is_empty() {
            draw_poster(p, page, &item, come[4], &way);
        } else {
            draw_shade(p, page, way.rest * come[0].clamp(0.0, 1.0), view);
        }
    }
    // Down at the similar titles the whole page has moved up.
    let scrolled = p.motion.peek(Key("card", id, 3)).unwrap_or(0.0) * more.clamp(0.0, 1.0);
    draw_title(p, &item, more, up, come[0], scrolled, view);
    if way.rest > 0.0 {
        let v = |c: f32| way.rest * c.clamp(0.0, 1.0);
        let facts = card_facts(page, &item, p.lang);
        draw_facts(p, &item, &facts, FACTS_MID + down(come[1]), SIDE_W, v(come[1]));
        draw_buttons(p, page, BUTTONS_Y + down(come[2]), v(come[2]), live && up < 0.5);
        draw_plot(p, page, &item, PLOT[1] + down(come[3]), v(come[3]));
        draw_below(p, page, BELOW_Y + down(come[4]), v(come[4]), live && up < 0.5, view);
    }
    if live && !page.expanded {
        fetch_below(p, page);
    }
    if more > 0.004 {
        p.gfx.shift_y = p.px((1.0 - more) * 90.0);
        p.gfx.alpha = base * (more * 1.5 - 0.5).clamp(0.0, 1.0);
        draw_details(p, page, more, live && page.expanded, view);
        p.gfx.shift_y = 0.0;
        p.gfx.alpha = base;
    }
    if listed > 0.004
        && let Some((list, open)) = episodes
    {
        p.gfx.shift_y = p.px((1.0 - listed) * 90.0);
        p.gfx.alpha = base * (listed * 1.5 - 0.5).clamp(0.0, 1.0);
        draw_episodes(p, list, live && open, view);
        p.gfx.shift_y = 0.0;
        p.gfx.alpha = base;
    }
    draw_lists(p, page, live, view);
}

/// The pictures of the full information, while the card is looked at.
fn fetch_below(p: &mut Painter, page: &ItemPage) {
    for (i, name) in page.people().into_iter().take(PEOPLE_AHEAD).enumerate() {
        if let Photo::At(url, _) = p.people.photo(name) {
            p.images.prefetch(face_key(p, url), 60 + i as i32, || Source::Face(url.to_owned()));
        }
    }
    for (i, item) in page.similar.iter().take(SIMILAR_AHEAD).enumerate() {
        p.prefetch(item, &ROW_CARD, 80 + i as i32);
    }
}

fn face_key(p: &Painter, url: &str) -> ImageKey {
    let px = p.px(FACE * 1.05) as u32;
    ImageKey { id: crate::images::url_hash(url), width: px, height: px }
}

/// Nothing of the title is known yet: a ring, or why it did not come.
fn draw_unknown(p: &mut Painter, page: &ItemPage, view: (f32, f32)) {
    match page.failure() {
        Some(_) => {
            let (title, text) = crate::browse_ui::trouble(p, "errorLoading", "loadingFailedHint");
            p.text_box(REGULAR, 56.0, 68.0, LEFT, 380.0, title, WHITE, 1500.0);
            for (i, line) in p.lines(REGULAR, 28.0, text, 920.0, 3).iter().enumerate() {
                p.text_box(REGULAR, 28.0, 42.0, LEFT, 466.0 + 42.0 * i as f32, line, theme::TEXT_BODY, 940.0);
            }
        }
        None => look::waiting(p, view.0 / 2.0, view.1 / 2.0, 30.0, theme::TEXT_2),
    }
}

/// The dark the text stands on, in the picture's own tone.
fn draw_shade(p: &mut Painter, page: &ItemPage, a: f32, view: (f32, f32)) {
    let known = frame_of(page, view, p.s).and_then(|f| p.images.tone(f.key.id)).unwrap_or([7, 8, 11]);
    let tone: [f32; 3] =
        std::array::from_fn(|i| p.motion.to(Key("card-shade", page.serial, i as u64), known[i] as f32, FADE));
    let c = Color([tone[0] as u8, tone[1] as u8, tone[2] as u8, 255]);
    look::shade(p, [0.0, SHADE_Y, view.0, view.1 - SHADE_Y], c, &SHADE, a);
}

/// The whole poster of a title that has no wide frame. It flies there from
/// the row or the grid it was opened from, and back when the card closes.
fn draw_poster(p: &mut Painter, page: &ItemPage, item: &crate::kinopub::Item, come: f32, way: &Way) {
    let url = poster_of(page).to_owned();
    if url.is_empty() {
        return;
    }
    let [x, y, w, h] = POSTER_FRAME;
    let origin = p.stage.origin.clone().filter(|o| o.id == page.id);
    let from = origin.as_ref().map_or([x, y + 80.0, w, h], |o| o.rect);
    let closing = p.stage.card != page.serial;
    let to = if closing && origin.is_some() { from } else { POSTER_FRAME };
    // It flies when the card opens; back from the player it is in place.
    let start = if p.now - page.opened_at < 0.5 { from } else { to };
    let place: [f32; 4] =
        std::array::from_fn(|i| p.motion.from(Key("card-poster", page.serial, i as u64), start[i], to[i], LAYER));
    let [x, y, w, h] = [place[0], place[1] - 150.0 * way.up, place[2], place[3]];
    let a = way.rest * if origin.is_some() { 1.0 } else { come.clamp(0.0, 1.0) };
    let s = p.s;
    let deep = ((w - from[2]) / (POSTER_FRAME[2] - from[2]).max(1.0)).clamp(0.0, 1.0);
    p.gfx.shadow(x * s, (y + 20.0) * s, w * s, h * s, 70.0 * s, Color([0, 0, 0, (150.0 * a * deep) as u8]));
    // The small picture it flew with, until the large one is there.
    let key = ImageKey { id: item.id, width: p.px(POSTER_FRAME[2]) as u32, height: p.px(POSTER_FRAME[3]) as u32 };
    let large = p.images.get(key, 0, || Source::Url(url));
    let ready = large.map_or(0.0, |(_, age)| (age / look::FADE_IN).min(1.0));
    if let Some(o) = origin.filter(|_| ready < 1.0)
        && let Some((t, _)) = p.images.get(o.key, 0, || Source::Url(o.url.clone()))
    {
        p.gfx.image(&t, x * s, y * s, w * s, h * s, 12.0 * s, (255.0 * a) as u8);
    }
    if let Some((t, _)) = large {
        p.gfx.image(&t, x * s, y * s, w * s, h * s, 12.0 * s, (255.0 * a * ready) as u8);
    }
}

/// The title: on the card, at the top of an open page, or on its way.
#[allow(clippy::too_many_arguments)]
fn draw_title(
    p: &mut Painter,
    item: &crate::kinopub::Item,
    more: f32,
    up: f32,
    come: f32,
    scrolled: f32,
    view: (f32, f32),
) {
    let lang = p.lang;
    let title = i18n::card_title(&item.title, lang).to_owned();
    let room = SIDE_W;
    // A long title is written smaller before it is cut.
    let sizes = [TITLE, (46.0, 56.0)];
    let (size, line_h) = fitting(p, &sizes, &title, room, 2);
    let lines = p.lines(REGULAR, size, &title, room, 2);
    let a = come.clamp(0.0, 1.0);
    let wide = view.0 - LEFT - theme::RIGHT;
    let (top_size, top_line) = fitting(p, &[TOP_TITLE, (40.0, 58.0), (34.0, 58.0)], &title, wide, 1);
    let top_y = TOP_TITLE_Y + p.top_inset * 0.5 - scrolled;
    if lines.len() == 1 {
        // One line travels, growing smaller on the way.
        let y = mix(TITLE_Y + 60.0 * (1.0 - come), top_y, up);
        if up > 0.998 {
            p.text_box(REGULAR, top_size, top_line, LEFT, y, &title, WHITE, wide);
        } else {
            let k = mix(1.0, top_size / size, up);
            let (px, py) = (p.px(LEFT), p.px(y));
            p.gfx.zoom(Some((k, px, py)));
            look::text_over(p, REGULAR, size, line_h, LEFT, y, &title, alpha(WHITE, a), room + 60.0);
            p.gfx.zoom(None);
        }
    } else {
        // Two lines cannot become one on the way: one goes, one comes.
        let below = a * (1.0 - up * 2.4).clamp(0.0, 1.0);
        let y = TITLE_Y + TITLE.1 - 2.0 * line_h + 60.0 * (1.0 - come) - 150.0 * up;
        for (i, line) in lines.iter().enumerate().filter(|_| below > 0.0) {
            let y = y + line_h * i as f32;
            look::text_over(p, REGULAR, size, line_h, LEFT, y, line, alpha(WHITE, below), room + 60.0);
        }
        let above = (up * 1.8 - 0.8).clamp(0.0, 1.0);
        if above > 0.0 {
            let y = top_y + 60.0 * (1.0 - up);
            p.text_box(REGULAR, top_size, top_line, LEFT, y, &title, alpha(WHITE, above), wide);
        }
    }
    // The title in the other language, beside it.
    let beside = ((more - 0.88) / 0.12).clamp(0.0, 1.0);
    if beside > 0.0
        && let Some(other) = other_title(&item.title, lang)
    {
        let w = p.measure(REGULAR, top_size, &title);
        let x = LEFT + w + 24.0;
        if x < view.0 - 500.0 {
            let c = alpha(theme::TEXT_2, beside);
            p.text_box(REGULAR, 28.0, 40.0, x, top_y + 14.0, other, c, view.0 - theme::RIGHT - x);
        }
    }
}

/// The first of `sizes` (letters, line) in which `text` fits into `most`
/// lines `room` wide; the last one if none does.
fn fitting(p: &mut Painter, sizes: &[(f32, f32)], text: &str, room: f32, most: usize) -> (f32, f32) {
    let fits = |p: &mut Painter, size: f32| p.lines(REGULAR, size, text, room, most + 1).len() <= most;
    sizes.iter().copied().find(|s| fits(p, s.0)).unwrap_or(sizes[sizes.len() - 1])
}

/// "Local / Original": the one the card does not show, if they differ.
fn other_title(title: &str, lang: Lang) -> Option<&str> {
    let (local, original) = title.split_once('/')?;
    let (local, original) = (local.trim(), original.trim());
    let shown = i18n::card_title(title, lang);
    let other = if shown == local { original } else { local };
    (!other.is_empty() && other != shown && i18n::legible(other)).then_some(other)
}

/// The year, the length or the seasons, what is new, what it is if not a
/// film or a series, the genres.
fn card_facts(page: &ItemPage, item: &crate::kinopub::Item, lang: Lang) -> Vec<(String, Color)> {
    let plain = theme::TEXT_BODY;
    let mut out = Vec::new();
    if item.year > 0 {
        out.push((item.year.to_string(), plain));
    }
    let d = page.details.as_ref();
    if page.has_seasons() {
        if let Some(n) = d.map(|d| d.seasons.len()).filter(|n| *n > 0) {
            out.push((i18n::counted(n as u64, Counted::Seasons, lang), plain));
        }
        let seen = page.preview.as_ref().and_then(|i| i.episodes);
        if let Some(e) = item.episodes.or(seen).filter(|e| e.new > 0) {
            out.push((i18n::counted(e.new as u64, Counted::NewEpisodes, lang), theme::ATTENTION));
        }
    } else {
        let version = page.versions().iter().find(|v| v.number == page.version);
        let known = (item.minutes > 0).then_some(item.minutes as u32);
        if let Some(minutes) = d.and_then(|d| d.duration_minutes(version)).or(known) {
            out.push((look::duration(minutes, lang), plain));
        }
    }
    let kind = match page.kind() {
        "documovie" => Some("typeDocumentary"),
        "docuserial" => Some("typeDocuseries"),
        "tvshow" => Some("typeTvShow"),
        "concert" => Some("typeConcert"),
        "3D" => Some("type3D"),
        _ => None,
    };
    let genres = match &page.details {
        Some(d) => look::listed(d.genres.iter().map(|g| g.title.as_str()), 4),
        None => look::listed(item.genres.split(','), 4),
    };
    out.extend(kind.map(|k| (tr(lang, k).to_owned(), plain)));
    out.extend(Some(genres).filter(|g| !g.is_empty()).map(|g| (g, plain)));
    out
}

/// What Down and the wheel lead to: a word over an arrow at the bottom of
/// the screen (the owner, 22 Dec 2026).
fn draw_below(p: &mut Painter, page: &ItemPage, y: f32, a: f32, live: bool, view: (f32, f32)) {
    let id = look::name_of("card-below", page.serial, 0);
    let known = if page.details.is_some() { 1.0 } else { 0.0 };
    let a = a * p.motion.to(Key("card-below", page.serial, 0), known, FADE).clamp(0.0, 1.0);
    let text = tr(p.lang, "moreAbout");
    let w = p.measure(MEDIUM, 28.0, text);
    let x = (view.0 - w) / 2.0;
    let rect = [x - 34.0, y - 4.0, w + 68.0, 76.0];
    let lit = if live { look::lit(p, id, rect) } else { 0.0 };
    p.round_rect(rect[0], rect[1], rect[2], rect[3], theme::BUTTON_RADIUS, alpha(theme::RAISED, a * lit));
    look::text_over(p, MEDIUM, 28.0, 36.0, x, y, text, alpha(WHITE, a), w + 4.0);
    let nod = nod(p.now - page.opened_at);
    p.icon(Icon::Below, view.0 / 2.0 - 30.0, y + 18.0 + nod, 60.0, alpha(WHITE, a));
    if live {
        page.hits.borrow_mut().push((rect, Hit::More));
    }
}

/// How far down the arrow is `age` seconds after the card has opened: it
/// nods twice, and twice again now and then for the first half a minute.
fn nod(age: f64) -> f32 {
    const NOD: f64 = 0.95;
    let t = age - 1.3;
    if !(0.0..27.0).contains(&t) || t % 9.0 > 2.0 * NOD {
        return 0.0;
    }
    8.0 * (t % 9.0 / NOD * std::f64::consts::PI).sin().powi(2) as f32
}

/// The ratings and the facts in one line; what has no room is left out,
/// from the end.
fn draw_facts(p: &mut Painter, item: &crate::kinopub::Item, facts: &[(String, Color)], mid: f32, room: f32, a: f32) {
    if a <= 0.0 {
        return;
    }
    let mut facts = facts.to_vec();
    while !facts.is_empty() && look::facts_width(p, item, 32.0, &facts) > room {
        // A line of genres first loses its last one.
        let last = facts.last_mut().unwrap();
        match last.0.rsplit_once(", ") {
            Some((head, _)) => last.0 = head.to_owned(),
            None => {
                facts.pop();
            }
        }
    }
    look::facts(p, item, LEFT, mid, 32.0, &facts, a);
}

fn item_plot<'a>(page: &'a ItemPage, item: &'a crate::kinopub::Item) -> &'a str {
    page.details.as_ref().map_or(item.plot.trim(), |d| d.plot.trim())
}

/// The beginning of the plot in one paragraph, or why there is none.
fn draw_plot(p: &mut Painter, page: &ItemPage, item: &crate::kinopub::Item, y: f32, a: f32) {
    if a <= 0.0 {
        return;
    }
    let [x, _, w] = PLOT;
    let failed = page.failure().is_some() && page.details.is_none();
    let text = if failed { tr(p.lang, "loadingFailedHint") } else { item_plot(page, item) }.replace('\n', " ");
    for (i, line) in p.lines(REGULAR, 28.0, &text, w, PLOT_LINES).iter().enumerate() {
        let y = y + PLOT_LINE * i as f32;
        look::text_over(p, REGULAR, 28.0, PLOT_LINE, x, y, line, alpha(theme::TEXT_BODY, a), w + 20.0);
    }
}

// ---------- The buttons ----------

/// What the main button does, in its words.
fn play_text(page: &ItemPage, lang: Lang) -> String {
    let at = page.position().map(look::clock_time);
    match page.continue_action() {
        Some(ContinueAction::Completed) => tr(lang, "allWatched").to_owned(),
        Some(ContinueAction::Start { season: 1, episode: 1 }) => tr(lang, "play").to_owned(),
        Some(ContinueAction::Start { season, episode } | ContinueAction::Continue { season, episode }) => {
            let place = i18n::episode_place(season, episode, lang);
            match at {
                Some(at) => tr_with(lang, "placeFrom", &[("place", &place), ("time", &at)]),
                None => place,
            }
        }
        None => match at {
            Some(at) => tr_with(lang, "continueFrom", &[("time", &at)]),
            None => tr(lang, "play").to_owned(),
        },
    }
}

/// A button's words, its sign, and whether a ring turns in the sign's place.
fn button_look(page: &ItemPage, which: Focus, lang: Lang, starting: bool) -> (String, Option<Icon>, bool) {
    let words = |key: &'static str| tr(lang, key).to_owned();
    match which {
        Focus::Start => (words("fromStart"), None, false),
        Focus::Quality => {
            let q = page.quality.as_deref().unwrap_or("");
            (look::stream_quality(q, lang).0, None, false)
        }
        Focus::Version => {
            let version = page.versions().iter().find(|v| v.number == page.version);
            (version.map_or_else(String::new, |v| details::version_label(v, tr(lang, "videoVersion"))), None, false)
        }
        Focus::Seasons => (words("allEpisodes"), None, false),
        Focus::Watching => {
            let sign = if page.in_watchlist { Icon::Check } else { Icon::Plus };
            (words("imWatching"), Some(sign), page.watchlist_busy)
        }
        Focus::Watchlist => (words("toBookmarks"), Some(Icon::Bookmark), page.folders_busy && page.folders.is_none()),
        Focus::Trailer => (words("trailer"), Some(Icon::Trailer), false),
        _ => (play_text(page, lang), Some(Icon::Play), starting),
    }
}

/// What the main button says where there is little room.
fn play_short(page: &ItemPage, lang: Lang) -> String {
    match (page.continue_action(), page.position()) {
        (None, Some(at)) => tr_with(lang, "fromTime", &[("time", &look::clock_time(at))]),
        (Some(ContinueAction::Continue { season, episode }), Some(_)) => i18n::episode_place(season, episode, lang),
        _ => play_text(page, lang),
    }
}

const BUTTON_GAP: f32 = 16.0;
/// A button that is only its sign.
const SIGN_W: f32 = BUTTON_H + 6.0;
/// The least a version's name is cut to, while «From the start» has its
/// words and when it has not.
const NAME_W: (f32, f32) = (230.0, 170.0);
/// How far the row may move aside for a sign that unfolds under the focus:
/// a part of the main button stays in sight.
const ASIDE: f32 = 190.0;
/// The steps of [`arrange`].
const TIGHTEST: usize = 6;

/// A button in its row.
#[derive(Clone, Debug)]
struct Stand {
    which: Focus,
    text: String,
    icon: Option<Icon>,
    wait: bool,
    x: f32,
    w: f32,
}

/// The row of buttons in its `room`, beside the plot, which it must never
/// reach. A row too long gives way step by step:
/// 1. «To bookmarks» and «Trailer» go without their signs;
/// 2. they and «I'm watching» are signs that unfold under the focus;
/// 3. the version goes without the word «version» and the quality;
/// 4. the main button says only from where;
/// 5. the version's name is cut;
/// 6. «From the start» and «All episodes» are signs too.
///
/// The step does not depend on the focus: no word changes as it moves.
fn arrange(
    page: &ItemPage,
    focus: Focus,
    lang: Lang,
    starting: bool,
    room: f32,
    measure: &mut dyn FnMut(&str) -> f32,
) -> Vec<Stand> {
    let mut row: Vec<Stand> = Vec::new();
    for step in 0..=TIGHTEST {
        // As it is with the focus on the main button, and what a sign takes
        // more when it has the focus.
        let (mut folded, mut unfolds) = (-BUTTON_GAP, 0.0f32);
        row.clear();
        for which in page.buttons() {
            let (mut text, mut icon, wait) = button_look(page, which, lang, starting && focus == which);
            let mut sign = false;
            match which {
                Focus::Watchlist | Focus::Trailer if step == 1 && !wait => icon = None,
                Focus::Watchlist | Focus::Trailer | Focus::Watching => sign = step >= 2,
                Focus::Version if step >= 3 => {
                    text = details::version_short(page.versions(), page.version, tr(lang, "videoVersion"));
                }
                Focus::Play if step >= 4 => text = play_short(page, lang),
                Focus::Start if step >= 6 => (icon, sign) = (Some(Icon::Restart), true),
                Focus::Seasons if step >= 6 => (icon, sign) = (Some(Icon::Catalog), true),
                _ => {}
            }
            let whole = Label { icon, key: None, text: &text, size: 30.0 }.width_by(measure);
            let least = if sign { SIGN_W } else { whole };
            folded += least + BUTTON_GAP;
            unfolds = unfolds.max(whole - least);
            let w = if which == focus { whole } else { least };
            row.push(Stand { which, text, icon, wait, x: 0.0, w });
        }
        let over = (folded - room).max(folded + unfolds - room - ASIDE);
        if over <= 0.0 {
            break;
        }
        if step < 5 {
            continue;
        }
        if let Some(name) = row.iter_mut().find(|b| b.which == Focus::Version) {
            let least = if step == TIGHTEST { NAME_W.1 } else { NAME_W.0 };
            if name.w - over >= least {
                name.w -= over;
                break;
            }
            name.w = name.w.min(least);
        }
    }
    let mut x = 0.0;
    for b in &mut row {
        b.x = x;
        x += b.w + BUTTON_GAP;
    }
    row
}

/// The row of buttons; it moves under the focus.
fn draw_buttons(p: &mut Painter, page: &ItemPage, y: f32, a: f32, live: bool) {
    let room = SIDE_W + 12.0;
    let focus = match page.focus {
        Focus::QualitySelect => Focus::Quality,
        Focus::VersionSelect => Focus::Version,
        f => f,
    };
    let (lang, starting) = (p.lang, p.starting);
    let row = arrange(page, focus, lang, starting, room, &mut |text| p.measure(MEDIUM, 30.0, text));
    let end = row.last().map_or(0.0, |b| b.x + b.w);
    let last = (end - room).max(0.0);
    let here = row.iter().find(|b| b.which == focus).map_or((0.0, 0.0), |b| (b.x, b.w));
    let to = (here.0 + here.1 + 160.0 - room).clamp(0.0, last);
    let scroll = p.motion.to(Key("card", page.serial, 2), to, SCROLL);
    let open_list = page.folders.is_some() || matches!(page.focus, Focus::QualitySelect | Focus::VersionSelect);
    if last > 0.0 {
        p.beside(LEFT - 40.0);
    }
    for Stand { which, text, icon, wait, x, w } in row {
        // The details bring more buttons: the ones there make room. While
        // the row itself comes in, they stand in their places at once.
        let place = Key("button", page.serial, which as u64);
        let width = Key("button-w", page.serial, which as u64);
        if a < 0.9 {
            p.motion.put(place, x, LAYER);
            p.motion.put(width, w, LAYER);
        }
        let x = p.motion.to(place, x, LAYER);
        let w = p.motion.to(width, w, LAYER);
        let come = p.motion.from(Key("button-in", page.serial, which as u64), 0.0, 1.0, FADE);
        let x = LEFT + x - scroll;
        // The plot stands behind the room: nothing goes over it.
        let come = come * (1.0 - (x + w - LEFT - room) / 40.0).clamp(0.0, 1.0);
        if come <= 0.0 {
            continue;
        }
        let whole = Label { icon, key: None, text: &text, size: 30.0 }.width(p);
        // A name too long for its button is cut; other words come and go
        // with the button's width.
        let cut = which == Focus::Version && w < whole - 2.0;
        let text = if cut { p.fit(MEDIUM, 30.0, &text, w - 66.0) } else { text };
        let label = Label { icon, key: None, text: &text, size: 30.0 };
        let words = if w < whole - 2.0 && !cut { ((w - 120.0) / (whole - 120.0)).clamp(0.0, 1.0) } else { 1.0 };
        let kind = match which {
            Focus::Play => Kind::Main,
            _ => Kind::Plain,
        };
        let id = look::name_of("card-button", page.serial, which as u64);
        let on = live && focus == which && !open_list;
        look::button_words(p, id, [x, y, w, BUTTON_H], &label, kind, on, wait, a * come, words);
        if live {
            page.hits.borrow_mut().push(([x, y, w, BUTTON_H], Hit::Button(which)));
        }
    }
    p.whole();
}

// ---------- Lists at the right ----------

/// The list open over the card: qualities, versions or bookmark folders.
fn draw_lists(p: &mut Painter, page: &ItemPage, live: bool, view: (f32, f32)) {
    let lang = p.lang;
    let mut kept = KeptPanel::default();
    let open = if let Some(f) = &page.folders {
        kept.title = tr(lang, "toBookmarks").to_owned();
        kept.focus = f.focus;
        kept.rows = f.list.iter().map(|x| (x.title.clone(), x.count.to_string(), f.marked.contains(&x.id))).collect();
        true
    } else if page.focus == Focus::QualitySelect {
        kept.title = tr(lang, "qualityShort").to_owned();
        kept.focus = page.dropdown;
        let row = |q: &&'static str| {
            let (name, lines) = look::stream_quality(q, lang);
            (name, lines, Some(*q) == page.quality.as_deref())
        };
        kept.rows = page.qualities().iter().map(row).collect();
        true
    } else if page.focus == Focus::VersionSelect {
        kept.title = tr(lang, "videoVersions").to_owned();
        kept.focus = page.dropdown;
        let row = |v: &Video| {
            let long = if v.duration > 0 { look::duration(v.duration / 60, lang) } else { String::new() };
            (details::version_label(v, tr(lang, "videoVersion")), long, v.number == page.version)
        };
        kept.rows = page.versions().iter().map(row).collect();
        true
    } else {
        false
    };
    let v = p.motion.to(Key("list", page.serial, 0), if open && live { 1.0 } else { 0.0 }, LAYER);
    if v < 0.004 {
        p.stage.kept.first = 0;
        return;
    }
    if open {
        kept.first = browse_ui::panel_first(view.1, kept.focus, kept.rows.len(), p.stage.kept.first);
        p.stage.kept = kept;
    }
    let kept = p.stage.kept.clone();
    let rows: Vec<PanelRow> = kept
        .rows
        .iter()
        .map(|(text, right, current)| PanelRow { text, right, current: *current, icon: None })
        .collect();
    let [x, y, w, _] = browse_ui::panel(p, view, v, &kept.title, &rows, kept.focus, kept.first, open && live);
    if rows.is_empty() {
        p.text_box(REGULAR, 28.0, 60.0, x + 20.0, y, tr(lang, "errorNoItems"), theme::TEXT_2, w - 40.0);
    }
    if !(open && live) {
        return;
    }
    let mut hits = page.hits.borrow_mut();
    hits.push(([0.0, 0.0, view.0, view.1], Hit::Backdrop));
    for i in kept.first..kept.rows.len() {
        let y = y + (i - kept.first) as f32 * crate::browse::OPTION_H;
        let to = if page.folders.is_some() { Hit::Folder(i) } else { Hit::Option(i) };
        hits.push(([x, y, w, crate::browse::OPTION_H - 8.0], to));
    }
}

// ---------- The full information ----------

fn draw_details(p: &mut Painter, page: &ItemPage, more: f32, live: bool, view: (f32, f32)) {
    let Some(d) = page.details.as_ref() else { return };
    let lang = p.lang;
    let base = p.gfx.alpha;
    // The text at the left waits until the title has passed over its place.
    let text_a = ((more - 0.86) / 0.14).clamp(0.0, 1.0);
    let lines = p.lines(REGULAR, 28.0, d.plot.trim(), PLOT_W, 40);
    let facts = fact_rows(page);
    let right = view.0 - theme::RIGHT;
    // Measured first: the rows below stand under the longer side.
    let fact_lines: Vec<Vec<String>> =
        facts.iter().map(|(_, value)| p.lines(REGULAR, 26.0, value, right - FACT_X, 2)).collect();
    let facts_h: f32 = fact_lines.iter().map(|l| FACT_LINE * l.len().max(1) as f32 + 6.0).sum();
    let people_y = PEOPLE_Y.max(TEXT_Y + facts_h.max(40.0 * lines.len() as f32) + 30.0);
    let similar_y = people_y + if page.people().is_empty() { 0.0 } else { PEOPLE_H };
    let similar_h = if page.similar.is_empty() { 0.0 } else { 58.0 + ROW_CARD.height() + 26.0 };
    let genres_y = similar_y + similar_h;
    let end = genres_y + if page.genres().is_empty() { 0.0 } else { GENRE_H + 44.0 };
    // Down at a row the page moves up until it is whole; the genres are seen
    // under the similar titles.
    let below = match page.focus {
        Focus::Similar | Focus::Genres => end,
        Focus::Cast => people_y + PEOPLE_H,
        _ => 0.0,
    };
    let scroll = p.motion.to(Key("card", page.serial, 3), (below - view.1).max(0.0), SCROLL);
    let base_shift = p.gfx.shift_y;
    p.gfx.shift_y = base_shift - p.px(scroll);
    p.over_the_top(true);

    p.gfx.alpha = base * text_a;
    for (i, line) in lines.iter().enumerate() {
        p.text_box(REGULAR, 28.0, 40.0, LEFT, TEXT_Y + 40.0 * i as f32, line, theme::TEXT_BODY, PLOT_W + 20.0);
    }
    p.gfx.alpha = base;
    let mut y = TEXT_Y;
    for ((name, _), lines) in facts.iter().zip(&fact_lines) {
        p.text_box(REGULAR, 26.0, FACT_LINE, FACTS_X, y, tr(lang, name), theme::TEXT_2, FACT_X - FACTS_X - 10.0);
        for (i, line) in lines.iter().enumerate() {
            p.text_box(REGULAR, 26.0, FACT_LINE, FACT_X, y + FACT_LINE * i as f32, line, WHITE, right - FACT_X + 20.0);
        }
        y += FACT_LINE * lines.len().max(1) as f32 + 6.0;
    }
    draw_people(p, page, people_y, live, view);
    draw_similar(p, page, similar_y, more, live, view);
    draw_genres(p, page, genres_y, live);
    p.over_the_top(false);
    p.gfx.shift_y = base_shift;
}

/// Country, genres, voices and subtitles; the ones KinoPub knows.
fn fact_rows(page: &ItemPage) -> Vec<(&'static str, String)> {
    let Some(d) = page.details.as_ref() else { return Vec::new() };
    let mut out = Vec::new();
    let mut add = |name: &'static str, value: String| {
        if !value.is_empty() {
            out.push((name, value));
        }
    };
    add("factCountry", d.countries.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
    add("factGenres", look::listed(page.genres().iter().map(|g| g.title.as_str()), 8));
    if let Some(v) = page.video() {
        // Each kind of voice once, with how many there are of it.
        let mut kinds: Vec<(String, usize)> = Vec::new();
        for a in &v.audios {
            let name =
                if a.kind.trim().is_empty() { details::language_name(&a.lang) } else { a.kind.trim().to_owned() };
            match kinds.iter_mut().find(|k| k.0 == name) {
                Some(k) => k.1 += 1,
                None => kinds.push((name, 1)),
            }
        }
        let each = kinds.into_iter().enumerate().map(|(i, (name, n))| {
            let name = if i == 0 { name } else { look::uncapital(&name) };
            if n > 1 { format!("{name} ×{n}") } else { name }
        });
        add("factVoices", each.collect::<Vec<_>>().join(", "));
        let mut langs: Vec<String> = Vec::new();
        for s in &v.subtitles {
            let name = details::language_name(&s.lang);
            if !name.is_empty() && !langs.contains(&name) {
                langs.push(name);
            }
        }
        add("factSubtitles", langs.join(", "));
    }
    out
}

/// The genres, each of which opens its catalog: the last row of the page.
fn draw_genres(p: &mut Painter, page: &ItemPage, y: f32, live: bool) {
    if page.genres().is_empty() {
        return;
    }
    let text = tr(p.lang, "moreInGenres");
    let mut x = LEFT + 28.0 + p.text_box(REGULAR, 26.0, GENRE_H, LEFT, y, text, theme::TEXT_2, 500.0);
    for (i, g) in page.genres().iter().enumerate() {
        let label = Label { size: 26.0, ..Label::new(&g.title) };
        let rect = [x, y, label.width(p), GENRE_H];
        let on = live && page.focus == Focus::Genres && page.meta_focus == i;
        look::button(p, look::name_of("genre", page.serial, i as u64), rect, &label, Kind::Plain, on, false, 1.0);
        if live {
            add_hit(p, page, rect, Hit::Genre(i));
        }
        x += rect[2] + 16.0;
    }
}

/// A pointer target where it is drawn now.
fn add_hit(p: &Painter, page: &ItemPage, rect: [f32; 4], hit: Hit) {
    let (dx, dy) = p.shift();
    page.hits.borrow_mut().push(([rect[0] + dx, rect[1] + dy, rect[2], rect[3]], hit));
}

/// The people in one row: directors, then the cast. It runs under the focus
/// as the rows of posters do; what they did stays over them.
fn draw_people(p: &mut Painter, page: &ItemPage, y: f32, live: bool, view: (f32, f32)) {
    let people = page.people();
    if people.is_empty() {
        return;
    }
    let directors = page.directors();
    // The cast stands a little apart from the directors.
    let place = |i: usize| i as f32 * PERSON_STEP + if directors > 0 && i >= directors { 26.0 } else { 0.0 };
    let room = view.0 - theme::RIGHT - LEFT;
    let whole = place(people.len() - 1) + PERSON_W;
    let to = (place(page.person_focus.min(people.len() - 1)) + PERSON_W / 2.0 - room * 0.55).max(0.0);
    let scroll = p.motion.to(Key("card", page.serial, 4), to.min((whole - room).max(0.0)), SCROLL);
    let focused = live && page.focus == Focus::Cast;
    // Whose photos these are; of one of Wikipedia's in focus, who took it.
    let mut from: Vec<&str> = Vec::new();
    for name in &people {
        if let Photo::At(_, source) = p.people.photo(name) {
            let source = match source {
                From::Tmdb => "TMDB",
                From::Wikipedia => tr(p.lang, "wikipedia"),
            };
            if !from.contains(&source) {
                from.push(source);
            }
        }
    }
    let credit = people.get(page.meta_focus).filter(|_| focused).and_then(|name| p.people.credit(name));
    if let Some(credit) = credit {
        from = vec![credit, tr(p.lang, "wikipedia")];
    }
    if !from.is_empty() {
        let text = tr_with(p.lang, "photosFrom", &[("from", &from.join(", "))]);
        let a = look::appear(p, "photos-from", look::name_of(&text, page.serial, 0));
        let w = p.measure(REGULAR, 22.0, &text);
        p.text_box(REGULAR, 22.0, 34.0, view.0 - theme::RIGHT - w, y, &text, alpha(theme::TEXT_3, a), w + 4.0);
    }
    p.beside(LEFT);
    let label = |p: &mut Painter, x: f32, key: &'static str| {
        p.text_box(REGULAR, 26.0, 34.0, LEFT + x, y, tr(p.lang, key), theme::TEXT_2, 400.0);
    };
    if directors > 0 {
        label(p, -scroll, "roleDirector");
    }
    if directors < people.len() {
        // At the left while the rest of them pass.
        label(p, (place(directors) - scroll).max(0.0), "roleCast");
    }
    for (i, name) in people.iter().enumerate() {
        let x = LEFT + place(i) - scroll;
        if x > view.0 || x + PERSON_W < LEFT - 62.0 {
            continue;
        }
        let on = focused && page.meta_focus == i;
        let id = look::name_of("person", page.serial, i as u64);
        draw_person(p, name, id, x, y + FACE_Y, on);
        if live {
            add_hit(p, page, [x, y + FACE_Y, PERSON_W, PEOPLE_H - FACE_Y - 36.0], Hit::Person(i));
        }
    }
    p.whole();
}

/// A round portrait and the name under it. Without a photo the initials
/// stand there; until it is known whether there is one, nothing does.
fn draw_person(p: &mut Painter, name: &str, id: u64, x: f32, y: f32, on: bool) {
    let held = look::held(p, id, on);
    let press = if on { p.pressed } else { 0.0 };
    let k = 1.0 + 0.05 * held - 0.03 * press;
    let side = FACE * k;
    let mid = x + FACE / 2.0;
    let (fx, fy) = (mid - side / 2.0, y + (FACE - side) / 2.0);
    let s = p.s;
    let photo = p.people.photo(name);
    let mut shown = 0.0;
    let mut texture = None;
    if let Photo::At(url, _) = photo
        && let Some((t, age)) = p.images.get(face_key(p, url), 1, || Source::Face(url.to_owned()))
    {
        shown = (age / look::FADE_IN).min(1.0);
        texture = Some(t);
    }
    if shown < 1.0 {
        let c = look::blend(theme::RAISED, theme::RAISED_HI, held.clamp(0.0, 1.0));
        p.round_rect(fx, fy, side, side, side / 2.0, c);
        let nobody = p.motion.to(Key("initials", id, 0), if photo == Photo::Nowhere { 1.0 } else { 0.0 }, FADE);
        if nobody > 0.01 {
            let letters = crate::people::initials(name);
            let w = p.measure(MEDIUM, 50.0, &letters);
            let c = alpha(theme::TEXT_2, nobody.min(1.0));
            p.text_box(MEDIUM, 50.0, side, mid - w / 2.0, fy, &letters, c, w + 4.0);
        }
    }
    if let Some(t) = texture {
        p.gfx.image(&t, fx * s, fy * s, side * s, side * s, side / 2.0 * s, (255.0 * shown) as u8);
    }
    if on {
        look::focus_button(p, id, [fx, fy, side, side], side / 2.0);
    }
    // The first name over the last one.
    let (first, last) = name.trim().rsplit_once(' ').unwrap_or((name, ""));
    let c = look::blend(theme::TEXT_BODY, WHITE, held.clamp(0.0, 1.0));
    for (i, part) in [first, last].into_iter().filter(|t| !t.is_empty()).enumerate() {
        let w = p.measure(MEDIUM, 25.0, part).min(PERSON_W);
        p.text_box(MEDIUM, 25.0, 31.0, mid - w / 2.0, y + FACE + 14.0 + 31.0 * i as f32, part, c, w + 2.0);
    }
}

/// A row of titles like this one.
fn draw_similar(p: &mut Painter, page: &ItemPage, y: f32, more: f32, live: bool, view: (f32, f32)) {
    if page.similar.is_empty() {
        return;
    }
    let come = p.motion.from(Key("card-in", page.serial, 8), 0.0, 1.0, LAYER);
    let a = come.clamp(0.0, 1.0);
    let y = y + (1.0 - more) * 50.0 + (1.0 - come) * 50.0;
    p.text_box(MEDIUM, 32.0, 40.0, LEFT, y, tr(p.lang, "similar"), alpha(Color::rgb(0xdcdce2), a), 800.0);
    let scroll = page.similar_scroll.value(p.now).round();
    let went = if live { page.went.take() } else { (0.0, 0.0) };
    let mut cards = Vec::new();
    for (i, item) in page.similar.iter().enumerate() {
        let x = LEFT + i as f32 * CARD_STEP - scroll;
        if x > view.0 || x + ROW_CARD.poster_w < LEFT - 62.0 {
            continue;
        }
        let focused = live && page.focus == Focus::Similar && page.similar_focus == i;
        let id = look::name_of("similar", page.serial, i as u64);
        if focused && went != (0.0, 0.0) {
            look::lean(p, id, went.0, went.1);
        }
        let poster = p.poster(item, &ROW_CARD, if focused { 0 } else { 2 });
        let card_y = y + 58.0;
        cards.push(CardDraw {
            x,
            y: card_y,
            id,
            item: Some(item),
            style: ROW_CARD,
            focused,
            poster,
            alpha: a,
            focus_age: 0.0,
            note: None,
            note_new: false,
            below: 1.0,
        });
        if live {
            add_hit(p, page, [x, card_y, ROW_CARD.poster_w, ROW_CARD.height()], Hit::Similar(i));
        }
    }
    p.beside(LEFT);
    look::draw_cards(p, &cards);
    p.whole();
}

// ---------- The episodes ----------

/// The seasons as tabs and the episodes of the open one.
fn draw_episodes(p: &mut Painter, page: &SeasonsPage, live: bool, view: (f32, f32)) {
    let lang = p.lang;
    page.hits.borrow_mut().clear();
    page.view.set(view);
    let Some(d) = page.details.as_ref() else {
        match &page.failed {
            Some(_) => {
                let (title, text) = crate::browse_ui::trouble(p, "errorLoading", "loadingFailedHint");
                p.text_box(REGULAR, 44.0, 56.0, LEFT, 400.0, title, theme::TEXT_2, 1500.0);
                for (i, line) in p.lines(REGULAR, 28.0, text, 920.0, 3).iter().enumerate() {
                    p.text_box(REGULAR, 28.0, 42.0, LEFT, 472.0 + 42.0 * i as f32, line, theme::TEXT_BODY, 940.0);
                }
            }
            None => look::waiting(p, view.0 / 2.0, view.1 / 2.0, 30.0, theme::TEXT_2),
        }
        return;
    };
    if d.seasons.is_empty() {
        p.text_box(REGULAR, 44.0, 56.0, LEFT, 400.0, tr(lang, "noSeasonsAvailable"), theme::TEXT_2, 1500.0);
        return;
    }
    let (went, stuck) = if live { (page.went.take(), page.stuck.take()) } else { Default::default() };
    p.motion.nudge(stuck.0 * 300.0, stuck.1 * 260.0);
    draw_season_tabs(p, page, live, view);

    // Another season comes in from its side and pushes the last one out.
    const WAY: f32 = 120.0;
    let [slide, came, side] = [0, 1, 4].map(|i| Key("season", page.id, i));
    if p.stage.season.0 != page.id {
        p.stage.season = (page.id, page.row);
        p.stage.season_before = None;
    } else if p.stage.season.1 != page.row {
        let from = if page.row > p.stage.season.1 { 1.0 } else { -1.0 };
        p.stage.season_before = Some((p.stage.season.1, p.stage.season_scroll));
        p.stage.season.1 = page.row;
        p.motion.put(slide, from, LAYER);
        p.motion.put(side, from, LAYER);
        p.motion.put(came, 0.0, FADE);
    }
    let at = p.motion.to(slide, 0.0, LAYER);
    let from = p.motion.peek(side).unwrap_or(0.0);
    p.motion.to(side, from, LAYER);
    let came = p.motion.to(came, 1.0, FADE).clamp(0.0, 1.0);
    let left = (1.0 - came * 1.7).max(0.0);
    if left <= 0.0 {
        p.stage.season_before = None;
    }

    // Rows that leave dissolve under the seasons.
    let edge = (seasons::TOP * p.s + p.gfx.shift_y, p.s);
    p.gfx.dissolve(Some((edge.0 - 42.0 * edge.1, edge.0 - 14.0 * edge.1)), None);
    if let Some((old, scroll)) = p.stage.season_before {
        let moved = ((at - from) * WAY, scroll);
        draw_season(p, page, d, old, moved, left, false, view, Default::default());
    }
    let scroll = page.scroll.value(p.now).round();
    p.stage.season_scroll = scroll;
    draw_season(p, page, d, page.row, (at * WAY, scroll), came, live, view, went);
    p.whole();
}

/// The episodes of season `row`, moved to the right and scrolled.
#[allow(clippy::too_many_arguments)]
fn draw_season(
    p: &mut Painter,
    page: &SeasonsPage,
    d: &details::Details,
    row: usize,
    (dx, scroll): (f32, f32),
    shown: f32,
    live: bool,
    view: (f32, f32),
    went: (f32, f32),
) {
    let Some(season) = d.seasons.get(row) else { return };
    let (columns, w) = seasons::layout(view.0);
    let h = (w * 0.5625).round();
    let mut last = None;
    for (i, e) in season.episodes.iter().enumerate() {
        let x = LEFT + (i % columns) as f32 * (w + seasons::GAP) + dx;
        let y = seasons::TOP + (i / columns) as f32 * page.pitch() - scroll;
        if y > view.1 || y + page.pitch() < seasons::TOP - 60.0 {
            continue;
        }
        let focused = live && !page.on_tabs && i == page.col;
        let tile = Tile { e, number: season.number, x, y, w, h, focused, shown };
        if focused {
            last = Some(tile);
        } else {
            draw_tile(p, page, d, &tile, went);
        }
        if live {
            page.hits.borrow_mut().push(([x, y, w, h + 70.0], seasons::Hit::Episode(i)));
        }
    }
    if let Some(tile) = last {
        draw_tile(p, page, d, &tile, went);
    }
}

struct Tile<'a> {
    e: &'a Video,
    number: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    focused: bool,
    shown: f32,
}

fn draw_tile(p: &mut Painter, page: &SeasonsPage, d: &details::Details, t: &Tile, went: (f32, f32)) {
    let lang = p.lang;
    let e = t.e;
    let id = look::name_of("episode", page.id ^ (t.number as u64) << 48, e.number as u64);
    if t.focused && went != (0.0, 0.0) {
        look::lean(p, id, went.0, went.1);
    }
    let watched = e.finished();
    let left = e.progress_time().filter(|_| e.duration > 0);
    let own = e.thumbnail.trim();
    let frame = Frame {
        url: if own.is_empty() { &d.wide } else { own },
        own: !own.is_empty(),
        number: e.number,
        watched,
        tick: false,
        share: left.map(|at| (at / e.duration as f64) as f32),
    };
    let body = look::draw_frame(p, &frame, id, [t.x, t.y, t.w, t.h], t.focused, t.shown);
    if t.focused && p.starting {
        look::starting(p, body);
    }
    let held = look::held(p, id, t.focused).clamp(0.0, 1.0);
    let y = t.y + t.h + 12.0 + 5.0 * held;
    let title = match e.title.trim() {
        "" => format!("{} {}", tr(lang, "episode"), e.number),
        name => format!("{}. {name}", e.number),
    };
    p.text_box(MEDIUM, 26.0, 34.0, t.x, y, &title, alpha(WHITE, t.shown), t.w);
    let y = y + 34.0;
    let green = alpha(theme::POSITIVE, t.shown);
    if watched {
        p.icon(Icon::Check, t.x, y + 4.0, 24.0, green);
        p.text_box(REGULAR, 24.0, 32.0, t.x + 32.0, y, tr(lang, "episodeWatched"), green, t.w - 32.0);
    } else if let Some(at) = left {
        let minutes = ((e.duration as f64 - at).max(0.0) / 60.0).ceil().max(1.0) as u32;
        let text = tr_with(lang, "remaining", &[("time", &look::duration(minutes, lang))]);
        p.text_box(REGULAR, 24.0, 32.0, t.x, y, &text, green, t.w);
    } else if e.duration > 0 {
        let text = look::duration((e.duration / 60).max(1), lang);
        p.text_box(REGULAR, 24.0, 32.0, t.x, y, &text, alpha(theme::TEXT_2, t.shown), t.w);
    }
}

/// The seasons in a row, and what the green button does at its right end.
fn draw_season_tabs(p: &mut Painter, page: &SeasonsPage, live: bool, view: (f32, f32)) {
    const Y: f32 = 142.0;
    let lang = p.lang;
    let Some(d) = page.details.as_ref() else { return };
    let watched = page.episode().is_some_and(|(_, e)| e.finished());
    let hint = tr(lang, if watched { "markUnwatched" } else { "markWatched" });
    let hint_w = look::hint_width(p, hint, false);
    let hint_x = view.0 - theme::RIGHT - hint_w;
    let on_episode = p.motion.to(Key("season", page.id, 2), if page.on_tabs { 0.0 } else { 1.0 }, FADE);
    look::hint(p, hint_x, Y + 26.0, 2, hint, false, on_episode.clamp(0.0, 1.0));
    if live && !page.on_tabs {
        page.hits.borrow_mut().push((look::hint_box(hint_x, Y + 26.0, hint_w), seasons::Hit::Mark));
    }
    // The tabs move so that the open season has its neighbours beside it.
    let names: Vec<String> = d.seasons.iter().map(|s| i18n::season_name(s.number, lang)).collect();
    let widths: Vec<f32> = names.iter().map(|n| p.measure(MEDIUM, 32.0, n)).collect();
    let gap = 44.0;
    let place = |i: usize| widths[..i].iter().map(|w| w + gap).sum::<f32>();
    let room = hint_x - 60.0 - LEFT;
    let whole = place(names.len()) - gap;
    let to = (place(page.row) + widths[page.row] / 2.0 - room / 2.0).clamp(0.0, (whole - room).max(0.0));
    let scroll = p.motion.to(Key("season", page.id, 3), to, SCROLL);
    p.beside(LEFT);
    for (i, name) in names.iter().enumerate() {
        let x = LEFT + place(i) - scroll;
        // Out of sight before the hint; on the other side the edge
        // dissolves.
        let edge = ((LEFT + room + 20.0 - x - widths[i]) / 60.0).clamp(0.0, 1.0);
        if edge <= 0.0 || x + widths[i] < LEFT - 62.0 {
            continue;
        }
        let rect = [x - 18.0, Y - 2.0, widths[i] + 36.0, 56.0];
        let light = match i == page.row {
            true => 1.0,
            false if p.pointed(rect) => 0.86,
            false => 0.56,
        };
        let light = p.motion.to(Key("season-tab", page.id, i as u64), light, FADE);
        p.text_box(MEDIUM, 32.0, 52.0, x, Y, name, alpha(WHITE, light * edge), widths[i] + 4.0);
        if i == page.row && names.len() > 1 {
            let id = look::name_of("seasons", page.id, 0);
            look::tab_mark(p, id, [LEFT + place(i), Y + 52.0, widths[i]], -scroll, page.on_tabs && live);
        }
        if i == page.row && page.on_tabs && live {
            look::focus_button(p, look::name_of("season-tab", page.id, i as u64), rect, theme::BUTTON_RADIUS);
        }
        if live && names.len() > 1 {
            page.hits.borrow_mut().push((rect, seasons::Hit::Tab(i)));
        }
    }
    p.whole();
}

/// The card's tree for the test channel: positions and states only.
#[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
pub fn item_tree(page: &ItemPage) -> String {
    format!(
        "{{\"role\":\"card\",\"loaded\":{},\"failed\":{},\"focus\":\"{}\",\"index\":{},\"series\":{},\"versions\":{},\"qualities\":{},\"quality\":{},\"buttons\":[{}],\"position\":{},\"expanded\":{},\"similar\":{},\"in_watchlist\":{},\"folders\":{},\"continue\":{},\"imdb_below_5\":{}}}",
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
        page.buttons().iter().map(|b| format!("\"{}\"", b.name())).collect::<Vec<_>>().join(","),
        page.position().is_some(),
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
        "{{\"role\":\"seasons\",\"loaded\":{},\"seasons\":{},\"tabs\":{},\"row\":{},\"column\":{},\"columns\":{},\"episodes_in_row\":{},\"watched\":{}}}",
        d.is_some(),
        d.map_or(0, |d| d.seasons.len()),
        page.on_tabs,
        page.row,
        page.col,
        seasons::layout(page.view.get().0).0,
        page.episodes_in(page.row),
        page.episode().is_some_and(|(_, e)| e.finished())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genres_and_titles_read_naturally() {
        assert_eq!(look::uncapital("Детектив"), "детектив");
        assert_eq!(look::uncapital("3D"), "3D");
        assert_eq!(look::uncapital("HBO"), "HBO");
        assert_eq!(look::uncapital(""), "");
        assert_eq!(other_title("Чужой / Alien", Lang::Ru), Some("Alien"));
        assert_eq!(other_title("Чужой / Alien", Lang::En), Some("Чужой"));
        assert_eq!(other_title("Без перевода", Lang::Ru), None);
        assert_eq!(other_title("Same / Same", Lang::Ru), None);
        assert_eq!(other_title("Паразиты / 기생충", Lang::Ru), None);
    }

    #[test]
    fn the_main_button_says_what_it_does() {
        let page = |json: &str| {
            let mut p = ItemPage::new(77, None, 0.0);
            let d = details::parse_details(json.as_bytes()).unwrap();
            let answer = Ok(std::sync::Arc::new(crate::api::Data::Details(Box::new(d))));
            p.answer(&crate::api::Ticket::Details { id: 77 }, &answer, None);
            p
        };
        assert_eq!(play_text(&page(details::tests::SERIES), Lang::Ru), "1 сезон, 2 серия, с 10:00");
        let film = page(details::tests::MOVIE);
        let text = play_text(&film, Lang::Ru);
        assert!(text.starts_with("Продолжить с "), "{text}");
        assert_eq!(play_text(&ItemPage::new(1, None, 0.0), Lang::Ru), "Смотреть");
    }

    /// A film as KinoPub sends it, with the names of its versions, where the
    /// first was left, and maybe a trailer.
    fn film(versions: &[&str], left: u32, trailer: bool) -> ItemPage {
        let videos: Vec<serde_json::Value> = versions
            .iter()
            .enumerate()
            .map(|(i, title)| {
                let files = serde_json::json!([{"quality": "2160p", "url": {"hls4": "https://c/4.m3u8"}}]);
                let time = if i == 0 { left } else { 0 };
                serde_json::json!({"id": 500 + i, "number": i + 1, "title": title, "duration": 8220,
                    "files": files, "watching": {"status": 0, "time": time}})
            })
            .collect();
        let mut item = serde_json::json!({"id": 77, "title": "Фильм", "type": "movie", "videos": videos});
        if trailer {
            item["trailer"] = serde_json::json!({"id": 3, "url": "https://t/x.mp4"});
        }
        let mut p = ItemPage::new(77, None, 0.0);
        let d = details::parse_details(serde_json::json!({"item": item}).to_string().as_bytes()).unwrap();
        let answer = Ok(std::sync::Arc::new(crate::api::Data::Details(Box::new(d))));
        p.answer(&crate::api::Ticket::Details { id: 77 }, &answer, None);
        p
    }

    #[test]
    fn the_buttons_never_reach_the_plot() {
        let room = SIDE_W + 12.0;
        let names: [&[&str]; 5] = [
            &[""],
            &["Театральная версия 4K", "Режиссёрская версия 4K"],
            &["", "Extended"],
            &["Расширенная режиссёрская версия с альтернативной концовкой (4K, HDR)", "Прокатная"],
            &["Театральная версия 4K", "Театральная версия"],
        ];
        let mut pages: Vec<ItemPage> = names
            .iter()
            .flat_map(|n| {
                [(0, false), (0, true), (3535, false), (3535, true), (8_000, true)].map(|(t, tr)| film(n, t, tr))
            })
            .collect();
        let mut series = ItemPage::new(77, None, 0.0);
        let d = details::parse_details(details::tests::SERIES.as_bytes()).unwrap();
        let answer = Ok(std::sync::Arc::new(crate::api::Data::Details(Box::new(d))));
        series.answer(&crate::api::Ticket::Details { id: 77 }, &answer, None);
        pages.push(series);
        // About the widths of Fira Sans Medium at this size, and wider.
        for per_letter in [15.0, 17.0] {
            let mut measure = |text: &str| text.chars().count() as f32 * per_letter;
            for (page, lang) in pages.iter().flat_map(|p| [Lang::Ru, Lang::Uk, Lang::En, Lang::De].map(|l| (p, l))) {
                let rest = arrange(page, Focus::Play, lang, false, room, &mut measure);
                let words = |row: &[Stand]| row.iter().map(|b| b.text.clone()).collect::<Vec<_>>();
                let what = format!("{lang:?} {per_letter} {:?}", words(&rest));
                let end = |row: &[Stand]| row.last().map_or(0.0, |b| b.x + b.w);
                assert!(end(&rest) <= room, "{} of {room}: {what}", end(&rest));
                for focus in page.buttons() {
                    let row = arrange(page, focus, lang, false, room, &mut measure);
                    assert_eq!(words(&row), words(&rest), "no word changes with the focus");
                    let at = row.iter().find(|b| b.which == focus).unwrap();
                    assert!(end(&row) - room <= ASIDE + 1.0, "{} aside: {what}, {focus:?}", end(&row) - room);
                    assert!(at.w > SIGN_W + 10.0 || at.text.chars().count() < 3, "{focus:?} shows its words: {what}");
                }
            }
        }
        // Where there is room nothing is shortened.
        let mut measure = |text: &str| text.chars().count() as f32 * 15.0;
        let row = arrange(&film(&[""], 3535, false), Focus::Play, Lang::Ru, false, room, &mut measure);
        assert_eq!(row[0].text, "Продолжить с 58:55");
        // The film of the owner's photo.
        let row = arrange(&film(names[1], 3535, true), Focus::Play, Lang::Ru, false, room, &mut measure);
        let texts: Vec<&str> = row.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, ["С 58:55", "С начала", "4K", "Театральная", "В закладки", "Трейлер"]);
    }
}
