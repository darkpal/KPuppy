//! Requests to KinoPub on worker threads, with the web app's cache
//! (src/api/cache.ts): answers are kept 5 minutes, parallel askers of the
//! same thing share one request, and an answer that arrives after its
//! cache entry was invalidated is delivered but not cached.
//!
//! The render thread calls `request` and, once a frame, `poll`; nothing
//! here blocks it. Workers log each request with `net::sanitize_url`.
//!
//! What a film's start waits for is asked for twice if need be: see `Twice`.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::details::{self, Device, Folder, MediaLinks, Watching};
use crate::kinopub::{self, Country, DeviceCode, Genre, Item, Page, Poll, Query, Standing, User};
use crate::lists;
use crate::live;
use crate::net::{NetError, Request, Response, Transport, sanitize_path};
use crate::session::{AuthError, Session};
use crate::subtitles::{self, Cue};

/// Who asked: answers are handed back with it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ticket {
    DeviceCode,
    Poll,
    Notify,
    User,
    /// A home row's page.
    Row {
        row: usize,
        page: u32,
    },
    /// Ratings and quality for a "Continue watching" card.
    Meta {
        id: u64,
    },
    /// A grid page; `version` changes with the filters, so pages of old
    /// filters are recognised and dropped.
    Grid {
        section: usize,
        page: u32,
        version: u64,
    },
    Genres,
    Countries,
    /// A title's details: the card, its seasons, the player.
    Details {
        id: u64,
    },
    /// Files and subtitles of a video or episode.
    MediaLinks {
        media_id: String,
    },
    /// What a stream's server says to the app itself. Looks have numbers: on
    /// a poor network an old one comes back after a newer has begun.
    Look(u32),
    /// What a stream that the TV does not play is made of.
    Inside,
    /// The player sets the device to another server.
    Server,
    /// How the account stands.
    Standing,
    Similar {
        id: u64,
    },
    /// The series in "I'm watching", to tell whether one is there.
    WatchingSerials,
    ToggleWatchlist {
        id: u64,
    },
    Folders,
    ItemFolders {
        id: u64,
    },
    Bookmark {
        item: u64,
        folder: u64,
        add: bool,
    },
    /// Where a video or episode stopped, before playing it.
    Progress {
        id: u64,
    },
    Device,
    DeviceSettings,
    MarkTime,
    ToggleWatched {
        id: u64,
        season: Option<u32>,
        video: Option<u32>,
    },
    Subtitles {
        url: String,
    },
    /// A card's details fetched ahead, while the focus rests on it.
    Preload {
        id: u64,
    },
    /// The device's details, to give it the web app's settings once.
    DeviceDefaults,
    /// What a live channel is made of, and whether it is there yet.
    Live,
    // Stage 5's screens.
    History {
        page: u32,
    },
    ClearHistory {
        id: u64,
    },
    BookmarkItems {
        folder: u64,
        page: u32,
    },
    CreateFolder,
    RemoveFolder {
        folder: u64,
    },
    Collections {
        page: u32,
    },
    CollectionItems {
        id: u64,
    },
    Types,
    /// A search; `seq` tells an old answer from the latest.
    Search {
        seq: u64,
    },
    Tv,
    /// «I'm watching» page's list, and the card fields of its titles.
    WatchingPage,
    PageMeta {
        id: u64,
    },
    /// The settings page's own copy of the device's settings.
    SettingsDevice,
    /// The device's settings, to work out the recommended ones from.
    SettingsRecommend,
    /// A setting changed on the settings page, or the recommended ones.
    SettingsSave {
        recommended: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    DeviceCode,
    Poll(String),
    /// Registers the device, with its hardware line.
    Notify(String),
    Items(Query),
    /// /v1/items/fresh and the like.
    Shortcut {
        path: &'static str,
        kind: Option<&'static str>,
        page: u32,
        perpage: u32,
    },
    /// Both "I'm watching" lists, movies then series (getWatching).
    Watching,
    Meta(u64),
    Genres,
    Countries,
    User,
    Details(u64),
    MediaLinks(String),
    /// The same asked for anew, whatever is cached: its addresses are no
    /// good any more.
    FreshLinks(String),
    /// Whether a stream's servers give the app what they do not give the
    /// media server (src/live.rs).
    Look(String, Duration),
    /// What a stream is made of, for the journal (src/live.rs).
    Inside(String),
    /// How the account stands, when a stream is refused.
    Standing,
    Similar(u64),
    WatchingSerials,
    ToggleWatchlist(u64),
    Folders,
    ItemFolders(u64),
    Bookmark {
        item: u64,
        folder: u64,
        add: bool,
    },
    Progress {
        id: u64,
        video: Option<u32>,
        season: Option<u32>,
    },
    Device,
    /// New settings for the device (JSON), by its id.
    DeviceSettings(u64, String),
    MarkTime {
        id: u64,
        time: u32,
        video: Option<u32>,
        season: Option<u32>,
    },
    ToggleWatched {
        id: u64,
        video: Option<u32>,
        season: Option<u32>,
    },
    /// A subtitle file, read into cues.
    Subtitles(String),
    History {
        page: u32,
    },
    ClearHistory(u64),
    BookmarkItems {
        folder: u64,
        page: u32,
    },
    CreateFolder(String),
    RemoveFolder(u64),
    Collections {
        page: u32,
    },
    CollectionItems(u64),
    Types,
    Search {
        q: String,
        field: Option<&'static str>,
        kind: Option<String>,
    },
    Tv,
    /// A live channel's stream (src/live.rs): on a thread of its own, for
    /// some channels take long to answer.
    Live(String),
}

/// What the cache keys of collections' titles begin with.
const COLLECTION: &str = "collection:";

/// The cache key of a title's details (the web app's `item:nolinks:<id>`).
pub fn details_key(id: u64) -> String {
    format!("item:nolinks:{id}")
}

