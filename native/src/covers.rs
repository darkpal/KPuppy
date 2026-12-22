//! Tiles of three posters: the collections and the folders of bookmarks.
//! The posters of a tile come when it is first seen; a new order makes the
//! tiles fly to their new places. The collections' are kept for the next
//! run: KinoPub sends a whole collection for them, up to 3 MB and 6 s.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use crate::anim::Tween;
use crate::browse::{self, CardStyle, EDGE_PUSH, GRID_TOP};
use crate::browse_ui::Painter;
use crate::gfx::Color;
use crate::icons::Icon;
use crate::images::{ImageKey, Images, Source};
use crate::input::Button;
use crate::kinopub::Item;
use crate::look::{self, CardDraw, alpha};
use crate::motion::{Key, LAYER, mix};
use crate::text::{MEDIUM, REGULAR};
use crate::theme;

const GAP: f32 = 33.0;
const RADIUS: f32 = 12.0;
/// From one row of tiles to the next: the picture, the name, a gap.
const ROW_GAP: f32 = 88.0;
/// Tiles whose posters are asked for at a time.
const AT_ONCE: usize = 2;
/// Posters on a tile.
pub const POSTERS: usize = 3;
/// Days before the posters kept from an earlier run are asked for again.
const FRESH_DAYS: u32 = 7;
/// On a tile 540 units wide: from one poster to the next, a poster's size.
const FAN: (f32, f32, f32) = (171.0, 200.0, 300.0);

/// A tile to be drawn.
pub struct Tile<'a> {
    pub id: u64,
    pub title: &'a str,
    pub count: Option<u32>,
    /// «New folder»: a plus instead of posters.
    pub plus: bool,
}

/// The posters of a tile as they are kept for the next run.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedTile {
    id: u64,
    /// The day they came, since 1970.
    day: u32,
    items: Vec<Item>,
}

/// Today, since 1970.
fn today() -> u32 {
    (crate::probe::unix_now() / 86_400) as u32
}

#[derive(Default)]
pub struct Covers {
    pub index: usize,
    scroll: Tween,
    posters: HashMap<u64, Vec<Item>>,
    /// The day each tile's posters came.
    days: HashMap<u64, u32>,
    /// Posters of an earlier run, shown until newer ones come.
    old: HashSet<u64>,
    /// There are posters not yet kept for the next run.
    pub changed: bool,
    /// Asked for and not answered yet.
    waiting: HashSet<u64>,
    /// Seen without posters, nearest to the focus first.
    missing: RefCell<Vec<(usize, u64)>>,
    hits: RefCell<Vec<(usize, [f32; 4])>>,
    went: Cell<(f32, f32)>,
    /// The tile in focus as it was drawn last.
    body: Cell<[f32; 4]>,
}

/// Something opening into the grid of its titles, or closing: how far open
/// it is, 0 to 1 and a little over, and what of the grid was seen before.
#[derive(Clone, Copy, Debug)]
pub struct Unfold {
    pub v: f32,
    pub seen: Seen,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seen {
    /// Nothing: the two give way to each other in place.
    Nothing,
    /// The first three posters, on this tile.
    Tile([f32; 4]),
    /// The first cards, so much lower; what they stood on draws them while
    /// it is the one in use.
    Cards(usize, f32),
}

impl Unfold {
    /// Card `pos` of the grid was seen before.
    pub fn knows(&self, pos: usize) -> bool {
        match self.seen {
            Seen::Nothing => false,
            Seen::Tile(_) => pos < POSTERS,
            Seen::Cards(n, _) => pos < n,
        }
    }

    /// How much lower the grid's cards still are.
    pub fn lower(&self, pos: usize) -> f32 {
        match self.seen {
            Seen::Cards(_, dy) => dy * (1.0 - self.v),
            _ if self.knows(pos) => 0.0,
            _ => 40.0 * (1.0 - self.v),
        }
    }

