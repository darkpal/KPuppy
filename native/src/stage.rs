//! What stays while the screens change: the light behind everything and the
//! film's wide picture. There is one of each; a screen says what should be
//! seen and where, and they give way to the next picture or move there.

use crate::browse_ui::Painter;
use crate::gfx::{Color, ImageTexture};
use crate::images::{ImageKey, Images, Source, url_hash};
use crate::light::{Kind, LIGHT_H, LIGHT_W};
use crate::motion::{FADE, Key, LAYER, LIGHT, Spring, Way};
use crate::theme;

/// A picture that is not ready lets the one before it go after this long.
const PATIENCE: f64 = 0.25;
/// Shown more than this, a picture hides what is under it.
const HIDES: f32 = 0.985;
/// Pictures over one another at most: each of the lights paints the whole
/// screen, the film's frame a corner of the home screen.
const LIGHTS: usize = 2;
const FRAMES: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub key: ImageKey,
    pub source: Source,
    /// The same picture in another size has the same subject.
    pub subject: u64,
}

struct Layer {
    picture: Picture,
    shown: Spring,
    ready: bool,
}

/// Pictures of which the last asked for is seen: it comes in over the one
/// before, and what it has covered is dropped.
#[derive(Default)]
pub struct Change {
    layers: Vec<Layer>,
    since: f64,
    asked: bool,
}

impl Change {
    /// Nothing is seen now: what comes next does not come over the picture
    /// before it.
    fn start_with(&mut self, want: &Option<Picture>) {
        self.layers.retain(|l| Some(&l.picture) == want.as_ref());
    }

    /// What to draw in this frame, bottom first, with its opacity. With
    /// `most` pictures over one another the next waits for its turn, and
    /// what is asked for in between is never seen: a row run through does
    /// not paint the screen a dozen times.
    pub fn show(
        &mut self,
        mut want: Option<Picture>,
        mut way: Way,
        most: usize,
        images: &mut Images,
        now: f64,
        dt: f32,
    ) -> Vec<(ImageTexture, f32)> {
        self.asked = true;
        let coming = self.layers.last().filter(|l| l.ready && l.shown.value < HIDES).map(|l| l.picture.clone());
        if let (Some(next), Some(coming)) = (&want, coming)
            && *next != coming
            && self.layers.len() >= most
        {
            images.prefetch(next.key, 1, || next.source.clone());
            want = Some(coming);
            way = FADE;
        }
        if self.layers.last().map(|l| &l.picture) != want.as_ref() {
            self.since = now;
            // A layer that never came to be seen leaves no trace.
            self.layers.retain(|l| l.shown.value > 0.0 && Some(&l.picture) != want.as_ref());
            if let Some(picture) = &want {
                self.layers.push(Layer { picture: picture.clone(), shown: Spring::new(0.0, way), ready: false });
            }
        }
        let wanted = want.is_some();
        let subject = want.map(|w| w.subject);
        let last = self.layers.len().saturating_sub(1);
        let mut out = Vec::new();
        let mut top_ready = false;
        for (i, l) in self.layers.iter_mut().enumerate().rev() {
            let top = wanted && i == last;
            let texture = images.get(l.picture.key, if top { 1 } else { 50 }, || l.picture.source.clone());
            if top && !l.ready && texture.is_some() && matches!(l.picture.source, Source::Url(_)) {
                images.stats.frame_wait_ms.add(((now - self.since) * 1000.0) as f32);
            }
            l.ready = texture.is_some();
            top_ready |= top && l.ready;
            // Covered layers stay as they are until the new one hides them;
            // without a new one they go.
            let target = if top {
                if l.ready { 1.0 } else { 0.0 }
            } else if !wanted || (!top_ready && Some(l.picture.subject) != subject && now - self.since > PATIENCE) {
                0.0
            } else {
                l.shown.target
            };
            l.shown.go(target, way);
            l.shown.step(dt);
            if let Some((t, _)) = texture {
                out.push((t, l.shown.value.clamp(0.0, 1.0)));
            }
        }
        out.reverse();
        // Hidden behind another one, or gone.
        if let Some(i) = self.layers.iter().rposition(|l| wanted && l.ready && l.shown.value > HIDES) {
            self.layers.drain(..i);
        }
        self.layers.retain(|l| l.shown.value > 0.002 || l.shown.target > 0.0 || (wanted && !l.ready));
        out
    }
}

