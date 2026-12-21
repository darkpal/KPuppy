//! Test builds only: titles, lists and pictures from a folder instead of the
//! made-up ones, for pictures of the interface (KPUPPY_SHOWCASE=<folder>
//! together with KPUPPY_FAKE=1). `titles.json` in the folder holds the texts;
//! the wide frames and episode pictures it names lie next to it. The yellow
//! test banner and the frame-rate line are off then, the clock stands at
//! `clock`, and off the TV the player shows the title's wide frame.

use std::path::{Path, PathBuf};

use serde_json::Value;

pub struct Showcase {
    dir: PathBuf,
    pub data: Value,
    /// KPUPPY_SHOWCASE_FAIL=<path>: this address answers 502, for pictures
    /// of the error screens.
    pub fail: Option<String>,
}

impl Showcase {
    pub fn from_env() -> Option<Showcase> {
        let mut showcase = Showcase::open(Path::new(&std::env::var_os("KPUPPY_SHOWCASE")?))?;
        showcase.fail = std::env::var("KPUPPY_SHOWCASE_FAIL").ok();
        Some(showcase)
    }

    fn open(dir: &Path) -> Option<Showcase> {
        let text = std::fs::read_to_string(dir.join("titles.json")).ok()?;
        match serde_json::from_str(&text) {
            Ok(data) => Some(Showcase { dir: dir.to_owned(), data, fail: None }),
            Err(e) => {
                eprintln!("kpuppy-native: titles.json of the showcase: {e}");
                None
            }
        }
    }

    /// A picture from the folder ("wide/house.jpg"); nothing outside it.
    pub fn file(&self, name: &str) -> Option<Vec<u8>> {
        let safe = !name.is_empty()
            && name.split('/').all(|part| {
                !part.is_empty() && part != ".." && part.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            });
        safe.then(|| std::fs::read(self.dir.join(name)).ok()).flatten()
    }

    /// The ids of a list ("popular/movie"), if the folder names it.
    pub fn list(&self, name: &str) -> Option<Vec<u64>> {
        let ids = self.data["lists"][name].as_array()?;
        Some(ids.iter().filter_map(Value::as_u64).collect())
    }

    /// `now` moved to the folder's time of day.
    pub fn clock(&self, now: i64) -> i64 {
        let Some((h, m)) = self.data["clock"]
            .as_str()
            .and_then(|c| c.split_once(':'))
            .and_then(|(h, m)| Some((h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)))
        else {
            return now;
        };
        let Some((_, _, _, hour, minute, _)) = crate::kinopub::local_time(now) else { return now };
        now + (h - i64::from(hour)) * 3600 + (m - i64::from(minute)) * 60
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_gives_lists_pictures_and_the_time() {
        let dir = std::env::temp_dir().join(format!("kpuppy-showcase-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("wide")).unwrap();
        std::fs::write(dir.join("titles.json"), r#"{"clock":"22:19","lists":{"popular/movie":[3,1]}}"#).unwrap();
        std::fs::write(dir.join("wide/a.jpg"), b"x").unwrap();
        let s = Showcase::open(&dir).unwrap();
        assert_eq!(s.list("popular/movie"), Some(vec![3, 1]));
        assert_eq!(s.list("fresh/movie"), None);
        assert_eq!(s.file("wide/a.jpg").as_deref(), Some(b"x".as_slice()));
        assert_eq!(s.file("../wide/a.jpg"), None);
        assert_eq!(s.file("/etc/hostname"), None);
        let t = crate::kinopub::local_time(s.clock(1_798_020_300)).unwrap();
        assert_eq!((t.3, t.4), (22, 19));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
