//! Frame timing: frames per second, frame-time average and worst case, and
//! long frames (a frame that took more than 1.5 presentation intervals means
//! at least one missed vsync).
//!
//! The presentation interval is measured, not taken from the refresh rate
//! the system reports: LG's 2020 OLEDs report the panel's 120 Hz while the
//! picture is presented at 60 Hz, so every frame would count as late. The
//! median interval of frames 31 to 150 (2 seconds at 60 Hz), snapped to a
//! common rate, is used from then on; long frames are counted only after it.

use std::collections::VecDeque;

const KEEP_SECONDS: f64 = 10.0;
/// Frames skipped before measuring (start-up), and frames measured.
const CALIBRATION_SKIP: u64 = 30;
const CALIBRATION_FRAMES: usize = 120;
const COMMON_RATES: [f32; 13] = [24.0, 25.0, 30.0, 48.0, 50.0, 60.0, 72.0, 75.0, 90.0, 100.0, 120.0, 144.0, 240.0];

#[derive(Debug, Default)]
pub struct FrameStats {
    /// (time of frame end, interval since the previous frame in ms)
    recent: VecDeque<(f64, f32)>,
    /// (time, ms the app worked on the frame before handing it over)
    work: VecDeque<(f64, f32)>,
    last: Option<f64>,
    pub frames: u64,
    pub long_frames: u64,
    long_times: VecDeque<f64>,
    /// Long frames the TV caused: the app had its frames ready in time and
    /// the display gave the buffer back late (a subset of the long frames).
    pub held_frames: u64,
    held_times: VecDeque<f64>,
    last_long: bool,
    calibration: Vec<f32>,
    presented_hz: Option<f32>,
}

impl FrameStats {
    /// Records the end of a frame at `now` (seconds). Returns the measured
    /// presentation rate in Hz on the frame that completes the measurement.
    pub fn tick(&mut self, now: f64) -> Option<f32> {
        self.frames += 1;
        let mut measured = None;
        self.last_long = false;
        if let Some(last) = self.last {
            let ms = ((now - last) * 1000.0) as f32;
            self.recent.push_back((now, ms));
            match self.presented_ms() {
                Some(expected) if ms > expected * 1.5 => {
                    self.long_frames += 1;
                    self.long_times.push_back(now);
                    self.last_long = true;
                }
                Some(_) => {}
                None if self.frames > CALIBRATION_SKIP => {
                    self.calibration.push(ms);
                    if self.calibration.len() >= CALIBRATION_FRAMES {
                        let hz = presentation_rate(&mut std::mem::take(&mut self.calibration));
                        self.presented_hz = Some(hz);
                        measured = Some(hz);
                    }
                }
                None => {}
            }
        }
        self.last = Some(now);
        while self.recent.front().is_some_and(|&(t, _)| now - t > KEEP_SECONDS) {
            self.recent.pop_front();
        }
        while self.long_times.front().is_some_and(|&t| now - t > KEEP_SECONDS) {
            self.long_times.pop_front();
        }
        while self.held_times.front().is_some_and(|&t| now - t > KEEP_SECONDS) {
            self.held_times.pop_front();
        }
        measured
    }

    /// The app lets the next frame wait: the time until it is not a frame's.
    pub fn pause(&mut self) {
        self.last = None;
    }

    /// Whether the frame of the last [`FrameStats::tick`] was long.
    pub fn last_was_long(&self) -> bool {
        self.last_long
    }

    /// Counts the long frame of the last tick as caused by the TV.
    pub fn mark_held(&mut self) {
        if std::mem::take(&mut self.last_long)
            && let Some(at) = self.last
        {
            self.held_frames += 1;
            self.held_times.push_back(at);
        }
    }

    /// Long frames caused by the TV during the last [`KEEP_SECONDS`].
    #[cfg(any(test, feature = "test-channel"))]
    pub fn held_recent(&self) -> usize {
        self.held_times.len()
    }

    /// The measured presentation rate, once known.
    pub fn presented_hz(&self) -> Option<f32> {
        self.presented_hz
    }

    /// One presentation interval in ms, once measured.
    pub fn presented_ms(&self) -> Option<f32> {
        self.presented_hz.map(|hz| 1000.0 / hz)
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

    /// Records how long the app worked on a frame (events, drawing, uploads;
    /// not the wait for the display): the headroom left in the interval.
    pub fn record_work(&mut self, now: f64, ms: f32) {
        self.work.push_back((now, ms));
        while self.work.front().is_some_and(|&(t, _)| now - t > KEEP_SECONDS) {
            self.work.pop_front();
        }
    }

    /// Average and maximum work per frame over the last `seconds`.
    pub fn work_ms(&self, now: f64, seconds: f64) -> Option<(f32, f32)> {
        let window: Vec<f32> = self.work.iter().filter(|&&(t, _)| now - t <= seconds).map(|&(_, ms)| ms).collect();
        if window.is_empty() {
            return None;
        }
        let avg = window.iter().sum::<f32>() / window.len() as f32;
        Some((avg, window.iter().cloned().fold(0.0, f32::max)))
    }

    /// The last `n` frame intervals in ms, oldest first.
    pub fn last_intervals(&self, n: usize) -> impl Iterator<Item = f32> + '_ {
        self.recent.iter().skip(self.recent.len().saturating_sub(n)).map(|&(_, ms)| ms)
    }
}

