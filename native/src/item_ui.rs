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
use crate::seasons::{self, SeasonsPage};
use crate::stage::{self, KeptPanel, Place};
use crate::text::{MEDIUM, REGULAR};
use crate::theme;

const LEFT: f32 = theme::LEFT;
const WHITE: Color = theme::TEXT;

// The card.
const TITLE: (f32, f32) = (60.0, 72.0);
const TITLE_Y: f32 = 758.0;
const FACTS_MID: f32 = 864.0;
const BUTTONS_Y: f32 = 920.0;
const BUTTON_H: f32 = 84.0;
const PLOT: [f32; 3] = [1240.0, 750.0, 590.0];
/// The dark under the text: from this height down.
const SHADE_Y: f32 = 600.0;
const SHADE: [(f32, f32); 6] = [(0.0, 0.0), (0.154, 0.10), (0.30, 0.45), (0.435, 0.80), (0.571, 0.92), (1.0, 0.96)];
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
/// The people, in one row above the similar titles.
const PEOPLE_Y: f32 = 458.0;
const PEOPLE_H: f32 = 148.0;
const PERSON_GAP: f32 = 44.0;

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
    draw_title(p, page, &item, more, up, come[0], scrolled, view);
    if way.rest > 0.0 {
        let v = |c: f32| way.rest * c.clamp(0.0, 1.0);
        let facts = card_facts(page, &item, p.lang);
        let room = if page.wide().is_empty() { 1100.0 } else { PLOT[0] - LEFT - 40.0 };
        draw_facts(p, &item, &facts, FACTS_MID + down(come[1]), room, v(come[1]));
        draw_buttons(p, page, BUTTONS_Y + down(come[2]), v(come[2]), live && up < 0.5, view);
        draw_plot(p, page, &item, PLOT[1] + down(come[3]), v(come[3]));
    }
    if more > 0.004 {
        p.gfx.shift_y = p.px((1.0 - more) * 90.0);
        p.gfx.alpha = base * (more * 1.5 - 0.5).clamp(0.0, 1.0);
        draw_details(p, page, &item, more, live && page.expanded, view);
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

/// Nothing of the title is known yet: a ring, or why it did not come.
fn draw_unknown(p: &mut Painter, page: &ItemPage, view: (f32, f32)) {
    let lang = p.lang;
    match page.failure() {
        Some(_) => {
            p.text_box(REGULAR, 56.0, 68.0, LEFT, 380.0, tr(lang, "errorLoading"), WHITE, 1500.0);
            for (i, line) in p.lines(REGULAR, 28.0, tr(lang, "loadingFailedHint"), 920.0, 3).iter().enumerate() {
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
    page: &ItemPage,
    item: &crate::kinopub::Item,
    more: f32,
    up: f32,
    come: f32,
    scrolled: f32,
    view: (f32, f32),
) {
    let lang = p.lang;
    let title = i18n::card_title(&item.title, lang).to_owned();
    let room = if page.wide().is_empty() || item_plot(page, item).is_empty() { 1140.0 } else { 1056.0 };
    // A long title is written smaller before it is cut.
    let sizes = [TITLE, (TOP_TITLE.0, 60.0)];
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

/// The year, the length or the seasons, what is new, the genres.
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
    let genres = genre_line(page, item, 3);
    if !genres.is_empty() {
        out.push((genres, plain));
    }
    out
}

/// "Ужасы, детектив": as many as given, the first with its capital.
fn genre_line(page: &ItemPage, item: &crate::kinopub::Item, most: usize) -> String {
    let names: Vec<String> = match &page.details {
        Some(d) => d.genres.iter().map(|g| g.title.clone()).collect(),
        None => item.genres.split(',').map(|g| g.trim().to_owned()).filter(|g| !g.is_empty()).collect(),
    };
    let lower = |(i, g): (usize, String)| if i == 0 { g } else { uncapital(&g) };
    names.into_iter().take(most).enumerate().map(lower).collect::<Vec<_>>().join(", ")
}

/// The first letter small, unless the word is written in capitals ("3D").
fn uncapital(word: &str) -> String {
    let mut letters = word.chars();
    match (letters.next(), letters.clone().next()) {
        (Some(first), Some(second)) if second.is_lowercase() => first.to_lowercase().chain(letters).collect(),
        _ => word.to_owned(),
    }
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

fn draw_plot(p: &mut Painter, page: &ItemPage, item: &crate::kinopub::Item, y: f32, a: f32) {
    if a <= 0.0 {
        return;
    }
    let [x, _, w] = PLOT;
    let failed = page.failure().is_some() && page.details.is_none();
    let text = if failed { tr(p.lang, "loadingFailedHint") } else { item_plot(page, item) }.to_owned();
    for (i, line) in p.lines(REGULAR, 28.0, &text, w, 4).iter().enumerate() {
        look::text_over(p, REGULAR, 28.0, 40.0, x, y + 40.0 * i as f32, line, alpha(theme::TEXT_BODY, a), w + 20.0);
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
        Focus::More => (words("moreAbout"), Some(Icon::ChevronDown), false),
        _ => (play_text(page, lang), Some(Icon::Play), starting),
    }
}

/// The row of buttons. More than the screen holds: the row moves under the
/// focus.
fn draw_buttons(p: &mut Painter, page: &ItemPage, y: f32, a: f32, live: bool, view: (f32, f32)) {
    const GAP: f32 = 24.0;
    let lang = p.lang;
    let focus = match page.focus {
        Focus::QualitySelect => Focus::Quality,
        Focus::VersionSelect => Focus::Version,
        f => f,
    };
    let starting = p.starting;
    let room = view.0 - LEFT - theme::RIGHT;
    let mut x = 0.0;
    let mut row = Vec::new();
    for signs in [true, false] {
        x = 0.0;
        row.clear();
        for which in page.buttons() {
            let (text, icon, wait) = button_look(page, which, lang, starting && focus == which);
            // Too many for the screen: those whose words say enough go
            // without their signs.
            let icon = icon.filter(|_| signs || wait || !matches!(which, Focus::Watchlist | Focus::Trailer));
            let w = Label { icon, key: None, text: &text, size: 30.0 }.width(p);
            row.push((which, text, icon, wait, x, w));
            x += w + GAP;
        }
        if x - GAP <= room {
            break;
        }
    }
    let last = (x - GAP - room).max(0.0);
    let here = row.iter().find(|b| b.0 == focus).map_or((0.0, 0.0), |b| (b.4, b.5));
    let to = (here.0 + here.1 + 160.0 - room).clamp(0.0, last);
    let scroll = p.motion.to(Key("card", page.serial, 2), to, SCROLL);
    let open_list = page.folders.is_some() || matches!(page.focus, Focus::QualitySelect | Focus::VersionSelect);
    if last > 0.0 {
        p.beside(LEFT - 40.0);
    }
    for (which, text, icon, wait, x, w) in row {
        // The details bring more buttons: the ones there make room. While
        // the row itself comes in, they stand in their places at once.
        let place = Key("button", page.serial, which as u64);
        if a < 0.9 {
            p.motion.put(place, x, LAYER);
        }
        let x = p.motion.to(place, x, LAYER);
        let come = p.motion.from(Key("button-in", page.serial, which as u64), 0.0, 1.0, FADE);
        let x = LEFT + x - scroll;
        let label = Label { icon, key: None, text: &text, size: 30.0 };
        let kind = match which {
            Focus::Play => Kind::Main,
            Focus::More => Kind::Bare,
            _ => Kind::Plain,
        };
        let id = look::name_of("card-button", page.serial, which as u64);
        let on = live && focus == which && !open_list;
        look::button(p, id, [x, y, w, BUTTON_H], &label, kind, on, wait, a * come);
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

fn draw_details(
    p: &mut Painter,
    page: &ItemPage,
    item: &crate::kinopub::Item,
    more: f32,
    live: bool,
    view: (f32, f32),
) {
    let Some(d) = page.details.as_ref() else { return };
    let lang = p.lang;
    let base = p.gfx.alpha;
    // The text at the left waits until the title has passed over its place.
    let text_a = ((more - 0.86) / 0.14).clamp(0.0, 1.0);
    let lines = p.lines(REGULAR, 28.0, d.plot.trim(), PLOT_W, 40);
    let facts = fact_rows(page, lang);
    let right = view.0 - theme::RIGHT;
    let genres = genre_places(p, page, FACT_X, right);
    // Measured first: the rows below stand under the longer side.
    let fact_lines: Vec<Vec<String>> = facts
        .iter()
        .map(|(name, value)| match *name {
            "factGenres" => vec![String::new(); genres.last().map_or(1, |g| g.2 + 1)],
            _ => p.lines(REGULAR, 26.0, value, right - FACT_X, 2),
        })
        .collect();
    let facts_h: f32 = fact_lines.iter().map(|l| FACT_LINE * l.len().max(1) as f32 + 6.0).sum();
    let people_y = PEOPLE_Y.max(TEXT_Y + facts_h.max(40.0 * lines.len() as f32) + 30.0);
    let similar_y = people_y + if page.people().is_empty() { 0.0 } else { PEOPLE_H };
    // Down at a row the page moves up until it is whole.
    let below = match page.focus {
        Focus::Similar => similar_y + 58.0 + 408.0 + 92.0,
        Focus::Cast => people_y + PEOPLE_H,
        _ => 0.0,
    };
    let scroll = p.motion.to(Key("card", page.serial, 3), (below - view.1).max(0.0), SCROLL);
    let base_shift = p.gfx.shift_y;
    p.gfx.shift_y = base_shift - p.px(scroll);

    p.gfx.alpha = base * text_a;
    for (i, line) in lines.iter().enumerate() {
        p.text_box(REGULAR, 28.0, 40.0, LEFT, TEXT_Y + 40.0 * i as f32, line, theme::TEXT_BODY, PLOT_W + 20.0);
    }
    p.gfx.alpha = base;
    let mut y = TEXT_Y;
    for ((name, _), lines) in facts.iter().zip(&fact_lines) {
        p.text_box(REGULAR, 26.0, FACT_LINE, FACTS_X, y, tr(lang, name), theme::TEXT_2, FACT_X - FACTS_X - 10.0);
        if *name == "factGenres" {
            draw_genres(p, page, &genres, y, live);
        }
        for (i, line) in lines.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
            p.text_box(REGULAR, 26.0, FACT_LINE, FACT_X, y + FACT_LINE * i as f32, line, WHITE, right - FACT_X + 20.0);
        }
        y += FACT_LINE * lines.len().max(1) as f32 + 6.0;
    }
    draw_people(p, page, people_y, live, view);
    draw_similar(p, page, similar_y, more, live, view);
    p.gfx.shift_y = base_shift;
    let _ = item;
}

/// Country, genres, voices and subtitles; the ones KinoPub knows.
fn fact_rows(page: &ItemPage, lang: Lang) -> Vec<(&'static str, String)> {
    let Some(d) = page.details.as_ref() else { return Vec::new() };
    let mut out = Vec::new();
    let mut add = |name: &'static str, value: String| {
        if !value.is_empty() {
            out.push((name, value));
        }
    };
    add("factCountry", d.countries.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
    add("factGenres", page.genres().iter().map(|g| g.title.clone()).collect::<Vec<_>>().join(", "));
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
            let name = if i == 0 { name } else { uncapital(&name) };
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
    let _ = lang;
    out
}

/// The genres' names, where each stands and on which line.
fn genre_places(p: &mut Painter, page: &ItemPage, x: f32, right: f32) -> Vec<(String, f32, usize)> {
    let (mut at, mut line) = (x, 0);
    let mut out = Vec::new();
    for (i, g) in page.genres().iter().enumerate() {
        let name = if i == 0 { g.title.clone() } else { uncapital(&g.title) };
        let w = p.measure(REGULAR, 26.0, &name);
        if at > x && at + w > right {
            (at, line) = (x, line + 1);
        }
        out.push((name, at, line));
        at += w + p.measure(REGULAR, 26.0, ",") + 8.0;
    }
    out
}

/// The genres, each of which opens its catalog.
fn draw_genres(p: &mut Painter, page: &ItemPage, places: &[(String, f32, usize)], y: f32, live: bool) {
    for (i, (name, x, line)) in places.iter().enumerate() {
        let (x, y) = (*x, y + FACT_LINE * *line as f32);
        let w = p.measure(REGULAR, 26.0, name);
        let on = live && page.focus == Focus::Genres && page.meta_focus == i;
        let id = look::name_of("genre", page.serial, i as u64);
        let rect = [x - 12.0, y - 2.0, w + 24.0, 42.0];
        let held = look::held(p, id, on).clamp(0.0, 1.0);
        p.round_rect(rect[0], rect[1], rect[2], rect[3], 10.0, alpha(Color([255, 255, 255, 46]), held));
        p.text_box(REGULAR, 26.0, FACT_LINE, x, y, name, WHITE, w + 4.0);
        if on {
            look::focus_button(p, id, rect, 10.0);
        }
        if live {
            add_hit(p, page, rect, Hit::Genre(i));
        }
        if i + 1 < places.len() {
            p.text_box(REGULAR, 26.0, FACT_LINE, x + w, y, ",", alpha(WHITE, 1.0 - held), 20.0);
        }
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
    let mut end = 0.0;
    let mut places = Vec::with_capacity(people.len());
    for (i, name) in people.iter().enumerate() {
        if i == directors && directors > 0 {
            end += 28.0;
        }
        let w = p.measure(MEDIUM, 32.0, name).min(560.0);
        places.push((end, w));
        end += w + PERSON_GAP;
    }
    let room = view.0 - theme::RIGHT - LEFT;
    let (x, w) = places[page.person_focus.min(people.len() - 1)];
    let to = (x + w / 2.0 - room * 0.55).clamp(0.0, (end - PERSON_GAP - room).max(0.0));
    let scroll = p.motion.to(Key("card", page.serial, 4), to, SCROLL);
    p.beside(LEFT);
    let label = |p: &mut Painter, x: f32, key: &'static str| {
        p.text_box(REGULAR, 26.0, 34.0, LEFT + x, y, tr(p.lang, key), theme::TEXT_2, 400.0);
    };
    if directors > 0 {
        label(p, places[0].0 - scroll, "roleDirector");
    }
    if directors < people.len() {
        // At the left while the rest of them pass.
        label(p, (places[directors].0 - scroll).max(0.0), "roleCast");
    }
    let focused = live && page.focus == Focus::Cast;
    for (i, (name, &(x, w))) in people.iter().zip(&places).enumerate() {
        let x = LEFT + x - scroll;
        if x > view.0 || x + w < LEFT - 62.0 {
            continue;
        }
        let on = focused && page.meta_focus == i;
        let id = look::name_of("person", page.serial, i as u64);
        let rect = [x - 16.0, y + 46.0, w + 32.0, 48.0];
        let held = look::held(p, id, on).clamp(0.0, 1.0);
        p.round_rect(rect[0], rect[1], rect[2], rect[3], 10.0, alpha(Color([255, 255, 255, 46]), held));
        p.text_box(MEDIUM, 32.0, 48.0, x, rect[1], name, WHITE, w + 2.0);
        if on {
            look::focus_button(p, id, rect, 10.0);
        }
        if live {
            add_hit(p, page, rect, Hit::Person(i));
        }
    }
    p.whole();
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
                p.text_box(REGULAR, 44.0, 56.0, LEFT, 400.0, tr(lang, "errorLoading"), theme::TEXT_2, 1500.0);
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
        assert_eq!(uncapital("Детектив"), "детектив");
        assert_eq!(uncapital("3D"), "3D");
        assert_eq!(uncapital("HBO"), "HBO");
        assert_eq!(uncapital(""), "");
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
}
