//! Motion of the interface: springs instead of timed animations. Every
//! moving value has a place, a speed and a target; a new command changes the
//! target and keeps the speed, so quick key presses run together into one
//! movement.
//!
//! The screens are drawn anew every frame from their state, so the moving
//! values are kept here by key: the drawing code says where a value should
//! be ([`Motion::to`]) and gets where it is now. Values nobody asked for in
//! a frame are forgotten.

use std::collections::HashMap;

/// How a value moves: the time it takes to answer, in seconds, and the
/// damping (1: stops without passing the target, 0.8: passes it a little).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub response: f32,
    pub damping: f32,
}

/// The ways of the whole application.
pub const FOCUS: Way = Way { response: 0.30, damping: 0.80 };
pub const SCROLL: Way = Way { response: 0.44, damping: 1.0 };
pub const LAYER: Way = Way { response: 0.50, damping: 0.88 };
pub const FADE: Way = Way { response: 0.26, damping: 1.0 };
pub const LIGHT: Way = Way { response: 0.60, damping: 1.0 };

/// Longest step of a spring: after a long frame it goes on from where it
/// was instead of jumping.
const MAX_FRAME: f64 = 0.040;
const STEP: f32 = 0.004;

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub speed: f32,
    pub target: f32,
    way: Way,
}

impl Spring {
    pub fn new(value: f32, way: Way) -> Spring {
        Spring { value, speed: 0.0, target: value, way }
    }

    /// Goes to `target` in this way from where it is.
    pub fn go(&mut self, target: f32, way: Way) {
        self.target = target;
        self.way = way;
    }

    pub fn step(&mut self, dt: f32) {
        if self.at_rest() || dt <= 0.0 {
            return;
        }
        let w = std::f32::consts::TAU / self.way.response;
        let (stiffness, friction) = (w * w, 2.0 * self.way.damping * w);
        let n = (dt / STEP).ceil().max(1.0);
        let h = dt / n;
        for _ in 0..n as usize {
            self.speed += (stiffness * (self.target - self.value) - friction * self.speed) * h;
            self.value += self.speed * h;
        }
        // Close enough for the eye, for values from 0..1 to pixels; a large
        // one stops where its last digits end.
        let near = (self.target.abs() * 4e-6).max(0.0015);
        if (self.target - self.value).abs() < near && self.speed.abs() < near * 14.0 {
            self.value = self.target;
            self.speed = 0.0;
        }
    }

    pub fn at_rest(&self) -> bool {
        self.value == self.target && self.speed == 0.0
    }
}

/// A key of a moving value: what it is and up to two numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key(pub &'static str, pub u64, pub u64);

struct Kept {
    spring: Spring,
    frame: u64,
}

/// What the focus frame goes around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Around {
    /// Red: a poster, a picture, a collection.
    Card,
    /// White: a button, a line of a list.
    Button,
}

/// The one focus frame of the application: it flies from one target to the
/// next, changing its size and colour on the way.
struct Ring {
    /// The target's name and place, as given in this frame.
    id: u64,
    target: [f32; 4],
    /// How far the frame still is from the target.
    off: [Spring; 4],
    radius: Spring,
    white: Spring,
    shown: Spring,
    asked: bool,
    /// How it goes to a new target in this frame.
    way: Way,
}

/// The focus frame as it is to be drawn: box, corner radius, how white it
/// is (else red) and how opaque.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingNow {
    pub rect: [f32; 4],
    pub radius: f32,
    pub white: f32,
    pub alpha: f32,
}

pub struct Motion {
    now: f64,
    dt: f32,
    frame: u64,
    values: HashMap<Key, Kept>,
    ring: Ring,
}

impl Default for Motion {
    fn default() -> Self {
        Motion::new()
    }
}

impl Motion {
    pub fn new() -> Motion {
        let still = |v: f32, way: Way| Spring::new(v, way);
        Motion {
            now: f64::NAN,
            dt: 0.0,
            frame: 0,
            values: HashMap::new(),
            ring: Ring {
                id: 0,
                target: [0.0; 4],
                off: [still(0.0, FOCUS); 4],
                radius: still(10.0, FOCUS),
                white: still(0.0, FADE),
                shown: still(0.0, FADE),
                asked: false,
                way: FOCUS,
            },
        }
    }

