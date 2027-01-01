//! HTTPS for the background threads (native/SPEC.md, section 5: nothing
//! blocking on the render thread). ureq with rustls and Mozilla's root
//! certificates from webpki-roots: the TV's own TLS libraries and
//! certificate store differ between webOS versions, the bundled ones do not.
//!
//! Requests are logged without anything personal (section 8): the path with
//! numbers replaced by `{id}` and the names of query parameters, never their
//! values, headers or bodies.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};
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
    /// The server is there, but the encrypted connection to it is cut before
    /// it begins: what providers do to a site they block.
    Cut(String),
    TooLarge,
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetError::Timeout => f.write_str("timeout"),
            NetError::Connection(e) | NetError::Cut(e) => write!(f, "no connection: {e}"),
            NetError::TooLarge => f.write_str("response too large"),
        }
    }
}

/// Sends requests; tests replace it with recorded answers.
/// An answer read as it comes: its status, its length if told, its body.
pub type Open = (u16, Option<u64>, Box<dyn Read + Send>);

pub trait Transport: Send + Sync {
    fn send(&self, request: &Request) -> Result<Response, NetError>;

    /// Sends it over a connection of its own, for an answer within `limit`:
    /// one that is kept may have died without a word.
    fn send_anew(&self, request: &Request, _limit: Duration) -> Result<Response, NetError> {
        self.send(request)
    }

    /// Gets something long, to be read as it comes.
    fn open(&self, url: &str) -> Result<Open, NetError> {
        let r = self.send(&Request::get(url.to_owned()))?;
        Ok((r.status, Some(r.body.len() as u64), Box::new(std::io::Cursor::new(r.body))))
    }

    /// Gets a page within `limit` and tells who gave it.
    fn ask(&self, url: &str, _limit: Duration) -> Result<(Response, Giver), NetError> {
        let giver = Giver { said: String::new(), host: host(url).to_owned() };
        Ok((self.send(&Request::get(url.to_owned()))?, giver))
    }
}

/// Who gave a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Giver {
    /// For the journal: the server's kind and the way there, nothing of the
    /// address.
    pub said: String,
    /// The host, after any redirects.
    pub host: String,
}

/// Bodies larger than this are refused (an API page is under 200 KB, a
/// poster under 1 MB).
const MAX_BODY: u64 = 16 << 20;

/// A connection is there within this long, or it will not be. On the network
/// of a TV in Russia (23 Dec 2026) every tenth hung in the handshake for the
/// whole answer's 20 s, while the others took a fifth of a second.
const CONNECT: Duration = Duration::from_secs(5);

/// The handshake with a limit of its own: ureq has one for the TCP
/// connection and one for the whole answer.
pub(crate) struct Handshake {
    tls: Arc<rustls::ClientConfig>,
    limit: Duration,
}

impl Handshake {
    pub(crate) fn within(limit: Duration) -> Arc<Handshake> {
        // As ureq sets it up for itself; one for all, for its sessions.
        static TLS: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
        let tls = TLS.get_or_init(|| {
            // Out of favour for lack of post-quantum ciphers; ureq has it, too.
            #[allow(deprecated)]
            let ring = Arc::new(rustls::crypto::ring::default_provider());
            let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
            let config = rustls::ClientConfig::builder_with_provider(ring)
                .with_protocol_versions(&[&rustls::version::TLS12, &rustls::version::TLS13])
                .expect("ring has ciphers for both");
            Arc::new(config.with_root_certificates(roots).with_no_client_auth())
        });
        Arc::new(Handshake { tls: Arc::clone(tls), limit })
    }
}

impl ureq::TlsConnector for Handshake {
    fn connect(&self, name: &str, io: Box<dyn ureq::ReadWrite>) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        let whole = io.socket().and_then(|s| s.read_timeout().ok()).flatten();
        if let Some(socket) = io.socket() {
            let _ = socket.set_read_timeout(Some(whole.map_or(self.limit, |w| w.min(self.limit))));
        }
        let stream = self.tls.connect(name, io)?;
        if let Some(socket) = stream.socket() {
            let _ = socket.set_read_timeout(whole);
        }
        Ok(stream)
    }
}

/// A connection that is kept may have been closed by its server after so
/// long, and what is sent over it is lost (a report of 24 Dec 2026, in the
/// end sent by hand again). ureq asks once more by itself, but never sends a
/// body twice.
const STALE: Duration = Duration::from_secs(15);