    /// How visible card `pos` is.
    pub fn shown(&self, pos: usize) -> f32 {
        if self.knows(pos) { 1.0 } else { ((self.v - 0.25) / 0.75).clamp(0.0, 1.0) }
    }
}

/// Poster `j` of a tile: the whole of it, and the part of it the tile shows.
fn fan_poster(tile: [f32; 4], j: usize) -> ([f32; 4], [f32; 4]) {
    let [x, y, w, h] = tile;
    let k = w / 540.0;
    let (share, from) = fan_part(tile);
    let (x, whole_h) = (x + j as f32 * FAN.0 * k, h / share);
    let shown = (FAN.1 * k).min(tile[0] + w - x);
    ([x, y - from * whole_h, FAN.1 * k, whole_h], [x, y, shown, h])
}

/// Which part of a poster's height a tile shows, a little above its middle:
/// its size and where it begins.
fn fan_part(tile: [f32; 4]) -> (f32, f32) {
    let share = (tile[3] / tile[2] * 540.0 / FAN.2).min(1.0);
    (share, (1.0 - share) * 0.2)
}

/// A card of the grid on its way from its poster's place on the tile: the
/// same card, drawn smaller and cut as the tile cuts it.
pub fn fly(p: &mut Painter, tile: [f32; 4], v: f32, j: usize, mut card: CardDraw) {
    let (from, shown) = fan_poster(tile, j);
    let (style, in_way) = (card.style, v.clamp(0.0, 1.0));
    let (x, y, w) = (mix(from[0], card.x, v), mix(from[1], card.y, v), mix(from[2], style.poster_w, v));
    // What the tile cuts off comes in on the way.
    let room = 70.0;
    let whole = [card.x - room, card.y - room, style.poster_w + 2.0 * room, style.height() + 2.0 * room];
    let cut: [f32; 4] = std::array::from_fn(|i| {
        let end = |r: [f32; 4]| if i < 2 { r[i] } else { r[i - 2] + r[i] };
        mix(end(shown), end(whole), in_way)
    });
    p.clip(cut[0], cut[1], cut[2] - cut[0], cut[3] - cut[1]);
    let (live, s) = (std::mem::replace(&mut p.live, false), p.s);
    let shift = (p.gfx.shift_x, p.gfx.shift_y);
    p.gfx.shift_x += (x - card.x) * s;
    p.gfx.shift_y += (y - card.y) * s;
    let corner = (card.x * s + p.gfx.shift_x, card.y * s + p.gfx.shift_y);
    p.gfx.zoom(Some((w / style.poster_w, corner.0, corner.1)));
    card.below = ((v - 0.6) / 0.4).clamp(0.0, 1.0);
    let (id, focused) = (card.id, card.focused);
    let place = [card.x, card.y, style.poster_w, style.body()];
    look::draw_cards(p, &[card]);
    p.gfx.zoom(None);
    (p.gfx.shift_x, p.gfx.shift_y) = shift;
    p.unclip();
    p.live = live;
    if focused {
        look::focus_card(p, id, place, theme::POSTER_RADIUS);
    }
}

/// Columns and the size of a tile for a content width.
pub fn layout(view_w: f32) -> (usize, f32, f32) {
    let room = view_w - theme::LEFT - theme::RIGHT + GAP;
    let columns = ((room / 573.0).round() as usize).max(1);
    let w = (room / columns as f32).floor() - GAP;
    (columns, w, (w * 268.0 / 540.0).round())
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    None,
    Moved,
    LeftEdge,
    TopEdge,
}

impl Covers {
    /// The posters of a tile arrived (its first titles).
    pub fn set(&mut self, id: u64, items: &[Item]) {
        self.waiting.remove(&id);
        self.old.remove(&id);
        self.posters.insert(id, items.iter().filter(|i| !i.poster.is_empty()).take(POSTERS).cloned().collect());
        self.changed |= self.days.insert(id, today()) != Some(today());
    }

    /// They could not be loaded: the tile stays as it is.
    pub fn failed(&mut self, id: u64) {
        self.waiting.remove(&id);
        self.old.remove(&id);
        self.posters.entry(id).or_default();
    }