    /// Once a frame, before drawing: moves everything on.
    pub fn begin(&mut self, now: f64) {
        self.dt = if self.now.is_nan() { 0.0 } else { (now - self.now).clamp(0.0, MAX_FRAME) as f32 };
        self.now = now;
        self.frame += 1;
        let (dt, frame) = (self.dt, self.frame);
        self.values.retain(|_, k| k.frame + 1 >= frame);
        for k in self.values.values_mut() {
            k.spring.step(dt);
        }
        let r = &mut self.ring;
        if !r.asked {
            r.shown.target = 0.0;
        }
        r.asked = false;
        r.way = FOCUS;
        for s in r.off.iter_mut().chain([&mut r.radius, &mut r.white, &mut r.shown]) {
            s.step(dt);
        }
    }

    /// Seconds since the frame before.
    pub fn dt(&self) -> f32 {
        self.dt
    }

    /// Where the value of `key` is on its way to `target`; a value not seen
    /// in the frame before starts at the target.
    pub fn to(&mut self, key: Key, target: f32, way: Way) -> f32 {
        self.from(key, target, target, way)
    }

    /// The same, but a new value starts at `start`.
    pub fn from(&mut self, key: Key, start: f32, target: f32, way: Way) -> f32 {
        let frame = self.frame;
        let kept = self.values.entry(key).or_insert_with(|| Kept { spring: Spring::new(start, way), frame });
        kept.frame = frame;
        kept.spring.target = target;
        kept.spring.way = way;
        kept.spring.value
    }

    /// The value as it is now, without asking it to move.
    pub fn peek(&self, key: Key) -> Option<f32> {
        self.values.get(&key).map(|k| k.spring.value)
    }

    /// Puts a value somewhere at once.
    pub fn put(&mut self, key: Key, value: f32, way: Way) {
        self.values.insert(key, Kept { spring: Spring::new(value, way), frame: self.frame });
    }

    /// A push: the value leaves its place at `speed` and comes back.
    pub fn push(&mut self, key: Key, speed: f32, way: Way) {
        let frame = self.frame;
        let kept = self.values.entry(key).or_insert_with(|| Kept { spring: Spring::new(0.0, way), frame });
        kept.frame = frame;
        kept.spring.speed += speed;
    }

    /// The focus is on `rect` (screen units) in this frame. A target with
    /// another `id` makes the frame fly there; the same one carries the
    /// frame along as it moves.
    pub fn focus(&mut self, id: u64, rect: [f32; 4], radius: f32, around: Around) {
        let r = &mut self.ring;
        let white = if around == Around::Button { 1.0 } else { 0.0 };
        if r.shown.value < 0.3 && r.shown.target == 0.0 {
            // Nothing had the focus, or what had it is as good as gone: the
            // frame appears in its place.
            r.off = [Spring::new(0.0, FOCUS); 4];
            r.radius = Spring::new(radius, FOCUS);
            r.white = Spring::new(white, FADE);
        } else if r.id != id {
            for (off, (was, is)) in r.off.iter_mut().zip(r.target.iter().zip(rect)) {
                off.value += was - is;
                off.target = 0.0;
                off.way = r.way;
            }
        }
        r.id = id;
        r.target = rect;
        r.radius.target = radius;
        r.white.target = white;
        r.shown.target = 1.0;
        r.asked = true;
    }

    /// If the focus changes in this frame, the frame goes to its new target
    /// in this way: together with a layer that opens or closes around it.
    pub fn ring_goes(&mut self, way: Way) {
        self.ring.way = way;
    }

    /// Nudges the focus frame: a key that leads nowhere is still answered.
    pub fn nudge(&mut self, dx: f32, dy: f32) {
        self.ring.off[0].speed += dx;
        self.ring.off[1].speed += dy;
    }

    pub fn ring(&self) -> Option<RingNow> {
        let r = &self.ring;
        let at = |i: usize| r.target[i] + r.off[i].value;
        (r.shown.value > 0.004).then(|| RingNow {
            rect: [at(0), at(1), at(2), at(3)],
            radius: r.radius.value,
            white: r.white.value.clamp(0.0, 1.0),
            alpha: r.shown.value.clamp(0.0, 1.0),
        })
    }
}

