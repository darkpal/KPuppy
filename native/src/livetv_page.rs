//! Live TV (LiveTVScreen.tsx): KinoPub's channels four to a row, logo and
//! name; OK plays the channel in the player, as the web app plays it
//! (handlePlayTrailer: the address alone, no progress).

use std::cell::{Cell, RefCell};

use crate::anim::Tween;
use crate::api::{Answer, Call, Data, Ticket};
use crate::browse::{GRID_PAD_X, MENU_W};
use crate::browse_ui::{CARD_BG, Painter, RED, WHITE};
use crate::cardgrid;
use crate::gfx::Color;
use crate::i18n::tr;
use crate::images::{ImageKey, Source, url_hash};
use crate::input::Button;
use crate::lists::Channel;
use crate::pages::{PageOut, centred_note, spinner, title};
use crate::text::BOLD;

const COLUMNS: usize = 4;
const GAP: f32 = 28.0;
const CARD_H: f32 = 28.0 + 120.0 + 18.0 + 2.0 * 27.5 + 24.0;
const LOGO_H: f32 = 120.0;
const LOGO_KEY: u64 = 1 << 60;

#[derive(Default)]
pub struct LiveTvPage {
    pub channels: Vec<Channel>,
    pub index: usize,
    pub loading: bool,
    pub failed: bool,
    pub scroll: Tween,
    pub wanted: Vec<(Call, Ticket)>,
    focus_since: f64,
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

    fn card_w(view_w: f32) -> f32 {
        let width = view_w - MENU_W - 2.0 * GRID_PAD_X;
        (width - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32
    }

    pub fn press(&mut self, b: Button, view: (f32, f32), now: f64) -> PageOut {
        if self.loading {
            return if matches!(b, Button::Left | Button::Back) { PageOut::Menu } else { PageOut::None };
        }
        if self.failed {
            return match b {
                Button::Ok => {
                    self.opened(now);
                    PageOut::None
                }
                Button::Left | Button::Back => PageOut::Menu,
                _ => PageOut::None,
            };
        }
        let count = self.channels.len();
        if count == 0 {
            return if matches!(b, Button::Left | Button::Back) { PageOut::Menu } else { PageOut::None };
        }
        let before = self.index;
        match b {
            Button::Back => return PageOut::Menu,
            Button::Left if self.index.is_multiple_of(COLUMNS) => return PageOut::Menu,
            Button::Left => self.index -= 1,
            Button::Right => self.index = (self.index + 1).min(count - 1),
            Button::Up if self.index >= COLUMNS => self.index -= COLUMNS,
            Button::Down if self.index + COLUMNS < count => self.index += COLUMNS,
            Button::Down if self.index / COLUMNS < (count - 1) / COLUMNS => self.index = count - 1,
            Button::Ok => {
                let c = &self.channels[self.index];
                if c.url.is_empty() {
                    return PageOut::None;
                }
                return PageOut::Live { url: c.url.clone(), title: c.title.clone() };
            }
            _ => {}
        }
        if self.index != before {
            self.focus_since = now;
        }
        self.follow(view, now);
        PageOut::None
    }

    fn follow(&mut self, view: (f32, f32), now: f64) {
        let view_h = cardgrid::bottom(view.1) - self.top.get();
        let y = (self.index / COLUMNS) as f32 * (CARD_H + GAP);
        let current = self.scroll.target();
        let target = if y < current + 14.0 {
            y - 14.0
        } else if y + CARD_H > current + view_h - 14.0 {
            y + CARD_H - view_h + 14.0
        } else {
            current
        };
        self.scroll.scroll_to(target.max(0.0), now, view_h);
    }

    pub fn pointer(&mut self, x: f32, y: f32, now: f64) -> bool {
        let hit = self.boxes.borrow().iter().position(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]);
        if let Some(i) = hit
            && i != self.index
        {
            self.index = i;
            self.focus_since = now;
        }
        hit.is_some()
    }

    pub fn wheel(&mut self, notches: i32, view: (f32, f32), now: f64) {
        let view_h = cardgrid::bottom(view.1) - self.top.get();
        let total = self.channels.len().div_ceil(COLUMNS) as f32 * (CARD_H + GAP);
        let max = (total - view_h).max(0.0);
        self.scroll.wheel_to((self.scroll.target() - notches as f32 * 100.0).clamp(0.0, max), now);
    }