    /// What to keep for the next run: what the cards show, not the texts.
    pub fn save(&self) -> Vec<SavedTile> {
        let short = |i: &Item| Item {
            plot: String::new(),
            wide: String::new(),
            genres: String::new(),
            countries: String::new(),
            directors: String::new(),
            cast: String::new(),
            ..i.clone()
        };
        let tiles = self.posters.iter().filter(|(_, items)| !items.is_empty());
        let tiles = tiles.filter_map(|(id, items)| {
            Some(SavedTile { id: *id, day: *self.days.get(id)?, items: items.iter().map(short).collect() })
        });
        tiles.collect()
    }

    pub fn load(&mut self, tiles: Vec<SavedTile>) {
        for SavedTile { id, day, items } in tiles {
            if self.posters.contains_key(&id) {
                continue;
            }
            // A clock set back must not keep them for ever.
            if today().abs_diff(day) >= FRESH_DAYS {
                self.old.insert(id);
            }
            self.days.insert(id, day);
            self.posters.insert(id, items);
        }
    }

    /// No posters are on their way.
    pub fn idle(&self) -> bool {
        self.waiting.is_empty()
    }

    /// The titles whose posters are on a tile, if they fill it.
    pub fn fan(&self, id: u64) -> &[Item] {
        self.posters.get(&id).filter(|i| i.len() == POSTERS).map_or(&[], Vec::as_slice)
    }

    /// The tile in focus as it was drawn last.
    pub fn body(&self) -> [f32; 4] {
        self.body.get()
    }

    /// The tiles whose posters should be asked for now.
    pub fn ask(&mut self) -> Vec<u64> {
        let mut out = Vec::new();
        for (_, id) in self.missing.borrow_mut().drain(..) {
            let known = self.posters.contains_key(&id) && !self.old.contains(&id);
            if self.waiting.len() < AT_ONCE && !known && self.waiting.insert(id) {
                out.push(id);
            }
        }
        out
    }

    pub fn press(&mut self, b: Button, count: usize, columns: usize, now: f64) -> Step {
        let i = self.index;
        let to = match b {
            Button::Left if i.is_multiple_of(columns) => return Step::LeftEdge,
            Button::Left => i - 1,
            Button::Right => (i + 1).min(count.saturating_sub(1)),
            Button::Up if i < columns => return Step::TopEdge,
            Button::Up => i - columns,
            Button::Down if i + columns < count => i + columns,
            Button::Down if i / columns < count.saturating_sub(1) / columns => count - 1,
            Button::Down => {
                self.scroll.bump(EDGE_PUSH, now);
                return Step::None;
            }
            _ => return Step::None,
        };
        if to != i {
            self.went.set(match b {
                Button::Left => (-1.0, 0.0),
                Button::Right => (1.0, 0.0),
                Button::Up => (0.0, -1.0),
                _ => (0.0, 1.0),
            });
        }
        self.index = to;
        Step::Moved
    }

    fn scroll_for(row: usize, count: usize, view: (f32, f32)) -> f32 {
        let (columns, _, h) = layout(view.0);
        let whole = count.div_ceil(columns) as f32 * (h + ROW_GAP) - ROW_GAP + 52.0 + browse::GRID_END;
        browse::scroll_for(row as f32 * (h + ROW_GAP), whole, view.1 - GRID_TOP)
    }

    pub fn follow(&mut self, count: usize, view: (f32, f32), now: f64) {
        let to = Self::scroll_for(self.index / layout(view.0).0, count, view);
        self.scroll.scroll_to(to, now, view.1);
    }

    /// Rows on the screen.
    pub fn page_rows(view: (f32, f32)) -> usize {
        let (_, _, h) = layout(view.0);
        (((view.1 - 222.0) / (h + ROW_GAP)).floor() as usize).max(1)
    }

    pub fn wheel(&mut self, notches: i32, count: usize, view: (f32, f32), now: f64) {
        let max = Self::scroll_for(count, count, view);
        self.scroll.wheel_to((self.scroll.target() - notches as f32 * 110.0).clamp(0.0, max), now);
    }

