//! The KinoPub login: tokens kept in a file of the app's data folder
//! (mode 0600) and refreshed when they expire, once for all threads.
//!
//! Tokens never reach the journal, reports or the control channel
//! (native/SPEC.md, sections 8 and 9). A refresh the server refuses ends
//! the session; a refresh that fails for lack of network keeps it, so a TV
//! that boots before its network is up does not log out.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::kinopub::{self, Tokens};
use crate::net::{NetError, Response, Transport};

#[derive(Clone, PartialEq)]
struct Stored {
    access: String,
    refresh: String,
    /// Unix milliseconds.
    expires_at: u64,
}

impl std::fmt::Debug for Stored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Stored(expires at {})", self.expires_at)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AuthError {
    /// No tokens: the login screen.
    LoggedOut,
    /// The server refused the refresh token: logged out.
    Refused,
    /// The refresh could not reach the server; the session stays.
    Offline(String),
}

pub struct Session {
    pub web: Mutex<Option<std::sync::Arc<crate::mirror::Web>>>,
    stored: Mutex<Option<Stored>>,
    path: Option<PathBuf>,
    /// The last request to KinoPub was cut before it began.
    cut: AtomicBool,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Session {
    /// Reads the tokens from `path` (None: memory only, for tests).
    pub fn open(path: Option<PathBuf>) -> Session {
        let stored = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| parse(&b));
        Session { web: Mutex::new(None), stored: Mutex::new(stored), path, cut: AtomicBool::new(false) }
    }

    /// How a request to KinoPub went.
    pub fn met(&self, answer: &Result<Response, NetError>) {
        match answer {
            Ok(_) => self.cut.store(false, Ordering::Relaxed),
            Err(NetError::Cut(_)) => self.cut.store(true, Ordering::Relaxed),
            // Nothing new of it: no network at all, or a slow one.
            Err(_) => {}
        }
    }

    /// KinoPub's server is there, but connections to it are cut before they
    /// begin: a provider blocks it, as it looks.
    pub fn blocked(&self) -> bool {
        self.cut.load(Ordering::Relaxed)
    }

    pub fn logged_in(&self) -> bool {
        self.stored.lock().map(|s| s.is_some()).unwrap_or(false)
    }

    /// Keeps tokens from a login or refresh.
    pub fn set(&self, tokens: &Tokens) {
        let stored = Stored {
            access: tokens.access.clone(),
            refresh: tokens.refresh.clone(),
            expires_at: now_ms() + tokens.expires_in * 1000,
        };
        if let Ok(mut s) = self.stored.lock() {
            self.write(Some(&stored));
            *s = Some(stored);
        }
    }

    /// Logs out: forgets the tokens and deletes the file.
    pub fn clear(&self) {
        if let Some(web) = self.web.lock().unwrap().take() {
            web.clear();
        }
        if let Ok(mut s) = self.stored.lock() {
            *s = None;
            self.write(None);
        }
    }

    /// A valid access token, refreshing it first if it has expired. Threads
    /// that ask during a refresh wait for it instead of starting their own.
    pub fn access(&self, transport: &dyn Transport, base: &str) -> Result<String, AuthError> {
        let Ok(mut guard) = self.stored.lock() else { return Err(AuthError::LoggedOut) };
        let Some(stored) = guard.as_ref() else { return Err(AuthError::LoggedOut) };
        if now_ms() < stored.expires_at {
            return Ok(stored.access.clone());
        }
        let request = kinopub::refresh_request(base, &stored.refresh);
        let answer = transport.send(&request);
        self.met(&answer);
        match answer {
            Ok(r) if r.ok() => match kinopub::parse_refresh(&r.body) {
                Ok(tokens) => {
                    let fresh = Stored {
                        access: tokens.access.clone(),
                        refresh: tokens.refresh,
                        expires_at: now_ms() + tokens.expires_in * 1000,
                    };
                    self.write(Some(&fresh));
                    *guard = Some(fresh);
                    Ok(tokens.access)
                }
                Err(e) => Err(AuthError::Offline(format!("refresh answer: {e}"))),
            },
            Ok(r) if matches!(r.status, 400 | 401 | 403) => {
                *guard = None;
                self.write(None);
                Err(AuthError::Refused)
            }
            Ok(r) => Err(AuthError::Offline(format!("refresh: HTTP {}", r.status))),
            Err(e) => Err(AuthError::Offline(e.to_string())),
        }
    }