    pub fn draw(&self, p: &mut Painter, view: (f32, f32), has_focus: bool) {
        let lang = p.lang;
        let now = p.now;
        let top = title(p, view.0, tr(lang, "menuLiveTV"));
        self.top.set(top);
        if self.loading {
            spinner(p, view, view.1 / 2.0);
            return;
        }
        if self.failed {
            centred_note(p, view, top + 120.0, tr(lang, "errorLoading"));
            centred_note(p, view, top + 150.0, &format!("OK — {}", tr(lang, "retry")));
            return;
        }
        if self.channels.is_empty() {
            centred_note(p, view, top + 120.0, tr(lang, "errorNoItems"));
            return;
        }
        let bottom = cardgrid::bottom(view.1);
        let left = MENU_W + GRID_PAD_X;
        let w = Self::card_w(view.0);
        let scroll = self.scroll.value(now).round();
        let mut boxes = Vec::new();
        p.clip(MENU_W, top - 10.0, view.0 - MENU_W, bottom - top + 10.0);
        for (i, c) in self.channels.iter().enumerate() {
            let (x, y) =
                (left + (i % COLUMNS) as f32 * (w + GAP), top + (i / COLUMNS) as f32 * (CARD_H + GAP) - scroll);
            if y + CARD_H < top - 10.0 || y > bottom {
                boxes.push([0.0, -1000.0, 0.0, 0.0]);
                continue;
            }
            let focused = has_focus && i == self.index;
            // .livetv-card.focused: a red border and 4 % larger.
            let grow = if focused {
                1.0 + 0.04 * crate::browse_ui::ease(((now - self.focus_since) / 0.15) as f32)
            } else {
                1.0
            };
            let (gw, gh) = (w * grow, CARD_H * grow);
            let (gx, gy) = (x - (gw - w) / 2.0, y - (gh - CARD_H) / 2.0);
            let bg = if focused { Color::rgb(0x2a2a2a) } else { CARD_BG };
            if focused {
                p.bordered(gx, gy, gw, gh, 8.0, 3.0, RED, bg);
            } else {
                p.round_rect(gx, gy, gw, gh, 8.0, bg);
            }
            let logo_w = (gw - 40.0).min(220.0);
            let (lx, ly) = (gx + (gw - logo_w) / 2.0, gy + 28.0);
            let drawn = !c.logo.is_empty() && {
                let key = ImageKey {
                    id: url_hash(&c.logo) | LOGO_KEY,
                    width: p.px(logo_w) as u32,
                    height: p.px(LOGO_H) as u32,
                };
                match p.images.get(key, i as i32, || Source::Logo(c.logo.clone())) {
                    Some((t, age)) => {
                        let alpha = (255.0 * (age / crate::browse_ui::FADE_IN).min(1.0)) as u8;
                        let (x0, y0, x1, y1) = (p.px(lx), p.px(ly), p.px(lx + logo_w), p.px(ly + LOGO_H));
                        p.gfx.image(&t, x0, y0, x1 - x0, y1 - y0, 4.0 * p.s, alpha);
                        true
                    }
                    None => false,
                }
            };
            if !drawn {
                p.gradient(lx, ly, logo_w, LOGO_H, Color::rgb(0x2a2a2a), Color::rgb(0x1a1a1a));
                let initial: String = c.title.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                p.text_centred(BOLD, 56.0, LOGO_H, lx + logo_w / 2.0, ly, &initial, Color::rgb(0x888888));
            }
            let lines = p.lines(BOLD, 22.0, &c.title, gw - 40.0, 2);
            let ty = ly + LOGO_H + 18.0;
            for (n, line) in lines.iter().enumerate() {
                p.text_centred(BOLD, 22.0, 27.5, gx + gw / 2.0, ty + n as f32 * 27.5, line, WHITE);
            }
            boxes.push([x, y, w, CARD_H]);
        }
        p.unclip();
        *self.boxes.borrow_mut() = boxes;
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
