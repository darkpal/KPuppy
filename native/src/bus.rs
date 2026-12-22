//! One question to the TV's bus through webOS's `luna-send-pub`, which
//! every app may run: the calls of applications, as the web app has them.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TOOL: &str = "/usr/bin/luna-send-pub";

/// The answer, or why there is none, without what was asked. It takes a
/// moment: not for the thread that draws.
pub fn ask(uri: &str, payload: &str, patience: Duration) -> Result<String, String> {
    if !Path::new(TOOL).exists() {
        return Err("no luna-send-pub (not a TV?)".into());
    }
    let mut child = Command::new(TOOL)
        .args(["-n", "1", uri, payload])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("luna-send-pub: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < patience => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("luna-send-pub did not answer in {} s", patience.as_secs()));
            }
        }
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut out);
    }
    Ok(out)
}
