//! What the app keeps between runs about playback, in `playback.json` in its
//! data folder (mode 0600: it shows what was watched):
//!
//! - the last position of recent videos, so a TV switched off before the
//!   server heard of it still resumes there (saveLocalPlaybackProgress in
//!   src/storage.ts, 40 entries);
//! - the voice chosen for each title (saveAudioPreference);
//! - the subtitle language and quality chosen for each title, used again on
//!   the next episode (proposal 9 of the player document);
//! - the subtitle size and background (proposal 10);
//! - which places' servers have given video to this TV: one of them that is
//!   silent for once is asked again before another is tried.
//!
//! Writes go to a background thread; the render thread never waits for the
//! disk.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::details::SavedAudio;

pub const FILE: &str = "playback.json";
const PROGRESS_LIMIT: usize = 40;
const TITLES_LIMIT: usize = 400;
/// Kino.watch has two or three.
const PLACES_LIMIT: usize = 8;

/// A video's position, seconds, and when it was saved (unix ms).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Position {
    time: u32,
    at: u64,
}

/// A subtitle choice: off, or a language (with "forced" or not).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SubtitleChoice {
    Off,
    Lang { lang: String, forced: bool },
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Title {
    audio: Option<SavedAudio>,
    subtitles: Option<SubtitleChoice>,
    quality: Option<String>,
    at: u64,
}

/// Subtitle sizes: small, medium, large.
pub const SUBTITLE_SIZES: usize = 3;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Data {
    version: u32,
    progress: BTreeMap<String, Position>,
    titles: BTreeMap<u64, Title>,
    subtitle_size: usize,
    subtitle_background: bool,
    /// The places of servers that have given video, the latest last.
    gave: Vec<String>,
}

impl Default for Data {
    fn default() -> Self {
        Data {
            version: 1,
            progress: BTreeMap::new(),
            titles: BTreeMap::new(),
            subtitle_size: 1,
            subtitle_background: true,
            gave: Vec::new(),
        }
    }
}

pub struct Store {
    path: Option<PathBuf>,
    data: Data,
}