impl Call {
    /// Cached and shared under this key; None: never cached.
    fn key(&self) -> Option<String> {
        match self {
            Call::Items(q) => Some(q.cache_key()),
            Call::Shortcut { path, kind, page, perpage } => {
                Some(format!("items:{path}:{}:{page}:{perpage}", kind.unwrap_or("")))
            }
            Call::Watching => Some("watching_base_v2".into()),
            // The card fields come from the title's details: a card whose
            // ratings were filled opens at once.
            Call::Meta(id) => Some(details_key(*id)),
            Call::Genres => Some("genres".into()),
            Call::Countries => Some("countries".into()),
            Call::Details(id) => Some(details_key(*id)),
            Call::MediaLinks(mid) => Some(format!("media-links:{mid}")),
            Call::Similar(id) => Some(format!("similar:{id}")),
            Call::WatchingSerials => Some("watching_serials".into()),
            Call::Folders => Some("bookmarks".into()),
            Call::Device => Some("device:info".into()),
            Call::Subtitles(url) => Some(format!("subtitles:{url}")),
            Call::History { page } => Some(format!("history:{page}")),
            Call::BookmarkItems { folder, page } => Some(format!("bookmarks:{folder}:{page}")),
            Call::Collections { page } => Some(format!("collections:{page}")),
            Call::CollectionItems(id) => Some(format!("{COLLECTION}{id}")),
            Call::Types => Some("types".into()),
            Call::Search { q, field, kind } => {
                Some(format!("search:{q}:{}:{}", field.unwrap_or(""), kind.as_deref().unwrap_or("")))
            }
            Call::Tv => Some("tv".into()),
            Call::ClearHistory(_) | Call::CreateFolder(_) | Call::RemoveFolder(_) | Call::Live(_) => None,
            Call::FreshLinks(_) | Call::Look(..) | Call::Inside(_) | Call::Standing => None,
            Call::DeviceCode
            | Call::Poll(_)
            | Call::Notify(_)
            | Call::User
            | Call::ToggleWatchlist(_)
            | Call::ItemFolders(_)
            | Call::Bookmark { .. }
            | Call::Progress { .. }
            | Call::DeviceSettings(..)
            | Call::MarkTime { .. }
            | Call::ToggleWatched { .. } => None,
        }
    }

    /// What the start of a film waits for, by name. Only what may be asked
    /// for twice: some of KinoPub's GETs change things.
    fn for_a_start(&self) -> Option<&'static str> {
        match self {
            Call::MediaLinks(_) => Some("the video's addresses"),
            Call::Progress { .. } => Some("the place on the server"),
            _ => None,
        }
    }

    /// Lower runs first: card details wait behind rows and pages.
    fn priority(&self) -> u8 {
        match self {
            Call::Meta(_) => 2,
            Call::Genres | Call::Countries | Call::Notify(_) | Call::Similar(_) | Call::DeviceSettings(..) => 1,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    DeviceCode(DeviceCode),
    Poll(Poll),
    Done,
    Page(Page),
    Items(Vec<Item>),
    Genres(Vec<Genre>),
    Countries(Vec<Country>),
    User(User),
    Details(Box<details::Details>),
    MediaLinks(MediaLinks),
    Folders(Vec<Folder>),
    /// Where a video stopped; None when the server does not say.
    Progress(Option<Watching>),
    Device(Device),
    Cues(Vec<Cue>),
    History(lists::HistoryPage),
    Collections(lists::CollectionsPage),
    Types(Vec<lists::ContentType>),
    Channels(Vec<lists::Channel>),
    /// A bookmark folder just made.
    Folder(Folder),
    Live(live::Found),
    /// How a stream met the app itself.
    Look(live::Seen),
    Standing(Standing),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// No session, or the server ended it: the login screen.
    LoggedOut,
    /// No answer from the server (no network, timeout).
    Offline(String),
    Http(u16),
    /// An answer that could not be read.
    Bad(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::LoggedOut => f.write_str("logged out"),
            Failure::Offline(e) => write!(f, "offline ({e})"),
            Failure::Http(s) => write!(f, "HTTP {s}"),
            Failure::Bad(e) => write!(f, "bad answer ({e})"),
        }
    }
}

pub type Answer = Result<Arc<Data>, Failure>;

const TTL: Duration = Duration::from_secs(5 * 60);
/// Titles of collections kept at a time: one can have 800 of them, and the
/// pages leaf through dozens.
const COLLECTION_TITLES: usize = 2000;

/// An answer takes a fifth of a second; one that has not come in this long
/// is asked for a second time. On a viewer's TV (30 Dec 2026) two of the four
/// requests of a card, the film's addresses among them, got no answer for
/// 20 s, and the other two came as ever.
const SECOND_AFTER: Duration = Duration::from_secs(3);
/// The second has so long: both are given up at about the same time.
const SECOND_WITHIN: Duration = Duration::from_secs(17);

/// A request that is sent a second time, over a connection of its own, if the
/// first is lost or gets no answer for a while. The first answer counts.
struct Twice {
    call: Call,
    what: &'static str,
    since: Instant,
    /// So many of the two are under way.
    out: u8,
    /// The second one was sent.
    again: bool,
}

/// Sends over connections of their own.
struct Anew<'a>(&'a dyn Transport);

impl Transport for Anew<'_> {
    fn send(&self, request: &Request) -> Result<Response, NetError> {
        self.0.send_anew(request, SECOND_WITHIN)
    }
}

struct Job {
    id: u64,
    call: Call,
}

struct Finished {
    id: u64,
    answer: Answer,
    log: Vec<String>,
}

struct Queue {
    jobs: VecDeque<Job>,
    stop: bool,
}

pub struct Api {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    finished: mpsc::Receiver<Finished>,
    done: mpsc::Sender<Finished>,
    workers: Vec<JoinHandle<()>>,
    transport: Arc<dyn Transport>,
    base: String,
    relay: Arc<live::Relay>,
    /// Which live channel is wanted: a look at another one stops.
    live: Arc<AtomicU64>,
    live_job: Option<u64>,
    /// Job id → its cache key and who waits for it.
    waiting: HashMap<u64, (Option<String>, Vec<Ticket>)>,
    /// Those of them that may be sent twice.
    twice: HashMap<u64, Twice>,
    second_after: Duration,
    /// Cache key → the job fetching it.
    inflight: HashMap<String, u64>,
    cache: HashMap<String, (Instant, Arc<Data>)>,
    /// Cache hits, handed out at the next poll.
    ready: Vec<(Ticket, Answer)>,
    next_id: u64,
    pub session: Arc<Session>,
    /// Sanitized request lines for the journal.
    pub log: Vec<String>,
    /// A request found the session ended.
    pub logged_out: bool,
    stopped: Arc<AtomicBool>,
}