    /// The server said the access token is no good (401): logged out.
    pub fn rejected(&self) {
        self.clear();
    }

    fn write(&self, stored: Option<&Stored>) {
        let Some(path) = &self.path else { return };
        match stored {
            None => {
                let _ = std::fs::remove_file(path);
            }
            Some(s) => {
                let json = serde_json::json!({ "access": s.access, "refresh": s.refresh, "expiresAt": s.expires_at });
                let tmp = path.with_extension("tmp");
                if write_private(&tmp, json.to_string().as_bytes()).is_ok() {
                    let _ = std::fs::rename(&tmp, path);
                }
            }
        }
    }
}

fn parse(bytes: &[u8]) -> Option<Stored> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let stored = Stored {
        access: v["access"].as_str()?.to_owned(),
        refresh: v["refresh"].as_str()?.to_owned(),
        expires_at: v["expiresAt"].as_u64()?,
    };
    (!stored.access.is_empty() && !stored.refresh.is_empty()).then_some(stored)
}

fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::net::Request;
    use std::sync::Mutex as StdMutex;
    use std::time::Duration;

    /// Answers requests from a list, in order, and records them.
    pub struct Script {
        pub answers: StdMutex<Vec<Result<Response, NetError>>>,
        pub seen: StdMutex<Vec<Request>>,
    }

    impl Script {
        pub fn new(answers: Vec<Result<Response, NetError>>) -> Script {
            Script { answers: StdMutex::new(answers), seen: StdMutex::new(Vec::new()) }
        }
    }

    pub fn answer(status: u16, body: impl AsRef<[u8]>) -> Result<Response, NetError> {
        Ok(Response { status, body: body.as_ref().to_vec(), elapsed: Duration::from_millis(5) })
    }

    impl Transport for Script {
        fn send(&self, request: &Request) -> Result<Response, NetError> {
            self.seen.lock().unwrap().push(request.clone());
            let mut answers = self.answers.lock().unwrap();
            if answers.is_empty() { Err(NetError::Connection("no more answers".into())) } else { answers.remove(0) }
        }
    }

    fn expired(session: &Session) {
        if let Some(s) = session.stored.lock().unwrap().as_mut() {
            s.expires_at = 1;
        }
    }

    #[test]
    fn keeps_tokens_in_a_private_file() {
        let dir = std::env::temp_dir().join(format!("kpuppy-session-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        let s = Session::open(Some(path.clone()));
        assert!(!s.logged_in());
        s.set(&Tokens { access: "a".into(), refresh: "r".into(), expires_in: 3600 });
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let again = Session::open(Some(path.clone()));
        assert!(again.logged_in());
        let t = Script::new(vec![]);
        assert_eq!(again.access(&t, "https://h"), Ok("a".into()));
        assert!(t.seen.lock().unwrap().is_empty(), "no refresh while valid");
        again.clear();
        assert!(!path.exists());
        assert!(!Session::open(Some(path)).logged_in());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn refreshes_once_expired() {
        let s = Session::open(None);
        s.set(&Tokens { access: "old".into(), refresh: "r1".into(), expires_in: 3600 });
        expired(&s);
        let t = Script::new(vec![answer(200, r#"{"access_token":"new","refresh_token":"r2","expires_in":86400}"#)]);
        assert_eq!(s.access(&t, "https://h"), Ok("new".into()));
        assert_eq!(s.access(&t, "https://h"), Ok("new".into()), "kept, not refreshed again");
        let seen = t.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].url.ends_with("/oauth2/token"));
    }

    #[test]
    fn a_refused_refresh_logs_out_but_no_network_does_not() {
        let s = Session::open(None);
        s.set(&Tokens { access: "old".into(), refresh: "r1".into(), expires_in: 3600 });
        expired(&s);
        let offline = Script::new(vec![Err(NetError::Timeout), answer(502, "bad gateway")]);
        assert!(matches!(s.access(&offline, "https://h"), Err(AuthError::Offline(_))));
        assert!(matches!(s.access(&offline, "https://h"), Err(AuthError::Offline(_))));
        assert!(s.logged_in(), "kept through network trouble");
        let refused = Script::new(vec![answer(400, r#"{"error":"invalid_grant"}"#)]);
        assert_eq!(s.access(&refused, "https://h"), Err(AuthError::Refused));
        assert!(!s.logged_in());
        assert_eq!(s.access(&refused, "https://h"), Err(AuthError::LoggedOut));
    }
}
