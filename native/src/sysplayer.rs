//! The TV's own player (launchNativePlayer of the web app, src/webos/
//! player.ts): with «Native (webOS)» chosen as the player in the settings,
//! a stream opens in webOS's «Photo & Video» app, with the title, a
//! picture and where to start. The stream's address never reaches the
//! journal: only whether the TV took it.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const LUNA: &str = "/usr/bin/luna-send-pub";
const APP: &str = "com.webos.app.photovideo";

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
    if !Path::new(LUNA).exists() {
        return Err("no luna-send-pub (not a TV)".into());
    }
    let mut child = Command::new(LUNA)
        .args(["-n", "1", "luna://com.webos.applicationManager/launch", payload])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("luna-send-pub: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() > Duration::from_secs(5) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("no answer in 5 s".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        use std::io::Read;
        let _ = stdout.read_to_string(&mut out);
    }
    answer(&out)
}

/// The launch's answer, reduced to what may be logged.
fn answer(out: &str) -> Result<(), String> {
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