/// From `a` to `b` by `t`.
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: Key = Key("t", 1, 0);

    fn run(m: &mut Motion, now: &mut f64, frames: usize, target: f32, way: Way) -> Vec<f32> {
        (0..frames)
            .map(|_| {
                *now += 1.0 / 60.0;
                m.begin(*now);
                m.to(K, target, way)
            })
            .collect()
    }

    #[test]
    fn every_way_comes_to_rest_at_its_end() {
        for way in [FOCUS, SCROLL, LAYER, FADE, LIGHT] {
            for (from, to) in [(0.0, 1.0), (840.0, 1920.0), (12_000.0, 24_500.0), (0.3, 0.0)] {
                let mut s = Spring::new(from, way);
                s.target = to;
                for _ in 0..240 {
                    s.step(1.0 / 60.0);
                }
                assert!(s.at_rest(), "{from} → {to}: still at {} after 4 s", s.value);
            }
        }
    }

    #[test]
    fn a_value_starts_in_place_and_springs_to_a_new_target() {
        let (mut m, mut now) = (Motion::new(), 0.0);
        assert_eq!(run(&mut m, &mut now, 3, 5.0, SCROLL), [5.0; 3]);
        let path = run(&mut m, &mut now, 60, 105.0, SCROLL);
        assert!(path[2] > 5.0 && path[2] < 60.0, "it sets off at once: {path:?}");
        assert!(path.windows(2).all(|w| w[1] >= w[0] - 0.01), "no way back with full damping");
        assert!((path[59] - 105.0).abs() < 0.05);
        run(&mut m, &mut now, 30, 105.0, SCROLL);
        assert_eq!(m.peek(K), Some(105.0), "at rest on the target");
    }

    #[test]
    fn a_new_target_on_the_way_keeps_the_speed() {
        let (mut m, mut now) = (Motion::new(), 0.0);
        run(&mut m, &mut now, 1, 0.0, SCROLL);
        let first = run(&mut m, &mut now, 8, 100.0, SCROLL);
        let speed = first[7] - first[6];
        let next = run(&mut m, &mut now, 2, 200.0, SCROLL);
        assert!(next[0] - first[7] > speed * 0.8, "no stop between two moves");
    }

    #[test]
    fn values_nobody_asks_for_are_forgotten() {
        let (mut m, mut now) = (Motion::new(), 0.0);
        run(&mut m, &mut now, 1, 0.0, FADE);
        run(&mut m, &mut now, 5, 1.0, FADE);
        for _ in 0..3 {
            now += 1.0 / 60.0;
            m.begin(now);
        }
        assert_eq!(m.peek(K), None);
        assert_eq!(m.from(K, 0.0, 1.0, FADE), 0.0, "new again: from its start");
    }

    #[test]
    fn the_frame_flies_to_another_target_and_rides_with_its_own() {
        let mut m = Motion::new();
        let mut now = 0.0;
        let mut frame = |m: &mut Motion, id: u64, rect: [f32; 4]| {
            now += 1.0 / 60.0;
            m.begin(now);
            m.focus(id, rect, 10.0, Around::Card);
            m.ring()
        };
        frame(&mut m, 1, [0.0, 0.0, 100.0, 100.0]);
        for _ in 0..40 {
            frame(&mut m, 1, [0.0, 0.0, 100.0, 100.0]);
        }
        // Its target moves: the frame moves with it, without lagging.
        let r = frame(&mut m, 1, [50.0, 0.0, 100.0, 100.0]).unwrap();
        assert_eq!(r.rect[0], 50.0);
        // Another target: it flies there from where it was.
        let r = frame(&mut m, 2, [400.0, 0.0, 200.0, 100.0]).unwrap();
        assert!((r.rect[0] - 50.0).abs() < 1.0 && (r.rect[2] - 100.0).abs() < 1.0);
        for _ in 0..90 {
            frame(&mut m, 2, [400.0, 0.0, 200.0, 100.0]);
        }
        assert_eq!(frame(&mut m, 2, [400.0, 0.0, 200.0, 100.0]).unwrap().rect, [400.0, 0.0, 200.0, 100.0]);
    }

    #[test]
    fn the_frame_keeps_pace_with_a_layer_that_opens_and_closes() {
        let (mut m, mut now) = (Motion::new(), 0.0);
        let (tile, card) = ([600.0, 200.0, 540.0, 270.0], [144.0, 150.0, 254.0, 420.0]);
        let mut frame = |m: &mut Motion, open: bool| {
            now += 1.0 / 60.0;
            m.begin(now);
            let v = m.to(K, if open { 1.0 } else { 0.0 }, LAYER);
            m.ring_goes(LAYER);
            if open {
                m.focus(2, card, 10.0, Around::Card)
            } else {
                m.focus(1, tile, 10.0, Around::Card)
            }
            (v, m.ring().map(|r| r.rect))
        };
        for i in 0..200 {
            // Opened, closed halfway, opened again.
            let (v, r) = frame(&mut m, (30..42).contains(&i) || i > 50);
            let Some(r) = r else {
                assert!(i < 2, "the frame is there from the start");
                continue;
            };
            for k in 0..4 {
                assert!((r[k] - mix(tile[k], card[k], v)).abs() < 1.0, "frame {i}, {v}: {r:?}");
            }
        }
    }
}
