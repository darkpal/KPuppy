//! Speech recognition by the TV: the service that its own keyboard asks
//! (com.webos.service.voiceconductor), with the remote's microphone. The
//! service is not among those LG documents for apps, but webOS 5.4.1 answers
//! the app (checked on the owner's TV, 22 Dec 2026). A TV that refuses does
//! so at once, and the app opens the TV's keyboard instead, or says that this
//! TV cannot do it where the keyboard is not to be had (webOS 3, which has no
//! such service either). The words go to the search field and nowhere else:
//! never into the journal.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::i18n::Lang;
use crate::luna::{Luna, Reply};

const SERVICE: &str = "luna://com.webos.service.voiceconductor";
/// The TV listens within this time, and has understood within that.
const START: Duration = Duration::from_secs(6);
const LISTEN: Duration = Duration::from_secs(20);

/// The words are being spoken: what the TV hears of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hearing {
    /// The microphone is on.
    pub on: bool,
    pub level: f32,
    pub words: String,
}

/// What a page asks the app of the TV's ears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ears {
    Listen,
    Stop,
}

/// A page with a field that takes spoken words.
pub trait Listener {
    fn take_ears(&mut self) -> Option<Ears>;
    /// The language of the words: the one its keyboard types.
    fn spoken(&self) -> Lang;
    /// The page is left, or another app comes in front.
    fn stop(&mut self);
    /// What the TV has heard.
    fn heard(&mut self, what: Heard, now: f64);
}

/// What comes of listening.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// The microphone is on.
    Listening,
    /// How loud it is, 0 to 1.
    Level(f32),
    /// The words so far.
    Words(String),
    /// What was said; the end.
    Said(String),
    /// Nothing came of it, and why (a key of the interface's words); the
    /// end.
    Nothing(&'static str),
    /// The TV does not let the app listen; the end.
    Refused,
    /// A line for the journal.
    Note(String),
}

/// Listening once. Dropping it stops the microphone.
pub struct Voice {
    heard: Receiver<Heard>,
    stop: Arc<AtomicBool>,
}

impl Voice {
    pub fn start(lang: Lang) -> Voice {
        let (tx, heard) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let out = tx.clone();
        let thread = std::thread::Builder::new().name("voice".into()).spawn(move || listen(lang, &out, &stopped));
        if thread.is_err() {
            let _ = tx.send(Heard::Refused);
        }
        Voice { heard, stop }
    }

    /// What was heard since the last call.
    pub fn poll(&self) -> Vec<Heard> {
        self.heard.try_iter().collect()
    }

    /// As if `words` were said (tests, and test builds with the made-up
    /// KinoPub: they never turn the microphone on).
    #[cfg(any(test, feature = "test-channel"))]
    pub fn pretend(words: &str, step: Duration) -> Voice {
        let (tx, heard) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, words) = (Arc::clone(&stop), words.to_owned());
        let half: String = words.chars().take(words.chars().count() / 2).collect();
        let mut told = vec![Heard::Listening];
        told.extend((0..8).map(|i| Heard::Level((i as f32 * 1.3).sin().abs())));
        told.extend([Heard::Words(half), Heard::Level(0.5), Heard::Words(words.clone()), Heard::Said(words)]);
        std::thread::spawn(move || {
            for h in told {
                std::thread::sleep(step);
                if stopped.load(Ordering::Relaxed) || tx.send(h).is_err() {
                    return;
                }
            }
        });
        Voice { heard, stop }
    }

    #[cfg(test)]
    pub fn refused() -> Voice {
        let (tx, heard) = channel();
        tx.send(Heard::Refused).unwrap();
        Voice { heard, stop: Arc::default() }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn code(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en-US",
        Lang::Ru => "ru-RU",
        Lang::Uk => "uk-UA",
        Lang::De => "de-DE",
    }
}

/// The connection has no name: SDL holds the app's own.
fn listen(lang: Lang, out: &Sender<Heard>, stop: &AtomicBool) {
    if let Err(why) = Luna::start(None).and_then(|luna| session(&luna, lang, out, stop)) {
        let _ = out.send(Heard::Note(format!("voice: refused: {why}")));
        let _ = out.send(Heard::Refused);
    }
}