pub struct Http {
    agent: ureq::Agent,
    /// Keeps no connection: for what has a body, where the last request to
    /// the host was long ago, and for what is sent anew.
    fresh: ureq::Agent,
    stale: Duration,
    /// When each host was last asked.
    asked: Mutex<HashMap<String, Instant>>,
    /// For what is read as it comes: no limit for the whole of it.
    long: ureq::Agent,
    user_agent: String,
    /// A connection that does not come is tried again until so long after
    /// the start; None: never.
    insist: Option<Duration>,
}

impl Http {
    pub fn new(user_agent: String) -> Http {
        // As the web app's authFetch: 20 s for the whole answer.
        Http::with(Duration::from_secs(20), CONNECT, true, user_agent)
    }

    /// `limit`: for a whole answer, whatever keeps it.
    pub fn within(limit: Duration, user_agent: String) -> Http {
        Http::with(limit, CONNECT.min(limit), false, user_agent)
    }

    fn with(limit: Duration, connect: Duration, insist: bool, user_agent: String) -> Http {
        let ordinary = |kept: usize| {
            ureq::AgentBuilder::new()
                .timeout_connect(connect)
                .tls_connector(Handshake::within(connect))
                .timeout(limit)
                .max_idle_connections_per_host(kept)
                .build()
        };
        let (agent, fresh) = (ordinary(4), ordinary(0));
        let long = ureq::AgentBuilder::new()
            .timeout_connect(connect * 2)
            .tls_connector(Handshake::within(connect * 2))
            .timeout_read(Duration::from_secs(15))
            .build();
        // Time for a second one after a first that hung.
        let insist = insist.then_some(connect * 8 / 5);
        Http { agent, fresh, stale: STALE, asked: Mutex::default(), long, user_agent, insist }
    }

    /// The agent for a request, by when its host was asked last.
    fn agent_for(&self, request: &Request) -> &ureq::Agent {
        let Ok(mut asked) = self.asked.lock() else { return &self.fresh };
        let last = asked.insert(host(&request.url).to_owned(), Instant::now());
        let kept = last.is_some_and(|at| at.elapsed() < self.stale);
        if request.body.is_some() && !kept { &self.fresh } else { &self.agent }
    }
}

impl Http {
    fn fetch(
        &self,
        agent: &ureq::Agent,
        request: &Request,
        limit: Option<Duration>,
    ) -> Result<(Response, Giver), NetError> {
        let started = Instant::now();
        let attempt = || {
            let mut call = agent.request(request.method, &request.url).set("User-Agent", &self.user_agent);
            if let Some(limit) = limit {
                call = call.timeout(limit);
            }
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
        // Once more, as long as nothing of the request was sent.
        for wait in [150, 400] {
            let until = match result.as_ref().err().map(|e| e.kind()) {
                // In its first half second the app may be told that a host
                // has no address (seen on the TV, 22 Dec 2026).
                Some(ureq::ErrorKind::Dns) => Duration::from_secs(2),
                Some(ureq::ErrorKind::ConnectionFailed) => {
                    self.insist.unwrap_or_default().min(limit.unwrap_or(Duration::MAX))
                }
                _ => break,
            };
            if started.elapsed() > until {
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
                } else if text.contains(NO_HANDSHAKE) {
                    NetError::Cut(first_line(&text))
                } else {
                    NetError::Connection(first_line(&text))
                });
            }
        };
        let status = response.status();
        let who = who(&response, &request.url);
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
        Ok((Response { status, body, elapsed: started.elapsed() }, who))
    }
}

impl Transport for Http {
    fn send(&self, request: &Request) -> Result<Response, NetError> {
        self.fetch(self.agent_for(request), request, None).map(|(response, _)| response)
    }

    fn send_anew(&self, request: &Request, limit: Duration) -> Result<Response, NetError> {
        self.fetch(&self.fresh, request, Some(limit)).map(|(response, _)| response)
    }

