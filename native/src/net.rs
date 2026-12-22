//! HTTPS for the background threads (native/SPEC.md, section 5: nothing
//! blocking on the render thread). ureq with rustls and Mozilla's root
//! certificates from webpki-roots: the TV's own TLS libraries and
//! certificate store differ between webOS versions, the bundled ones do not.
//!
//! Requests are logged without anything personal (section 8): the path with
//! numbers replaced by `{id}` and the names of query parameters, never their
//! values, headers or bodies.

use std::io::Read;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// application/x-www-form-urlencoded
    Form(String),
    Json(String),
    /// Text of another type, which is named first.
    Other(&'static str, String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    /// Bearer token, added by the sender; never logged.
    pub bearer: Option<String>,
    pub body: Option<Body>,
}

impl Request {
    pub fn get(url: String) -> Request {
        Request { method: "GET", url, bearer: None, body: None }
    }

    pub fn post(url: String, body: Body) -> Request {
        Request { method: "POST", url, bearer: None, body: Some(body) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    pub elapsed: Duration,
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// A request that got no HTTP answer.
#[derive(Clone, Debug, PartialEq)]
pub enum NetError {
    Timeout,
    /// DNS, connection refused, TLS and the like; the text is the cause.
    Connection(String),
    TooLarge,
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetError::Timeout => f.write_str("timeout"),
            NetError::Connection(e) => write!(f, "no connection: {e}"),
            NetError::TooLarge => f.write_str("response too large"),
        }
    }
}

/// Sends requests; tests replace it with recorded answers.
/// An answer read as it comes: its status, its length if told, its body.
pub type Open = (u16, Option<u64>, Box<dyn Read + Send>);

pub trait Transport: Send + Sync {
    fn send(&self, request: &Request) -> Result<Response, NetError>;

    /// Gets something long, to be read as it comes.
    fn open(&self, url: &str) -> Result<Open, NetError> {
        let r = self.send(&Request::get(url.to_owned()))?;
        Ok((r.status, Some(r.body.len() as u64), Box::new(std::io::Cursor::new(r.body))))
    }
}

/// Bodies larger than this are refused (an API page is under 200 KB, a
/// poster under 1 MB).
const MAX_BODY: u64 = 16 << 20;

pub struct Http {
    agent: ureq::Agent,
    /// For what is read as it comes: no limit for the whole of it.
    long: ureq::Agent,
    user_agent: String,
}

impl Http {
    pub fn new(user_agent: String) -> Http {
        // As the web app's authFetch: 20 s for the whole answer.
        Http::within(Duration::from_secs(20), user_agent)
    }

    /// `limit`: for a whole answer.
    pub fn within(limit: Duration, user_agent: String) -> Http {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(limit.min(Duration::from_secs(10)))
            .timeout(limit)
            .max_idle_connections_per_host(4)
            .build();
        let long = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(15))
            .build();
        Http { agent, long, user_agent }
    }
}

impl Transport for Http {
    fn send(&self, request: &Request) -> Result<Response, NetError> {
        let started = Instant::now();
        let attempt = || {
            let mut call = self.agent.request(request.method, &request.url).set("User-Agent", &self.user_agent);
            if let Some(token) = &request.bearer {
                call = call.set("Authorization", &format!("Bearer {token}"));
            }
            let answer = match &request.body {
                None => call.call(),
                Some(Body::Form(form)) => {
                    call.set("Content-Type", "application/x-www-form-urlencoded").send_string(form)
                }
                Some(Body::Json(json)) => call.set("Content-Type", "application/json").send_string(json),
                Some(Body::Other(kind, text)) => call.set("Content-Type", kind).send_string(text),
            };
            answer.map_err(Box::new)
        };
        let mut result = attempt();
        // In its first half second the app may be told that a host has no
        // address (seen on the TV, 22 Dec 2026). Nothing was sent yet.
        for wait in [150, 400] {
            let no_address = matches!(&result, Err(e) if e.kind() == ureq::ErrorKind::Dns);
            if !no_address || started.elapsed() > Duration::from_secs(2) {
                break;
            }
            std::thread::sleep(Duration::from_millis(wait));
            result = attempt();
        }
        let response = match result.map_err(|e| *e) {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(t)) => {
                let text = t.to_string();
                return Err(if text.contains("timed out") || text.contains("Timeout") {
                    NetError::Timeout
                } else {
                    NetError::Connection(first_line(&text))
                });
            }
        };
        let status = response.status();
        let mut body = Vec::new();
        let read = response.into_reader().take(MAX_BODY + 1).read_to_end(&mut body);
        match read {
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock => {
                return Err(NetError::Timeout);
            }
            Err(e) => return Err(NetError::Connection(first_line(&e.to_string()))),
            Ok(_) if body.len() as u64 > MAX_BODY => return Err(NetError::TooLarge),
            Ok(_) => {}
        }
        Ok(Response { status, body, elapsed: started.elapsed() })
    }

    fn open(&self, url: &str) -> Result<Open, NetError> {
        // As it is, not packed: its length is told.
        let call = self.long.get(url).set("User-Agent", &self.user_agent).set("Accept-Encoding", "identity");
        let r = match call.call() {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(t)) => return Err(NetError::Connection(first_line(&t.to_string()))),
        };
        let length = r.header("Content-Length").and_then(|n| n.parse().ok());
        Ok((r.status(), length, r.into_reader()))
    }
}