/// Median interval, snapped to a common refresh rate when within 6 %.
fn presentation_rate(samples: &mut [f32]) -> f32 {
    samples.sort_by(f32::total_cmp);
    let median = samples[samples.len() / 2].max(0.1);
    let hz = 1000.0 / median;
    let nearest = COMMON_RATES.iter().copied().min_by(|a, b| (a - hz).abs().total_cmp(&(b - hz).abs()));
    match nearest {
        Some(rate) if (rate - hz).abs() / rate < 0.06 => rate,
        _ => hz,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ticks `n` frames `interval` seconds apart, returning the last
    /// measured rate.
    fn run(s: &mut FrameStats, t: &mut f64, n: usize, interval: f64) -> Option<f32> {
        let mut measured = None;
        for _ in 0..n {
            *t += interval;
            measured = s.tick(*t).or(measured);
        }
        measured
    }

    #[test]
    fn steady_sixty_hz() {
        let mut s = FrameStats::default();
        let mut t = 0.0;
        assert_eq!(run(&mut s, &mut t, 240, 1.0 / 60.0), Some(60.0));
        assert_eq!(s.presented_hz(), Some(60.0));
        assert!((s.fps(t) - 60.0).abs() <= 1.0, "{}", s.fps(t));
        let (avg, max) = s.frame_ms(t, 2.0).unwrap();
        assert!((avg - 16.67).abs() < 0.1 && max < 17.0, "{avg} {max}");
        assert_eq!(s.long_frames, 0);
        assert_eq!(s.frames, 240);
    }

    #[test]
    fn a_rest_is_not_a_long_frame() {
        let mut s = FrameStats::default();
        let mut t = 0.0;
        run(&mut s, &mut t, 240, 1.0 / 60.0);
        s.pause();
        t += 0.1;
        s.tick(t);
        assert!(!s.last_was_long());
        run(&mut s, &mut t, 10, 1.0 / 60.0);
        assert_eq!(s.long_frames, 0);
        t += 0.1;
        s.tick(t);
        assert!(s.last_was_long(), "without a rest it is one");
    }

    #[test]
    fn sixty_hz_on_a_panel_reporting_120() {
        // What the LG OLED does: frames every 16.7 ms whatever the panel
        // reports. Nothing is late.
        let mut s = FrameStats::default();
        let mut t = 0.0;
        run(&mut s, &mut t, 600, 1.0 / 60.0);
        assert_eq!(s.presented_hz(), Some(60.0));
        assert_eq!(s.long_frames, 0);
    }

    #[test]
    fn measures_other_rates_and_ignores_outliers() {
        let mut s = FrameStats::default();
        let mut t = 0.0;
        for i in 0..200 {
            t += if i % 25 == 0 { 0.05 } else { 1.0 / 120.0 };
            s.tick(t);
        }
        assert_eq!(s.presented_hz(), Some(120.0));
        let mut s = FrameStats::default();
        let mut t = 0.0;
        run(&mut s, &mut t, 200, 1.0 / 50.0);
        assert_eq!(s.presented_hz(), Some(50.0));
    }

    #[test]
    fn counts_missed_vsyncs_after_measuring() {
        let mut s = FrameStats::default();
        let mut t = 0.0;
        run(&mut s, &mut t, 200, 1.0 / 60.0);
        for i in 0..120 {
            t += if i == 50 || i == 90 { 3.0 / 60.0 } else { 1.0 / 60.0 };
            s.tick(t);
        }
        assert_eq!(s.long_frames, 2);
        assert_eq!(s.long_recent(), 2);
        let (_, max) = s.frame_ms(t, 10.0).unwrap();
        assert!((max - 50.0).abs() < 0.5, "{max}");
        // Old long frames age out of the recent count.
        run(&mut s, &mut t, 60 * 11, 1.0 / 60.0);
        assert_eq!(s.long_recent(), 0);
        assert_eq!(s.long_frames, 2);
    }

    #[test]
    fn long_frames_the_tv_caused_are_counted_apart() {
        let mut s = FrameStats::default();
        let mut t = 0.0;
        run(&mut s, &mut t, 200, 1.0 / 60.0);
        t += 2.0 / 60.0;
        s.tick(t);
        assert!(s.last_was_long());
        s.mark_held();
        assert!(!s.last_was_long(), "marked once");
        s.mark_held();
        t += 2.0 / 60.0;
        s.tick(t);
        run(&mut s, &mut t, 10, 1.0 / 60.0);
        s.mark_held();
        assert_eq!((s.long_frames, s.held_frames), (2, 1));
        assert_eq!((s.long_recent(), s.held_recent()), (2, 1));
        run(&mut s, &mut t, 60 * 11, 1.0 / 60.0);
        assert_eq!((s.long_recent(), s.held_recent()), (0, 0));
        assert_eq!(s.held_frames, 1);
    }

    #[test]
    fn nothing_counts_as_late_before_measuring() {
        let mut s = FrameStats::default();
        let mut t = 0.0;
        run(&mut s, &mut t, 20, 0.2);
        assert_eq!(s.long_frames, 0);
        assert_eq!(s.presented_hz(), None);
    }

    #[test]
    fn empty_stats() {
        let s = FrameStats::default();
        assert_eq!(s.fps(1.0), 0.0);
        assert!(s.frame_ms(1.0, 1.0).is_none());
    }
}