/// Listens over one connection; an error is the TV's refusal.
fn session(luna: &Luna, lang: Lang, out: &Sender<Heard>, stop: &AtomicBool) -> Result<(), String> {
    let (tx, rx) = channel();
    let ask = json!({ "subscribe": true, "language": code(lang), "runVoiceUi": false });
    let call = luna.call(&format!("{SERVICE}/system/recognizeVoiceWithDetails"), &ask.to_string(), true, tx)?;
    let begun = Instant::now();
    let mut ticket = None;
    let mut listening = false;
    let end = loop {
        if stop.load(Ordering::Relaxed) {
            break None;
        }
        if begun.elapsed() > if listening { LISTEN } else { START } {
            break Some(Heard::Nothing(if listening { "voiceNothing" } else { "voiceFailed" }));
        }
        let Ok(Reply { payload, .. }) = rx.recv_timeout(Duration::from_millis(50)) else { continue };
        let v: Value = serde_json::from_str(&payload).unwrap_or_default();
        if let Some(t) = v["voiceTicket"].as_str() {
            ticket = Some(t.to_owned());
        }
        match read(&v) {
            Read::Denied(why) => return Err(why),
            Read::Event(h) => {
                if h == Heard::Listening {
                    listening = true;
                }
                if matches!(h, Heard::Said(_) | Heard::Nothing(_)) {
                    break Some(h);
                }
                let _ = out.send(h);
            }
            Read::Error(code) => {
                let _ = out.send(Heard::Note(format!("voice: error {code}")));
                break Some(Heard::Nothing(why(code)));
            }
            Read::Other(event) => {
                if !event.is_empty() {
                    let _ = out.send(Heard::Note(format!("voice: {event}")));
                }
                if event == "sessionEnd" {
                    break Some(Heard::Nothing("voiceNothing"));
                }
            }
        }
    };
    // The microphone goes off with the call; a recognition still running is
    // told to end.
    if !matches!(end, Some(Heard::Said(_))) {
        let which = ticket.map_or(json!({}), |t| json!({ "voiceTicket": t }));
        let _ = luna.call_wait(&format!("{SERVICE}/cancelRecognition"), &which.to_string(), Duration::from_secs(1));
    }
    luna.cancel(call);
    let seconds = begun.elapsed().as_secs_f32();
    let how = match &end {
        Some(Heard::Said(words)) => format!("{} letters", words.chars().count()),
        Some(Heard::Nothing(why)) => format!("nothing ({why})"),
        _ => "stopped".into(),
    };
    let _ = out.send(Heard::Note(format!("voice: {how} after {seconds:.1} s")));
    if let Some(end) = end {
        let _ = out.send(end);
    }
    Ok(())
}

/// Whether the TV would listen, without turning the microphone on (test
/// builds).
#[cfg(feature = "test-channel")]
pub fn probe() -> String {
    let answer = Luna::start(None).and_then(|luna| {
        luna.call_wait(&format!("{SERVICE}/system/getSupportedLanguages"), "{}", Duration::from_secs(4))
    });
    let answer: String = answer.unwrap_or_else(|e| e).chars().take(300).collect();
    json!({ "ok": true, "answer": answer }).to_string()
}

#[derive(Debug, PartialEq)]
enum Read {
    Denied(String),
    Event(Heard),
    Error(i64),
    Other(String),
}

/// A message of the service.
fn read(v: &Value) -> Read {
    let error = v["errorText"].as_str().unwrap_or("");
    if v["returnValue"].as_bool() == Some(false) && (error.contains("Denied") || error.contains("not exist")) {
        // The bus itself answers so, without anything that was said.
        return Read::Denied(error.chars().take(120).collect());
    }
    let words = || {
        let first = v["text"].as_array().and_then(|t| t.first()).unwrap_or(&v["text"]);
        first.as_str().unwrap_or("").trim().to_owned()
    };
    match v["event"].as_str().unwrap_or("") {
        "sttStart" => Read::Event(Heard::Listening),
        "sttVoiceLevel" => {
            Read::Event(Heard::Level((v["level"].as_f64().unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32))
        }
        "sttPartialResult" => Read::Event(Heard::Words(words())),
        "sttResult" => Read::Event(match words() {
            w if w.is_empty() => Heard::Nothing("voiceNothing"),
            w => Heard::Said(w),
        }),
        "sttError" => Read::Error(v["errorCode"].as_i64().unwrap_or(0)),
        _ if v["returnValue"].as_bool() == Some(false) => Read::Error(v["errorCode"].as_i64().unwrap_or(0)),
        other => Read::Other(other.to_owned()),
    }
}

/// The service's error codes in words.
fn why(code: i64) -> &'static str {
    match code {
        6020 => "voiceMicrophone",
        6027 | 6045 => "voiceNothing",
        _ => "voiceFailed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_of_the_service_are_understood() {
        let of = |text: &str| read(&serde_json::from_str(text).unwrap());
        let event = |tail: &str| of(&format!("{{\"returnValue\":true,\"subscribed\":true,{tail}}}"));
        assert_eq!(event("\"event\":\"registered\""), Read::Other("registered".into()));
        assert_eq!(event("\"event\":\"sttStart\",\"voiceTicket\":\"1\""), Read::Event(Heard::Listening));
        assert_eq!(event("\"event\":\"sttVoiceLevel\",\"level\":80"), Read::Event(Heard::Level(0.8)));
        assert_eq!(
            event("\"event\":\"sttPartialResult\",\"text\":[\"ночной\"]"),
            Read::Event(Heard::Words("ночной".into()))
        );
        assert_eq!(
            event("\"event\":\"sttResult\",\"text\":[\" ночной прилив\",\"b\"]"),
            Read::Event(Heard::Said("ночной прилив".into()))
        );
        assert_eq!(event("\"event\":\"sttResult\",\"text\":[]"), Read::Event(Heard::Nothing("voiceNothing")));
        assert_eq!(event("\"event\":\"sttError\",\"errorCode\":6020"), Read::Error(6020));
        assert_eq!(why(6020), "voiceMicrophone");
        assert_eq!(why(6022), "voiceFailed");
        let denied =
            "{\"returnValue\":false,\"errorCode\":-1,\"errorText\":\"Denied method call x for category /system\"}";
        assert_eq!(of(denied), Read::Denied("Denied method call x for category /system".into()));
    }
}