fn first_line(s: &str) -> String {
    let line = s.lines().next().unwrap_or("");
    // Transport errors name the URL; keep only what follows it.
    let line = match line.find("https://").or_else(|| line.find("http://")) {
        Some(i) => {
            let rest = &line[i..];
            let end = rest.find(' ').unwrap_or(rest.len());
            format!("{}{}{}", &line[..i], sanitize_url(&rest[..end]), &rest[end..])
        }
        None => line.to_owned(),
    };
    line.chars().take(160).collect()
}

/// A URL as it may appear in the journal: host, path with every number
/// replaced by `{id}`, and the names of the query parameters only. Item
/// and episode numbers say what someone watched; query values hold search
/// words and codes.
pub fn sanitize_url(url: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let base = base.split_once('#').map_or(base, |(b, _)| b);
    let (scheme, rest) = match base.split_once("://") {
        Some((s, r)) => (format!("{s}://"), r),
        None => (String::new(), base),
    };
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    // Credentials in the authority are dropped.
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let path: Vec<String> = path.split('/').map(sanitize_segment).collect();
    let mut out = format!("{scheme}{host}{}", path.join("/"));
    if let Some(query) = query {
        let names: Vec<&str> =
            query.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').map_or(p, |(k, _)| k)).collect();
        if !names.is_empty() {
            out.push('?');
            out.push_str(&names.join("&"));
        }
    }
    out
}

/// The path and parameter names of a URL, as `sanitize_url` leaves them,
/// without scheme and host: what the journal keeps of a request (it
/// shortens whole URLs to their host).
pub fn sanitize_path(url: &str) -> String {
    let clean = sanitize_url(url);
    let rest = clean.split_once("://").map_or(clean.as_str(), |(_, r)| r);
    match rest.find('/') {
        Some(i) => rest[i..].to_owned(),
        None => "/".to_owned(),
    }
}

/// One path segment: numbers become `{id}` (also in file names such as
/// `12345.jpg`), long or opaque tokens (hashes, codes) become `{…}`.
fn sanitize_segment(segment: &str) -> String {
    let (stem, ext) = match segment.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) => {
            (stem, Some(ext))
        }
        _ => (segment, None),
    };
    let stem = if !stem.is_empty() && stem.chars().all(|c| c.is_ascii_digit()) {
        "{id}".to_owned()
    } else if stem.len() > 24 || (stem.len() > 12 && stem.chars().any(|c| c.is_ascii_digit())) {
        "{…}".to_owned()
    } else {
        stem.to_owned()
    };
    match ext {
        Some(ext) => format!("{stem}.{ext}"),
        None => stem,
    }
}

/// application/x-www-form-urlencoded value (and URL query value) encoding.
pub fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitized_urls_keep_no_ids_values_or_credentials() {
        assert_eq!(
            sanitize_url("https://api.service-kp.com/v1/items/12345?nolinks=1"),
            "https://api.service-kp.com/v1/items/{id}?nolinks"
        );
        assert_eq!(
            sanitize_url("https://api.service-kp.com/v1/items/search?q=%D0%B0%D0%B1&field=title&page=2"),
            "https://api.service-kp.com/v1/items/search?q&field&page"
        );
        assert_eq!(
            sanitize_url("https://api.service-kp.com/v1/items?type=movie&conditions%5B0%5D=created%3E%3D1700000000"),
            "https://api.service-kp.com/v1/items?type&conditions%5B0%5D"
        );
        assert_eq!(
            sanitize_url("https://user:secret@cdn.example.com/poster/item/big/98765.jpg?t=1"),
            "https://cdn.example.com/poster/item/big/{id}.jpg?t"
        );
        assert_eq!(
            sanitize_url("https://api.service-kp.com/v1/watching/serials?subscribed=1"),
            "https://api.service-kp.com/v1/watching/serials?subscribed"
        );
        assert_eq!(
            sanitize_url("https://api.service-kp.com/oauth2/device"),
            "https://api.service-kp.com/oauth2/device"
        );
        assert_eq!(sanitize_url("https://h.example/a/9f86d081884c7d659a2feaa0c55ad015/x"), "https://h.example/a/{…}/x");
        assert_eq!(sanitize_url("https://h.example/v1/bookmarks/77"), "https://h.example/v1/bookmarks/{id}");
        assert_eq!(sanitize_url("https://h.example/v1"), "https://h.example/v1");
    }

    #[test]
    fn transport_errors_lose_the_url_details() {
        let line = first_line("https://api.service-kp.com/v1/items/42?q=secret: Connection refused");
        assert!(!line.contains("42") && !line.contains("secret"), "{line}");
        assert!(line.contains("Connection refused"), "{line}");
    }

    #[test]
    fn request_paths_survive_the_journal_without_ids_or_values() {
        let url = "https://api.service-kp.com/v1/items?type=movie&sort=views-&page=0&perpage=20&conditions%5B0%5D=created%3E%3D1700000000";
        let path = sanitize_path(url);
        assert_eq!(path, "/v1/items?type&sort&page&perpage&conditions%5B0%5D");
        let line = crate::journal::sanitize(&format!("GET {path} → 200 (120 ms, 40 KB)"));
        assert_eq!(line, format!("GET {path} → 200 (120 ms, 40 KB)"));
        assert_eq!(sanitize_path("https://api.service-kp.com/v1/items/12345?nolinks=1"), "/v1/items/{id}?nolinks");
        assert_eq!(sanitize_path("https://api.service-kp.com"), "/");
    }

    #[test]
    fn form_encoding() {
        assert_eq!(encode("abc-_.~"), "abc-_.~");
        assert_eq!(encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }
}