impl Api {
    pub fn new(transport: Arc<dyn Transport>, session: Arc<Session>, base: String, workers: usize) -> Api {
        let queue = Arc::new((Mutex::new(Queue { jobs: VecDeque::new(), stop: false }), Condvar::new()));
        let (tx, finished) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let (done, relay) = (tx.clone(), Arc::new(live::Relay::new(Arc::clone(&transport))));
        let of_live = Arc::clone(&transport);
        let workers = (0..workers.max(1))
            .filter_map(|i| {
                let (queue, tx, transport, session, base) =
                    (Arc::clone(&queue), tx.clone(), Arc::clone(&transport), Arc::clone(&session), base.clone());
                std::thread::Builder::new()
                    .name(format!("kpuppy-api-{i}"))
                    .spawn(move || worker(&queue, &tx, transport.as_ref(), &session, &base))
                    .ok()
            })
            .collect();
        Api {
            queue,
            finished,
            done,
            workers,
            transport: of_live,
            base,
            relay,
            live: Arc::default(),
            live_job: None,
            waiting: HashMap::new(),
            twice: HashMap::new(),
            second_after: SECOND_AFTER,
            inflight: HashMap::new(),
            cache: HashMap::new(),
            ready: Vec::new(),
            next_id: 1,
            session,
            log: Vec::new(),
            logged_out: false,
            stopped,
        }
    }

    /// Asks for `call` on behalf of `ticket`: from the cache at the next
    /// poll, by joining a request already under way, or by a new one.
    pub fn request(&mut self, call: Call, ticket: Ticket) {
        let call = match call {
            Call::FreshLinks(media_id) => {
                let call = Call::MediaLinks(media_id);
                if let Some(key) = call.key() {
                    self.invalidate_key(&key);
                }
                call
            }
            call => call,
        };
        let key = call.key();
        if let Some(key) = &key {
            if let Some((at, data)) = self.cache.get(key) {
                if at.elapsed() < TTL {
                    self.ready.push((ticket, Ok(Arc::clone(data))));
                    return;
                }
                self.cache.remove(key);
            }
            if let Some(id) = self.inflight.get(key)
                && let Some((_, tickets)) = self.waiting.get_mut(id)
            {
                tickets.push(ticket);
                return;
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        if let Some(key) = &key {
            self.inflight.insert(key.clone(), id);
        }
        self.waiting.insert(id, (key, vec![ticket]));
        if let Call::Live(url) = call {
            self.look_at_live(id, url);
            return;
        }
        if let Call::Look(url, limit) = call {
            self.look_at_stream(id, url, limit);
            return;
        }
        if let Call::Inside(url) = call {
            self.look_inside(id, url);
            return;
        }
        if let Some(what) = call.for_a_start() {
            self.twice.insert(id, Twice { call: call.clone(), what, since: Instant::now(), out: 1, again: false });
        }
        let (lock, wake) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            let priority = call.priority();
            let at = q.jobs.iter().position(|j| j.call.priority() > priority).unwrap_or(q.jobs.len());
            q.jobs.insert(at, Job { id, call });
            wake.notify_one();
        }
    }

    /// What has had no answer for a while is sent a second time.
    fn mind_what_hangs(&mut self) {
        let late = |t: &Twice| !t.again && t.since.elapsed() >= self.second_after;
        let late: Vec<u64> = self.twice.iter().filter(|(_, t)| late(t)).map(|(id, _)| *id).collect();
        for id in late {
            self.send_second(id);
        }
    }

    /// On a thread of its own: the workers may all wait for what hangs.
    fn send_second(&mut self, id: u64) {
        let Some(t) = self.twice.get_mut(&id) else { return };
        t.again = true;
        let (call, base, done) = (t.call.clone(), self.base.clone(), self.done.clone());
        let (transport, session) = (Arc::clone(&self.transport), Arc::clone(&self.session));
        let ask = move || {
            crate::images::lower_thread_priority();
            let mut log = Vec::new();
            let answer = run(&call, &Anew(transport.as_ref()), &session, &base, &mut log);
            let _ = done.send(Finished { id, answer, log });
        };
        if std::thread::Builder::new().name("kpuppy-second".into()).spawn(ask).is_ok() {
            t.out += 1;
            self.log.push(format!("no answer yet: {}, asked for once more over a new connection", t.what));
        }
    }

    /// One of two requests is lost, and the other may still bring the answer.
    fn other_may_come(&mut self, done: &Finished) -> bool {
        let Some(t) = self.twice.get_mut(&done.id) else { return false };
        t.out -= 1;
        let (lost, again) = (matches!(done.answer, Err(Failure::Offline(_))), t.again);
        if lost && !again {
            self.send_second(done.id);
        }
        let waits = lost && self.twice.get(&done.id).is_some_and(|t| t.out > 0);
        if !waits {
            self.twice.remove(&done.id);
        }
        waits
    }

    /// Asks a live channel what it is; the one asked before it is let go.
    fn look_at_live(&mut self, id: u64, url: String) {
        let turn = self.live.fetch_add(1, Ordering::SeqCst) + 1;
        self.live_job = Some(id);
        let (transport, relay, live) = (Arc::clone(&self.transport), Arc::clone(&self.relay), Arc::clone(&self.live));
        let done = self.done.clone();
        let look = move || {
            crate::images::lower_thread_priority();
            let on = || live.load(Ordering::SeqCst) == turn;
            let (found, said) = live::look(transport.as_ref(), &relay, &url, &on);
            let log = vec![format!("live channel: {said}")];
            let _ = done.send(Finished { id, answer: Ok(Arc::new(Data::Live(found))), log });
        };
        let _ = std::thread::Builder::new().name("kpuppy-look".into()).spawn(look);
    }

    /// Asks a stream's server on a thread of its own: it may take long.
    fn look_at_stream(&self, id: u64, url: String, limit: Duration) {
        let (transport, done) = (Arc::clone(&self.transport), self.done.clone());
        let look = move || {
            crate::images::lower_thread_priority();
            let (seen, said) = live::walk(transport.as_ref(), &url, limit);
            let log = vec![format!("the stream's servers answer the app itself: {said}")];
            let _ = done.send(Finished { id, answer: Ok(Arc::new(Data::Look(seen))), log });
        };
        let _ = std::thread::Builder::new().name("kpuppy-look".into()).spawn(look);
    }

    /// Reads the head of a stream that the TV does not play, likewise.
    fn look_inside(&self, id: u64, url: String) {
        let (transport, done) = (Arc::clone(&self.transport), self.done.clone());
        let look = move || {
            crate::images::lower_thread_priority();
            let log = vec![format!("inside the stream: {}", live::inside(transport.as_ref(), &url))];
            let _ = done.send(Finished { id, answer: Ok(Arc::new(Data::Done)), log });
        };
        let _ = std::thread::Builder::new().name("kpuppy-look".into()).spawn(look);
    }

    /// The last request found that the connection to KinoPub is cut before
    /// it begins: a provider blocks it, as it looks.
    pub fn blocked(&self) -> bool {
        self.session.blocked()
    }

    /// A look at a stream or at its servers is under way.
    pub fn looking(&self) -> bool {
        let look = |t: &Ticket| matches!(t, Ticket::Look(_) | Ticket::Inside);
        self.waiting.values().any(|(_, tickets)| tickets.iter().any(look))
    }

    /// Nobody waits for a live channel any more.
    pub fn leave_live(&mut self) {
        self.live.fetch_add(1, Ordering::SeqCst);
        self.live_job = None;
    }

    /// Answers that arrived since the last poll.
    pub fn poll(&mut self) -> Vec<(Ticket, Answer)> {
        self.mind_what_hangs();
        let mut out = std::mem::take(&mut self.ready);
        while let Ok(mut done) = self.finished.try_recv() {
            self.log.append(&mut done.log);
            if done.answer == Err(Failure::LoggedOut) {
                self.logged_out = true;
            }
            if self.other_may_come(&done) {
                continue;
            }
            let Some((key, tickets)) = self.waiting.remove(&done.id) else { continue };
            if tickets == [Ticket::Live] && self.live_job != Some(done.id) {
                continue;
            }
            if let Some(key) = key {
                // Only the request the cache still expects may write it.
                if self.inflight.get(&key) == Some(&done.id) {
                    self.inflight.remove(&key);
                    if let Ok(data) = &done.answer {
                        let collection = key.starts_with(COLLECTION);
                        self.cache.insert(key, (Instant::now(), Arc::clone(data)));
                        if collection {
                            self.trim_collections();
                        }
                    }
                }
            }
            let setting =
                |t: &Ticket| matches!(t, Ticket::Server | Ticket::DeviceSettings | Ticket::SettingsSave { .. });
            if done.answer.is_ok() && tickets.iter().any(setting) {
                // Addresses are made for the server and the types it had.
                self.invalidate("device:info");
                self.invalidate("media-links:");
            }
            for ticket in tickets {
                out.push((ticket, done.answer.clone()));
            }
        }
        out
    }

    /// Lets the collections read longest ago go, but never the latest.
    fn trim_collections(&mut self) {
        let size = |data: &Data| if let Data::Items(items) = data { items.len() } else { 0 };
        loop {
            let kept = || self.cache.iter().filter(|(k, _)| k.starts_with(COLLECTION));
            if kept().count() < 2 || kept().map(|(_, (_, data))| size(data)).sum::<usize>() <= COLLECTION_TITLES {
                return;
            }
            let oldest = kept().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone());
            let Some(oldest) = oldest else { return };
            self.cache.remove(&oldest);
        }
    }

