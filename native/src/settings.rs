//! The app's own settings (the web app's LocalSettings in src/storage.ts),
//! in `settings.json` of the data folder: the default quality, which
//! streams to prefer, «Continue watching» on the home screen and the
//! interface language when chosen (otherwise the TV's).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::i18n::Lang;

pub const FILE: &str = "settings.json";

/// The default quality's choices: None is «Auto (best)».
pub const QUALITIES: [Option<&str>; 5] = [None, Some("2160p"), Some("1080p"), Some("720p"), Some("480p")];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Local {
    /// "1080p" and the like; None: the best there is.
    pub quality: Option<String>,
    /// The web app's «Built-in» player (its default): classic HLS first,
    /// the voice chosen by the stream's address. Otherwise («Native
    /// (webOS)»): the stream type set for the device.
    pub builtin: bool,
    pub show_continue: bool,
    /// The side menu stays expanded, the content beside it.
    pub pin_menu: bool,
    /// "ru", "uk", "en", "de"; None: the TV's menu language.
    pub language: Option<String>,
    /// Crashes and errors are told of (src/sentry.rs), if the build can.
    pub tell_crashes: bool,
    /// GitHub is asked once a day whether there is a newer version
    /// (src/newest.rs).
    pub tell_newer: bool,
}

impl Default for Local {
    fn default() -> Self {
        Local {
            quality: None,
            builtin: true,
            show_continue: true,
            pin_menu: false,
            language: None,
            tell_crashes: !cfg!(feature = "mirror-plus"),
            tell_newer: !cfg!(feature = "mirror-plus"),
        }
    }
}

impl Local {
    pub fn load(dir: Option<&PathBuf>) -> Local {
        dir.and_then(|d| std::fs::read(d.join(FILE)).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: Option<&PathBuf>) {
        if let (Some(d), Ok(json)) = (dir, serde_json::to_vec_pretty(self)) {
            crate::app::write_private(d, FILE, &json);
        }
    }

    pub fn lang(&self) -> Option<Lang> {
        self.language.as_deref().and_then(Lang::from_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_was_chosen_and_defaults_the_rest() {
        let path = std::env::temp_dir().join(format!("kpuppy-settings-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&path);
        let dir = Some(path.clone());
        assert_eq!(Local::load(dir.as_ref()), Local::default());
        let chosen = Local {
            quality: Some("720p".into()),
            builtin: false,
            show_continue: false,
            pin_menu: true,
            language: Some("uk".into()),
            tell_crashes: false,
            tell_newer: false,
        };
        chosen.save(dir.as_ref());
        assert_eq!(Local::load(dir.as_ref()), chosen);
        assert_eq!(chosen.lang(), Some(Lang::Uk));
        // An older file without some fields.
        std::fs::write(path.join(FILE), br#"{"quality":"480p"}"#).unwrap();
        let read = Local::load(dir.as_ref());
        assert_eq!(read.quality.as_deref(), Some("480p"));
        assert!(
            read.builtin
                && read.show_continue
                && !read.pin_menu
                && read.tell_crashes == Local::default().tell_crashes
                && read.tell_newer == Local::default().tell_newer
        );
        let _ = std::fs::remove_dir_all(path);
    }
}
