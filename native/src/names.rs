//! A list of names in two columns: the collections. With posters it waited
//! seconds for KinoPub, which sends a whole collection for three of them
//! (the owner, 22 Dec 2026).

use std::cell::{Cell, RefCell};

use crate::anim::Tween;
use crate::browse::{self, EDGE_PUSH};
use crate::browse_ui::Painter;
use crate::covers::Step;
use crate::input::Button;
use crate::look::{self, alpha};
use crate::motion::{Key, LAYER};
use crate::text::{MEDIUM, REGULAR, even_digits};
use crate::theme;

const COLUMNS: usize = 2;
const GAP: f32 = 26.0;
/// From one line to the next, and a line's box.
const PITCH: f32 = 78.0;
const BOX_H: f32 = 68.0;
const PAD: f32 = 24.0;

pub struct Name<'a> {
    pub id: u64,
    pub text: &'a str,
    /// At the right: how many titles.
    pub count: u32,
}

#[derive(Default)]
pub struct Names {
    pub index: usize,
    scroll: Tween,
    hits: RefCell<Vec<(usize, [f32; 4])>>,
    went: Cell<(f32, f32)>,
}

fn rows(count: usize) -> usize {
    count.div_ceil(COLUMNS)
}

impl Names {
    /// The room for lines between `top` and the bottom of the screen.
    fn room(view: (f32, f32), top: f32) -> f32 {
        view.1 - top
    }

    /// Lines on a screen, in both columns.
    pub fn page(view: (f32, f32), top: f32) -> usize {
        ((Self::room(view, top) / PITCH).floor() as usize).max(1) * COLUMNS
    }

    fn max_scroll(count: usize, room: f32) -> f32 {
        (rows(count) as f32 * PITCH + browse::GRID_END - room).max(0.0)
    }

    pub fn press(&mut self, b: Button, count: usize, now: f64) -> Step {
        let i = self.index;
        let to = match b {
            Button::Left if i.is_multiple_of(COLUMNS) => return Step::LeftEdge,
            Button::Left => i - 1,
            Button::Right if i % COLUMNS + 1 < COLUMNS => (i + 1).min(count.saturating_sub(1)),
            Button::Up if i < COLUMNS => return Step::TopEdge,
            Button::Up => i - COLUMNS,
            Button::Down if i + COLUMNS < count => i + COLUMNS,
            Button::Down if i / COLUMNS + 1 < rows(count) => count - 1,
            Button::Down => {
                self.scroll.bump(EDGE_PUSH, now);
                return Step::None;
            }
            _ => return Step::None,
        };
        self.go(to);
        Step::Moved
    }

    /// The focus goes to a line; the box leans the way it went.
    pub fn go(&mut self, to: usize) {
        let way = |a: usize, b: usize| (b as f32 - a as f32).clamp(-1.0, 1.0);
        self.went.set((way(self.index % COLUMNS, to % COLUMNS), way(self.index / COLUMNS, to / COLUMNS)));
        self.index = to;
    }

    /// The line with the focus stands in the middle, the list runs under it.
    pub fn follow(&mut self, count: usize, view: (f32, f32), top: f32, now: f64) {
        let room = Self::room(view, top);
        let to = ((self.index / COLUMNS) as f32 + 0.5) * PITCH - room / 2.0;
        self.scroll.scroll_to(to.clamp(0.0, Self::max_scroll(count, room)), now, view.1);
    }

    pub fn wheel(&mut self, notches: i32, count: usize, view: (f32, f32), top: f32, now: f64) {
        let max = Self::max_scroll(count, Self::room(view, top));
        self.scroll.wheel_to((self.scroll.target() - notches as f32 * PITCH).clamp(0.0, max), now);
    }

