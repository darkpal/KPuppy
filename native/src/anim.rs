//! Time-based easing of scroll positions, as the web app animates its rows
//! (src/hooks/useScrollToFocused.ts, src/hooks/useWheelScroll.ts): a short
//! quadratic ease-out driven by the frame clock, so a late frame advances by
//! the real time that passed instead of slowing the motion down.

/// Duration of a focus scroll, seconds (SMOOTH_DURATION_MS in the web app).
pub const FOCUS_SCROLL: f64 = 0.14;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    from: f32,
    to: f32,
    start: f64,
    duration: f64,
}

impl Default for Tween {
    fn default() -> Tween {
        Tween::new(0.0)
    }
}

impl Tween {
    pub fn new(value: f32) -> Tween {
        Tween { from: value, to: value, start: 0.0, duration: 0.0 }
    }

    pub fn value(&self, now: f64) -> f32 {
        if self.duration <= 0.0 || now >= self.start + self.duration {
            return self.to;
        }
        let t = ((now - self.start) / self.duration).clamp(0.0, 1.0) as f32;
        let eased = 1.0 - (1.0 - t) * (1.0 - t);
        self.from + (self.to - self.from) * eased
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn moving(&self, now: f64) -> bool {
        self.duration > 0.0 && now < self.start + self.duration && self.from != self.to
    }

    /// Glides from where the value is now to `to`.
    pub fn go(&mut self, to: f32, now: f64, duration: f64) {
        if to == self.to {
            return;
        }
        self.from = self.value(now);
        self.to = to;
        self.start = now;
        self.duration = duration;
    }

    /// Jumps to `to` at once.
    pub fn snap(&mut self, to: f32) {
        *self = Tween::new(to);
    }

    /// As the web app does: a short move glides, a long jump (more than one
    /// and a half viewports) snaps, so the eye is not dragged across pages.
    pub fn scroll_to(&mut self, to: f32, now: f64, viewport: f32) {
        let distance = (to - self.value(now)).abs();
        if distance < 1.0 || distance > viewport * 1.5 {
            self.snap(to);
        } else {
            self.go(to, now, FOCUS_SCROLL);
        }
    }

    /// Wheel scrolling (useWheelScroll): a duration that grows with the
    /// distance, 120–220 ms.
    pub fn wheel_to(&mut self, to: f32, now: f64) {
        let distance = (to - self.value(now)).abs() as f64;
        self.go(to, now, (0.110 + distance * 0.00045).clamp(0.120, 0.220));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_out_and_lands_exactly() {
        let mut t = Tween::new(0.0);
        t.go(100.0, 1.0, 0.14);
        assert_eq!(t.value(1.0), 0.0);
        let half = t.value(1.07);
        assert!(half > 70.0 && half < 80.0, "ease-out is ahead of linear: {half}");
        assert_eq!(t.value(1.14), 100.0);
        assert_eq!(t.value(5.0), 100.0);
        assert!(t.moving(1.1) && !t.moving(1.2));
    }

    #[test]
    fn retargeting_starts_from_the_current_position() {
        let mut t = Tween::new(0.0);
        t.go(100.0, 0.0, 0.14);
        let mid = t.value(0.07);
        t.go(300.0, 0.07, 0.14);
        assert_eq!(t.value(0.07), mid, "no jump when the target changes");
        assert_eq!(t.value(0.21), 300.0);
    }

    #[test]
    fn long_jumps_snap() {
        let mut t = Tween::new(0.0);
        t.scroll_to(2000.0, 0.0, 1000.0);
        assert_eq!(t.value(0.0), 2000.0);
        t.scroll_to(2400.0, 1.0, 1000.0);
        assert!(t.moving(1.01));
        let mut w = Tween::new(0.0);
        w.wheel_to(100.0, 0.0);
        assert!(w.moving(0.1) && !w.moving(0.16));
    }
}