    fn ask(&self, url: &str, limit: Duration) -> Result<(Response, Giver), NetError> {
        let request = Request::get(url.to_owned());
        let (response, giver) = self.fetch(self.agent_for(&request), &request, Some(limit))?;
        Ok((response, Giver { said: format!("{}{}", giver.said, ways_to(url)), ..giver }))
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

pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

/// The name a host's owner has registered ("cdn.net" of "s7.eu.cdn.net"):
/// what a VPN's list of sites holds. An address of numbers stays as it is.
pub fn domain(host: &str) -> &str {
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    if host.split('.').all(|part| part.parse::<u8>().is_ok()) {
        return host;
    }
    let mut dots = host.rmatch_indices('.').map(|(at, _)| at);
    let (Some(last), second, third) = (dots.next(), dots.next(), dots.next()) else { return host };
    // "site.co.uk": the name before a short one.
    let short = second.is_some_and(|second| last - second <= 4 && host.len() - last <= 3);
    match (short, second, third) {
        (true, _, Some(at)) | (false, Some(at), _) => &host[at + 1..],
        _ => host,
    }
}

/// What ureq says when the server takes the connection and the encryption
/// does not begin: no answer to it in time, or the connection is dropped.
const NO_HANDSHAKE: &str = "tls connection init failed";

/// The kind of the server that answered, and whether over IPv4 or IPv6.
fn who(r: &ureq::Response, asked: &str) -> Giver {
    let plain = |c: &char| c.is_ascii_alphanumeric() || " ./-".contains(*c);
    let kind: String = r.header("Server").unwrap_or("no name").chars().filter(plain).take(24).collect();
    let way = if r.remote_addr().is_ipv4() { "IPv4" } else { "IPv6" };
    let host_now = host(r.get_url());
    let moved = if host_now == host(asked) { "" } else { " after a redirect" };
    Giver { said: format!("{kind}, {way}{moved}"), host: host_now.to_owned() }
}

/// How many addresses the server's name has, if IPv6 ones are among them:
/// the media server may take another way than the app.
fn ways_to(url: &str) -> String {
    use std::net::ToSocketAddrs;
    let host = host(url).rsplit('@').next().unwrap_or("");
    let found = if host.contains(':') { host.to_socket_addrs() } else { (host, 443).to_socket_addrs() };
    let Ok(found) = found else { return String::new() };
    let (v4, v6): (Vec<_>, Vec<_>) = found.partition(|a| a.is_ipv4());
    if v6.is_empty() { String::new() } else { format!(" of {} IPv4 and {} IPv6", v4.len(), v6.len()) }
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

    /// A server that does `with` to every connection, and their number.
    fn server(with: impl Fn(std::net::TcpStream) + Send + 'static) -> (u16, Arc<std::sync::atomic::AtomicU32>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let counted = Arc::clone(&count);
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                with(connection);
            }
        });
        (port, count)
    }

    fn tries(count: &std::sync::atomic::AtomicU32) -> u32 {
        count.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[test]
    fn a_handshake_that_hangs_is_given_up_and_tried_again() {
        let kept = std::sync::Mutex::new(Vec::new());
        let (port, count) = server(move |c| kept.lock().unwrap().push(c));
        let get = Request::get(format!("https://127.0.0.1:{port}/v1/items/77?q=x"));
        let short = Duration::from_millis(600);
        // The certificates are read once, which takes long under emulation.
        Handshake::within(short);
        let started = Instant::now();
        let error = Http::with(Duration::from_secs(20), short, true, "test".into()).send(&get).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        assert_eq!(tries(&count), 2);
        assert!(!error.to_string().contains("items/77"), "{error}");
        assert!(matches!(error, NetError::Cut(_)), "blocked, as it looks: {error:?}");
        // What is asked for in passing waits once.
        Http::with(Duration::from_secs(20), short, false, "test".into()).send(&get).unwrap_err();
        assert_eq!(tries(&count), 3);
    }

    #[test]
    fn a_connection_that_breaks_off_is_tried_again_but_nothing_is_sent_twice() {
        let (port, count) = server(drop);
        let http = Http::new("test".into());
        let error = http.send(&Request::get(format!("https://127.0.0.1:{port}/"))).unwrap_err();
        assert!(matches!(error, NetError::Cut(_)), "{error:?}");
        assert_eq!(tries(&count), 3, "the handshake: nothing was sent yet");
        // The server read the request, and may have done what it says.
        let (port, count) = server(|mut c| {
            let _ = c.read(&mut [0; 1024]);
        });
        http.send(&Request::post(format!("http://127.0.0.1:{port}/"), Body::Form("a=1".into()))).unwrap_err();
        assert_eq!(tries(&count), 1);
    }

    /// A server that has forgotten a connection and drops what comes over it.
    #[test]
    fn a_body_is_not_sent_over_a_connection_that_may_be_forgotten() {
        use std::io::Write;
        let (port, count) = server(|mut c| {
            std::thread::spawn(move || {
                let _ = c.read(&mut [0; 1024]);
                let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                let _ = c.read(&mut [0; 1024]);
            });
        });
        let mut http = Http::new("test".into());
        let url = format!("http://127.0.0.1:{port}/");
        let post = || Request::post(url.clone(), Body::Form("a=1".into()));
        assert!(http.send(&Request::get(url.clone())).unwrap().ok());
        // Soon after another request it is believed in: lost.
        assert!(matches!(http.send(&post()), Err(NetError::Connection(_))));
        assert!(http.send(&Request::get(url.clone())).unwrap().ok());
        http.stale = Duration::ZERO;
        assert!(http.send(&post()).unwrap().ok());
        assert_eq!(tries(&count), 3);
    }

    /// A kept connection that died without a word: what goes over it gets no
    /// answer, what goes over a new one does.
    #[test]
    fn what_is_sent_anew_does_not_go_over_a_kept_connection() {
        use std::io::Write;
        let (port, count) = server(|mut c| {
            std::thread::spawn(move || {
                let _ = c.read(&mut [0; 1024]);
                let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                // From now on it only listens.
                while c.read(&mut [0; 1024]).is_ok_and(|n| n > 0) {}
            });
        });
        let http = Http::with(Duration::from_secs(2), CONNECT, true, "test".into());
        let get = Request::get(format!("http://127.0.0.1:{port}/"));
        assert!(http.send(&get).unwrap().ok());
        assert!(http.send_anew(&get, Duration::from_secs(5)).unwrap().ok());
        assert_eq!(tries(&count), 2);
        assert_eq!(http.send(&get), Err(NetError::Timeout), "over the kept one");
        assert_eq!(tries(&count), 2);
    }

    #[test]
    fn who_answers_is_told_without_the_address() {
        let (port, _) = server(|mut c| {
            use std::io::Write;
            let _ = c.read(&mut [0; 1024]);
            let _ = c.write_all(
                b"HTTP/1.1 403 Forbidden\r\nServer: nginx/1.24 (https://x.y)\r\nContent-Length: 2\r\n\r\nno",
            );
        });
        let url = format!("http://127.0.0.1:{port}/secret/9.m3u8");
        let (r, who) = Http::new("test".into()).ask(&url, Duration::from_secs(5)).unwrap();
        assert_eq!((r.status, r.body.as_slice()), (403, &b"no"[..]));
        assert_eq!(who, Giver { said: "nginx/1.24 https//x.y, IPv4".into(), host: format!("127.0.0.1:{port}") });
        assert_eq!(host("https://a.b:8/c?d"), "a.b:8");
        for (host, name) in [
            ("s7.eu.cdn.net:443", "cdn.net"),
            ("cdn.net", "cdn.net"),
            ("a.site.co.uk", "site.co.uk"),
            ("203.0.113.7:80", "203.0.113.7"),
            ("me:pass@s.cdn.net", "cdn.net"),
            ("localhost", "localhost"),
            ("", ""),
        ] {
            assert_eq!(domain(host), name, "{host}");
        }
    }

    /// The handshake with its own limit and the certificates inside, with
    /// servers of different authorities.
    #[test]
    #[ignore = "needs the internet"]
    fn real_servers_are_reached() {
        let http = Http::new("KPuppy-checks (https://github.com/darkpal/KPuppy)".into());
        for url in ["https://github.com/robots.txt", "https://www.wikipedia.org/robots.txt"] {
            let ask = || http.ask(url, Duration::from_secs(10));
            let mut answer = ask();
            for _ in 0..2 {
                if answer.is_err() {
                    std::thread::sleep(Duration::from_secs(5));
                    answer = ask();
                }
            }
            let (r, who) = answer.unwrap();
            assert!(r.ok() && !r.body.is_empty(), "{url}: {}", r.status);
            println!("{url}: {} after {:?}, {}", r.status, r.elapsed, who.said);
            // The connection is kept for the next one.
            let again = http.send(&Request::get(url.into())).unwrap();
            println!("again after {:?}", again.elapsed);
            let (status, ..) = http.open(url).unwrap();
            assert_eq!(status, 200);
        }
    }

    #[test]
    fn form_encoding() {
        assert_eq!(encode("abc-_.~"), "abc-_.~");
        assert_eq!(encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }
}