    pub fn moving(&self, now: f64) -> bool {
        self.scroll.moving(now)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let hits = self.hits.borrow();
        hits.iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| *i)
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), top: f32, names: &[Name], has_focus: bool) {
        let w = (view.0 - theme::LEFT - theme::RIGHT + 2.0 * PAD - GAP) / COLUMNS as f32;
        let scroll = self.scroll.value(p.now).round();
        let mut hits = self.hits.borrow_mut();
        hits.clear();
        p.under(top);
        for (i, name) in names.iter().enumerate() {
            // The words stand at the page's edge, their boxes begin before.
            let place = (theme::LEFT - PAD + (i % COLUMNS) as f32 * (w + GAP), (i / COLUMNS) as f32 * PITCH);
            let far = top + place.1 - scroll;
            if far > view.1 + view.1 || far < -view.1 {
                continue;
            }
            // A new order: from the old place to the new one.
            let x = p.motion.to(Key("name", name.id, 0), place.0, LAYER);
            let y = top + p.motion.to(Key("name", name.id, 1), place.1, LAYER) - scroll;
            if y > view.1 || y + BOX_H < top - browse::EDGE.0 {
                continue;
            }
            let id = look::name_of("name", name.id, 0);
            let focused = has_focus && i == self.index;
            if focused {
                let (dx, dy) = self.went.take();
                look::lean(p, id, dx, dy);
            }
            let held = look::held(p, id, focused).clamp(0.0, 1.0);
            let press = if focused { p.pressed * 2.0 } else { 0.0 };
            let (lx, ly) = look::leaning(p, id, focused || held > 0.01);
            let body = [x + lx + press, y + ly + press, w - 2.0 * press, BOX_H - 2.0 * press];
            p.round_rect(body[0], body[1], body[2], body[3], theme::BUTTON_RADIUS, alpha(theme::RAISED_HI, held));
            let mut room = w - 2.0 * PAD;
            if name.count > 0 {
                let text = even_digits(&name.count.to_string());
                let tw = p.measure(REGULAR, 27.0, &text);
                let c = look::blend(theme::TEXT_3, theme::TEXT, held);
                p.text_box(REGULAR, 27.0, BOX_H, body[0] + body[2] - PAD - tw, body[1], &text, c, tw + 2.0);
                room -= tw + 24.0;
            }
            p.text_box(MEDIUM, 30.0, BOX_H, body[0] + PAD, body[1], name.text, theme::TEXT, room);
            hits.push((i, [x, y, w, PITCH]));
            if focused {
                look::focus_button(p, id, body, theme::BUTTON_RADIUS);
            }
        }
        p.whole();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_through_two_columns() {
        let view = (1920.0, 1080.0);
        let top = crate::pages::UNDER_TABS;
        let mut n = Names::default();
        let press = |n: &mut Names, b| n.press(b, 61, 0.0);
        assert_eq!(press(&mut n, Button::Up), Step::TopEdge);
        assert_eq!(press(&mut n, Button::Left), Step::LeftEdge);
        press(&mut n, Button::Right);
        assert_eq!((press(&mut n, Button::Right), n.index), (Step::None, 1), "the second column is the last");
        for _ in 0..29 {
            press(&mut n, Button::Down);
        }
        assert_eq!(n.index, 59);
        press(&mut n, Button::Down);
        assert_eq!(n.index, 60, "the last line has one name");
        assert_eq!(press(&mut n, Button::Down), Step::None);
        // The focus stands in the middle but at the ends.
        n.follow(61, view, top, 1.0);
        let end = n.scroll.target();
        assert_eq!(end, 31.0 * PITCH + browse::GRID_END - (1080.0 - top));
        n.go(30);
        n.follow(61, view, top, 2.0);
        assert_eq!(top + 15.5 * PITCH - n.scroll.target(), top + (1080.0 - top) / 2.0);
        n.go(3);
        n.follow(61, view, top, 3.0);
        assert_eq!(n.scroll.target(), 0.0);
        assert_eq!(Names::page(view, top), 22);
    }
}