/// The text beside the home screen's picture: it waits until the focus has
/// come to rest, so it does not flicker while the row runs.
#[derive(Default)]
pub struct Story {
    /// The title the text tells about now.
    pub id: u64,
    /// The one the focus is on, and since when.
    pub next: u64,
    pub since: f64,
}

#[derive(Default)]
pub struct Stage {
    light: Change,
    wide: Change,
    pub story: Story,
    /// The browsing page drawn last: another one comes in with a move; and
    /// the one before it, while it goes out.
    pub page: Option<crate::browse::MenuId>,
    pub before: Option<crate::browse::MenuId>,
    /// The filter's list shown last, while its panel goes out.
    pub panel: Option<crate::browse::Dropdown>,
    /// The same of a film's card.
    pub kept: KeptPanel,
    /// The poster that has the focus, as drawn last.
    pub held: Option<Poster>,
    /// The card drawn last (its page's name), the poster it was opened from
    /// and when.
    pub card: u64,
    pub origin: Option<Poster>,
    pub opened: f64,
    /// The same of every card in the stack.
    pub origins: Vec<(u64, Option<Poster>)>,
    /// The wide picture was wanted in the frame before.
    pub wide_on: bool,
    /// It comes in over the page it was opened from, not behind it.
    pub over: bool,
    /// It grows out of the poster in `origin`, drawn under it meanwhile.
    grows: bool,
    /// The series and the season whose episodes were drawn last, and how
    /// far they were scrolled: another season comes in from its side.
    pub season: (u64, usize),
    pub season_scroll: f32,
    /// The season before it and its scroll, while it goes out.
    pub season_before: Option<(usize, f32)>,
}

/// A poster on the screen: its picture and its box. The film's card grows
/// out of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Poster {
    pub id: u64,
    pub key: ImageKey,
    pub url: String,
    pub rect: [f32; 4],
}

/// A list at the right as it was last seen, to be drawn on its way out.
#[derive(Clone, Debug, Default)]
pub struct KeptPanel {
    pub title: String,
    /// A line, what stands at its right end, whether it is in use.
    pub rows: Vec<(String, String, bool)>,
    pub focus: usize,
    pub first: usize,
}

/// Where the wide picture stands and how: its box (`None`: where it is),
/// how much its left and lower edges dissolve, how opaque it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub rect: Option<[f32; 4]>,
    pub soft: f32,
    pub alpha: f32,
}

/// The light a picture throws on the screen.
pub fn light_of(url: &str, kind: Kind) -> Option<Picture> {
    if url.is_empty() {
        return None;
    }
    let tag = match kind {
        Kind::Home => 1,
        Kind::Deep => 2,
        Kind::Poster => 3,
    };
    let id = url_hash(url).rotate_left(7) ^ tag;
    let key = ImageKey { id, width: LIGHT_W as u32, height: LIGHT_H as u32 };
    Some(Picture { key, source: Source::Light(url.to_owned(), kind), subject: id })
}

/// A film's wide picture, `width` × `height` pixels.
pub fn wide(url: &str, width: u32, height: u32) -> Option<Picture> {
    if url.is_empty() {
        return None;
    }
    let subject = url_hash(url);
    let key = ImageKey { id: subject.rotate_left(3) ^ 0x51de, width, height };
    Some(Picture { key, source: Source::Url(url.to_owned()), subject })
}

/// The wide picture fills the screen, opaque: nothing behind it is seen.
/// (While the page gives way to the video, only the video shows through.)
pub fn covers(p: &Painter, view: (f32, f32)) -> bool {
    let at = |i: u64| p.motion.peek(Key("wide", i, 0)).unwrap_or(0.0);
    let whole = p.stage.wide.layers.iter().any(|l| l.ready && l.shown.value > 0.999);
    // A sliver narrower than this has no pixel of its own.
    let sliver = 0.05;
    whole
        && at(5) > 0.999
        && at(0) <= sliver
        && at(1) <= sliver
        && at(0) + at(2) >= view.0 - sliver
        && at(1) + at(3) >= view.1 - sliver
}