    pub fn moving(&self, now: f64) -> bool {
        self.scroll.moving(now)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let hits = self.hits.borrow();
        hits.iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| *i)
    }

    /// The tone of the first poster of tile `id`, for the page's light.
    pub fn tint(&self, id: u64, images: &Images) -> Option<([u8; 3], f32)> {
        let first = self.posters.get(&id)?.first()?;
        let hits = self.hits.borrow();
        let x = hits.iter().find(|(i, _)| *i == self.index).map_or(400.0, |(_, r)| r[0] + 130.0);
        Some((images.tone(first.id)?, x))
    }

    /// Draws the tiles from `top` to the bottom of the screen.
    /// `away`: the tile whose posters are on their way to or from the grid.
    pub fn draw(
        &self,
        p: &mut Painter,
        view: (f32, f32),
        top: f32,
        tiles: &[Tile],
        has_focus: bool,
        away: Option<u64>,
    ) {
        let (columns, w, h) = layout(view.0);
        let style = crate::cardgrid::layout(view.0, false).1;
        let scroll = self.scroll.value(p.now).round();
        let mut hits = self.hits.borrow_mut();
        let mut missing = self.missing.borrow_mut();
        hits.clear();
        missing.clear();
        // Rows that leave dissolve under the header.
        p.under(top);
        for (i, tile) in tiles.iter().enumerate() {
            let (col, row) = (i % columns, i / columns);
            let place = (theme::LEFT + col as f32 * (w + GAP), row as f32 * (h + ROW_GAP));
            let far = top + place.1 - scroll;
            if far > view.1 + 2.0 * h || far < -2.0 * h {
                continue;
            }
            // A new order: from the old place to the new one.
            let x = p.motion.to(Key("tile", tile.id, 0), place.0, LAYER);
            let y = top + p.motion.to(Key("tile", tile.id, 1), place.1, LAYER) - scroll;
            if y > view.1 || y + h + 60.0 < top - browse::EDGE.0 {
                continue;
            }
            if !tile.plus && (!self.posters.contains_key(&tile.id) || self.old.contains(&tile.id)) {
                missing.push((i.abs_diff(self.index), tile.id));
            }
            hits.push((i, [x, y, w, h + 60.0]));
            let focused = has_focus && i == self.index;
            self.draw_tile(p, tile, [x, y, w, h], &style, focused, away == Some(tile.id));
        }
        p.whole();
        missing.sort_unstable();
    }

