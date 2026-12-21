//! Test builds only: films the interface frame by frame, to look at the
//! motion exactly and to show it. With KPUPPY_FILM=<script> every frame is
//! 1/60 s after the one before, however long it takes to draw; the script's
//! commands (those of the control channel) come at their times, and from
//! `record` on each frame goes to KPUPPY_FILM_OUT as raw RGBA, bottom row
//! first (a pipe to ffmpeg, see scripts/film.sh).
//!
//! Script lines: `<seconds> <command>`, `<seconds> record`, `<seconds> end`;
//! `#` starts a comment.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::control::{Command, parse_command};

const STEP: f64 = 1.0 / 60.0;
/// Frames filmed so far; the simulated stream's clock while filming.
static FRAMES: AtomicU64 = AtomicU64::new(0);
static BASE: OnceLock<Instant> = OnceLock::new();

pub struct Film {
    lines: VecDeque<(f64, String)>,
    out: Option<File>,
    recording: bool,
    pub ended: bool,
}

/// Real time, or the film's while one is made.
pub fn instant() -> Instant {
    match BASE.get() {
        Some(base) => *base + Duration::from_secs_f64(FRAMES.load(Ordering::Relaxed) as f64 * STEP),
        None => Instant::now(),
    }
}

fn parse(script: &str) -> VecDeque<(f64, String)> {
    let lines = script.lines().map(|l| l.split('#').next().unwrap_or("").trim());
    lines.filter_map(|l| l.split_once(' ')).filter_map(|(t, c)| Some((t.parse().ok()?, c.trim().to_owned()))).collect()
}

impl Film {
    pub fn from_env() -> Option<Film> {
        let script = std::fs::read_to_string(std::env::var_os("KPUPPY_FILM")?).ok()?;
        let out = std::env::var_os("KPUPPY_FILM_OUT").and_then(|p| File::options().write(true).open(p).ok());
        let _ = BASE.set(Instant::now());
        Some(Film { lines: parse(&script), out, recording: false, ended: false })
    }

    /// The time of the next frame, in seconds.
    pub fn next_frame(&mut self) -> f64 {
        FRAMES.fetch_add(1, Ordering::Relaxed) as f64 * STEP
    }

    /// The commands whose time has come.
    pub fn due(&mut self, now: f64) -> Vec<Command> {
        let mut commands = Vec::new();
        while self.lines.front().is_some_and(|(t, _)| *t <= now) {
            let Some((_, line)) = self.lines.pop_front() else { break };
            match line.as_str() {
                "record" => self.recording = true,
                "end" => self.ended = true,
                other => match parse_command(other) {
                    Ok(c) => commands.push(c),
                    Err(e) => eprintln!("kpuppy-native: film: {other}: {e}"),
                },
            }
        }
        commands
    }

    pub fn wants_frame(&self) -> bool {
        self.recording && self.out.is_some()
    }

    pub fn frame(&mut self, rgba: &[u8]) {
        if let Some(out) = &mut self.out
            && out.write_all(rgba).is_err()
        {
            self.ended = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Button;

    #[test]
    fn a_script_gives_its_commands_at_their_times() {
        let mut film = Film {
            lines: parse("# home\n0.5 record\n1 PRESS Right # next\n1.0 PRESS Down\n\n2 end"),
            out: None,
            recording: false,
            ended: false,
        };
        assert!(film.due(0.4).is_empty() && !film.recording);
        assert!(film.due(0.5).is_empty() && film.recording);
        assert_eq!(film.due(1.01), vec![Command::Press(Button::Right), Command::Press(Button::Down)]);
        assert!(!film.ended);
        film.due(2.0);
        assert!(film.ended);
    }
}
