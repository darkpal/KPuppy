//! Live TV (LiveTVScreen.tsx): KinoPub's channels six to a row, logo and
//! name; OK plays the channel in the player, as the web app plays it
//! (handlePlayTrailer: the address alone, no progress).

use std::cell::{Cell, RefCell};

use crate::anim::Tween;
use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{self, EDGE_PUSH};
use crate::browse_ui::Painter;
use crate::i18n::{self, tr};
use crate::images::{ImageKey, Source, url_hash};
use crate::input::Button;
use crate::lists::Channel;
use crate::look::{self, alpha};
use crate::pages::{PageOut, empty_note, heading, retry_note, spinner};
use crate::text::{MEDIUM, REGULAR};
use crate::theme;

const GAP: f32 = 30.0;
const TILE_H: f32 = 156.0;
const STEP: f32 = TILE_H + 12.0 + 34.0 + 32.0;
const LOGO_H: f32 = 96.0;
const LOGO_KEY: u64 = 1 << 60;

/// Channels in a row and a tile's width.
fn layout(view_w: f32) -> (usize, f32) {
    let room = view_w - theme::LEFT - theme::RIGHT + GAP;
    let columns = ((room / 286.0).round() as usize).max(1);
    (columns, (room / columns as f32).floor() - GAP)
}

#[derive(Default)]
pub struct LiveTvPage {
    pub channels: Vec<Channel>,
    pub index: usize,
    pub loading: bool,
    pub failed: bool,
    pub scroll: Tween,
    pub wanted: Vec<(Call, Ticket)>,
    went: Cell<(f32, f32)>,
    top: Cell<f32>,
    boxes: RefCell<Vec<[f32; 4]>>,
}