/// The key of a video's position (playbackProgressKey).
fn key(id: u64, video: Option<u32>, season: Option<u32>) -> String {
    format!("{id}:{}:{}", season.map_or(String::new(), |s| s.to_string()), video.unwrap_or(1))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Writes run on threads: each snapshot has a number, and an older one
/// never overwrites a newer one.
static WRITING: Mutex<u64> = Mutex::new(0);
static LATEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Store {
    /// Reads the file in `dir`; a missing or broken file starts empty.
    pub fn open(dir: Option<PathBuf>) -> Store {
        let path = dir.map(|d| d.join(FILE));
        let data = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Data>(&b).ok())
            .unwrap_or_default();
        Store { path, data }
    }

    fn save(&self) {
        let Some(path) = self.path.clone() else { return };
        let Ok(json) = serde_json::to_vec(&self.data) else { return };
        let number = LATEST.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        std::thread::spawn(move || {
            let Ok(mut written) = WRITING.lock() else { return };
            if number <= *written {
                return;
            }
            if let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) {
                crate::app::write_private(dir, name, &json);
            }
            *written = number;
        });
    }

    /// The last position saved here for a video.
    pub fn position(&self, id: u64, video: Option<u32>, season: Option<u32>) -> u32 {
        self.data.progress.get(&key(id, video, season)).map_or(0, |p| p.time)
    }

    pub fn set_position(&mut self, id: u64, time: u32, video: Option<u32>, season: Option<u32>) {
        if id == 0 || time == 0 {
            return;
        }
        self.data.progress.insert(key(id, video, season), Position { time, at: now_ms() });
        if self.data.progress.len() > PROGRESS_LIMIT {
            let mut entries: Vec<(String, u64)> = self.data.progress.iter().map(|(k, p)| (k.clone(), p.at)).collect();
            entries.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
            for (k, _) in entries.into_iter().skip(PROGRESS_LIMIT) {
                self.data.progress.remove(&k);
            }
        }
        self.save();
    }

    fn title_mut(&mut self, id: u64) -> &mut Title {
        if !self.data.titles.contains_key(&id) && self.data.titles.len() >= TITLES_LIMIT {
            let oldest = self.data.titles.iter().min_by_key(|(_, t)| t.at).map(|(k, _)| *k);
            if let Some(k) = oldest {
                self.data.titles.remove(&k);
            }
        }
        let title = self.data.titles.entry(id).or_default();
        title.at = now_ms();
        title
    }

    pub fn audio(&self, id: u64) -> Option<&SavedAudio> {
        self.data.titles.get(&id).and_then(|t| t.audio.as_ref())
    }

    pub fn set_audio(&mut self, id: u64, audio: SavedAudio) {
        if id == 0 || self.audio(id) == Some(&audio) {
            return;
        }
        self.title_mut(id).audio = Some(audio);
        self.save();
    }

    pub fn subtitles(&self, id: u64) -> Option<&SubtitleChoice> {
        self.data.titles.get(&id).and_then(|t| t.subtitles.as_ref())
    }

    pub fn set_subtitles(&mut self, id: u64, choice: SubtitleChoice) {
        if id == 0 || self.subtitles(id) == Some(&choice) {
            return;
        }
        self.title_mut(id).subtitles = Some(choice);
        self.save();
    }

    pub fn quality(&self, id: u64) -> Option<&str> {
        self.data.titles.get(&id).and_then(|t| t.quality.as_deref())
    }

    pub fn set_quality(&mut self, id: u64, quality: &str) {
        if id == 0 || self.quality(id) == Some(quality) {
            return;
        }
        self.title_mut(id).quality = Some(quality.to_owned());
        self.save();
    }

    /// The voice and the quality chosen for a title, to be put back with
    /// [`Store::choose_again`] if new ones turn out not to come.
    pub fn chosen(&self, id: u64) -> (Option<SavedAudio>, Option<String>) {
        (self.audio(id).cloned(), self.quality(id).map(str::to_owned))
    }

    pub fn choose_again(&mut self, id: u64, chosen: (Option<SavedAudio>, Option<String>)) {
        if id == 0 || self.chosen(id) == chosen {
            return;
        }
        let title = self.title_mut(id);
        (title.audio, title.quality) = chosen;
        self.save();
    }

    /// Whether the servers of a place ("nl") give video to this TV as a
    /// rule. A file from before this was asked tells only that some do.
    pub fn gives(&self, place: &str) -> bool {
        if self.data.gave.is_empty() {
            return !self.data.progress.is_empty();
        }
        self.data.gave.iter().any(|p| p == place)
    }

    pub fn set_gives(&mut self, place: &str) {
        if self.data.gave.last().is_some_and(|p| p == place) {
            return;
        }
        self.data.gave.retain(|p| p != place);
        self.data.gave.push(place.to_owned());
        let over = self.data.gave.len().saturating_sub(PLACES_LIMIT);
        self.data.gave.drain(..over);
        self.save();
    }

    /// 0 small, 1 medium, 2 large.
    pub fn subtitle_size(&self) -> usize {
        self.data.subtitle_size.min(SUBTITLE_SIZES - 1)
    }

    pub fn subtitle_background(&self) -> bool {
        self.data.subtitle_background
    }

    pub fn set_subtitle_style(&mut self, size: usize, background: bool) {
        let size = size.min(SUBTITLE_SIZES - 1);
        if (self.data.subtitle_size, self.data.subtitle_background) != (size, background) {
            self.data.subtitle_size = size;
            self.data.subtitle_background = background;
            self.save();
        }
    }

    /// Waits for the latest write (before the app exits), at most a second.
    pub fn flush(&self) {
        if self.path.is_none() {
            return;
        }
        let latest = LATEST.load(std::sync::atomic::Ordering::SeqCst);
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(1) {
            if WRITING.lock().map(|w| *w >= latest).unwrap_or(true) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_positions_choices_and_style_across_runs() {
        let dir = std::env::temp_dir().join(format!("kpuppy-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(Some(dir.clone()));
        assert_eq!(store.position(5, Some(1), None), 0);
        store.set_position(5, 600, Some(2), Some(1));
        store.set_position(5, 0, Some(3), Some(1));
        store.set_audio(5, SavedAudio { id: 9, name: "Дубляж (RUS)".into() });
        store.set_subtitles(5, SubtitleChoice::Lang { lang: "eng".into(), forced: false });
        store.set_quality(5, "720p");
        store.set_subtitle_style(2, false);
        // Writes run on threads: wait for the last.
        store.flush();
        let again = Store::open(Some(dir.clone()));
        assert_eq!(again.position(5, Some(2), Some(1)), 600);
        assert_eq!(again.position(5, Some(3), Some(1)), 0);
        assert_eq!(again.audio(5).map(|a| a.id), Some(9));
        assert_eq!(again.subtitles(5), Some(&SubtitleChoice::Lang { lang: "eng".into(), forced: false }));
        assert_eq!(again.quality(5), Some("720p"));
        assert_eq!((again.subtitle_size(), again.subtitle_background()), (2, false));
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join(FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn knows_which_servers_give_video() {
        let mut store = Store::open(None);
        assert!(!store.gives("nl"), "a new TV knows of none");
        store.set_position(5, 600, None, None);
        assert!(store.gives("nl") && store.gives(""), "films were watched, from wherever");
        store.set_gives("ru");
        assert!(store.gives("ru") && !store.gives("nl"));
        for place in ["nl", "ru", "", "a", "b", "c", "d", "e", "f"] {
            store.set_gives(place);
        }
        assert!(store.gives("ru") && store.gives("") && !store.gives("nl"), "{:?}", store.data.gave);
    }

    #[test]
    fn a_choice_can_be_taken_back() {
        let mut store = Store::open(None);
        store.set_quality(5, "1080p");
        let chosen = store.chosen(5);
        store.set_audio(5, SavedAudio { id: 9, name: "Дубляж (RUS)".into() });
        store.set_quality(5, "2160p");
        store.choose_again(5, chosen);
        assert_eq!((store.audio(5), store.quality(5)), (None, Some("1080p")));
        store.choose_again(0, (None, None));
        assert_eq!(store.data.titles.len(), 1);
    }

    #[test]
    fn keeps_the_40_latest_positions() {
        let mut store = Store::open(None);
        for id in 1..=45 {
            store.set_position(id, 10, None, None);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(store.data.progress.len(), 40);
        assert_eq!(store.position(1, None, None), 0);
        assert_eq!(store.position(45, None, None), 10);
        assert_eq!(key(7, None, Some(2)), "7:2:1");
    }
}
