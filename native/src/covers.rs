//! Tiles of three posters: the collections and the folders of bookmarks.
//! The posters of a tile come when it is first seen; a new order makes the
//! tiles fly to their new places.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use crate::anim::Tween;
use crate::browse::{self, EDGE_PUSH, GRID_TOP};
use crate::browse_ui::Painter;
use crate::gfx::Color;
use crate::icons::Icon;
use crate::images::{ImageKey, Images, Source};
use crate::input::Button;
use crate::kinopub::Item;
use crate::look::{self, alpha};
use crate::motion::{Key, LAYER};
use crate::text::{MEDIUM, REGULAR};
use crate::theme;

const GAP: f32 = 33.0;
const RADIUS: f32 = 12.0;
/// From one row of tiles to the next: the picture, the name, a gap.
const ROW_GAP: f32 = 88.0;
/// Tiles whose posters are asked for at a time.
const AT_ONCE: usize = 2;

/// A tile to be drawn.
pub struct Tile<'a> {
    pub id: u64,
    pub title: &'a str,
    pub count: Option<u32>,
    /// «New folder»: a plus instead of posters.
    pub plus: bool,
}

#[derive(Default)]
pub struct Covers {
    pub index: usize,
    scroll: Tween,
    posters: HashMap<u64, Vec<Item>>,
    /// Asked for and not answered yet.
    waiting: HashSet<u64>,
    /// Seen without posters, nearest to the focus first.
    missing: RefCell<Vec<(usize, u64)>>,
    hits: RefCell<Vec<(usize, [f32; 4])>>,
    went: Cell<(f32, f32)>,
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
        self.posters.insert(id, items.iter().filter(|i| !i.poster.is_empty()).take(3).cloned().collect());
    }

    /// They could not be loaded: the tile stays plain.
    pub fn failed(&mut self, id: u64) {
        self.waiting.remove(&id);
        self.posters.entry(id).or_default();
    }

    /// The tiles whose posters should be asked for now.
    pub fn ask(&mut self) -> Vec<u64> {
        let mut out = Vec::new();
        for (_, id) in self.missing.borrow_mut().drain(..) {
            if self.waiting.len() < AT_ONCE && !self.posters.contains_key(&id) && self.waiting.insert(id) {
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
    pub fn draw(&self, p: &mut Painter, view: (f32, f32), top: f32, tiles: &[Tile], has_focus: bool) {
        let (columns, w, h) = layout(view.0);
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
            if !tile.plus && !self.posters.contains_key(&tile.id) {
                missing.push((i.abs_diff(self.index), tile.id));
            }
            hits.push((i, [x, y, w, h + 60.0]));
            let focused = has_focus && i == self.index;
            self.draw_tile(p, tile, [x, y, w, h], focused, 1.0);
        }
        p.whole();
        missing.sort_unstable();
    }

    fn draw_tile(&self, p: &mut Painter, tile: &Tile, rect: [f32; 4], focused: bool, a: f32) {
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
        let posters = self.posters.get(&tile.id);
        if tile.plus {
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
            poster_fan(p, items, body, a);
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

/// The pictures of the posters in a fan have all come in, opaque.
fn fan_covers(p: &mut Painter, items: &[Item], a: f32) -> bool {
    let size = fan_size(p);
    a >= 1.0
        && items.len() >= 3
        && items[..3].iter().all(|item| {
            let key = ImageKey { id: item.id, width: size.0, height: size.1 };
            let picture = p.images.get(key, 20, || Source::Url(item.poster.clone()));
            picture.is_some_and(|(_, age)| age >= look::FADE_IN)
        })
}

/// A poster's picture in a fan, pixels.
fn fan_size(p: &Painter) -> (u32, u32) {
    (p.px(200.0) as u32, p.px(300.0) as u32)
}

/// Up to three posters side by side, each lying on the one to its right.
fn poster_fan(p: &mut Painter, items: &[Item], body: [f32; 4], a: f32) {
    let s = p.s;
    let k = body[2] / 540.0;
    let (step, width) = (171.0 * k, 200.0 * k);
    let size = fan_size(p);
    let n = items.len().min(3);
    for (j, item) in items.iter().enumerate().take(n).rev() {
        let x = body[0] + j as f32 * step;
        let w = width.min(body[0] + body[2] - x);
        let key = ImageKey { id: item.id, width: size.0, height: size.1 };
        let url = item.poster.clone();
        let Some((t, age)) = p.images.get(key, 20 + j as i32, || Source::Url(url)) else { continue };
        let shown = ((age / look::FADE_IN).min(1.0) * a * 255.0) as u8;
        // The part of the poster a little above its middle.
        let share = (body[3] / body[2] * 540.0 / 300.0).min(1.0);
        let from = (1.0 - share) * 0.2;
        let uv = [0.0, from, w / width, from + share];
        // Its right corners are round; the left ones only on the first.
        let whole = if j == 0 { [x, body[1], w, body[3]] } else { [x - 40.0, body[1], w + 40.0, body[3]] };
        let whole = whole.map(|v| v * s);
        p.gfx.image_within(&t, x * s, body[1] * s, w * s, body[3] * s, uv, whole, RADIUS * s, shown);
    }
    // The shadow each throws on its neighbour.
    for j in 0..n.saturating_sub(1) {
        let x = body[0] + j as f32 * step + width;
        let dark = |v: f32| Color([0, 0, 0, (v * a) as u8]);
        p.gfx.gradient_x(x * s, (body[1] + 6.0) * s, 20.0 * k * s, (body[3] - 12.0) * s, dark(120.0), dark(0.0));
    }
}
