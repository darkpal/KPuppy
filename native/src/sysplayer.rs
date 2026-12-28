//! The TV's own player (launchNativePlayer of the web app, src/webos/
//! player.ts): with «Native (webOS)» chosen as the player in the settings,
//! a stream opens in webOS's «Photo & Video» app, with the title, a
//! picture and where to start. The stream's address never reaches the
//! journal: only whether the TV took it.

use std::sync::mpsc;
use std::time::Duration;

const APP: &str = "com.webos.app.photovideo";
/// Opens an app of the TV.
pub const LAUNCH: &str = "luna://com.webos.applicationManager/launch";

/// What applicationManager/launch is sent: the web app's payload.
pub fn launch_payload(url: &str, title: &str, thumbnail: &str, start: u32) -> String {
    serde_json::json!({
        "id": APP,
        "params": {"payload": [{
            "fullPath": url,
            "fileName": title,
            "thumbnail": thumbnail,
            "lastPlayPosition": if start > 0 { start as i64 } else { -1 },
            "mediaType": "VIDEO",
            "deviceType": "DMR",
            "artist": "",
            "album": "",
            "subtitle": "",
            "dlnaInfo": {
                "flagVal": 4096,
                "cleartextSize": "-1",
                "contentLength": "-1",
                "opVal": 1,
                "protocolInfo": "http-get:*:video/mp4:DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000",
                "duration": 0,
            },
        }]},
    })
    .to_string()
}

/// Opens the stream in the TV's player on a thread; the answer says
/// whether the TV took it (without the address).
pub fn launch(url: &str, title: &str, thumbnail: &str, start: u32) -> mpsc::Receiver<Result<(), String>> {
    let payload = launch_payload(url, title, thumbnail, start);
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("kpuppy-sysplayer".into()).spawn(move || {
        let _ = tx.send(send(&payload));
    });
    rx
}

fn send(payload: &str) -> Result<(), String> {
    answer(&crate::bus::ask(LAUNCH, payload, Duration::from_secs(5))?)
}

/// The launch's answer, reduced to what may be logged.
pub fn answer(out: &str) -> Result<(), String> {
    let v: serde_json::Value = serde_json::from_str(out.trim()).map_err(|_| "an answer that is not JSON".to_owned())?;
    if v["returnValue"].as_bool() == Some(true) {
        return Ok(());
    }
    // The error's code and text; the text is cut short and has no address.
    let code = v["errorCode"].as_i64().map_or(String::new(), |c| format!("{c} "));
    let text: String = v["errorText"].as_str().unwrap_or("refused").chars().take(80).collect();
    Err(format!("{code}{}", crate::media::without_urls(&text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_what_the_web_app_sends() {
        let v: serde_json::Value =
            serde_json::from_str(&launch_payload("https://cdn/x.m3u8", "Фильм", "https://p/w.jpg", 0)).unwrap();
        assert_eq!(v["id"], APP);
        let item = &v["params"]["payload"][0];
        assert_eq!(
            (item["fullPath"].as_str(), item["lastPlayPosition"].as_i64()),
            (Some("https://cdn/x.m3u8"), Some(-1))
        );
        assert_eq!((item["mediaType"].as_str(), item["dlnaInfo"]["flagVal"].as_i64()), (Some("VIDEO"), Some(4096)));
        let v: serde_json::Value = serde_json::from_str(&launch_payload("u", "t", "", 754)).unwrap();
        assert_eq!(v["params"]["payload"][0]["lastPlayPosition"], 754);
        assert_eq!(answer(r#"{"returnValue":true,"processId":"1"}"#), Ok(()));
        let e =
            answer(r#"{"returnValue":false,"errorCode":-1,"errorText":"denied for https://cdn/x.m3u8"}"#).unwrap_err();
        assert!(!e.contains("cdn"), "{e}");
    }
}