    /// Drops cached answers whose key contains `pattern` (all with ""), and
    /// stops requests under way from caching theirs: bookmarks and progress
    /// change what lists show.
    pub fn invalidate(&mut self, pattern: &str) {
        self.cache.retain(|k, _| !k.contains(pattern));
        self.inflight.retain(|k, _| !k.contains(pattern));
    }

    /// The same for one key exactly (`item:nolinks:7` and not
    /// `item:nolinks:70`).
    pub fn invalidate_key(&mut self, key: &str) {
        self.cache.remove(key);
        self.inflight.remove(key);
    }

    /// Whether an answer for `call` is cached and fresh.
    pub fn cached(&self, call: &Call) -> bool {
        call.key().and_then(|k| self.cache.get(&k)).is_some_and(|(at, _)| at.elapsed() < TTL)
    }

    /// Forgets queued requests nobody waits for any more.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn cancel_queued(&mut self, keep: impl Fn(&Ticket) -> bool) {
        let (lock, _) = &*self.queue;
        let Ok(mut q) = lock.lock() else { return };
        let waiting = &mut self.waiting;
        let inflight = &mut self.inflight;
        q.jobs.retain(|job| {
            let Some((key, tickets)) = waiting.get_mut(&job.id) else { return false };
            tickets.retain(|t| keep(t));
            if tickets.is_empty() {
                if let Some(key) = key {
                    inflight.remove(key);
                }
                waiting.remove(&job.id);
                false
            } else {
                true
            }
        });
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn busy(&self) -> usize {
        self.waiting.len()
    }