/// The light of `picture` over the whole screen; without one the ground is
/// dark. `alpha` lets a tinted page show instead; `hidden`: something covers
/// it, the picture is only kept.
pub fn draw_light(p: &mut Painter, picture: Option<Picture>, alpha: f32, hidden: bool) {
    let (now, dt) = (p.now, p.motion.dt());
    let layers = p.stage.light.show(picture, LIGHT, LIGHTS, p.images, now, dt);
    let alpha = p.motion.to(Key("light", 0, 0), alpha, LIGHT).clamp(0.0, 1.0);
    if hidden {
        return;
    }
    let (w, h) = p.gfx.size();
    for (t, a) in layers {
        p.gfx.light(&t, 0.0, 0.0, w, h, (a * alpha * 255.0).round() as u8);
    }
}

/// The wide picture, moving to `place` if it is elsewhere.
pub fn draw_wide(p: &mut Painter, picture: Option<Picture>, place: Place) {
    let (now, dt) = (p.now, p.motion.dt());
    let part = |i: usize| Key("wide", i as u64, 0);
    let hidden = p.motion.peek(part(5)).is_none_or(|a| a < 0.01);
    let wanted = place.alpha > 0.0;
    let was_wanted = std::mem::replace(&mut p.stage.wide_on, wanted);
    let first = wanted && !was_wanted;
    if hidden && first {
        p.stage.wide.start_with(&picture);
    }
    let layers = p.stage.wide.show(picture, LIGHT, FRAMES, p.images, now, dt);
    let ready = !layers.is_empty();
    if let Some([x, y, w, h]) = place.rect.filter(|_| hidden && first) {
        // It was not there: it grows out of the poster it belongs to, or
        // comes in at its place a little larger.
        let k = 0.03;
        let larger = [x - w * k / 2.0, y - h * k / 2.0, w * (1.0 + k), h * (1.0 + k)];
        let poster = p.stage.origin.as_ref().filter(|_| place.soft == 0.0 && now - p.stage.opened < 0.2);
        p.stage.grows = poster.is_some();
        for (i, v) in poster.map_or(larger, |o| o.rect).into_iter().chain([place.soft]).enumerate() {
            p.motion.put(part(i), v, LAYER);
        }
    }
    let at: [f32; 4] = std::array::from_fn(|i| {
        let to = place.rect.map(|r| r[i]).or(p.motion.peek(part(i))).unwrap_or(crate::light::HOME_FRAME[i]);
        p.motion.to(part(i), to, LAYER)
    });
    let soft = p.motion.to(part(4), place.soft, LAYER).clamp(0.0, 1.0);
    let alpha = p.motion.to(part(5), if ready { place.alpha } else { 0.0 }, FADE).clamp(0.0, 1.0);
    if p.stage.grows {
        draw_growing(p, at, place);
    }
    if alpha < 0.004 {
        return;
    }
    let [x, y, w, h] = at;
    let (view_w, view_h) = (p.gfx.size().0 / p.s, p.gfx.size().1 / p.s);
    // An edge dissolves only while there is room beside it: against the
    // screen's edge the picture ends as the screen does.
    let left = 0.16 * soft * (x / 420.0).clamp(0.0, 1.0);
    let bottom = 0.17 * soft * ((view_h - y - h) / 300.0).clamp(0.0, 1.0);
    let _ = view_w;
    let s = p.s;
    for (t, a) in layers {
        // The picture fills its box, cut at the sides or above and below.
        let (tw, th) = (t.width as f32, t.height as f32);
        let k = (w / tw).max(h / th);
        let (cu, cv) = ((w / (tw * k)).min(1.0), (h / (th * k)).min(1.0));
        let uv = [(1.0 - cu) / 2.0, (1.0 - cv) / 2.0, (1.0 + cu) / 2.0, (1.0 + cv) / 2.0];
        p.gfx.image_soft(&t, x * s, y * s, w * s, h * s, uv, left, bottom, (a * alpha * 255.0).round() as u8);
    }
}

/// The poster a card was opened from, growing with the wide picture and
/// giving way to it.
fn draw_growing(p: &mut Painter, at: [f32; 4], place: Place) {
    let (Some(o), Some(to)) = (p.stage.origin.clone(), place.rect) else { return };
    let way = ((at[2] - o.rect[2]) / (to[2] - o.rect[2]).max(1.0)).clamp(0.0, 1.0);
    // Opaque over the page it leaves, then it dissolves into the frame.
    let a = (1.0 - (way - 0.35) / 0.65).min(1.0);
    if a <= 0.01 || place.alpha <= 0.0 {
        p.stage.grows = false;
        return;
    }
    let Some((t, _)) = p.images.get(o.key, 0, || Source::Url(o.url.clone())) else { return };
    let s = p.s;
    let k = (at[2] / t.width as f32).max(at[3] / t.height as f32);
    let (cu, cv) = ((at[2] / (t.width as f32 * k)).min(1.0), (at[3] / (t.height as f32 * k)).min(1.0));
    let uv = [(1.0 - cu) / 2.0, (1.0 - cv) / 2.0, (1.0 + cu) / 2.0, (1.0 + cv) / 2.0];
    let whole = at.map(|v| v * s);
    let radius = theme::POSTER_RADIUS * (1.0 - way) * s;
    p.gfx.image_within(&t, whole[0], whole[1], whole[2], whole[3], uv, whole, radius, (a * 255.0) as u8);
}

