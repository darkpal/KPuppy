//! The whole picture of a frame: what stands behind the pages, the browsing
//! page, the film's card over it, the menu, the clock, the one frame of the
//! focus and the messages; and how one gives way to another. The player
//! draws over the video once there is a picture; until then the page it was
//! opened from stays, with a ring where the title is being started.

use crate::app::{App, Screen};
use crate::browse_ui::{self, Painter};
use crate::item::ItemPage;
use crate::item_ui;
use crate::look;
use crate::motion::{FADE, Key, LAYER, Way};
use crate::player_ui;
use crate::seasons::SeasonsPage;
use crate::stage;

/// The page gives way to the video, and comes back.
const VIDEO: Way = Way { response: 0.42, damping: 1.0 };
/// What is closer to its end than this counts as there.
const DONE: f32 = 0.996;

/// The card that has the screen, and the episodes open over it.
fn on_top(app: &App) -> (Option<&ItemPage>, Option<&SeasonsPage>) {
    let (mut card, mut episodes) = (None, None);
    let (mut items, mut seasons) = (app.items.iter(), app.seasons.iter());
    for screen in &app.screens {
        match screen {
            Screen::Item => (card, episodes) = (items.next(), None),
            Screen::Seasons => episodes = seasons.next(),
            _ => {}
        }
    }
    (card, episodes)
}

/// The video is on the screen, under a see-through window.
pub fn video_shows(app: &App) -> bool {
    *app.top() == Screen::Player && app.player.as_ref().is_some_and(|p| p.shows())
}

/// Draws everything but the technical screens.
pub fn draw(p: &mut Painter, app: &App, view: (f32, f32)) {
    let auth = app.auth.as_ref().filter(|_| *app.top() == Screen::Auth);
    let curtain = p.motion.to(Key("auth", 0, 0), if auth.is_some() { 1.0 } else { 0.0 }, FADE);
    if let Some(auth) = auth {
        browse_ui::draw_auth(p, auth, view);
    } else {
        let shows = video_shows(app);
        let video = p.motion.to(Key("video", 0, 0), if shows { 1.0 } else { 0.0 }, VIDEO).clamp(0.0, 1.0);
        if video < DONE {
            p.gfx.alpha = 1.0 - video;
            // The focus is on the page once it can be made out.
            draw_pages(p, app, view, !shows && video < 0.35);
            p.gfx.alpha = 1.0;
        }
        let closed = app.left.player.as_ref().filter(|_| !shows && video > 0.004);
        if let Some(player) = app.player.as_ref().filter(|_| shows).or(closed.map(|(player, _)| player)) {
            let ready = shows && video > 0.8;
            p.live = ready;
            if !player.started || !shows {
                // There was no picture, and it failed or looks for a server:
                // that comes in as the page goes. Closed, it goes as the page
                // comes.
                p.gfx.alpha = video;
            }
            player_ui::draw(p, player, view, ready);
            p.gfx.alpha = 1.0;
        }
        if curtain > 0.004 {
            // Signed in: the home screen comes out of the dark.
            p.gfx.alpha = curtain.clamp(0.0, 1.0);
            stage::draw_ground(p);
            p.gfx.alpha = 1.0;
        }
    }
    p.live = true;
    look::draw_ring(p);
    browse_ui::draw_exit_banner(p, app.back.is_armed(p.now));
}