    pub fn shutdown(&mut self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.leave_live();
        let (lock, wake) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            q.stop = true;
            q.jobs.clear();
        }
        wake.notify_all();
        // Workers may be inside a request with a 20 s timeout: they are
        // not joined, so leaving the app never waits for the network.
        self.workers.clear();
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker(
    queue: &(Mutex<Queue>, Condvar),
    done: &mpsc::Sender<Finished>,
    transport: &dyn Transport,
    session: &Session,
    base: &str,
) {
    // Reading a long answer must not take time from the drawing.
    crate::images::lower_thread_priority();
    loop {
        let job = {
            let (lock, wake) = queue;
            let Ok(mut q) = lock.lock() else { return };
            loop {
                if q.stop {
                    return;
                }
                if let Some(job) = q.jobs.pop_front() {
                    break job;
                }
                q = match wake.wait(q) {
                    Ok(q) => q,
                    Err(_) => return,
                };
            }
        };
        let mut log = Vec::new();
        let answer = run(&job.call, transport, session, base, &mut log);
        if done.send(Finished { id: job.id, answer, log }).is_err() {
            return;
        }
    }
}

/// Sends one request, authorised when `auth`, and logs it.
fn send(
    request: Request,
    auth: bool,
    transport: &dyn Transport,
    session: &Session,
    base: &str,
    log: &mut Vec<String>,
) -> Result<Response, Failure> {
    let mut request = request;
    let web = if auth { session.web.lock().unwrap().clone() } else { None };
    if auth && web.is_none() {
        match session.access(transport, base) {
            Ok(token) => request.bearer = Some(token),
            Err(AuthError::LoggedOut | AuthError::Refused) => {
                log.push(format!("{} {} → not logged in", request.method, sanitize_path(&request.url)));
                return Err(Failure::LoggedOut);
            }
            Err(AuthError::Offline(e)) => {
                log.push(format!("token refresh failed: {e}"));
                return Err(Failure::Offline(e));
            }
        }
    }
    let line = format!("{} {}", request.method, sanitize_path(&request.url));
    let answer = if let Some(web) = web { web.send(&request) } else { transport.send(&request) };
    session.met(&answer);
    match answer {
        Ok(r) => {
            log.push(format!(
                "{line} → {} ({} ms, {} KB)",
                r.status,
                r.elapsed.as_millis(),
                r.body.len().div_ceil(1024)
            ));
            if auth && r.status == 401 {
                session.rejected();
                return Err(Failure::LoggedOut);
            }
            Ok(r)
        }
        Err(e) => {
            log.push(format!("{line} → {e}"));
            Err(Failure::Offline(e.to_string()))
        }
    }
}

fn ok(r: Response) -> Result<Response, Failure> {
    if r.ok() { Ok(r) } else { Err(Failure::Http(r.status)) }
}

fn run(call: &Call, transport: &dyn Transport, session: &Session, base: &str, log: &mut Vec<String>) -> Answer {
    let bad = |e: String| Failure::Bad(e);
    let data = match call {
        Call::DeviceCode => {
            let r = ok(send(kinopub::device_code_request(base), false, transport, session, base, log)?)?;
            Data::DeviceCode(kinopub::parse_device_code(&r.body).map_err(bad)?)
        }
        Call::Poll(code) => {
            let r = send(kinopub::poll_request(base, code), false, transport, session, base, log)?;
            Data::Poll(
                kinopub::parse_poll(r.status, &r.body)
                    .map_err(|e| if r.ok() { Failure::Bad(e) } else { Failure::Http(r.status) })?,
            )
        }
        Call::Notify(hardware) => {
            ok(send(kinopub::notify_request(base, hardware), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::Items(query) => {
            let r = ok(send(kinopub::items_request(base, query), true, transport, session, base, log)?)?;
            let page = query.page.unwrap_or(0);
            Data::Page(kinopub::parse_page(&r.body, page, query.perpage.unwrap_or(0)).map_err(bad)?)
        }
        Call::Shortcut { path, kind, page, perpage } => {
            let request = kinopub::shortcut_request(base, path, *kind, *page, *perpage);
            let r = ok(send(request, true, transport, session, base, log)?)?;
            Data::Page(kinopub::parse_page(&r.body, *page, *perpage).map_err(bad)?)
        }
        Call::Watching => {
            // As getWatching: a failed list counts as empty, unless the
            // session is gone or there is no network at all.
            let mut items = Vec::new();
            for serials in [false, true] {
                let r = send(kinopub::watching_request(base, serials), true, transport, session, base, log)?;
                if r.ok() {
                    items.extend(kinopub::parse_watching(&r.body));
                    // Which fields the lists carry (names only): whether a
                    // watched bar for movies is possible (proposal 6).
                    if let Some(fields) = kinopub::first_item_fields(&r.body) {
                        let list = if serials { "serials" } else { "movies" };
                        log.push(format!("watching/{list} item fields: {fields}"));
                    }
                }
            }
            Data::Items(items)
        }
        Call::Meta(id) | Call::Details(id) => {
            let r = ok(send(kinopub::item_request(base, *id), true, transport, session, base, log)?)?;
            Data::Details(Box::new(details::parse_details(&r.body).map_err(bad)?))
        }
        Call::Genres => {
            let r = ok(send(kinopub::genres_request(base), true, transport, session, base, log)?)?;
            Data::Genres(kinopub::parse_genres(&r.body).map_err(bad)?)
        }
        Call::Countries => {
            let r = ok(send(kinopub::countries_request(base), true, transport, session, base, log)?)?;
            Data::Countries(kinopub::parse_countries(&r.body).map_err(bad)?)
        }
        Call::User => {
            let r = ok(send(kinopub::user_request(base), true, transport, session, base, log)?)?;
            Data::User(kinopub::parse_user(&r.body).map_err(bad)?)
        }
        Call::MediaLinks(mid) => {
            let r = ok(send(details::media_links_request(base, mid), true, transport, session, base, log)?)?;
            Data::MediaLinks(details::parse_media_links(&r.body).map_err(bad)?)
        }
        Call::Similar(id) => {
            let r = ok(send(details::similar_request(base, *id), true, transport, session, base, log)?)?;
            Data::Items(details::parse_items(&r.body).map_err(bad)?)
        }
        Call::WatchingSerials => {
            let r = ok(send(kinopub::watching_request(base, true), true, transport, session, base, log)?)?;
            Data::Items(kinopub::parse_watching(&r.body))
        }
        Call::ToggleWatchlist(id) => {
            ok(send(details::toggle_watchlist_request(base, *id), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::Folders => {
            let r = ok(send(details::folders_request(base), true, transport, session, base, log)?)?;
            Data::Folders(details::parse_folders(&r.body).map_err(bad)?)
        }
        Call::ItemFolders(id) => {
            let r = ok(send(details::item_folders_request(base, *id), true, transport, session, base, log)?)?;
            Data::Folders(details::parse_folders(&r.body).map_err(bad)?)
        }
        Call::Bookmark { item, folder, add } => {
            ok(send(details::bookmark_request(base, *item, *folder, *add), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::Progress { id, video, season } => {
            // As getWatchingProgress: a failed answer means "unknown".
            let r = send(details::progress_request(base, *id, *video, *season), true, transport, session, base, log)?;
            Data::Progress(if r.ok() { details::parse_progress(&r.body, *video, *season) } else { None })
        }
        Call::Device => {
            let r = ok(send(details::device_request(base), true, transport, session, base, log)?)?;
            Data::Device(details::parse_device(&r.body).map_err(bad)?)
        }
        Call::DeviceSettings(id, json) => {
            let settings: serde_json::Value = serde_json::from_str(json).map_err(|e| Failure::Bad(e.to_string()))?;
            let request = details::device_settings_request(base, *id, &settings);
            ok(send(request, true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::MarkTime { id, time, video, season } => {
            let request = details::marktime_request(base, *id, *time, *video, *season);
            ok(send(request, true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::ToggleWatched { id, video, season } => {
            // As toggleWatched: the answer is not checked.
            send(details::toggle_watched_request(base, *id, *video, *season), true, transport, session, base, log)?;
            Data::Done
        }
        Call::Subtitles(url) => {
            // A file on KinoPub's servers: no token goes with it.
            let r = ok(send(crate::net::Request::get(url.clone()), false, transport, session, base, log)?)?;
            Data::Cues(subtitles::parse(&r.body))
        }
        Call::History { page } => {
            let r = ok(send(lists::history_request(base, *page, 50), true, transport, session, base, log)?)?;
            Data::History(lists::parse_history(&r.body).map_err(bad)?)
        }
        Call::ClearHistory(id) => {
            ok(send(lists::clear_history_request(base, *id), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::BookmarkItems { folder, page } => {
            let r = ok(send(
                lists::bookmark_items_request(base, *folder, *page, 50),
                true,
                transport,
                session,
                base,
                log,
            )?)?;
            Data::Page(lists::parse_bookmark_items(&r.body, *page, 50).map_err(bad)?)
        }
        Call::CreateFolder(title) => {
            let r = ok(send(lists::create_folder_request(base, title), true, transport, session, base, log)?)?;
            Data::Folder(lists::parse_created_folder(&r.body, title).map_err(bad)?)
        }
        Call::RemoveFolder(folder) => {
            ok(send(lists::remove_folder_request(base, *folder), true, transport, session, base, log)?)?;
            Data::Done
        }
        Call::Collections { page } => {
            let r = ok(send(lists::collections_request(base, *page, 40), true, transport, session, base, log)?)?;
            Data::Collections(lists::parse_collections(&r.body).map_err(bad)?)
        }
        Call::CollectionItems(id) => {
            let r = ok(send(lists::collection_items_request(base, *id), true, transport, session, base, log)?)?;
            Data::Items(details::parse_items(&r.body).map_err(bad)?)
        }
        Call::Types => {
            let r = ok(send(lists::types_request(base), true, transport, session, base, log)?)?;
            Data::Types(lists::parse_types(&r.body).map_err(bad)?)
        }
        Call::Search { q, field, kind } => {
            let request = lists::search_request(base, q, *field, kind.as_deref(), 48);
            let r = ok(send(request, true, transport, session, base, log)?)?;
            Data::Items(details::parse_items(&r.body).map_err(bad)?)
        }
        // Never queued (Api::request).
        Call::Live(_) | Call::Look(..) | Call::Inside(_) | Call::FreshLinks(_) => Data::Done,
        Call::Standing => {
            let mut ask = |request| ok(send(request, true, transport, session, base, log)?);
            let active = kinopub::parse_active(&ask(kinopub::user_request(base))?.body);
            // Less than the subscription, which may tell all.
            let bound = ask(kinopub::devices_request(base)).ok().and_then(|r| kinopub::parse_devices(&r.body));
            let says = |known: Option<bool>| known.map_or("not told", |yes| if yes { "active" } else { "ended" });
            let (devices, browsers) = bound.unzip();
            let number = |n: Option<usize>| n.map_or("—".to_owned(), |n| n.to_string());
            let line = format!("devices {}, browsers {}", number(devices), number(browsers));
            log.push(format!("the account: subscription {}, {line}", says(active)));
            Data::Standing(Standing { active, devices })
        }
        Call::Tv => {
            let r = ok(send(lists::tv_request(base), true, transport, session, base, log)?)?;
            Data::Channels(lists::parse_channels(&r.body).map_err(bad)?)
        }
    };
    Ok(Arc::new(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinopub::Tokens;
    use crate::session::tests::{Script, answer};

    fn logged_in() -> Arc<Session> {
        let s = Arc::new(Session::open(None));
        s.set(&Tokens { access: "tok".into(), refresh: "ref".into(), expires_in: 3600 });
        s
    }

    fn wait(api: &mut Api, n: usize) -> Vec<(Ticket, Answer)> {
        let mut out = Vec::new();
        let started = Instant::now();
        while out.len() < n && started.elapsed() < Duration::from_secs(5) {
            out.extend(api.poll());
            std::thread::sleep(Duration::from_millis(2));
        }
        out
    }

    const PAGE: &str = r#"{"items":[{"id":1,"title":"A","posters":{"medium":"m"}}],"pagination":{"current":1,"total":3,"total_items":120,"perpage":48}}"#;

    #[test]
    fn fresh_links_pass_the_cache_by_and_take_its_place() {
        let links =
            |n: u32| answer(200, format!(r#"{{"files":[{{"quality":"720p","url":{{"hls":"https://c/{n}"}}}}]}}"#));
        let t = Arc::new(Script::new(vec![links(1), links(2)]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        let ticket = || Ticket::MediaLinks { media_id: "7".into() };
        let mut ask = |call: Call| {
            api.request(call, ticket());
            let got = wait(&mut api, 1);
            let Ok(data) = &got[0].1 else { panic!("{got:?}") };
            let Data::MediaLinks(l) = data.as_ref() else { panic!("{got:?}") };
            l.files[0].hls.clone()
        };
        assert_eq!(ask(Call::MediaLinks("7".into())), "https://c/1");
        assert_eq!(ask(Call::MediaLinks("7".into())), "https://c/1", "from the cache");
        assert_eq!(ask(Call::FreshLinks("7".into())), "https://c/2");
        assert_eq!(ask(Call::MediaLinks("7".into())), "https://c/2");
    }

    /// The addresses in the cache are of the server the device had.
    #[test]
    fn another_server_takes_the_kept_addresses_along() {
        let links = |n: u32| {
            answer(200, format!(r#"{{"files":[{{"quality":"{n}p","urls":{{"hls":"https://c/{n}.m3u8"}}}}]}}"#))
        };
        let t = Arc::new(Script::new(vec![links(1), answer(200, r#"{"status":200}"#)]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        let ticket = || Ticket::MediaLinks { media_id: "9".into() };
        api.request(Call::MediaLinks("9".into()), ticket());
        wait(&mut api, 1);
        assert!(api.cached(&Call::MediaLinks("9".into())));
        api.request(Call::DeviceSettings(1, r#"{"serverLocation":9}"#.into()), Ticket::Server);
        assert_eq!(wait(&mut api, 1)[0].0, Ticket::Server);
        assert!(!api.cached(&Call::MediaLinks("9".into())));
    }

    #[test]
    fn a_stream_s_server_is_asked_without_a_word_of_its_address() {
        let t = Arc::new(Script::new(vec![answer(403, "")]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        let url = "https://s1.cdn.net/secret/9.m3u8".to_owned();
        api.request(Call::Look(url, Duration::from_secs(1)), Ticket::Look(1));
        assert!(api.looking());
        let seen = live::Seen { way: live::Way::Refused(Some(403)), domains: vec!["cdn.net".into()] };
        assert_eq!(wait(&mut api, 1), [(Ticket::Look(1), Ok(Arc::new(Data::Look(seen))))]);
        assert!(!api.looking());
        assert_eq!(api.log, ["the stream's servers answer the app itself: playlist 403 “” from cdn.net"]);
        // The journal keeps all that a real server's answer has to say.
        let line = "the stream's servers answer the app itself: playlist 200; level 403 “403 Forbidden” from \
                    cdn2site.com → cdntogo.net (nginx/1.24, IPv4 after a redirect of 2 IPv4 and 1 IPv6)";
        assert_eq!(crate::journal::sanitize(line), line);
    }

    #[test]
    fn what_is_inside_a_stream_is_for_the_journal() {
        let t = Arc::new(Script::new(vec![answer(200, "#EXTM3U\n#EXTINF:6,\n1.ts\n"), answer(200, "ID3")]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        api.request(Call::Inside("https://s1.cdn.net/secret/9.m3u8".into()), Ticket::Inside);
        assert!(api.looking());
        assert_eq!(wait(&mut api, 1), [(Ticket::Inside, Ok(Arc::new(Data::Done)))]);
        assert!(!api.looking());
        assert_eq!(api.log, ["inside the stream: HLS 1, bare sound"]);
    }

    #[test]
    fn the_account_s_standing_is_told_without_its_name() {
        let user = r#"{"user":{"username":"me","subscription":{"active":false,"end_time":1,"days":0}}}"#;
        let devices = r#"{"devices":[{"id":1,"title":"TV","is_browser":false},{"id":2,"is_browser":true},{"id":3}]}"#;
        let t =
            Arc::new(Script::new(vec![answer(200, user), answer(200, devices), answer(200, "{}"), answer(500, "")]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        api.request(Call::Standing, Ticket::Standing);
        let known = Standing { active: Some(false), devices: Some(2) };
        assert_eq!(wait(&mut api, 1), [(Ticket::Standing, Ok(Arc::new(Data::Standing(known))))]);
        assert_eq!(api.log.last().unwrap(), "the account: subscription ended, devices 2, browsers 1");
        api.request(Call::Standing, Ticket::Standing);
        assert_eq!(wait(&mut api, 1), [(Ticket::Standing, Ok(Arc::new(Data::Standing(Standing::default()))))]);
        assert_eq!(api.log.last().unwrap(), "the account: subscription not told, devices —, browsers —");
        for line in &api.log {
            assert_eq!(&crate::journal::sanitize(line), line);
        }
    }

    #[test]
    fn a_provider_that_blocks_kinopub_is_known_by_the_cut_handshake() {
        let cut = || Err(crate::net::NetError::Cut("tls connection init failed".into()));
        let nobody = || Err(crate::net::NetError::Connection("Dns Failed".into()));
        let t = Arc::new(Script::new(vec![cut(), nobody(), answer(500, "")]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        for blocked in [true, true, false] {
            api.request(Call::User, Ticket::User);
            wait(&mut api, 1);
            assert_eq!(api.blocked(), blocked);
        }
    }

    /// Its kept connections have died: what goes over them is lost after a
    /// while.
    struct Dead(Script);

    impl Transport for Dead {
        fn send(&self, _: &Request) -> Result<Response, NetError> {
            std::thread::sleep(Duration::from_millis(300));
            Err(NetError::Timeout)
        }

        fn send_anew(&self, request: &Request, _: Duration) -> Result<Response, NetError> {
            self.0.send(request)
        }
    }

    /// A viewer's TV, 30 Dec 2026: the addresses of a film got no answer.
    #[test]
    fn what_hangs_is_asked_for_over_a_new_connection() {
        let links = r#"{"files":[{"quality":"720p","url":{"hls":"https://c/1"}}]}"#;
        let t = Arc::new(Dead(Script::new(vec![answer(200, links)])));
        // One worker: it waits for the first one.
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        api.second_after = Duration::from_millis(20);
        let asked = Call::MediaLinks("7".into());
        for page in ["card", "player"] {
            api.request(asked.clone(), Ticket::MediaLinks { media_id: page.into() });
        }
        let got = wait(&mut api, 2);
        assert_eq!(got.len(), 2, "both askers answered");
        assert!(got.iter().all(|(_, a)| matches!(a.as_deref(), Ok(Data::MediaLinks(l)) if l.files.len() == 1)));
        assert!(api.cached(&asked));
        // The first one is lost: nobody hears of it.
        std::thread::sleep(Duration::from_millis(400));
        assert!(api.poll().is_empty());
        assert_eq!(
            api.log,
            [
                "no answer yet: the video's addresses, asked for once more over a new connection",
                "GET /v1/items/media-links?mid → 200 (5 ms, 1 KB)",
                "GET /v1/items/media-links?mid → timeout",
            ]
        );
        for line in &api.log {
            assert_eq!(&crate::journal::sanitize(line), line);
        }
    }

    #[test]
    fn only_what_is_lost_and_changes_nothing_is_sent_twice() {
        let lost = || Err(NetError::Timeout);
        let place = Call::Progress { id: 7, video: Some(1), season: None };
        let toggle = Call::ToggleWatched { id: 7, video: Some(1), season: None };
        for (call, first, sent) in [(place.clone(), lost(), 2), (place, answer(500, ""), 1), (toggle, lost(), 1)] {
            let failed = first.is_err();
            let t = Arc::new(Script::new(vec![first, lost(), lost()]));
            let mut api = Api::new(t.clone(), logged_in(), "https://h".into(), 1);
            api.request(call.clone(), Ticket::User);
            let got = wait(&mut api, 1);
            assert_eq!(matches!(got[0].1, Err(Failure::Offline(_))), failed, "{call:?}: {got:?}");
            std::thread::sleep(Duration::from_millis(50));
            assert!(api.poll().is_empty(), "{call:?}: told once");
            assert_eq!(t.seen.lock().unwrap().len(), sent, "{call:?}");
        }
    }

    #[test]
    fn caches_and_shares_requests() {
        let t = Arc::new(Script::new(vec![answer(200, PAGE)]));
        let mut api = Api::new(t.clone(), logged_in(), "https://h".into(), 1);
        let q = Query { kind: Some("movie"), page: Some(1), perpage: Some(48), ..Query::default() };
        api.request(Call::Items(q.clone()), Ticket::Grid { section: 0, page: 1, version: 1 });
        api.request(Call::Items(q.clone()), Ticket::Grid { section: 0, page: 1, version: 2 });
        let got = wait(&mut api, 2);
        assert_eq!(got.len(), 2, "both askers answered");
        assert!(got.iter().all(|(_, a)| matches!(a.as_deref(), Ok(Data::Page(p)) if p.items.len() == 1)));
        // From the cache: no second request.
        api.request(Call::Items(q), Ticket::Grid { section: 0, page: 1, version: 3 });
        assert_eq!(api.poll().len(), 1);
        let seen = t.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].bearer.as_deref(), Some("tok"));
        assert!(api.log.iter().any(|l| l.contains("/v1/items?type&page&perpage → 200")), "{:?}", api.log);
    }

    #[test]
    fn an_invalidated_answer_is_delivered_but_not_cached() {
        let t = Arc::new(Script::new(vec![answer(200, r#"{"items":[]}"#), answer(200, r#"{"items":[]}"#)]));
        let mut api = Api::new(t.clone(), logged_in(), "https://h".into(), 1);
        api.request(Call::Genres, Ticket::Genres);
        api.invalidate("genres");
        assert_eq!(wait(&mut api, 1).len(), 1);
        api.request(Call::Genres, Ticket::Genres);
        assert_eq!(wait(&mut api, 1).len(), 1);
        assert_eq!(t.seen.lock().unwrap().len(), 2, "asked again: the first answer was not cached");
    }

    #[test]
    fn a_rejected_token_ends_the_session() {
        let t = Arc::new(Script::new(vec![answer(401, "{}")]));
        let session = logged_in();
        let mut api = Api::new(t, Arc::clone(&session), "https://h".into(), 1);
        api.request(Call::User, Ticket::User);
        let got = wait(&mut api, 1);
        assert_eq!(got[0].1, Err(Failure::LoggedOut));
        assert!(api.logged_out && !session.logged_in());
    }

    #[test]
    fn no_network_is_offline_and_logged_without_details() {
        let t = Arc::new(Script::new(vec![Err(crate::net::NetError::Timeout)]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        api.request(Call::Meta(4242), Ticket::Meta { id: 4242 });
        let got = wait(&mut api, 1);
        assert!(matches!(&got[0].1, Err(Failure::Offline(_))));
        assert!(api.log.iter().all(|l| !l.contains("4242")), "{:?}", api.log);
    }

    #[test]
    fn device_login_needs_no_session() {
        let t = Arc::new(Script::new(vec![
            answer(200, r#"{"code":"c","user_code":"U1","verification_uri":"v","expires_in":300,"interval":5}"#),
            answer(400, r#"{"error":"authorization_pending"}"#),
        ]));
        let mut api = Api::new(t.clone(), Arc::new(Session::open(None)), "https://h".into(), 1);
        api.request(Call::DeviceCode, Ticket::DeviceCode);
        api.request(Call::Poll("c".into()), Ticket::Poll);
        let got = wait(&mut api, 2);
        assert!(matches!(got[0].1.as_deref(), Ok(Data::DeviceCode(c)) if c.user_code == "U1"));
        assert!(matches!(got[1].1.as_deref(), Ok(Data::Poll(Poll::Pending))));
        assert!(t.seen.lock().unwrap().iter().all(|r| r.bearer.is_none()));
    }

    #[test]
    fn queued_requests_nobody_wants_are_cancelled() {
        // No workers can take jobs while the only one is stopped below.
        let t = Arc::new(Script::new(vec![]));
        let mut api = Api::new(t, logged_in(), "https://h".into(), 1);
        {
            let (lock, _) = &*api.queue;
            lock.lock().unwrap().stop = true;
        }
        std::thread::sleep(Duration::from_millis(20));
        api.request(Call::Meta(1), Ticket::Meta { id: 1 });
        api.request(Call::Genres, Ticket::Genres);
        api.cancel_queued(|t| !matches!(t, Ticket::Meta { .. }));
        assert_eq!(api.busy(), 1);
        let (lock, _) = &*api.queue;
        assert_eq!(lock.lock().unwrap().jobs.len(), 1);
    }
}