/// A page tinted by the poster in focus: its tone glows where the poster
/// is and fades to a dark ground. `None`: the ground alone.
pub fn draw_tint(p: &mut Painter, tint: Option<([u8; 3], f32, f32)>, strength: f32) {
    let on = p.motion.to(Key("tint", 0, 0), if tint.is_some() { 1.0 } else { 0.0 }, LIGHT).clamp(0.0, 1.0);
    let keep = |p: &mut Painter, i: u64, v: Option<f32>| {
        let key = Key("tint", i, 0);
        let v = v.or_else(|| p.motion.peek(key)).unwrap_or(0.0);
        // The first tint starts in its place, only its strength grows.
        p.motion.to(key, v, LIGHT)
    };
    let (tone, at) = match tint {
        Some((t, x, y)) => (Some(t), Some((x, y))),
        None => (None, None),
    };
    let rgb: [f32; 3] = std::array::from_fn(|i| keep(p, 1 + i as u64, tone.map(|t| t[i] as f32 * strength)));
    let x = keep(p, 4, at.map(|a| a.0));
    let y = keep(p, 5, at.map(|a| a.1));
    if on < 0.004 {
        return;
    }
    let tone = Color([rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, (on * 255.0).round() as u8]);
    let glow = [x - 1200.0, y - 820.0, 2400.0, 1640.0].map(|v| v * p.s);
    p.gfx.tint(tone, 0.28, 0.22, glow);
}

/// The ground under everything. The frame was cleared with it already,
/// unless a video is to be seen through it.
pub fn draw_ground(p: &mut Painter) {
    if !p.gfx.transparent && p.gfx.alpha >= 1.0 {
        return;
    }
    let (w, h) = p.gfx.size();
    p.gfx.rect(0.0, 0.0, w, h, theme::BG);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(id: u64) -> Picture {
        let key = ImageKey { id, width: 4, height: 4 };
        Picture { key, source: Source::Url(String::new()), subject: id }
    }

    #[test]
    fn pictures_that_never_showed_are_forgotten() {
        let mut images = Images::new(1, 1 << 20, None);
        let mut c = Change::default();
        for id in 1..5 {
            assert!(c.show(Some(picture(id)), LIGHT, 2, &mut images, id as f64, 0.016).is_empty());
            assert_eq!(c.layers.len(), 1, "only the last one waits");
        }
        c.show(None, LIGHT, 2, &mut images, 9.0, 0.016);
        assert!(c.layers.is_empty());
        images.shutdown();
    }

    #[test]
    fn the_next_picture_waits_for_its_turn() {
        let mut images = Images::new(1, 1 << 20, None);
        let layer = |id: u64, shown: f32| Layer { picture: picture(id), shown: Spring::new(shown, LIGHT), ready: true };
        let seen = |c: &Change| c.layers.iter().map(|l| l.picture.key.id).collect::<Vec<_>>();
        let mut c = Change { layers: vec![layer(1, 1.0), layer(2, 0.5)], ..Change::default() };
        c.show(Some(picture(3)), LIGHT, 2, &mut images, 1.0, 0.0);
        assert_eq!(seen(&c), [1, 2], "the second is still coming in");
        let mut c = Change { layers: vec![layer(1, 1.0), layer(2, 0.99)], ..Change::default() };
        c.show(Some(picture(3)), LIGHT, 2, &mut images, 1.0, 0.0);
        assert_eq!(seen(&c).last(), Some(&3), "it is there: the next comes");
        let mut c = Change { layers: vec![layer(1, 1.0), layer(2, 0.5)], ..Change::default() };
        c.show(None, LIGHT, 2, &mut images, 1.0, 0.0);
        assert!(c.layers.iter().all(|l| l.shown.target == 0.0), "no picture: they go, whatever comes in");
        images.shutdown();
    }
}
