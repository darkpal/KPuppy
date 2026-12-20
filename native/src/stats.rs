//! Frame timing: frames per second, frame-time average and worst case, and
//! long frames (a frame that took more than 1.5 refresh intervals means at
//! least one missed vsync).

use std::collections::VecDeque;

const KEEP_SECONDS: f64 = 10.0;

#[derive(Debug, Default)]
pub struct FrameStats {
    /// (time of frame end, interval since the previous frame in ms)
    recent: VecDeque<(f64, f32)>,
    last: Option<f64>,
    pub frames: u64,
    pub long_frames: u64,
    long_times: VecDeque<f64>,
}

impl FrameStats {
    /// Records the end of a frame at `now` (seconds). `expected_ms` is one
    /// refresh interval.
    pub fn tick(&mut self, now: f64, expected_ms: f32) {
        self.frames += 1;
        if let Some(last) = self.last {
            let ms = ((now - last) * 1000.0) as f32;
            self.recent.push_back((now, ms));
            if ms > expected_ms * 1.5 {
                self.long_frames += 1;
                self.long_times.push_back(now);
            }
        }
        self.last = Some(now);
        while self.recent.front().is_some_and(|&(t, _)| now - t > KEEP_SECONDS) {
            self.recent.pop_front();
        }
        while self.long_times.front().is_some_and(|&t| now - t > KEEP_SECONDS) {
            self.long_times.pop_front();
        }
    }

    /// Frames completed during the last second.
    pub fn fps(&self, now: f64) -> f32 {
        let n = self.recent.iter().rev().take_while(|&&(t, _)| now - t <= 1.0).count();
        n as f32
    }

    /// Average and maximum frame time over the last `seconds`.
    pub fn frame_ms(&self, now: f64, seconds: f64) -> Option<(f32, f32)> {
        let window: Vec<f32> = self.recent.iter().filter(|&&(t, _)| now - t <= seconds).map(|&(_, ms)| ms).collect();
        if window.is_empty() {
            return None;
        }
        let avg = window.iter().sum::<f32>() / window.len() as f32;
        let max = window.iter().cloned().fold(0.0, f32::max);
        Some((avg, max))
    }

    /// Long frames during the last [`KEEP_SECONDS`] seconds.
    pub fn long_recent(&self) -> usize {
        self.long_times.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_sixty_hz() {
        let mut s = FrameStats::default();
        let mut t = 0.0;
        for _ in 0..240 {
            t += 1.0 / 60.0;
            s.tick(t, 16.67);
        }
        assert!((s.fps(t) - 60.0).abs() <= 1.0, "{}", s.fps(t));
        let (avg, max) = s.frame_ms(t, 2.0).unwrap();
        assert!((avg - 16.67).abs() < 0.1 && max < 17.0, "{avg} {max}");
        assert_eq!(s.long_frames, 0);
        assert_eq!(s.frames, 240);
    }

    #[test]
    fn counts_missed_vsyncs() {
        let mut s = FrameStats::default();
        let mut t = 0.0;
        for i in 0..120 {
            t += if i == 50 || i == 90 { 3.0 / 60.0 } else { 1.0 / 60.0 };
            s.tick(t, 16.67);
        }
        assert_eq!(s.long_frames, 2);
        assert_eq!(s.long_recent(), 2);
        let (_, max) = s.frame_ms(t, 10.0).unwrap();
        assert!((max - 50.0).abs() < 0.5, "{max}");
        // Old long frames age out of the recent count.
        for _ in 0..(60 * 11) {
            t += 1.0 / 60.0;
            s.tick(t, 16.67);
        }
        assert_eq!(s.long_recent(), 0);
        assert_eq!(s.long_frames, 2);
    }

    #[test]
    fn empty_stats() {
        let s = FrameStats::default();
        assert_eq!(s.fps(1.0), 0.0);
        assert!(s.frame_ms(1.0, 1.0).is_none());
    }
}
