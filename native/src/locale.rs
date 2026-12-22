//! The interface language, as the web app takes it (src/i18n/
//! systemLanguage.ts): the TV's menu language from the webOS settings
//! (localeInfo.locales.UI). The answer takes a moment, so the language of
//! the last run is used from the first frame and replaced if the TV's
//! setting changed; before any answer, the LANG variable, else Russian
//! (the owner's language; the web app would take English).

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use crate::i18n::Lang;

/// The language found last time, in the app's data folder.
pub const CACHE_FILE: &str = "system-language";

/// The language to start with, and where it came from.
pub fn initial(dir: Option<&Path>) -> (Lang, &'static str) {
    if let Some(lang) =
        dir.and_then(|d| std::fs::read_to_string(d.join(CACHE_FILE)).ok()).and_then(|s| Lang::from_code(s.trim()))
    {
        return (lang, "last run");
    }
    for var in ["LC_ALL", "LANG"] {
        if let Some(lang) = std::env::var(var).ok().and_then(|v| Lang::from_locale(&v)) {
            return (lang, "LANG");
        }
    }
    (Lang::Ru, "default")
}

pub fn remember(dir: Option<&Path>, lang: Lang) {
    if let Some(dir) = dir {
        let _ = std::fs::write(dir.join(CACHE_FILE), lang.code());
    }
}

/// Asks webOS for the menu language on a thread: the UI locale ("ru-RU")
/// or why there is none.
pub fn ask_webos() -> mpsc::Receiver<Result<String, String>> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("kpuppy-locale".into()).spawn(move || {
        let _ = tx.send(query());
    });
    rx
}

fn query() -> Result<String, String> {
    let uri = "luna://com.webos.settingsservice/getSystemSettings";
    let out = crate::bus::ask(uri, r#"{"keys":["localeInfo"]}"#, Duration::from_secs(3))?;
    ui_locale(&out).ok_or_else(|| format!("no UI locale in the answer ({} bytes)", out.len()))
}

/// localeInfo.locales.UI of a getSystemSettings answer.
pub fn ui_locale(answer: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(answer.trim()).ok()?;
    let ui = v["settings"]["localeInfo"]["locales"]["UI"].as_str()?;
    (!ui.is_empty()).then(|| ui.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_ui_locale_and_remembers_the_language() {
        let answer = r#"{"subscribed":false,"method":"getSystemSettings","settings":{"localeInfo":{"locales":{"UI":"uk-UA","TV":"uk-UA","FMT":"uk-UA"},"clock":"locale"}},"returnValue":true}"#;
        assert_eq!(ui_locale(answer).as_deref(), Some("uk-UA"));
        assert_eq!(ui_locale("{\"returnValue\":false}"), None);
        assert_eq!(ui_locale("not json"), None);
        let dir = std::env::temp_dir().join(format!("kpuppy-locale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        remember(Some(&dir), Lang::De);
        assert_eq!(initial(Some(&dir)), (Lang::De, "last run"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