    /// `style`: the cards of the grid it opens into.
    fn draw_tile(&self, p: &mut Painter, tile: &Tile, rect: [f32; 4], style: &CardStyle, focused: bool, away: bool) {
        let a = 1.0;
        let id = look::name_of("tile", tile.id, u64::from(tile.plus));
        if focused {
            let (dx, dy) = self.went.take();
            look::lean(p, id, dx, dy);
        }
        let held = look::held(p, id, focused);
        let press = if focused { p.pressed } else { 0.0 };
        let k = 1.0 + 0.03 * held - 0.02 * press;
        let [x, y, w, h] = rect;
        let (lx, ly) = look::leaning(p, id, focused || held > 0.01);
        let body = [x + lx - w * (k - 1.0) / 2.0, y + ly - h * (k - 1.0) / 2.0, w * k, h * k];
        let s = p.s;
        let px = body.map(|v| v * s);
        let r = RADIUS * s;
        if focused {
            self.body.set(body);
        }
        let posters = self.posters.get(&tile.id);
        if away {
            // Only its name stays; its pictures are made ready.
            fan_covers(p, posters.map_or(&[], Vec::as_slice), 1.0);
        } else if tile.plus {
            p.gfx.round_rect(px[0], px[1], px[2], px[3], r, alpha(theme::CHIP, a));
            let side = 64.0;
            let mid = (body[0] + body[2] / 2.0, body[1] + body[3] / 2.0);
            p.icon(Icon::Plus, mid.0 - side / 2.0, mid.1 - side / 2.0, side, alpha(theme::TEXT_BODY, a));
        } else if let Some(items) = posters.filter(|i| !i.is_empty()) {
            let tone = p.images.tone(items[0].id).unwrap_or([30, 31, 37]);
            if held > 0.02 {
                let glow = tone.map(|v| (v as f32 * 2.1).min(255.0) as u8);
                let c = Color([glow[0], glow[1], glow[2], (140.0 * held.min(1.0) * a) as u8]);
                p.gfx.shadow(px[0] + 8.0 * s, px[1] + 14.0 * s, px[2] - 16.0 * s, px[3], 44.0 * s, c);
            }
            // Its ground, until the posters hide it.
            if !fan_covers(p, items, a) {
                let ground = Color([tone[0], tone[1], tone[2], (255.0 * a) as u8]);
                p.gfx.round_rect(px[0], px[1], px[2], px[3], r, ground);
            }
            poster_fan(p, items, body, style, a);
        } else {
            let wave = if posters.is_some() { 0.5 } else { (p.now * 2.4 - x as f64 / 420.0).sin() as f32 * 0.5 + 0.5 };
            let c = Color([255, 255, 255, ((18.0 + 14.0 * wave) * a) as u8]);
            p.gfx.round_rect(px[0], px[1], px[2], px[3], r, c);
        }
        let ty = y + h + 14.0 + 4.0 * held;
        let mut room = w;
        if let Some(n) = tile.count {
            let text = n.to_string();
            let tw = p.measure(REGULAR, 26.0, &text);
            p.text_box(REGULAR, 26.0, 38.0, x + w - tw, ty, &text, alpha(theme::TEXT_2, a), tw + 2.0);
            room -= tw + 20.0;
        }
        p.text_box(MEDIUM, 30.0, 38.0, x, ty, tile.title, alpha(theme::TEXT, a), room);
        if focused {
            look::focus_card(p, id, body, RADIUS);
        }
    }
}

/// The pictures of the posters in a fan have all come in, opaque; those
/// that have not are asked for.
fn fan_covers(p: &mut Painter, items: &[Item], a: f32) -> bool {
    let size = fan_size(p);
    let came = |item: &Item| {
        let key = ImageKey { id: item.id, width: size.0, height: size.1 };
        let picture = p.images.get(key, 20, || Source::Url(item.poster.clone()));
        picture.is_some_and(|(_, age)| age >= look::FADE_IN)
    };
    items.iter().take(POSTERS).map(came).filter(|&c| c).count() == POSTERS && a >= 1.0
}

/// A poster's picture in a fan, pixels.
pub fn fan_size(p: &Painter) -> (u32, u32) {
    (p.px(FAN.1) as u32, p.px(FAN.2) as u32)
}