impl LiveTvPage {
    pub fn opened(&mut self, _now: f64) {
        self.loading = self.channels.is_empty();
        self.failed = false;
        self.wanted.push((Call::Tv, Ticket::Tv));
    }

    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, _now: f64) {
        if *ticket != Ticket::Tv {
            return;
        }
        self.loading = false;
        match answer.as_deref() {
            Ok(Data::Channels(c)) => {
                self.channels = c.clone();
                self.index = self.index.min(self.channels.len().saturating_sub(1));
            }
            _ => self.failed = self.channels.is_empty(),
        }
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        if self.loading {
            return crate::pages::leave(b);
        }
        if self.failed {
            return match b {
                Button::Ok => {
                    self.opened(now);
                    PageOut::None
                }
                _ => crate::pages::leave(b),
            };
        }
        let count = self.channels.len();
        if count == 0 {
            return crate::pages::leave(b);
        }
        let columns = layout(view.0).0;
        let before = self.index;
        match b {
            Button::Back => return PageOut::Menu,
            Button::Left if self.index.is_multiple_of(columns) => return PageOut::Menu,
            Button::Left => self.index -= 1,
            Button::Right => self.index = (self.index + 1).min(count - 1),
            Button::Up if self.index >= columns => self.index -= columns,
            Button::Down if self.index + columns < count => self.index += columns,
            Button::Down if self.index / columns < (count - 1) / columns => self.index = count - 1,
            Button::Ok => {
                let c = &self.channels[self.index];
                if c.url.is_empty() {
                    return PageOut::None;
                }
                return PageOut::Live { url: c.url.clone(), title: c.title.clone() };
            }
            Button::ChannelDown => self.index = (self.index + 3 * columns).min(count - 1),
            Button::ChannelUp => self.index = self.index.saturating_sub(3 * columns).max(self.index % columns),
            Button::Down => self.scroll.bump(EDGE_PUSH, now),
            _ => {}
        }
        if self.index != before {
            self.went.set(match b {
                Button::Left => (-1.0, 0.0),
                Button::Right => (1.0, 0.0),
                Button::Up | Button::ChannelUp => (0.0, -1.0),
                _ => (0.0, 1.0),
            });
            self.follow(view, now);
        }
        PageOut::None
    }

    /// The scroll with the focus in `row`: rows run under it, but not past
    /// the last one.
    fn scroll_for(&self, row: usize, view: (f32, f32)) -> f32 {
        let rows = self.channels.len().div_ceil(layout(view.0).0) as f32;
        // The row above the focused one stays in sight.
        browse::scroll_for((row as f32 - 1.0) * STEP, rows * STEP + 20.0, view.1 - self.top.get())
    }

    fn follow(&mut self, view: (f32, f32), now: f64) {
        let to = self.scroll_for(self.index / layout(view.0).0, view);
        self.scroll.scroll_to(to, now, view.1);
    }

    pub fn pointer(&mut self, x: f32, y: f32) -> bool {
        let hit = self.boxes.borrow().iter().position(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]);
        if let Some(i) = hit {
            self.index = i;
        }
        hit.is_some()
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), now: f64) {
        let max = self.scroll_for(usize::MAX >> 16, view);
        self.scroll.wheel_to((self.scroll.target() - notches as f32 * 100.0).clamp(0.0, max), now);
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        let n = self.channels.len() as u64;
        let note = if n > 0 { i18n::counted(n, i18n::Counted::Channels, lang) } else { String::new() };
        let top = heading(p, view.0, tr(lang, "menuLiveTV"), &note, &[]) + 8.0;
        self.top.set(top);
        if self.loading {
            spinner(p);
            return;
        }
        if self.failed {
            retry_note(p, has_focus);
            return;
        }
        if self.channels.is_empty() {
            empty_note(p, tr(lang, "errorNoItems"));
            return;
        }
        let (columns, w) = layout(view.0);
        let scroll = self.scroll.value(p.now).round();
        let mut boxes = Vec::new();
        p.under(top);
        for (i, c) in self.channels.iter().enumerate() {
            let x = theme::LEFT + (i % columns) as f32 * (w + GAP);
            let y = top + (i / columns) as f32 * STEP - scroll;
            if y + STEP < top - browse::EDGE.0 || y > view.1 {
                boxes.push([0.0, -1000.0, 0.0, 0.0]);
                continue;
            }
            self.draw_channel(p, c, i, [x, y, w, TILE_H], has_focus && i == self.index, 1.0);
            boxes.push([x, y, w, STEP - 32.0]);
        }
        p.whole();
        *self.boxes.borrow_mut() = boxes;
    }

    fn draw_channel(&self, p: &mut Painter, c: &Channel, i: usize, rect: [f32; 4], focused: bool, a: f32) {
        let id = look::name_of("channel", i as u64, 0);
        if focused {
            let (dx, dy) = self.went.take();
            look::lean(p, id, dx, dy);
        }
        let held = look::held(p, id, focused);
        let (lx, ly) = look::leaning(p, id, focused || held > 0.01);
        let k = 1.0 + look::GROW * held - if focused { 0.03 * p.pressed } else { 0.0 };
        let [x, y, w, h] = rect;
        let body = [x + lx - w * (k - 1.0) / 2.0, y + ly - h * (k - 1.0) / 2.0, w * k, h * k];
        let s = p.s;
        let fill = look::blend(theme::CHIP, theme::RAISED, held);
        p.gfx.round_rect(body[0] * s, body[1] * s, body[2] * s, body[3] * s, 12.0 * s, alpha(fill, a));
        let logo_w = w - 60.0;
        let key =
            ImageKey { id: url_hash(&c.logo) | LOGO_KEY, width: p.px(logo_w) as u32, height: p.px(LOGO_H) as u32 };
        let logo = (!c.logo.is_empty()).then(|| p.images.get(key, i as i32, || Source::Logo(c.logo.clone()))).flatten();
        let (mx, my) = (body[0] + body[2] / 2.0, body[1] + body[3] / 2.0);
        match logo {
            Some((t, age)) => {
                let shown = (255.0 * (age / look::FADE_IN).min(1.0) * a) as u8;
                let (lw, lh) = (logo_w * k, LOGO_H * k);
                p.gfx.image(&t, (mx - lw / 2.0) * s, (my - lh / 2.0) * s, lw * s, lh * s, 6.0 * s, shown);
            }
            None => {
                let first = c.title.chars().next().map_or(String::new(), |c| c.to_uppercase().collect());
                p.text_centred(REGULAR, 60.0, h, mx, my - h / 2.0, &first, alpha(theme::TEXT_3, a));
            }
        }
        let name = p.lines(MEDIUM, 26.0, &c.title, w, 1);
        if let Some(name) = name.first() {
            let ty = y + h + 12.0 + 5.0 * held;
            p.text_centred(MEDIUM, 26.0, 34.0, x + w / 2.0, ty, name, alpha(theme::TEXT, a));
        }
        if focused && p.starting {
            look::starting(p, body);
            if p.starting_slow {
                let a = look::appear(p, "starting-slow", 0);
                let ty = y + h + 12.0 + 5.0 * held + 31.0;
                let note = tr(p.lang, "channelStarting");
                p.text_centred(REGULAR, 22.0, 28.0, x + w / 2.0, ty, note, alpha(theme::TEXT_2, a));
            }
        }
        if focused {
            look::focus_card(p, id, body, 12.0);
        }
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn tree(&self) -> String {
        format!(
            "{{\"role\":\"livetv\",\"loading\":{},\"failed\":{},\"channels\":{},\"index\":{},\"playable\":{}}}",
            self.loading,
            self.failed,
            self.channels.len(),
            self.index,
            self.channels.iter().filter(|c| !c.url.is_empty()).count()
        )
    }
}