/// The browsing page and the cards over it.
fn draw_pages(p: &mut Painter, app: &App, view: (f32, f32), live: bool) {
    let b = &app.browse;
    let base = p.gfx.alpha;
    p.starting = live && *app.top() == Screen::Player;
    p.starting_slow = p.starting && app.player.as_ref().is_some_and(|player| player.slow_channel(p.now));
    let (card, episodes) = on_top(app);
    let menu = b.menu_open();
    let cover = p.motion.to(Key("cover", 0, 0), if card.is_some() { 1.0 } else { 0.0 }, LAYER);

    // What stands behind.
    let new = card.filter(|c| p.stage.card != c.serial);
    p.stage.card = card.map_or(0, |c| c.serial);
    if let Some(c) = new {
        // The film's frame, or its poster, grows out of the one it was
        // opened from.
        let held = p.stage.held.take().filter(|h| h.id == c.id);
        let known = p.stage.origins.iter().any(|o| o.0 == c.serial);
        if !known {
            p.stage.origins.retain(|o| app.items.iter().any(|i| i.serial == o.0));
            p.stage.origins.push((c.serial, held));
            p.stage.opened = p.now;
        }
        p.stage.origin = p.stage.origins.iter().find(|o| o.0 == c.serial).and_then(|o| o.1.clone());
    }
    if new.is_some() {
        p.stage.over = p.stage.origin.is_some() && !p.stage.wide_on;
    }
    let mut back = match card {
        Some(card) => item_ui::backdrop(p, card, card.expanded || episodes.is_some(), view),
        None => browse_ui::backdrop(p, b),
    };
    if card.is_none() && back.wide.is_none() {
        // Back in a list: the frame returns to where it came from.
        back.place.rect = p.stage.origin.as_ref().map(|o| o.rect);
    }
    let hidden = card.is_some() && stage::covers(p, view);
    if !hidden {
        stage::draw_ground(p);
    }
    let tinted = back.tint.is_some();
    stage::draw_light(p, back.light, if tinted { 0.0 } else { 1.0 }, hidden);
    if !hidden {
        stage::draw_tint(p, back.tint, back.tint_strength);
    }
    // The home screen's frame grows behind its posters; one that grows out
    // of a poster goes over the page, or over the card it was opened from.
    let gone = app.left.card.as_ref().map(|(page, _)| page);
    let below = app.nav.last().and_then(crate::app::NavEntry::card);
    let others = app.items.iter().chain(gone).chain(below);
    let others: Vec<&ItemPage> = others.filter(|o| card.is_none_or(|c| c.serial != o.serial)).collect();
    let going = |p: &Painter, page: &ItemPage| p.motion.peek(Key("card-out", page.serial, 0)).unwrap_or(0.0) > 0.004;
    let over = p.stage.over && card.is_some() && (cover < DONE || others.iter().any(|o| going(p, o)));
    if !over {
        stage::draw_wide(p, back.wide.clone(), back.place);
    }
    if cover < DONE {
        p.live = live && card.is_none();
        match app.left.search.as_ref().filter(|_| card.is_some()) {
            // Back from a person's search: it goes, not the page below.
            Some((search, _)) => browse_ui::draw_closed_search(p, b, search, cover.max(0.0)),
            None => browse_ui::draw(p, b, cover.max(0.0)),
        }
    }

    // Cards that lie under another one, or were closed, go out.
    for page in others {
        let a = p.motion.from(Key("card-out", page.serial, 0), 0.0, 0.0, FADE);
        if a > 0.004 {
            p.live = false;
            p.gfx.alpha = base * a.clamp(0.0, 1.0);
            item_ui::draw(p, page, None, false, view);
            p.gfx.alpha = base;
        }
    }
    if over {
        stage::draw_wide(p, back.wide, back.place);
    }
    if let Some(page) = card {
        // Back from what was opened over it, it comes as that goes.
        let a = p.motion.to(Key("card-out", page.serial, 0), 1.0, FADE);
        let closed = app.left.seasons.as_ref().filter(|(s, _)| s.id == page.id).map(|(s, _)| (s, false));
        let episodes = episodes.map(|s| (s, true)).or(closed);
        p.live = live && !menu;
        p.gfx.alpha = base * a.clamp(0.0, 1.0);
        item_ui::draw(p, page, episodes, live && !menu, view);
        p.gfx.alpha = base;
    }

    p.live = live;
    browse_ui::draw_menu(p, b, (1.0 - cover).clamp(0.0, 1.0));
    browse_ui::draw_clock(p, 1.0);
    browse_ui::draw_toast(p, b);
    p.starting = false;
}
