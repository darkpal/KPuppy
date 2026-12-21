//! Scroll positions: critically damped springs driven by the frame clock.
//! A new target keeps the speed the content already has, so a held key or
//! quick presses run together into one glide, and a late frame goes on by
//! the time that really passed.
//!
//! The place is computed from the moment of the last command (a closed
//! formula), so the same value can be asked for any time without stepping.

use crate::motion::SCROLL;

/// The spring's frequency, radians a second.
const OMEGA: f64 = std::f64::consts::TAU / SCROLL.response as f64;
/// After this long the content stands where it was sent.
const SETTLED: f64 = 0.75;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    from: f32,
    to: f32,
    /// The speed at `start`, units a second.
    speed: f32,
    start: f64,
    moving: bool,
}

impl Default for Tween {
    fn default() -> Tween {
        Tween::new(0.0)
    }
}

impl Tween {
    pub fn new(value: f32) -> Tween {
        Tween { from: value, to: value, speed: 0.0, start: 0.0, moving: false }
    }

    /// The place and the speed at `now`.
    fn at(&self, now: f64) -> (f32, f32) {
        let t = now - self.start;
        if !self.moving || t >= SETTLED {
            return (self.to, 0.0);
        }
        let t = t.max(0.0);
        let a = (self.from - self.to) as f64;
        let b = self.speed as f64 + OMEGA * a;
        let e = (-OMEGA * t).exp();
        ((self.to as f64 + (a + b * t) * e) as f32, ((b - OMEGA * (a + b * t)) * e) as f32)
    }

    pub fn value(&self, now: f64) -> f32 {
        self.at(now).0
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn moving(&self, now: f64) -> bool {
        self.moving && now < self.start + SETTLED
    }

    /// Glides from where the value is now to `to`.
    pub fn go(&mut self, to: f32, now: f64) {
        if to == self.to {
            return;
        }
        (self.from, self.speed) = self.at(now);
        self.to = to;
        self.start = now;
        self.moving = true;
    }

    /// Jumps to `to` at once.
    pub fn snap(&mut self, to: f32) {
        *self = Tween::new(to);
    }

    /// A short way glides; over a long one (more than one and a half
    /// screens) the content comes in from the last screen before the place,
    /// so the direction shows and the eye is not dragged across pages.
    pub fn scroll_to(&mut self, to: f32, now: f64, viewport: f32) {
        let distance = to - self.value(now);
        if distance.abs() < 0.5 {
            self.snap(to);
        } else if distance.abs() > viewport * 1.5 {
            self.snap(to - distance.signum() * viewport * 0.8);
            self.go(to, now);
        } else {
            self.go(to, now);
        }
    }

    /// Wheel scrolling: the same glide.
    pub fn wheel_to(&mut self, to: f32, now: f64) {
        self.go(to, now);
    }

    /// The end of the list: the content gives way by a little and comes
    /// back.
    pub fn bump(&mut self, speed: f32, now: f64) {
        let (at, v) = self.at(now);
        (self.from, self.speed) = (at, v + speed);
        self.start = now;
        self.moving = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glides_without_passing_the_target_and_ends_on_it() {
        let mut t = Tween::new(0.0);
        t.go(100.0, 1.0);
        assert_eq!(t.value(1.0), 0.0);
        let mut last = 0.0;
        for i in 1..45 {
            let v = t.value(1.0 + i as f64 / 60.0);
            assert!(v >= last && v <= 100.0, "{v} after {last}");
            last = v;
        }
        assert!(t.value(1.2) > 70.0, "most of the way in the first fifth of a second");
        assert_eq!(t.value(2.0), 100.0);
        assert!(t.moving(1.5) && !t.moving(1.8));
    }

    #[test]
    fn a_new_target_keeps_place_and_speed() {
        let mut t = Tween::new(0.0);
        t.go(100.0, 0.0);
        let (mid, before) = (t.value(0.07), t.value(0.07) - t.value(0.06));
        t.go(300.0, 0.07);
        assert!((t.value(0.07) - mid).abs() < 0.01, "no jump when the target changes");
        let after = t.value(0.08) - t.value(0.07);
        assert!(after > before * 0.9, "no stop either: {before} then {after}");
        assert_eq!(t.value(1.0), 300.0);
    }

    #[test]
    fn a_long_way_shows_only_its_last_screen() {
        let mut t = Tween::new(0.0);
        t.scroll_to(5000.0, 0.0, 1000.0);
        assert_eq!(t.value(0.0), 4200.0);
        assert_eq!(t.value(1.0), 5000.0);
        t.scroll_to(5400.0, 1.0, 1000.0);
        assert_eq!(t.value(1.0), 5000.0, "a short way is shown whole");
    }

    #[test]
    fn the_end_of_a_list_gives_way_and_comes_back() {
        let mut t = Tween::new(50.0);
        t.bump(600.0, 0.0);
        assert!(t.value(0.05) > 55.0 && t.value(0.05) < 80.0);
        assert_eq!(t.value(1.0), 50.0);
        assert_eq!(t.target(), 50.0);
    }
}