/// Up to three posters side by side, each lying on the one to its right.
/// `style`: a grid's cards, whose pictures stand in for those not ready.
fn poster_fan(p: &mut Painter, items: &[Item], body: [f32; 4], style: &CardStyle, a: f32) {
    let s = p.s;
    let k = body[2] / 540.0;
    let (step, width) = (FAN.0 * k, FAN.1 * k);
    let size = fan_size(p);
    let (share, from) = fan_part(body);
    let n = items.len().min(POSTERS);
    for (j, item) in items.iter().enumerate().take(n).rev() {
        let x = body[0] + j as f32 * step;
        let w = width.min(body[0] + body[2] - x);
        let key = ImageKey { id: item.id, width: size.0, height: size.1 };
        let url = item.poster.clone();
        let own = p.images.get(key, 20 + j as i32, || Source::Url(url));
        let came = own.map_or(0.0, |(_, age)| (age / look::FADE_IN).min(1.0));
        let stand_in = p.images.there(p.poster_key(item, style)).filter(|_| came < 1.0);
        let uv = [0.0, from, w / width, from + share];
        // Its right corners are round; the left ones only on the first.
        let whole = if j == 0 { [x, body[1], w, body[3]] } else { [x - 40.0, body[1], w + 40.0, body[3]] };
        let whole = whole.map(|v| v * s);
        for (t, shown) in stand_in.map(|t| (t, a)).into_iter().chain(own.map(|(t, _)| (t, came * a))) {
            let shown = (shown * 255.0) as u8;
            p.gfx.image_within(&t, x * s, body[1] * s, w * s, body[3] * s, uv, whole, RADIUS * s, shown);
        }
    }
    // The shadow each throws on its neighbour.
    for j in 0..n.saturating_sub(1) {
        let x = body[0] + j as f32 * step + width;
        let dark = |v: f32| Color([0, 0, 0, (v * a) as u8]);
        p.gfx.gradient_x(x * s, (body[1] + 6.0) * s, 20.0 * k * s, (body[3] - 12.0) * s, dark(120.0), dark(0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_opens_from_what_was_seen_before() {
        for seen in [Seen::Nothing, Seen::Tile([100.0, 200.0, 540.0, 268.0]), Seen::Cards(8, 72.0)] {
            let (start, end) = (Unfold { v: 0.0, seen }, Unfold { v: 1.0, seen });
            for pos in 0..12 {
                assert_eq!((end.lower(pos), end.shown(pos)), (0.0, 1.0), "all in place at the end");
                assert_eq!(start.shown(pos), if start.knows(pos) { 1.0 } else { 0.0 });
            }
        }
        let rows = Unfold { v: 0.0, seen: Seen::Cards(8, 72.0) };
        assert!(rows.knows(7) && !rows.knows(8));
        assert_eq!(rows.lower(9), 72.0, "the rows below come with them");
    }

    #[test]
    fn posters_are_kept_for_the_next_run() {
        let item = |id| Item { id, poster: format!("p{id}"), year: 2001, plot: "Plot".into(), ..Item::default() };
        let mut covers = Covers::default();
        covers.set(7, &[item(1), Item::default(), item(2), item(3), item(4)]);
        covers.failed(8);
        assert!(covers.changed);
        let saved = serde_json::to_string(&covers.save()).unwrap();
        assert!(!saved.contains("Plot"));

        let mut next = Covers::default();
        next.load(serde_json::from_str(&saved).unwrap());
        assert_eq!(next.fan(7).iter().map(|i| (i.id, i.year)).collect::<Vec<_>>(), [(1, 2001), (2, 2001), (3, 2001)]);
        assert!(!next.changed);
        next.missing.borrow_mut().extend([(0, 7), (1, 8)]);
        assert_eq!(next.ask(), [8], "one that failed is asked for again");

        // A week later they are shown and asked for.
        let mut tiles = covers.save();
        tiles[0].day -= FRESH_DAYS;
        let mut later = Covers::default();
        later.load(tiles);
        assert_eq!(later.fan(7).len(), 3);
        later.missing.borrow_mut().push((0, 7));
        assert_eq!(later.ask(), [7]);
        later.set(7, &[item(5), item(6), item(9)]);
        assert_eq!(later.fan(7)[0].id, 5);
        later.missing.borrow_mut().push((0, 7));
        assert!(later.ask().is_empty() && later.changed);
    }

    #[test]
    fn a_tile_shows_its_posters_in_its_own_box() {
        let tile = [144.0, 222.0, 556.0, 276.0];
        let mut right = 0.0;
        for j in 0..POSTERS {
            let (whole, shown) = fan_poster(tile, j);
            assert!(shown[0] >= tile[0] && shown[0] + shown[2] <= tile[0] + tile[2] + 0.01);
            assert_eq!((shown[1], shown[3]), (tile[1], tile[3]));
            // The poster itself is whole, the tile cuts its top and bottom.
            assert!((whole[3] / whole[2] - 1.5).abs() < 0.01, "{whole:?}");
            assert!(whole[1] <= tile[1] && whole[1] + whole[3] >= tile[1] + tile[3] - 0.01);
            right = shown[0] + shown[2];
        }
        assert!((right - tile[0] - tile[2]).abs() < 0.6, "no gap at the right: {right}");
    }
}
