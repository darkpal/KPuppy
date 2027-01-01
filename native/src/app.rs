//! State of the app and how events change it. Independent of SDL and GL so
//! it can be tested on any machine.
//!
//! Screens form a stack: the sign-in screen or the browsing screens (menu,
//! home rows, grids, profile) at the bottom; over them a title's card, its
//! seasons, the cards of similar titles and the player; the diagnostics
//! screen above them (opened from anywhere with the arrow combination),
//! and the report pager or the stage 0 probe screen (remote codes and
//! system facts) on top. Back returns to the screen below, as it was.
//!
//! KinoPub is reached through `api::Api`: each frame `network` sends what
//! the screens ask for and hands the answers back to them.

use std::path::PathBuf;
use std::sync::Arc;

use crate::api::{Answer, Api, Call, Data, Ticket};
use crate::auth::{Auth, Phase};
use crate::browse::{Area, Browse, KeptGrid, MenuId, Outcome};
use crate::i18n::{Lang, tr, tr_with};
use crate::input::{
    BackAction, BackGate, Button, Combo, EventLog, HoldToExit, SC_POINTER_CLICK, SC_WEBOS_CURSOR_HIDE,
    SC_WEBOS_CURSOR_SHOW, SeenKeys, classify, describe_key, describe_key_short,
};
use crate::item::ItemPage;
use crate::journal::Journal;
use crate::net::Transport;
use crate::newest::Newest;
use crate::pages::PageOut;
use crate::people::People;
use crate::player::{Opener, Player, Stream};
use crate::sdl::{Event, event_type, event_type_name, window_event, window_event_name};
use crate::search_page::SearchPage;
use crate::seasons::SeasonsPage;
use crate::sentry::{Event as Told, Run, Sending, Telling};
use crate::session::Session;
use crate::settings::Local;
use crate::stats::FrameStats;
use crate::store::Store;
use crate::voice::{Ears, Heard, Voice};

/// The home screen of the last run, in the app's data folder (proposal 4).
pub const HOME_FILE: &str = "home.json";
/// The posters on the collections' tiles, for the next run.
const TILES_FILE: &str = "collections.json";
/// The KinoPub tokens (mode 0600). Never read by tests or tools.
pub const SESSION_FILE: &str = "kinopub-session.json";
/// Focus moves of test builds, for the navigation test (positions only).
#[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
pub const NAVIGATION_FILE: &str = "navigation.log";
/// What the device was last registered as (POST /v1/device/notify).
pub const REGISTRATION_FILE: &str = "device-registration";
/// The web app's device settings were given to this install
/// (applyPreferredDeviceDefaultsOnce).
pub const DEFAULTS_FILE: &str = "device-defaults-applied";
/// A card's details are fetched once the focus rests on it this long
/// (proposal 15 of the UX document).
const PRELOAD_AFTER: f64 = 0.3;
/// A newer version is not told of before the home screen has settled.
const TELL_AFTER: f64 = 4.0;
/// webOS hides the pointer when it has not moved for this long, seconds.
const POINTER_SHOWS: f64 = 5.0;
/// The stream is prepared once the focus rests on "Play" this long
/// (proposal 13 of the player document) …
const PREPARE_AFTER: f64 = 0.6;
/// … and kept this long.
const PREPARED_FOR: f64 = 60.0;
/// The home screen is saved at most this often, seconds.
const HOME_SAVE_EVERY: f64 = 20.0;

/// Highlight time after a button press, seconds.
const FLASH: f64 = 0.35;

pub trait KeyNames {
    fn scancode_name(&self, scancode: i32) -> String;
    fn key_name(&self, keycode: i32) -> String;
}

/// What a person or a genre chosen on a card left behind (the web app's
/// navHistory, which knows persons only): Back brings it back as it was.
pub struct NavEntry {
    screens: Vec<Screen>,
    items: Vec<ItemPage>,
    seasons: Vec<SeasonsPage>,
    menu: MenuId,
    under: Under,
}

/// What the page opened from the card has taken the place of.
enum Under {
    Search(Box<SearchPage>),
    Catalogue(Box<KeptGrid>),
}

impl NavEntry {
    /// The card the page was opened from.
    pub fn card(&self) -> Option<&ItemPage> {
        self.items.last()
    }
}

/// Where a report was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskedBy {
    /// It is shown there, page by page.
    Diagnostics,
    /// Its number is.
    Settings,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReportView {
    pub id: String,
    pub sending: Sending,
    pub pages: Vec<Vec<String>>,
    pub page: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    /// Signing in to KinoPub: the base screen while there is no session.
    Auth,
    Browse,
    /// A title's card; its state is in `App::items`, one per card on the
    /// stack.
    Item,
    /// A series' seasons (`App::seasons`).
    Seasons,
    /// The player (`App::player`).
    Player,
    Probe,
    Diagnostics,
    Report(ReportView),
}

impl Screen {
    pub fn name(&self) -> &'static str {
        match self {
            Screen::Auth => "auth",
            Screen::Browse => "browse",
            Screen::Item => "card",
            Screen::Seasons => "seasons",
            Screen::Player => "player",
            Screen::Probe => "probe",
            Screen::Diagnostics => "diagnostics",
            Screen::Report(_) => "report",
        }
    }
}

/// What the app needs to reach KinoPub and keep its data.
pub struct Network {
    pub transport: Arc<dyn Transport>,
    pub base: String,
    /// The app's data folder: session, saved home screen.
    pub dir: Option<PathBuf>,
    /// Sent when registering the device (POST /v1/device/notify).
    pub hardware: String,
    /// For the photos of people (src/people.rs); none: no photos.
    pub photos: Option<Arc<dyn Transport>>,
}

/// Buttons of the diagnostics screen, top to bottom.
pub const DIAG_REPORT: usize = 0;
pub const DIAG_HUD: usize = 1;
pub const DIAG_PROBE: usize = 2;
pub const DIAG_BUTTONS: usize = 3;

pub struct App {
    pub seen: SeenKeys,
    pub log: EventLog,
    pub journal: Journal,
    pub screens: Vec<Screen>,
    pub back: BackGate,
    pub hold: HoldToExit,
    combo: Combo,
    last_press: [Option<f64>; Button::COUNT],
    pub held: Vec<Button>,
    /// Last pointer position in window coordinates.
    pub cursor: Option<(i32, i32)>,
    /// When the pointer moved last, unless a key was pressed since.
    pointer_moved_at: Option<f64>,
    /// From the webOS cursor show/hide keys, once one arrives.
    pub cursor_visible: Option<bool>,
    pub motion_events: u64,
    pub wheel: (i32, i32),
    pub visible: bool,
    /// The app's own events tell of the background too, not only the
    /// window's (before webOS 5).
    pub app_events: bool,
    pub size_changed: bool,
    /// Set by OK on the diagnostics screen; the main loop builds the report.
    pub report_requested: Option<AskedBy>,
    /// Crashes, errors and reports on their way to the owner.
    pub telling: Telling,
    /// Errors of the player that wait for the app's own look at the stream's
    /// servers, to be told with what it found; since when.
    untold: Vec<(String, f64)>,
    pub exit: Option<String>,
    pub stats: FrameStats,
    pub browse: Browse,
    /// The frame counter drawn over the browsing screens.
    pub hud: bool,
    /// Focused button of the diagnostics screen.
    pub diag_focus: usize,
    /// Base units per window pixel, set by the main loop: the pointer comes
    /// in window coordinates.
    pub pointer_scale: (f32, f32),
    pub lang: Lang,
    /// The sign-in, while there is no session.
    pub auth: Option<Auth>,
    pub api: Option<Api>,
    pub network: Option<Network>,
    home_saved_at: f64,
    /// Spent on answers from the network, for the journal's slow frames.
    pub answers_time: std::time::Duration,
    /// Test builds: focus moves go to navigation.log.
    pub navigation_log: Option<std::sync::mpsc::Sender<String>>,
    /// A remote key was pressed: the main loop hides the pointer.
    pub hide_pointer: bool,
    /// Cards on the stack, bottom first.
    pub items: Vec<ItemPage>,
    /// Photos of the people of titles.
    pub people: People,
    pub seasons: Vec<SeasonsPage>,
    pub player: Option<Player>,
    /// Streams unloading; the video window stays until they let go.
    pub releasing: Vec<Box<dyn Stream>>,
    /// Positions, voices and choices kept between runs.
    pub store: Store,
    /// Opens a stream in the video window (the media server on the TV).
    pub opener: Box<Opener>,
    /// The webOS window the video shows in, made by the main loop.
    pub video_window: Option<String>,
    /// The side menu is open over a card or the seasons.
    pub menu_over: bool,
    /// The card whose details were fetched ahead (UX proposal 15).
    preloaded: Option<u64>,
    /// Wide posters of preloaded cards, for the main loop to fetch.
    pub prefetch: Vec<String>,
    /// A playback prepared while "Play" had the focus, and when.
    prepared: Option<(Player, f64)>,
    /// The device settings step: waiting for the device's details.
    defaults_wanted: bool,
    /// The app's own settings (settings.json).
    pub local: Local,
    /// The screen in base units (the player's), set by the main loop.
    pub screen_view: (f32, f32),
    /// A stream handed to the TV's player: whether it took it.
    tv_player: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// Is there a newer version? And whether Homebrew Channel has opened.
    pub newest: Newest,
    store_opens: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// For the main loop: open (true) or close the TV's keyboard.
    pub text_input: Option<bool>,
    /// The TV's keyboard was asked for and not closed since.
    text_input_on: bool,
    /// The TV listens for the search page's words; it does not let the app
    /// (known since it was asked first); how it is asked.
    voice: Option<Voice>,
    no_voice: bool,
    pub listener: Box<dyn Fn(Lang) -> Voice>,
    /// The TV's keyboard may be asked for instead (`Sdl::has_tv_keyboard`).
    pub tv_keyboard: bool,
    /// Cards left for a person's search, newest last.
    pub nav: Vec<NavEntry>,
    /// The page under a card that came back from a genre, to be as it was,
    /// and since when.
    restore: Option<(Box<KeptGrid>, MenuId, f64)>,
    pub left: Left,
}

/// What was closed a moment ago and is still on its way out of the screen,
/// with the time it was closed.
#[derive(Default)]
pub struct Left {
    pub card: Option<(ItemPage, f64)>,
    pub seasons: Option<(SeasonsPage, f64)>,
    /// A person's search, closed with Back.
    pub search: Option<(SearchPage, f64)>,
    pub player: Option<(Player, f64)>,
    /// The closed player's stream, paused on its last picture, over which
    /// the page comes back.
    pub picture: Option<(Box<dyn Stream>, f64)>,
}

/// A closed page is kept this long.
const LEFT_FOR: f64 = 0.8;
/// The last picture of a closed player stays under the page coming back for
/// as long as that takes (scene.rs), then its stream unloads.
const PICTURE_FOR: f64 = 0.5;
/// An error waits so long for the look at the stream's servers.
const LOOK_PATIENCE: f64 = 20.0;

impl Default for App {
    fn default() -> Self {
        App::new(Journal::open(None, env!("CARGO_PKG_VERSION"), 0))
    }
}

/// How the device is registered: the web app's title and software, and the
/// hardware line.
fn registration(hardware: &str) -> String {
    format!("Kinopub TV | {hardware} | Web OS TV (Kinopub TV)")
}

/// Writes a file only the app can read (what the user watched is in it),
/// whole or not at all.
pub(crate) fn write_private(dir: &std::path::Path, name: &str, data: &[u8]) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = dir.join(format!("{name}.tmp"));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(data));
    if written.is_ok() {
        let _ = std::fs::rename(&tmp, dir.join(name));
    }
}

fn ms(now: f64) -> u64 {
    (now * 1000.0) as u64
}

impl App {
    pub fn new(journal: Journal) -> App {
        App {
            seen: SeenKeys::default(),
            log: EventLog::new(16),
            journal,
            screens: vec![Screen::Browse],
            back: BackGate::default(),
            hold: HoldToExit::default(),
            combo: Combo::default(),
            last_press: [None; Button::COUNT],
            held: Vec::new(),
            cursor: None,
            cursor_visible: None,
            pointer_moved_at: None,
            motion_events: 0,
            wheel: (0, 0),
            visible: true,
            app_events: false,
            size_changed: false,
            report_requested: None,
            telling: Telling::default(),
            untold: Vec::new(),
            exit: None,
            stats: FrameStats::default(),
            browse: Browse::new(crate::probe::unix_now() as i64, Lang::Ru),
            hud: cfg!(feature = "test-channel"),
            diag_focus: DIAG_REPORT,
            pointer_scale: (1.0, 1.0),
            lang: Lang::Ru,
            auth: None,
            api: None,
            network: None,
            home_saved_at: f64::NEG_INFINITY,
            answers_time: Default::default(),
            navigation_log: None,
            hide_pointer: false,
            items: Vec::new(),
            people: People::new(None, None),
            seasons: Vec::new(),
            player: None,
            releasing: Vec::new(),
            store: Store::open(None),
            opener: Box::new(|uri: &str, _window: &str| {
                Ok(Box::new(crate::player::SimStream::new(uri)) as Box<dyn Stream>)
            }),
            video_window: None,
            menu_over: false,
            preloaded: None,
            prefetch: Vec::new(),
            prepared: None,
            defaults_wanted: false,
            local: Local::default(),
            nav: Vec::new(),
            restore: None,
            left: Left::default(),
            screen_view: (1920.0, 1080.0),
            tv_player: None,
            newest: Newest::default(),
            store_opens: None,
            text_input: None,
            text_input_on: false,
            voice: None,
            no_voice: false,
            listener: Box::new(Voice::start),
            tv_keyboard: true,
        }
    }

    /// Connects the app to KinoPub: browsing with the saved session and the
    /// last run's home screen, or the sign-in screen.
    pub fn connect(&mut self, network: Network, now: f64) {
        let path = network.dir.as_ref().map(|d| d.join(SESSION_FILE));
        let session = Arc::new(Session::open(path));
        let logged_in = session.logged_in();
        self.store = Store::open(network.dir.clone());
        self.local = Local::load(network.dir.as_ref());
        if let Some(lang) = self.local.lang() {
            self.set_language(lang, now);
        }
        self.browse_settings(network.dir.clone(), now);
        self.api = Some(Api::new(Arc::clone(&network.transport), session, network.base.clone(), 3));
        self.people = People::new(network.dir.clone(), network.photos.clone());
        self.newest = Newest::new(network.dir.clone(), network.photos.clone(), self.local.tell_newer);
        if logged_in {
            let saved = network.dir.as_ref().and_then(|d| std::fs::read_to_string(d.join(HOME_FILE)).ok());
            let rows = saved.map_or(0, |s| self.browse.feed.load_home(&s));
            // Posters of the collections, which builds up to 0.5.0 kept.
            if let Some(dir) = &network.dir {
                let _ = std::fs::remove_file(dir.join(TILES_FILE));
            }
            self.browse.reconcile(now);
            self.journal.log(ms(now), "info", &format!("signed in; {rows} home rows from the last run"));
            self.screens = vec![Screen::Browse];
            // A device registered under another name is registered again.
            let registered = network.dir.as_ref().and_then(|d| std::fs::read_to_string(d.join(REGISTRATION_FILE)).ok());
            if registered.as_deref() != Some(registration(&network.hardware).as_str())
                && let Some(api) = &mut self.api
            {
                self.journal.log(ms(now), "info", "device registration out of date: registering again");
                api.request(Call::Notify(network.hardware.clone()), Ticket::Notify);
            } else {
                self.want_defaults(&network);
            }
        } else {
            self.journal.log(ms(now), "info", "not signed in: sign-in screen");
            let mut a = Auth::new(now);
            if cfg!(feature = "mirror-plus") && network.base == crate::kinopub::BASE_URL {
                a.wanted.clear();
                a.form = Some(crate::mirror::Form::new(network.dir.clone()));
            }
            self.auth = Some(a);
            self.screens = vec![Screen::Auth];
        }
        self.network = Some(network);
    }

    /// The browsing screens with what the app keeps on this TV: the settings
    /// page's copy, «Continue watching», the menu kept open, the recent
    /// searches.
    fn browse_settings(&mut self, dir: Option<PathBuf>, now: f64) {
        let recent = crate::search_page::Recent::load(dir.clone());
        self.browse.pages.search.recent = std::rc::Rc::new(std::cell::RefCell::new(recent));
        self.browse.pages.settings.local = self.local.clone();
        self.browse.pages.settings.dir = dir;
        self.browse.pages.settings.can_tell = self.telling.teller.works();
        self.browse.pinned = self.local.pin_menu;
        self.set_view(self.screen_view);
        self.browse.set_continue_watching(self.local.show_continue, now);
    }

    /// This run's journal, for an event that is told of.
    pub fn run(&self, now: f64) -> Run {
        Run::end(self.journal.entries().map(|e| e.line()), crate::probe::unix_now() as f64 - now)
    }

    /// An error the app goes on after.
    fn trouble(&mut self, kind: &'static str, what: &str, now: f64) {
        let version = self.telling.teller.about.version.clone();
        let event = Told::error(kind, what, &version, self.run(now));
        self.telling.error(&event);
    }

    /// Where a report is by now, for whoever shows it.
    fn report_is(&mut self, id: &str, how: Sending) {
        let settings = &mut self.browse.pages.settings;
        if let Some(report) = settings.report.as_mut().filter(|r| r.0 == id) {
            report.1 = how;
        }
        for screen in &mut self.screens {
            if let Screen::Report(view) = screen
                && view.id == id
            {
                view.sending = how;
            }
        }
    }

    fn new_browse(&mut self, now: f64) {
        self.browse = Browse::new(crate::probe::unix_now() as i64, self.lang);
        self.nav.clear();
        self.restore = None;
        let dir = self.network.as_ref().and_then(|n| n.dir.clone());
        self.browse_settings(dir, now);
    }

    /// A setting of the app changed on the settings page.
    fn settings_changed(&mut self, now: f64) {
        let local = self.browse.pages.settings.local.clone();
        if local.language != self.local.language
            && let Some(lang) = local.lang()
        {
            self.set_language(lang, now);
        }
        let changed = |a: bool, b: bool| if a == b { None } else { Some(b) };
        if let Some(on) = changed(self.local.show_continue, local.show_continue) {
            self.journal.log(ms(now), "info", &format!("setting: continue watching on the home screen {on}"));
        }
        if let Some(on) = changed(self.local.pin_menu, local.pin_menu) {
            self.journal.log(ms(now), "info", &format!("setting: side menu kept open {on}"));
        }
        if local.quality != self.local.quality {
            let q = local.quality.as_deref().unwrap_or("auto");
            self.journal.log(ms(now), "info", &format!("setting: default quality {q}"));
        }
        if local.builtin != self.local.builtin {
            let player = if local.builtin { "built-in" } else { "the TV's" };
            self.journal.log(ms(now), "info", &format!("setting: player {player}"));
        }
        if let Some(on) = changed(self.local.tell_crashes, local.tell_crashes) {
            self.journal.log(ms(now), "info", &format!("setting: crashes are told of {on}"));
            self.telling.teller.on = on;
        }
        if let Some(on) = changed(self.local.tell_newer, local.tell_newer) {
            self.journal.log(ms(now), "info", &format!("setting: newer versions are asked for {on}"));
            self.newest.on = on;
        }
        self.local = local;
        self.browse.pinned = self.local.pin_menu;
        self.set_view(self.screen_view);
        self.browse.set_continue_watching(self.local.show_continue, now);
    }

    /// The interface language changed (the TV's setting arrived).
    /// KinoPub's server is there, but connections to it are cut before they
    /// begin.
    pub fn blocked(&self) -> bool {
        self.api.as_ref().is_some_and(Api::blocked)
    }

    pub fn set_language(&mut self, lang: Lang, now: f64) {
        if lang != self.lang {
            self.journal.log(ms(now), "info", &format!("interface language {}", lang.code()));
            self.lang = lang;
            self.browse.lang = lang;
        }
    }

    /// The TV's menu language arrived: one chosen in the settings stays.
    pub fn set_tv_language(&mut self, lang: Lang, now: f64) {
        if self.local.lang().is_none() {
            self.set_language(lang, now);
        }
    }

    /// Once a frame: sends what the screens ask for, hands answers back,
    /// keeps the session and the home screen.
    pub fn network(&mut self, now: f64) {
        if let Some(f) = self.auth.as_mut().and_then(|a| a.form.as_mut()) {
            if f.changed {
                self.sign_out(None, now);
                return;
            }
            if f.cancel {
                self.auth = None;
                self.screens.pop();
                return;
            }
            if let Some(web) = f.poll() {
                if let Some(api) = &mut self.api {
                    *api.session.web.lock().unwrap() = Some(web);
                }
                self.auth = None;
                self.new_browse(now);
                self.screens = vec![Screen::Browse];
                self.journal.log(ms(now), "info", "website session accepted");
            }
            return;
        }
        let Some(api) = self.api.as_mut() else { return };
        if let Some(auth) = &mut self.auth {
            auth.update(now);
            for (call, ticket) in auth.wanted.drain(..) {
                api.request(call, ticket);
            }
        }
        if self.auth.is_none() {
            self.browse.update(now);
            for (call, ticket) in self.browse.pages.wanted() {
                api.request(call, ticket);
            }
            for (call, ticket) in self.browse.feed.wanted.drain(..) {
                api.request(call, ticket);
            }
            if self.browse.wants_user {
                self.browse.wants_user = false;
                api.request(Call::User, Ticket::User);
            }
            for page in &mut self.items {
                for (call, ticket) in page.wanted.drain(..) {
                    api.request(call, ticket);
                }
            }
            for page in &mut self.seasons {
                for (call, ticket) in page.wanted.drain(..) {
                    api.request(call, ticket);
                }
            }
            let prepared = self.prepared.as_mut().map(|(p, _)| p);
            for player in self.player.iter_mut().chain(prepared) {
                for (call, ticket) in player.wanted.drain(..) {
                    api.request(call, ticket);
                }
            }
            if self.defaults_wanted {
                self.defaults_wanted = false;
                api.request(Call::Device, Ticket::DeviceDefaults);
            }
        }
        let mut changed = false;
        let started = std::time::Instant::now();
        let answers = api.poll();
        let mut pages_answered: Vec<(Ticket, Answer)> = Vec::new();
        for (ticket, answer) in answers {
            if let Some(auth) = &mut self.auth
                && auth.answer(&ticket, &answer, now)
            {
                continue;
            }
            match ticket {
                Ticket::User => match answer.as_deref() {
                    Ok(Data::User(user)) => {
                        self.browse.profile.user = Some(user.clone());
                        self.browse.profile.failed = false;
                    }
                    _ => self.browse.profile.failed = true,
                },
                Ticket::Notify => {
                    let result = answer.as_ref().map_or_else(|e| e.to_string(), |_| "done".to_owned());
                    self.journal.log(ms(now), "info", &format!("device registration: {result}"));
                    if answer.is_ok()
                        && let Some(network) = &self.network
                        && let Some(dir) = &network.dir
                    {
                        let _ = std::fs::write(dir.join(REGISTRATION_FILE), registration(&network.hardware));
                    }
                    // Then the device's settings, once (registerDevice, then
                    // applyPreferredDeviceDefaultsOnce).
                    if let Some(network) = &self.network {
                        let dir = network.dir.clone();
                        if dir.is_some_and(|d| !d.join(DEFAULTS_FILE).exists()) {
                            self.defaults_wanted = true;
                        }
                    }
                }
                Ticket::DeviceDefaults => match answer.as_deref() {
                    Ok(Data::Device(device)) => {
                        let settings = crate::details::preferred_settings(device, crate::probe::shows_4k());
                        api.request(Call::DeviceSettings(device.id, settings.to_string()), Ticket::DeviceSettings);
                    }
                    _ => self.journal.log(ms(now), "info", "device settings: the device's details did not come"),
                },
                Ticket::DeviceSettings => {
                    let result = answer.as_ref().map_or_else(|e| e.to_string(), |_| "done".to_owned());
                    self.journal.log(ms(now), "info", &format!("device settings of the web app: {result}"));
                    if answer.is_ok() {
                        api.invalidate("device:info");
                        if let Some(dir) = self.network.as_ref().and_then(|n| n.dir.as_ref()) {
                            let _ = std::fs::write(dir.join(DEFAULTS_FILE), "1");
                        }
                    }
                }
                Ticket::Preload { id } => {
                    if let Ok(Data::Details(d)) = answer.as_deref()
                        && !d.wide.is_empty()
                        && self.preloaded == Some(id)
                    {
                        self.prefetch.push(d.wide.clone());
                    }
                }
                Ticket::ToggleWatchlist { .. } if answer.is_ok() => {
                    api.invalidate("watching");
                    pages_answered.push((ticket, answer));
                }
                Ticket::Bookmark { .. } if answer.is_ok() => {
                    api.invalidate("bookmarks");
                    pages_answered.push((ticket, answer));
                }
                Ticket::ToggleWatched { id, .. } if answer.is_ok() => {
                    api.invalidate("watching");
                    api.invalidate("history");
                    api.invalidate_key(&crate::api::details_key(id));
                    pages_answered.push((ticket, answer));
                }
                Ticket::Row { .. } | Ticket::Meta { .. } | Ticket::Grid { .. } | Ticket::Genres | Ticket::Countries => {
                    changed |= self.browse.feed.answer(&ticket, &answer)
                }
                // The settings page: what the server keeps changed.
                Ticket::SettingsSave { recommended } => {
                    if answer.is_ok() {
                        api.invalidate("device:info");
                        if recommended && let Some(dir) = self.network.as_ref().and_then(|n| n.dir.as_ref()) {
                            let _ = std::fs::write(dir.join(DEFAULTS_FILE), "1");
                        }
                    }
                    let result = answer.as_ref().map_or_else(|e| e.to_string(), |_| "done".to_owned());
                    let what = if recommended { "recommended settings" } else { "a device setting" };
                    self.journal.log(ms(now), "info", &format!("settings page: {what} saved: {result}"));
                    pages_answered.push((ticket, answer));
                }
                Ticket::ClearHistory { .. } if answer.is_ok() => {
                    api.invalidate("history");
                    pages_answered.push((ticket, answer));
                }
                Ticket::History { page } => {
                    if let Ok(Data::History(h)) = answer.as_deref() {
                        let dated = h.entries.iter().filter(|e| e.seen > 0).count();
                        let line = format!("history: page {page}, {} entries, {dated} with a date", h.entries.len());
                        self.journal.log(ms(now), "info", &line);
                    }
                    pages_answered.push((ticket, answer));
                }
                Ticket::CreateFolder | Ticket::RemoveFolder { .. } if answer.is_ok() => {
                    api.invalidate("bookmarks");
                    pages_answered.push((ticket, answer));
                }
                _ => pages_answered.push((ticket, answer)),
            }
        }
        for line in api.log.drain(..) {
            self.journal.log(ms(now), "net", &line);
        }
        let logged_out = std::mem::take(&mut api.logged_out);
        for (ticket, answer) in pages_answered {
            self.page_answer(&ticket, &answer, now);
        }
        if let Some(auth) = &mut self.auth {
            for line in auth.log.drain(..) {
                self.journal.log(ms(now), "auth", &line);
            }
        }
        if changed {
            self.browse.reconcile(now);
        }
        if self.auth.as_ref().is_some_and(|a| a.phase == Phase::Done) {
            self.signed_in(now);
        } else if logged_out && self.auth.is_none() {
            self.sign_out(Some("sessionEnded"), now);
        }
        if self.browse.feed.home_changed && now - self.home_saved_at >= HOME_SAVE_EVERY {
            self.save_home(now);
        }
        self.answers_time += started.elapsed();
    }

    /// Hands an answer to the pages of the menu, the cards, the seasons and
    /// the player.
    fn page_answer(&mut self, ticket: &Ticket, answer: &Answer, now: f64) {
        for out in self.browse.pages.answer(ticket, answer, now) {
            let outcome = self.browse.page_outcome(out, now);
            self.outcome(outcome, now);
        }
        let default_quality = self.local.quality.clone();
        let remembered = |store: &Store, id: u64| store.quality(id).map(str::to_owned).or(default_quality.clone());
        // Cards left for a person's search take their answers too.
        for entry in &mut self.nav {
            if let Under::Search(search) = &mut entry.under {
                search.answer(ticket, answer);
            }
            for page in &mut entry.items {
                page.answer(ticket, answer, remembered(&self.store, page.id).as_deref());
            }
            for page in &mut entry.seasons {
                page.answer(ticket, answer);
            }
        }
        for page in &mut self.items {
            page.answer(ticket, answer, remembered(&self.store, page.id).as_deref());
        }
        for page in &mut self.seasons {
            page.answer(ticket, answer);
        }
        if let Some(p) = &mut self.player {
            p.answer(ticket, answer, &mut self.store);
        }
        if let Some((p, _)) = &mut self.prepared {
            p.answer(ticket, answer, &mut self.store);
        }
    }

    /// Asks for the device's settings once per install, if not done yet.
    fn want_defaults(&mut self, network: &Network) {
        if network.dir.as_ref().is_some_and(|d| !d.join(DEFAULTS_FILE).exists()) {
            self.defaults_wanted = true;
        }
    }

    fn signed_in(&mut self, now: f64) {
        let Some(tokens) = self.auth.take().and_then(|a| a.signed_in) else { return };
        if let Some(api) = &mut self.api {
            api.session.set(&tokens);
            if let Some(network) = &self.network {
                api.request(Call::Notify(network.hardware.clone()), Ticket::Notify);
            }
        }
        self.journal.log(ms(now), "info", "signed in to KinoPub");
        self.new_browse(now);
        self.screens = vec![Screen::Browse];
    }

    /// Ends the session: by the user (Logout) or because the server ended
    /// it. Requests under way are dropped with the old connection.
    pub fn sign_out(&mut self, notice: Option<&'static str>, now: f64) {
        let why = if notice.is_some() { "the server ended the session" } else { "logout" };
        self.journal.log(ms(now), "info", &format!("signed out: {why}"));
        if let Some(api) = &mut self.api {
            api.session.clear();
            api.shutdown();
        }
        if let Some(network) = &self.network {
            if let Some(dir) = &network.dir {
                let _ = std::fs::remove_file(dir.join(HOME_FILE));
                let _ = std::fs::remove_file(dir.join(TILES_FILE));
                let _ = std::fs::remove_file(dir.join(crate::people::FILE));
            }
            self.people = People::new(network.dir.clone(), network.photos.clone());
            let session = Arc::new(Session::open(network.dir.as_ref().map(|d| d.join(SESSION_FILE))));
            self.api = Some(Api::new(Arc::clone(&network.transport), session, network.base.clone(), 3));
        }
        if notice.is_none() {
            // What this user searched for is not the next one's business.
            self.browse.pages.search.recent.borrow_mut().clear();
        }
        self.new_browse(now);
        self.close_pages(now);
        self.prepared = None;
        let mut auth = Auth::new(now);
        auth.notice = notice;
        if cfg!(feature = "mirror-plus")
            && let Some(n) = &self.network
            && n.base == crate::kinopub::BASE_URL
        {
            auth.wanted.clear();
            auth.form = Some(crate::mirror::Form::new(n.dir.clone()));
        }
        self.auth = Some(auth);
        self.screens = vec![Screen::Auth];
    }

    /// Writes the home screen and the collections' posters for the next
    /// start, off the render thread.
    fn save_home(&mut self, now: f64) {
        self.home_saved_at = now;
        let Some(write) = self.home_to_write() else { return };
        std::thread::spawn(move || {
            crate::images::lower_thread_priority();
            write();
        });
    }

    /// At exit: as they are now, written before leaving.
    pub fn save_home_now(&mut self) {
        if let Some(write) = self.home_to_write() {
            write();
        }
    }

    /// What changed of them since they were last written.
    fn home_to_write(&mut self) -> Option<impl FnOnce() + Send + 'static> {
        let home = std::mem::take(&mut self.browse.feed.home_changed).then(|| self.browse.feed.save_home())?;
        let dir = self.network.as_ref()?.dir.clone()?;
        Some(move || write_private(&dir, HOME_FILE, home.json().as_bytes()))
    }

    /// The search page's words are spoken: the TV listens for it. True if
    /// it does not let the app, and its keyboard is wanted instead. Where
    /// that is not to be had either, the page says so.
    fn listen(&mut self, now: f64) -> bool {
        let shown = (*self.top() == Screen::Browse && self.visible).then_some(self.browse.menu.selected);
        let instead = self.tv_keyboard;
        let refusal = if instead { Heard::Refused } else { Heard::Nothing("voiceNone") };
        for (id, page) in self.browse.pages.listeners() {
            if shown != Some(id) {
                page.stop();
            }
            match page.take_ears() {
                Some(Ears::Listen) if self.no_voice => {
                    page.heard(refusal, now);
                    return instead;
                }
                Some(Ears::Listen) => {
                    self.journal.log(ms(now), "info", "voice: the TV is asked to listen");
                    self.voice = Some((self.listener)(page.spoken()));
                }
                Some(Ears::Stop) => self.voice = None,
                None => {}
            }
        }
        let Some(voice) = &self.voice else { return false };
        for heard in voice.poll() {
            if let Heard::Note(line) = &heard {
                self.journal.log(ms(now), "info", line);
                continue;
            }
            let refused = heard == Heard::Refused;
            let heard = if refused { refusal.clone() } else { heard };
            // Only the page that asked takes it.
            for (_, page) in self.browse.pages.listeners() {
                page.heard(heard.clone(), now);
            }
            self.no_voice |= refused;
            if matches!(heard, Heard::Refused | Heard::Said(_) | Heard::Nothing(_)) {
                self.voice = None;
                return refused && instead;
            }
        }
        false
    }

    /// Focus moves of the browsing screens: test builds write them to
    /// navigation.log for the navigation test; release builds drop them.
    fn drain_focus_events(&mut self, now: f64) {
        if self.browse.focus_events.is_empty() {
            return;
        }
        let events = std::mem::take(&mut self.browse.focus_events);
        if let Some(log) = &self.navigation_log {
            let _ = log.send(events.iter().map(|e| format!("{now:>9.3} {e}\n")).collect());
        }
    }

    pub fn top(&self) -> &Screen {
        self.screens.last().unwrap_or(&Screen::Browse)
    }

    /// The remembered quality of a title, else the default quality of the
    /// settings (defaultQuality picks the card's first quality).
    fn remembered(&self, id: u64) -> Option<String> {
        self.store.quality(id).map(str::to_owned).or_else(|| self.local.quality.clone())
    }

    /// Opens a title's card over the current screen.
    pub fn open_item(&mut self, id: u64, preview: Option<crate::kinopub::Item>, now: f64) {
        // The title is not logged: what the user opens is private.
        let page = ItemPage::new(id, preview, now);
        self.items.push(page);
        self.push(Screen::Item, now);
    }

    fn open_seasons(&mut self, now: f64) {
        let Some(page) = self.items.last() else { return };
        let page = SeasonsPage::new(page.id, page.details.clone());
        self.seasons.push(page);
        self.push(Screen::Seasons, now);
    }

    /// Starts playing: from the prepared playback if it is the same one.
    fn play(&mut self, request: crate::item::PlayRequest, now: f64) {
        // One that failed meanwhile is begun anew.
        let failed = |p: &Player| matches!(p.phase, crate::player::Phase::Failed(_));
        let good = |(p, at): &(Player, f64)| p.request == request && now - at < PREPARED_FOR && !failed(p);
        let player = match self.prepared.take().filter(good) {
            Some((mut p, _)) => {
                p.opened_at = now;
                self.journal.log(ms(now), "play", "playback prepared ahead is used");
                p
            }
            None => Player::new(request, now, &self.store),
        };
        let mut player = player;
        player.system = !self.local.builtin;
        self.player = Some(player);
        self.push(Screen::Player, now);
    }

    /// «Native (webOS)» in the settings: the stream goes to the TV's player
    /// (launchNativePlayer), and the card stays where it was.
    fn hand_to_tv(&mut self, now: f64) {
        let Some(mut p) = self.player.take() else { return };
        if self.screens.last() == Some(&Screen::Player) {
            self.screens.pop();
        }
        let start = p.playback.start;
        self.tv_player = Some(crate::sysplayer::launch(&p.playback.url, &p.whole_title(), &p.poster, start));
        p.wanted.clear();
        for line in p.log.drain(..) {
            self.journal.log(ms(now), "play", &line);
        }
    }

    /// A live channel (handlePlayTrailer of the web app's live TV): the
    /// address alone, no progress.
    fn play_live(&mut self, url: String, title: String, now: f64) {
        let place = self.browse.pages.livetv.index;
        let kind = crate::player::stream_kind(&url);
        let mut player = Player::live(url, title, now, &self.store);
        player.log.push(format!("live channel at place {place}: {kind}"));
        self.player = Some(player);
        self.push(Screen::Player, now);
    }

    fn play_trailer(&mut self, url: String, title: String, now: f64) {
        let title = crate::i18n::card_title(&title, self.lang).to_owned();
        let mut player = Player::trailer(url, title, now, &self.store);
        player.version = Some(tr(self.lang, "trailer").to_owned());
        self.player = Some(player);
        self.push(Screen::Player, now);
    }

    /// Leaves the player: the position goes out, the stream unloads, and
    /// what playing changed is asked for again.
    fn close_player(&mut self, now: f64) {
        let Some(mut p) = self.player.take() else { return };
        self.let_picture_go();
        self.left.picture = p.leave(&mut self.store, now).map(|stream| (stream, now));
        let p = self.finish_player(p, now);
        if p.on_screen {
            self.left.player = Some((p, now));
        }
        if self.screens.last() == Some(&Screen::Player) {
            self.screens.pop();
            self.journal.log(ms(now), "info", "screen player closed");
        }
    }

    /// The closed player's last picture goes, its stream unloads.
    fn let_picture_go(&mut self) {
        if let Some((mut stream, _)) = self.left.picture.take() {
            stream.unload();
            self.releasing.push(stream);
        }
    }

    /// No stream of a player before holds the video window.
    pub fn video_is_free(&self) -> bool {
        self.releasing.is_empty() && self.left.picture.is_none()
    }

    /// The player's last requests, journal lines and streams; what is left of
    /// it can still be drawn.
    fn finish_player(&mut self, mut p: Player, now: f64) -> Player {
        // Prepared before this playback, it holds the old place.
        self.prepared = None;
        p.put_the_server_back();
        for line in p.log.drain(..) {
            self.journal.log(ms(now), "play", &line);
        }
        self.releasing.append(&mut p.releasing);
        let id = p.request.id;
        if let Some(api) = &mut self.api {
            for (call, ticket) in p.wanted.drain(..) {
                if matches!(call, Call::MarkTime { .. } | Call::DeviceSettings(..)) {
                    api.request(call, ticket);
                }
            }
            api.leave_live();
            if id != 0 {
                // invalidatePlaybackLists, and the card's progress.
                api.invalidate("watching");
                api.invalidate("history");
                api.invalidate_key(&crate::api::details_key(id));
            }
        }
        if id != 0 {
            for page in self.items.iter_mut().filter(|page| page.id == id) {
                page.reload();
            }
            for page in self.seasons.iter_mut().filter(|page| page.id == id) {
                page.reload();
                // The list goes to the episode the player was left at.
                if let (Some(season), Some(episode)) = (p.request.season, p.request.episode) {
                    page.show(season, episode);
                }
            }
            self.browse.feed.refresh_watching();
            self.browse.pages.stale();
        }
        p
    }

    /// Another episode or version of the same title, in the same player.
    fn switch_episode(&mut self, season: Option<u32>, episode: u32, now: f64) {
        let Some(mut old) = self.player.take() else { return };
        old.close(&mut self.store, now);
        let request = crate::item::PlayRequest {
            id: old.request.id,
            season,
            episode: Some(episode),
            quality: old.playback.quality.clone(),
            video: if season.is_none() { Some(episode) } else { None },
            from: crate::item::From::Ask,
        };
        self.journal.log(ms(now), "play", if season.is_some() { "next episode" } else { "another version" });
        let mut player = Player::new(request, now, &self.store);
        player.follow(&old);
        self.finish_player(old, now);
        self.player = Some(player);
    }

    /// Closes every card, the seasons and the player (back to browsing).
    fn close_pages(&mut self, now: f64) {
        self.settle(now, true);
        self.close_player(now);
        self.left.card = self.items.pop().map(|page| (page, now));
        self.left.seasons = None;
        self.items.clear();
        self.seasons.clear();
        self.menu_over = false;
        self.screens.retain(|s| !matches!(s, Screen::Item | Screen::Seasons | Screen::Player));
        if self.screens.is_empty() {
            self.screens.push(if self.auth.is_some() { Screen::Auth } else { Screen::Browse });
        }
    }

    /// What a card asked for.
    fn item_outcome(&mut self, outcome: crate::item::Outcome, now: f64) {
        use crate::item::Outcome as O;
        match outcome {
            O::None => {}
            O::Back => self.pop(now),
            O::Menu => self.open_menu_over(now),
            O::Play(request) => self.play(request, now),
            O::Seasons => self.open_seasons(now),
            O::Open(item) => self.open_item(item.id, Some(*item), now),
            O::Genre { id, kind } => {
                let menu = match kind.as_str() {
                    "serial" => MenuId::Series,
                    "concert" => MenuId::Concerts,
                    "3D" => MenuId::ThreeD,
                    "documovie" => MenuId::Docs,
                    "tvshow" => MenuId::TvShows,
                    _ => MenuId::Movies,
                };
                self.settle(now, true);
                let from = self.browse.menu.selected;
                let Some(kept) = self.browse.open_genre(menu, id, now) else { return };
                self.put_cards_aside(from, Under::Catalogue(Box::new(kept)), now);
                self.journal.log(ms(now), "info", &format!("section {} opened with a genre of a card", menu.name()));
            }
            O::Person { name, director } => self.person_search(&name, director, now),
            O::Trailer { url, title } => self.play_trailer(url, title, now),
        }
    }

    fn seasons_outcome(&mut self, outcome: crate::seasons::Outcome, now: f64) {
        use crate::seasons::Outcome as O;
        match outcome {
            O::None => {}
            O::Back => self.pop(now),
            O::Menu => self.open_menu_over(now),
            O::Play { season, episode } => {
                let Some(page) = self.seasons.last() else { return };
                let id = page.id;
                let quality = self.items.iter().rev().find(|i| i.id == id).and_then(|i| i.quality.clone());
                let request = crate::item::PlayRequest {
                    id,
                    season: Some(season),
                    episode: Some(episode),
                    quality,
                    video: None,
                    from: crate::item::From::Ask,
                };
                self.play(request, now);
            }
        }
    }

    fn player_outcome(&mut self, outcome: crate::player::Outcome, now: f64) {
        use crate::player::Outcome as O;
        match outcome {
            O::None => {}
            O::Close => self.close_player(now),
            O::Episode { season, episode } => self.switch_episode(season, episode, now),
        }
    }

    /// The side menu over a card: the keys go to it until it closes.
    fn open_menu_over(&mut self, now: f64) {
        self.settle(now, true);
        self.menu_over = true;
        self.browse.open_menu(now);
    }

    fn press_menu_over(&mut self, b: Button, now: f64) {
        let before = self.browse.menu.selected;
        let outcome = self.browse.press(b, now);
        if outcome == Outcome::BackFromMenu {
            self.browse.area = Area::Content;
        }
        if self.browse.area == Area::Content {
            self.menu_over = false;
            if b == Button::Ok {
                // A section was chosen: the cards close.
                self.close_pages(now);
                self.note_section(before, now);
            }
        }
    }

    /// Where the pointer is on the screen, base units, while it leads: until
    /// a key is pressed or the TV hides it.
    pub fn pointer(&self, now: f64) -> Option<(f32, f32)> {
        let fresh = self.pointer_moved_at.is_some_and(|at| now - at < POINTER_SHOWS);
        let (x, y) = self.cursor.filter(|_| fresh && self.cursor_visible != Some(false))?;
        Some((x as f32 * self.pointer_scale.0, y as f32 * self.pointer_scale.1))
    }

    /// A pointer position in base units. Beside a menu kept open the
    /// browsing screens and cards use their own units: over the menu, a
    /// point of the folded menu at the same height; beside it, the content's.
    pub fn base_point(&self, x: i32, y: i32) -> (f32, f32) {
        let (bx, by) = (x as f32 * self.pointer_scale.0, y as f32 * self.pointer_scale.1);
        if self.browse.pinned && (*self.top() == Screen::Browse || self.menu_over) {
            use crate::browse::{MENU_W, MENU_W_OPEN};
            return if bx < MENU_W_OPEN { (bx * MENU_W / MENU_W_OPEN, by) } else { (bx - (MENU_W_OPEN - MENU_W), by) };
        }
        (bx, by)
    }

    /// The screen's size in base units: the browsing screens get what the
    /// menu kept open leaves them.
    pub fn set_view(&mut self, base: (f32, f32)) {
        self.screen_view = base;
        self.browse.view = (base.0 - crate::browse_ui::pin_shift(&self.browse), base.1);
    }

    fn note_section(&mut self, before: crate::browse::MenuId, now: f64) {
        let after = self.browse.menu.selected;
        if after != before {
            self.journal.log(ms(now), "info", &format!("section {} opened", after.name()));
        }
    }

    fn outcome(&mut self, outcome: Outcome, now: f64) {
        match outcome {
            Outcome::None => {}
            Outcome::BackFromMenu => {
                if self.back.press(now) == BackAction::Exit {
                    self.request_exit("Back");
                }
            }
            Outcome::Open(id) => {
                let preview = self.browse.find_item(id).cloned();
                self.open_item(id, preview, now);
            }
            Outcome::Logout => self.sign_out(None, now),
            Outcome::Page(out) => self.page_out(out, now),
        }
    }

    /// What a page of the menu asked for.
    fn page_out(&mut self, out: PageOut, now: f64) {
        match out {
            // The browsing screens take the last two themselves.
            PageOut::None | PageOut::Menu | PageOut::Tabs => {}
            PageOut::Open(item) => self.open_item(item.id, Some(*item), now),
            PageOut::Live { url, title } => self.play_live(url, title, now),
            PageOut::Toast(text) => self.browse.show_toast(&text, now),
            PageOut::Settings => self.settings_changed(now),
            PageOut::Mirror => {
                if let Some(n) = &self.network {
                    let mut a = Auth::new(now);
                    a.wanted.clear();
                    a.form = Some(crate::mirror::Form::editor(n.dir.clone()));
                    self.auth = Some(a);
                    self.screens.push(Screen::Auth);
                }
            }
            PageOut::Report => self.report_requested = Some(AskedBy::Settings),
            PageOut::Update if self.store_opens.is_some() => {}
            PageOut::Update => {
                self.journal.log(ms(now), "info", "Homebrew Channel is asked to open");
                self.browse.show_toast(tr(self.lang, "storeOpens"), now);
                self.store_opens = Some(crate::newest::open_store());
            }
            PageOut::Back => self.back_to_card(now),
        }
    }

    /// The cards give way to a page opened from one of them, and wait for
    /// Back. `from`: the page of the menu under them.
    fn put_cards_aside(&mut self, from: MenuId, under: Under, now: f64) {
        self.close_player(now);
        self.nav.push(NavEntry {
            screens: std::mem::replace(&mut self.screens, vec![Screen::Browse]),
            items: std::mem::take(&mut self.items),
            seasons: std::mem::take(&mut self.seasons),
            menu: from,
            under,
        });
        self.menu_over = false;
        self.note_over_card();
    }

    /// Whether the catalogue shown was opened from a card.
    fn note_over_card(&mut self) {
        self.browse.over_card = self.nav.last().and_then(|n| match &n.under {
            Under::Catalogue(kept) => Some(kept.page),
            Under::Search(_) => None,
        });
    }

    /// An actor or director on a card (pushPersonSearch): the cards close,
    /// the search opens for the name, and Back from it brings them back.
    fn person_search(&mut self, name: &str, director: bool, now: f64) {
        self.settle(now, true);
        let field = if director { "director" } else { "actor" };
        let recent = self.browse.pages.search.recent.clone();
        let page = SearchPage::person(name, field, self.lang).with_recent(recent);
        let search = std::mem::replace(&mut self.browse.pages.search, page);
        self.put_cards_aside(self.browse.menu.selected, Under::Search(Box::new(search)), now);
        self.browse.menu.selected = MenuId::Search;
        self.browse.menu.focus = MenuId::Search.group();
        self.browse.area = Area::Content;
        // The name is not logged: what the user looks for is private.
        self.journal.log(ms(now), "info", &format!("search for an {field} opened from a card"));
    }

    /// Back from a person's search or from a genre: the cards as they were.
    fn back_to_card(&mut self, now: f64) {
        let Some(entry) = self.nav.pop() else {
            self.browse.open_menu(now);
            return;
        };
        self.items = entry.items;
        self.seasons = entry.seasons;
        self.screens = entry.screens;
        self.browse.area = Area::Content;
        match entry.under {
            Under::Search(search) => {
                let person = std::mem::replace(&mut self.browse.pages.search, *search);
                self.left.search = Some((person, now));
                self.browse.menu.selected = entry.menu;
                self.browse.menu.focus = entry.menu.group();
            }
            // It stays under the card until that has covered it.
            Under::Catalogue(kept) => self.restore = Some((kept, entry.menu, now)),
        }
        self.note_over_card();
        self.journal.log(ms(now), "info", "back to the card");
    }

    /// The page under a card that came back from a genre is as it was: once
    /// the card has covered the genre's catalogue, or at once, before
    /// anything needs that page.
    fn settle(&mut self, now: f64, at_once: bool) {
        if self.restore.as_ref().is_none_or(|(_, _, at)| !at_once && now - at < LEFT_FOR) {
            return;
        }
        if let Some((kept, menu, _)) = self.restore.take() {
            self.browse.put_back(*kept);
            self.browse.menu.selected = menu;
            self.browse.menu.focus = menu.group();
            self.browse.on_tabs = false;
            self.browse.area = Area::Content;
        }
    }

    /// Another section was chosen: Back leads to no card any more, and the
    /// catalogues that genres of cards had taken are as before; only the one
    /// on the screen stays as it is.
    fn forget_cards(&mut self) {
        let shown = self.browse.menu.selected;
        while let Some(entry) = self.nav.pop() {
            if let Under::Catalogue(kept) = entry.under
                && kept.page != shown
            {
                self.browse.put_back(*kept);
            }
        }
        self.browse.pages.search.over_card = false;
        self.browse.over_card = None;
    }

    pub fn push(&mut self, screen: Screen, now: f64) {
        self.journal.log(ms(now), "info", &format!("screen {} opened", screen.name()));
        self.screens.push(screen);
    }

    fn pop(&mut self, now: f64) {
        self.settle(now, true);
        if self.screens.len() > 1 {
            match self.screens.last() {
                Some(Screen::Player) => return self.close_player(now),
                Some(Screen::Item) => self.left.card = self.items.pop().map(|page| (page, now)),
                Some(Screen::Seasons) => self.left.seasons = self.seasons.pop().map(|page| (page, now)),
                _ => {}
            }
            let closed = self.screens.pop().unwrap();
            self.menu_over = false;
            self.journal.log(ms(now), "info", &format!("screen {} closed", closed.name()));
        }
    }

    /// 1 right after `button` was pressed, fading to 0.
    pub fn flash(&self, button: Button, now: f64) -> f32 {
        match self.last_press[button as usize] {
            Some(t) if now - t < FLASH => (1.0 - (now - t) / FLASH) as f32,
            _ => 0.0,
        }
    }

    pub fn request_exit(&mut self, reason: &str) {
        if self.exit.is_none() {
            self.exit = Some(reason.to_owned());
        }
    }

    pub fn handle(&mut self, event: &Event, now: f64, names: &impl KeyNames) {
        if self.auth.as_ref().is_some_and(|a| a.form.is_some()) {
            match *event {
                Event::Key { down, repeat, scancode, keycode, .. } => {
                    if down
                        && let Some(b) = classify(scancode, keycode)
                        && (!repeat
                            || matches!(b, Button::Left | Button::Right | Button::Up | Button::Down | Button::Red))
                    {
                        let f = self.auth.as_mut().unwrap().form.as_mut().unwrap();
                        if b == Button::Exit || (b == Button::Back && !f.back()) {
                            self.request_exit("Back");
                        } else {
                            f.key(b);
                        }
                    }
                    return;
                }
                Event::MouseMotion { x, y } | Event::MouseButton { x, y, .. } => {
                    self.cursor = Some((x, y));
                    let (x, y) = self.base_point(x, y);
                    let click = matches!(*event, Event::MouseButton { down: true, button: 1, .. });
                    if !matches!(*event, Event::MouseButton { down: false, .. }) {
                        self.auth.as_mut().unwrap().form.as_mut().unwrap().pointer(x, y, click);
                    }
                    return;
                }
                Event::TextInput(_) | Event::MouseWheel { .. } => return,
                _ => {}
            }
        }
        match *event {
            Event::Quit => {
                self.log.push(now, "QUIT (system asked the app to close)".into());
                self.journal.log(ms(now), "event", "SDL_QUIT");
                self.request_exit("SDL_QUIT");
            }
            Event::Key { down, repeat, scancode, keycode, modifiers, source } => {
                self.handle_key(down, repeat, scancode, keycode, modifiers, source, now, names)
            }
            Event::MouseMotion { x, y } => {
                // The first position is where the pointer happened to be when
                // the window opened, not a move.
                let moved = self.cursor.is_some_and(|c| c != (x, y));
                self.cursor = Some((x, y));
                self.motion_events += 1;
                self.log.push(now, "MOUSE MOTION".into());
                if moved {
                    let (bx, by) = self.base_point(x, y);
                    self.pointer_moved(bx, by, now);
                }
            }
            Event::MouseButton { down, button, clicks, x, y } => {
                self.cursor = Some((x, y));
                let state = if down { "down" } else { "up" };
                let clicks = if clicks > 1 { format!(" · clicks {clicks}") } else { String::new() };
                let text = format!("MOUSE BUTTON {button} {state} at {x},{y}{clicks}");
                self.journal.log(ms(now), "event", &text);
                self.log.push(now, text);
                // The Magic Remote's wheel press arrives as a left click while
                // the pointer is shown (on the TV, nearly always): on the
                // browsing screens it opens what is under the pointer, on the
                // others it is OK.
                if button == 1 {
                    if down {
                        self.seen.record(SC_POINTER_CLICK, 1, || "щелчок колесом при курсоре (OK)".to_owned());
                        let (bx, by) = self.base_point(x, y);
                        if !self.click_at(bx, by, now) {
                            self.act(Button::Ok, false, now);
                        }
                    } else {
                        self.seen.record_release(SC_POINTER_CLICK, 1);
                        self.release(Button::Ok, now);
                    }
                }
            }
            Event::MouseWheel { x, y, flipped } => {
                self.wheel.0 += x;
                self.wheel.1 += y;
                if y != 0 {
                    let px = self.cursor.map_or(960.0, |(cx, cy)| self.base_point(cx, cy).0);
                    let notches = if flipped { -y } else { y };
                    self.wheel_on_screen(px, notches, now);
                }
                let flipped = if flipped { " · flipped" } else { "" };
                let text = format!("MOUSE WHEEL x {x} y {y}{flipped}");
                self.journal.log(ms(now), "event", &text);
                self.log.push(now, text);
            }
            Event::Window { event, data1, data2 } => {
                match event {
                    window_event::SHOWN
                    | window_event::EXPOSED
                    | window_event::RESTORED
                    | window_event::FOCUS_GAINED => self.returned(now),
                    window_event::HIDDEN | window_event::MINIMIZED => self.hidden(now),
                    window_event::SIZE_CHANGED | window_event::RESIZED => self.size_changed = true,
                    window_event::CLOSE => self.request_exit("window closed"),
                    _ => {}
                }
                let data = match event {
                    window_event::SIZE_CHANGED | window_event::RESIZED => format!(" {data1}×{data2}"),
                    _ => String::new(),
                };
                let text = format!("WINDOW {}{data}", window_event_name(event));
                self.journal.log(ms(now), "event", &text);
                self.log.push(now, text);
            }
            Event::TextInput(ref text) => {
                // Typed text is user content: only the fact is recorded.
                self.journal.log(ms(now), "event", "TEXT INPUT");
                self.log.push(now, "TEXT INPUT".into());
                if *self.top() == Screen::Browse {
                    self.browse.typed(text, now);
                }
            }
            Event::Other(ty) => {
                match ty {
                    event_type::APP_DIDENTERBACKGROUND if self.app_events && self.visible => self.hidden(now),
                    event_type::APP_DIDENTERFOREGROUND if self.app_events => self.returned(now),
                    _ => {}
                }
                let name = event_type_name(ty);
                let text = if name.is_empty() { format!("EVENT {ty:#x}") } else { format!("EVENT {name} ({ty:#x})") };
                self.journal.log(ms(now), "event", &text);
                self.log.push(now, text);
            }
        }
    }

    /// The pointer moved, in base units.
    fn pointer_moved(&mut self, x: f32, y: f32, now: f64) {
        self.pointer_moved_at = Some(now);
        match self.top() {
            Screen::Browse => self.browse.pointer_moved(x, y, now),
            Screen::Item if !self.menu_over => {
                if let Some(page) = self.items.last_mut() {
                    page.pointer_moved(x, y, now);
                }
            }
            Screen::Item | Screen::Seasons if self.menu_over => self.browse.pointer_moved(x, y, now),
            Screen::Seasons => {
                if let Some(page) = self.seasons.last_mut() {
                    page.pointer_moved(x, y);
                }
            }
            Screen::Player => {
                if let Some(p) = &mut self.player {
                    p.pointer_moved(x, y, now);
                    // Over a panel's line: the cursor goes there; over the
                    // bar: the time there shows.
                    let hit = crate::player_ui::hit_at(x, y).map(|(h, _)| h);
                    if let Some(crate::player_ui::Hit::Item(i)) = hit {
                        p.point_line(i);
                    }
                    p.bar_hover = (hit == Some(crate::player_ui::Hit::Bar)).then_some(x);
                    p.point_at(hit);
                }
            }
            _ => {}
        }
    }

    /// A click at a point; false when nothing there takes it (then it is OK).
    fn click_at(&mut self, x: f32, y: f32, now: f64) -> bool {
        match self.top() {
            Screen::Browse => {
                let before = self.browse.menu.selected;
                let outcome = self.browse.click(x, y, now);
                self.note_section(before, now);
                self.outcome(outcome, now);
                true
            }
            // The menu open over a card: a click chooses there.
            Screen::Item | Screen::Seasons if self.menu_over => {
                let before = self.browse.menu.selected;
                let outcome = self.browse.click(x, y, now);
                if outcome == Outcome::BackFromMenu || self.browse.area == Area::Content {
                    self.menu_over = false;
                    if self.browse.menu.selected != before || self.browse.area == Area::Content {
                        self.close_pages(now);
                        self.note_section(before, now);
                    }
                }
                true
            }
            Screen::Item => {
                let Some(id) = self.items.last().map(|p| p.id) else { return false };
                let remembered = self.remembered(id);
                let outcome = match self.items.last_mut() {
                    Some(page) => page.click(x, y, remembered.as_deref(), now),
                    None => return false,
                };
                self.item_outcome(outcome, now);
                true
            }
            Screen::Seasons => {
                let outcome = match self.seasons.last_mut() {
                    Some(page) => page.click(x, y),
                    None => return false,
                };
                self.seasons_outcome(outcome, now);
                true
            }
            Screen::Player => {
                self.player_click(x, y, now);
                true
            }
            _ => false,
        }
    }

    /// The control channel's HOLD and RELEASE: a key kept down, let go.
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn hold_key(&mut self, b: Button, down: bool, now: f64) {
        if down {
            self.act(b, false, now);
        } else {
            self.release(b, now);
        }
    }

    /// The pointer on the player: the bar seeks, buttons and hints act.
    fn player_click(&mut self, x: f32, y: f32, now: f64) {
        use crate::player::{Panel, Primary};
        use crate::player_ui::Hit;
        let view = self.screen_view;
        let Some((hit, _)) = crate::player_ui::hit_at(x, y) else {
            // Elsewhere: closes a panel, or pauses and plays (handleSurfaceClick).
            let b =
                if self.player.as_ref().is_some_and(|p| p.panel != Panel::None) { Button::Back } else { Button::Ok };
            return self.act(b, false, now);
        };
        let Some(p) = &mut self.player else { return };
        let opener: &Opener = &*self.opener;
        let outcome = match hit {
            Hit::Bar => {
                p.seek_share(crate::player_ui::bar_share(x, view), &mut self.store, now);
                crate::player::Outcome::None
            }
            Hit::Primary(which) => {
                p.primary = Some(which);
                let o = p.press(Button::Ok, false, &mut self.store, opener, now);
                if which == Primary::Play {
                    p.primary = None;
                }
                o
            }
            Hit::Hint(panel) => {
                let b = match panel {
                    Panel::Quality => Button::Red,
                    Panel::Audio => Button::Green,
                    Panel::Subtitles => Button::Yellow,
                    _ => Button::Blue,
                };
                p.press(b, false, &mut self.store, opener, now)
            }
            Hit::Item(i) => {
                // A click chooses the line, as OK on it; the one with the
                // cursor while keys or the wheel lead.
                p.point_line(i);
                p.press(Button::Ok, false, &mut self.store, opener, now)
            }
            Hit::List => crate::player::Outcome::None,
            Hit::Resume(i) => {
                if let Some((at, _)) = p.resume_prompt {
                    p.resume_prompt = Some((at, i));
                }
                p.press(Button::Ok, false, &mut self.store, opener, now)
            }
            Hit::Next(i) => {
                if let Some((at, _)) = p.next_card {
                    p.next_card = Some((at, i));
                }
                p.press(Button::Ok, false, &mut self.store, opener, now)
            }
            Hit::Error(i) => {
                p.error_focus = i;
                p.press(Button::Ok, false, &mut self.store, opener, now)
            }
        };
        self.player_outcome(outcome, now);
    }

    fn wheel_on_screen(&mut self, x: f32, notches: i32, now: f64) {
        match self.top() {
            Screen::Browse => self.browse.wheel(x, notches, now),
            Screen::Item => {
                if let Some(page) = self.items.last_mut() {
                    page.wheel(notches, now);
                }
            }
            Screen::Seasons => {
                if let Some(page) = self.seasons.last_mut() {
                    page.wheel(notches, now);
                }
            }
            Screen::Player => {
                if let Some(p) = &mut self.player {
                    p.wheel(notches, now);
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_key(
        &mut self,
        down: bool,
        repeat: bool,
        scancode: i32,
        keycode: i32,
        modifiers: u16,
        source: Option<u32>,
        now: f64,
        names: &impl KeyNames,
    ) {
        let button = classify(scancode, keycode);
        if !down {
            self.seen.record_release(scancode, keycode);
            if let Some(b) = button {
                self.release(b, now);
            }
            return;
        }
        let (sc_name, key_name) = (names.scancode_name(scancode), names.key_name(keycode));
        let described = describe_key(scancode, keycode, &sc_name, &key_name);
        if !repeat {
            self.seen.record(scancode, keycode, || describe_key_short(scancode, keycode, &sc_name, &key_name));
            let source = source.map_or(String::new(), |s| format!(" · source {s}"));
            self.journal.log(ms(now), "key", &format!("{described} · mod {modifiers:#x}{source}"));
        }
        let mut text = format!("KEY {described}");
        if modifiers != 0 {
            text.push_str(&format!(" · mod {modifiers:#x}"));
        }
        if repeat {
            text.push_str(" · repeat");
        }
        self.log.push(now, text);
        match scancode {
            SC_WEBOS_CURSOR_SHOW => self.cursor_visible = Some(true),
            SC_WEBOS_CURSOR_HIDE => {
                self.cursor_visible = Some(false);
                if let Some(p) = &mut self.player {
                    p.bar_hover = None;
                    p.hover = None;
                }
            }
            _ => {}
        }
        let Some(b) = button else { return };
        if self.cursor_visible != Some(false)
            && matches!(self.top(), Screen::Browse | Screen::Auth | Screen::Item | Screen::Seasons | Screen::Player)
        {
            self.hide_pointer = true;
        }
        self.pointer_moved_at = None;
        self.act(b, repeat, now);
    }

    fn release(&mut self, b: Button, now: f64) {
        self.held.retain(|&h| h != b);
        if b == Button::Ok {
            self.hold.up();
        }
        if let Some(p) = &mut self.player {
            p.release(b, &mut self.store, now);
        }
    }

    /// What a pressed button does on the current screen.
    fn act(&mut self, b: Button, repeat: bool, now: f64) {
        self.last_press[b as usize] = Some(now);
        if !self.held.contains(&b) {
            self.held.push(b);
        }
        if cfg!(feature = "mirror-plus") && b == Button::ChannelUp && !repeat && matches!(self.top(), Screen::Browse) {
            self.page_out(PageOut::Mirror, now);
            return;
        }
        let combo_screens =
            matches!(self.top(), Screen::Browse | Screen::Probe | Screen::Auth | Screen::Item | Screen::Seasons);
        if !repeat && self.combo.press(b, now) && combo_screens {
            self.diag_focus = DIAG_REPORT;
            self.push(Screen::Diagnostics, now);
            return;
        }
        if b == Button::Exit && !repeat {
            self.request_exit("Exit");
            return;
        }
        match self.screens.last_mut() {
            Some(Screen::Diagnostics) => match b {
                Button::Back if !repeat => self.pop(now),
                Button::Up => self.diag_focus = self.diag_focus.saturating_sub(1),
                Button::Down => self.diag_focus = (self.diag_focus + 1).min(DIAG_BUTTONS - 1),
                Button::Ok if !repeat => match self.diag_focus {
                    DIAG_HUD => {
                        self.hud = !self.hud;
                        let state = if self.hud { "on" } else { "off" };
                        self.journal.log(ms(now), "info", &format!("frame counter {state}"));
                    }
                    DIAG_PROBE => self.push(Screen::Probe, now),
                    _ => self.report_requested = Some(AskedBy::Diagnostics),
                },
                _ => {}
            },
            Some(Screen::Auth) => match b {
                Button::Ok if !repeat => {
                    if let Some(auth) = &mut self.auth {
                        auth.retry_now();
                    }
                }
                Button::Back if !repeat && self.back.press(now) == BackAction::Exit => self.request_exit("Back"),
                _ => {}
            },
            Some(Screen::Browse) | None => {
                // Holding an arrow repeats it; OK and Back act once.
                if repeat && matches!(b, Button::Ok | Button::Back) {
                    return;
                }
                // Test builds: the blue button marks a moment of being lost
                // in the navigation test, where the page has no use for it.
                let page = self.browse.menu.selected;
                if b == Button::Blue && self.navigation_log.is_some() && !crate::pages::Pages::has_blue(page) {
                    if !repeat {
                        self.browse.focus_events.push(format!("LOST (blue button) at {}", self.browse.focus_text()));
                        self.journal.log(ms(now), "info", "navigation test: lost marker");
                        let text = tr(self.lang, "lostMarked");
                        self.browse.show_toast(text, now);
                    }
                    return;
                }
                let before = self.browse.menu.selected;
                let outcome = self.browse.press(b, now);
                self.note_section(before, now);
                self.outcome(outcome, now);
            }
            Some(Screen::Item | Screen::Seasons) if self.menu_over => {
                if !(repeat && matches!(b, Button::Ok | Button::Back)) {
                    self.press_menu_over(b, now);
                }
            }
            Some(Screen::Item) => {
                if repeat && matches!(b, Button::Ok | Button::Back) {
                    return;
                }
                let Some(id) = self.items.last().map(|p| p.id) else { return };
                let remembered = self.remembered(id);
                let Some(page) = self.items.last_mut() else { return };
                let outcome = page.press(b, remembered.as_deref(), now);
                self.item_outcome(outcome, now);
            }
            Some(Screen::Seasons) => {
                if repeat && matches!(b, Button::Ok | Button::Back) {
                    return;
                }
                let Some(page) = self.seasons.last_mut() else { return };
                let outcome = page.press(b, now);
                self.seasons_outcome(outcome, now);
            }
            Some(Screen::Player) => {
                let Some(p) = &mut self.player else { return };
                let outcome = p.press(b, repeat, &mut self.store, &*self.opener, now);
                self.player_outcome(outcome, now);
            }
            Some(Screen::Report(view)) => match b {
                Button::Back if !repeat => self.pop(now),
                Button::Left | Button::Up => view.page = view.page.saturating_sub(1),
                Button::Right | Button::Down | Button::Ok => {
                    view.page = (view.page + 1).min(view.pages.len().saturating_sub(1))
                }
                _ => {}
            },
            Some(Screen::Probe) => match b {
                Button::Back if !repeat => self.pop(now),
                Button::Ok => self.hold.down(now),
                _ => {}
            },
        }
    }

    /// A button press from the control channel (test builds): it acts like
    /// the remote but is not recorded as a remote key, so the table of codes
    /// shows only what the real remote sent.
    #[cfg(feature = "test-channel")]
    pub fn press(&mut self, b: Button, now: f64) {
        self.journal.log(ms(now), "ctrl", &format!("press {}", b.label()));
        self.log.push(now, format!("CONTROL PRESS {}", b.label()));
        self.pointer_moved_at = None;
        self.act(b, false, now);
        self.release(b, now);
        self.drain_focus_events(now);
    }

    /// The control channel moves the pointer, as the Magic Remote does; the
    /// point is in base units (1920×1080).
    #[cfg(feature = "test-channel")]
    pub fn pointer_to(&mut self, x: f32, y: f32, now: f64) {
        let (sx, sy) = self.pointer_scale;
        self.cursor = Some(((x / sx.max(1e-3)) as i32, (y / sy.max(1e-3)) as i32));
        self.pointer_moved(x, y, now);
        self.drain_focus_events(now);
    }

    /// The wheel pressed where the pointer is (control channel).
    #[cfg(feature = "test-channel")]
    pub fn click(&mut self, now: f64) {
        let Some((cx, cy)) = self.cursor else { return };
        let (x, y) = self.base_point(cx, cy);
        if !self.click_at(x, y, now) {
            self.act(Button::Ok, false, now);
            self.release(Button::Ok, now);
        }
        self.drain_focus_events(now);
    }

    /// Wheel notches where the pointer is (control channel).
    #[cfg(feature = "test-channel")]
    pub fn wheel_at_pointer(&mut self, notches: i32, now: f64) {
        let x = self.cursor.map_or(960.0, |(cx, cy)| self.base_point(cx, cy).0);
        self.wheel_on_screen(x, notches, now);
    }

    /// Opens a screen for the control channel: a menu section, the
    /// diagnostics screen, the probe screen over it, or a fresh report.
    #[cfg(feature = "test-channel")]
    pub fn go_to(&mut self, target: crate::control::Target, now: f64) {
        use crate::control::Target;
        self.journal.log(ms(now), "ctrl", &format!("screen {}", target.name()));
        while self.screens.len() > 1 {
            self.pop(now);
        }
        match target {
            Target::Page(id) if self.auth.is_none() => self.browse.select(id, now),
            Target::Page(_) => {}
            Target::Diagnostics | Target::Report | Target::Probe => {
                self.diag_focus = DIAG_REPORT;
                self.push(Screen::Diagnostics, now);
                match target {
                    Target::Probe => self.push(Screen::Probe, now),
                    Target::Report => self.report_requested = Some(AskedBy::Diagnostics),
                    _ => {}
                }
            }
        }
    }

    pub fn update(&mut self, now: f64) {
        for (id, how) in self.telling.update(now) {
            self.report_is(&id, how);
        }
        for line in std::mem::take(&mut self.telling.log) {
            self.journal.log(ms(now), "info", &line);
        }
        if self.hold.should_exit(now) {
            self.request_exit("OK held");
        }
        self.settle(now, false);
        // A section chosen in the menu forgets the cards a person's search
        // or a genre left (handleMenuSelect empties navHistory).
        if std::mem::take(&mut self.browse.chosen) {
            self.forget_cards();
        }
        // The TV's keyboard (proposal 16): opened by the microphone key
        // where the TV does not let the app listen by itself, closed once no
        // field takes its text.
        if self.listen(now) {
            self.text_input = Some(true);
            self.text_input_on = true;
            self.journal.log(ms(now), "info", "the TV's keyboard asked for");
        } else if self.text_input_on && !(*self.top() == Screen::Browse && self.browse.wants_text()) {
            self.text_input = Some(false);
            self.text_input_on = false;
            self.journal.log(ms(now), "info", "the TV's keyboard closed");
        }
        self.drain_focus_events(now);
        for page in &mut self.items {
            page.update(now);
            let imdb = page.details.as_ref().map_or(0, |d| d.imdb_id);
            if std::mem::take(&mut page.photos_expected) {
                self.people.expect(&page.people(), imdb);
            }
            if std::mem::take(&mut page.photos_wanted) {
                self.people.ask(&page.people(), imdb);
            }
        }
        self.people.update();
        for line in self.people.log.drain(..) {
            self.journal.log(ms(now), "info", &line);
        }
        let old = |at: f64| now - at > LEFT_FOR;
        self.left.card.take_if(|(_, at)| old(*at));
        self.left.seasons.take_if(|(_, at)| old(*at));
        self.left.search.take_if(|(_, at)| old(*at));
        self.left.player.take_if(|(_, at)| old(*at));
        // Another playback was asked for, or the page is back.
        if self.player.is_some() || self.left.picture.as_ref().is_some_and(|(_, at)| now - at > PICTURE_FOR) {
            self.let_picture_go();
        }
        self.releasing.retain_mut(|s| !s.released());
        // The player: events, timers, and the window once the last stream
        // let go of it.
        if let Some(p) = &mut self.player {
            if p.window.is_none()
                && p.wants_window()
                && self.releasing.is_empty()
                && self.left.picture.is_none()
                && let Some(w) = &self.video_window
            {
                p.attach(w, &*self.opener, now);
            }
            let outcome = p.update(&mut self.store, &*self.opener, now);
            let lines: Vec<String> = p.log.drain(..).collect();
            let trouble = p.trouble.take();
            for line in lines {
                self.journal.log(ms(now), "play", &line);
            }
            self.untold.extend(trouble.map(|why| (why, now)));
            if p.works() {
                self.telling.plays();
            }
            self.player_outcome(outcome, now);
        }
        // A look asked for just now is on its way from the next frame on.
        let looking = self.api.as_ref().is_some_and(Api::looking);
        if self.untold.first().is_some_and(|(_, at)| now > *at && !looking || now - at > LOOK_PATIENCE) {
            for (why, _) in std::mem::take(&mut self.untold) {
                self.trouble("Player", &why, now);
            }
        }
        // In the background (Home, another app) a stream that started while
        // loading is paused at once, as one already playing was.
        if !self.visible
            && let Some(p) = &mut self.player
            && p.playing
        {
            p.hidden(&mut self.store, now);
            self.journal.log(ms(now), "play", "paused: the app is in the background");
        }
        if self.player.as_ref().is_some_and(|p| p.phase == crate::player::Phase::System) {
            self.hand_to_tv(now);
        }
        if let Some(rx) = &self.tv_player
            && let Ok(result) = rx.try_recv()
        {
            self.tv_player = None;
            match result {
                Ok(()) => self.journal.log(ms(now), "play", "the TV's player took the stream"),
                Err(e) => {
                    let line = format!("the TV's player did not open: {e}");
                    self.journal.log(ms(now), "play", &line);
                    self.trouble("Player", &line, now);
                    let text = tr(self.lang, "systemPlayerFailed");
                    self.browse.show_toast(text, now);
                }
            }
        }
        self.preload(now);
        self.prepare(now);
        self.look_for_newer(now);
    }

    /// A newer version: asked for once a day, while nothing else is going on,
    /// and told of as often.
    fn look_for_newer(&mut self, now: f64) {
        let browsing = *self.top() == Screen::Browse && self.player.is_none();
        let quiet = browsing && self.browse.feed.rows.iter().any(|r| !r.items.is_empty());
        let unix = crate::probe::unix_now();
        self.newest.update(now, unix, quiet);
        for line in std::mem::take(&mut self.newest.log) {
            self.journal.log(ms(now), "info", &line);
        }
        let newer = self.newest.newer();
        self.browse.newer = newer.is_some();
        self.browse.pages.settings.set_newer(newer.map(|v| v.to_string()));
        // On the home screen, and not in place of another message.
        let b = &self.browse;
        let said = b.toast.as_ref().is_some_and(|(_, at)| now - at < b.toast_for);
        if quiet
            && now > TELL_AFTER
            && b.menu.selected == MenuId::Home
            && !b.menu_open()
            && !said
            && let Some(version) = self.newest.tell(unix)
        {
            let text = tr_with(self.lang, "newerOut", &[("a", &version.to_string())]);
            self.browse.show_long_toast(&text, now);
        }
        if let Some(Ok(result)) = self.store_opens.as_ref().map(|rx| rx.try_recv()) {
            self.store_opens = None;
            if let Err(e) = result {
                self.journal.log(ms(now), "info", &format!("Homebrew Channel did not open: {e}"));
                self.browse.show_long_toast(tr(self.lang, "storeFailed"), now);
            }
        }
    }

    /// The details of a card the focus rests on (UX proposal 15).
    fn preload(&mut self, now: f64) {
        if *self.top() != Screen::Browse || self.browse.menu_open() || now - self.browse.focus_since < PRELOAD_AFTER {
            return;
        }
        let Some(id) = self.browse.focused_item().map(|i| i.id) else { return };
        if self.preloaded == Some(id) {
            return;
        }
        self.preloaded = Some(id);
        if let Some(api) = &mut self.api
            && !api.cached(&Call::Details(id))
        {
            api.request(Call::Meta(id), Ticket::Preload { id });
        }
    }

    /// The stream prepared while "Play" has the focus (proposal 13): the
    /// title, its links, the position and the device are fetched, so OK
    /// only has to load the stream.
    fn prepare(&mut self, now: f64) {
        if let Some((_, at)) = &self.prepared
            && now - at >= PREPARED_FOR
        {
            self.prepared = None;
        }
        // The TV's own player gets the stream when asked, not before.
        if *self.top() != Screen::Item || self.menu_over || !self.local.builtin {
            return;
        }
        let Some(page) = self.items.last() else { return };
        let Some(since) = page.play_focus_since else { return };
        if now - since < PREPARE_AFTER || page.focus != crate::item::Focus::Play {
            return;
        }
        let Some(request) = page.play_request() else { return };
        if self.prepared.as_ref().is_some_and(|(p, _)| p.request == request) {
            return;
        }
        self.prepared = Some((Player::new(request, now, &self.store), now));
    }

    /// The app went to the background: playback pauses and keeps its place.
    pub fn hidden(&mut self, now: f64) {
        self.visible = false;
        if let Some(p) = &mut self.player {
            p.hidden(&mut self.store, now);
        }
        // The TV may end the app there without a word.
        self.save_home(now);
    }

    /// The app is in front again.
    fn returned(&mut self, now: f64) {
        self.visible = true;
        if let Some(p) = &mut self.player {
            p.returned(now);
        }
    }

    /// Before exiting: the player leaves its position and unloads.
    pub fn shutdown_player(&mut self, now: f64) {
        self.close_player(now);
        self.let_picture_go();
        self.prepared = None;
        self.store.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{
        DIAGNOSTICS_COMBO, SC_DOWN, SC_LEFT, SC_RETURN, SC_RIGHT, SC_UP, SC_WEBOS_BACK, SC_WEBOS_EXIT, SC_WEBOS_GREEN,
    };

    struct Names;
    impl KeyNames for Names {
        fn scancode_name(&self, scancode: i32) -> String {
            if scancode == SC_UP { "Up".into() } else { String::new() }
        }
        fn key_name(&self, _keycode: i32) -> String {
            String::new()
        }
    }

    fn key(down: bool, scancode: i32) -> Event {
        Event::Key { down, repeat: false, scancode, keycode: 0, modifiers: 0, source: None }
    }

    fn press(app: &mut App, scancode: i32, now: f64) {
        app.handle(&key(true, scancode), now, &Names);
        app.handle(&key(false, scancode), now + 0.05, &Names);
    }

    fn open_diagnostics(app: &mut App, start: f64) {
        for (i, b) in DIAGNOSTICS_COMBO.iter().enumerate() {
            let sc = match b {
                Button::Up => SC_UP,
                Button::Down => SC_DOWN,
                Button::Left => SC_LEFT,
                _ => SC_RIGHT,
            };
            press(app, sc, start + i as f64 * 0.2);
        }
    }

    /// Opens the probe screen: diagnostics, then its third button.
    fn open_probe(app: &mut App, start: f64) {
        open_diagnostics(app, start);
        press(app, SC_DOWN, start + 2.0);
        press(app, SC_DOWN, start + 2.1);
        press(app, SC_RETURN, start + 2.2);
        assert_eq!(*app.top(), Screen::Probe);
    }

    #[test]
    fn back_goes_to_the_menu_then_twice_exits_and_logs_codes() {
        let mut app = App::default();
        app.handle(&key(true, SC_WEBOS_BACK), 1.0, &Names);
        app.handle(&key(false, SC_WEBOS_BACK), 1.1, &Names);
        assert_eq!(app.browse.area, crate::browse::Area::Menu, "Back from the content opens the menu");
        assert!(!app.back.is_armed(1.5));
        assert_eq!(app.log.lines.back().unwrap().text, "KEY scancode 482 WEBOS_BACK · keycode 0x0 ?");
        assert_eq!(app.journal.entries().last().unwrap().text, "scancode 482 WEBOS_BACK · keycode 0x0 ? · mod 0x0");
        app.handle(&key(true, SC_WEBOS_BACK), 2.0, &Names);
        app.handle(&key(false, SC_WEBOS_BACK), 2.1, &Names);
        assert!(app.exit.is_none());
        assert!(app.back.is_armed(2.5));
        app.handle(&key(true, SC_WEBOS_BACK), 3.0, &Names);
        assert_eq!(app.exit.as_deref(), Some("Back"));
        let back = &app.seen.keys[0];
        assert_eq!((back.presses, back.releases), (3, 2));
    }

    /// An app whose home rows and grids have arrived.
    fn with_data() -> App {
        App { browse: crate::browse::tests::browse(), ..App::default() }
    }

    #[test]
    fn a_card_opens_over_the_rows_and_back_returns() {
        let mut app = with_data();
        press(&mut app, SC_RETURN, 1.0);
        assert_eq!(*app.top(), Screen::Item);
        assert_eq!(app.items.len(), 1);
        assert!(app.items[0].preview.is_some(), "the row's card shows at once");
        assert!(app.journal.entries().all(|e| !e.text.contains("1000")), "the card's id is not logged");
        assert!(app.exit.is_none(), "OK on the browsing screens never exits");
        app.update(10.0);
        assert!(app.exit.is_none());
        // Left from the first button: the side menu over the card; Right
        // back to the card; Back closes it.
        press(&mut app, SC_LEFT, 11.0);
        assert!(app.menu_over && app.browse.menu_open());
        press(&mut app, SC_RIGHT, 11.1);
        assert!(!app.menu_over && *app.top() == Screen::Item);
        press(&mut app, SC_WEBOS_BACK, 12.0);
        assert_eq!(*app.top(), Screen::Browse);
        assert!(app.items.is_empty());
    }

    #[test]
    fn back_from_a_genre_returns_to_the_card_and_then_to_the_place() {
        let mut app = with_data();
        app.browse.select(MenuId::Movies, 0.5);
        app.update(0.6);
        let section = MenuId::Movies.section().unwrap().index();
        app.browse.feed.grids[section].filters.year = Some(1999);
        app.browse.focus_grid(20, 0.7, true);
        let (count, version) = (app.browse.feed.grids[section].items.len(), app.browse.feed.grids[section].version);
        assert!(count > 20);
        // A card, its full information, a genre of films there.
        press(&mut app, SC_RETURN, 1.0);
        let id = app.items[0].id;
        app.items[0].expanded = true;
        let genre = |id| crate::item::Outcome::Genre { id, kind: "movie".into() };
        app.item_outcome(genre(5), 2.0);
        app.update(2.1);
        let grid = &app.browse.feed.grids[section];
        assert_eq!(
            (app.top(), grid.filters.genre, grid.filters.year, grid.items.len()),
            (&Screen::Browse, Some(5), None, 0)
        );
        assert!(app.browse.grids[section].index == 0 && app.nav.len() == 1);
        // Back, though there is nothing yet: the card as it was; the page
        // under it changes when the card has covered it.
        press(&mut app, SC_WEBOS_BACK, 3.0);
        assert!(*app.top() == Screen::Item && app.items[0].id == id && app.items[0].expanded);
        app.update(3.1);
        assert_eq!(app.browse.feed.grids[section].filters.genre, Some(5));
        app.update(4.5);
        let grid = &app.browse.feed.grids[section];
        assert_eq!((grid.filters.year, grid.items.len(), app.browse.grids[section].index), (Some(1999), count, 20));
        assert!(grid.version > version, "a late answer for the genre is not taken for it");
        // Again, now another card from the genre's list, and a genre of
        // series from there; and quickly back all the way.
        app.item_outcome(genre(5), 5.0);
        app.open_item(4242, None, 5.1);
        app.item_outcome(crate::item::Outcome::Genre { id: 6, kind: "serial".into() }, 5.2);
        app.update(5.3);
        assert_eq!((app.browse.menu.selected, app.browse.over_card), (MenuId::Series, Some(MenuId::Series)));
        press(&mut app, SC_WEBOS_BACK, 5.4);
        assert_eq!(app.items.last().unwrap().id, 4242);
        press(&mut app, SC_WEBOS_BACK, 5.5);
        assert_eq!((app.top(), app.browse.menu.selected), (&Screen::Browse, MenuId::Movies));
        assert_eq!(app.browse.feed.grids[section].filters.genre, Some(5));
        press(&mut app, SC_WEBOS_BACK, 5.6);
        assert_eq!(app.items.last().unwrap().id, id);
        app.items[0].expanded = false;
        press(&mut app, SC_WEBOS_BACK, 5.7);
        assert_eq!((app.top(), app.browse.grids[section].index), (&Screen::Browse, 20), "where the card was opened");
        assert_eq!(app.browse.feed.grids[section].filters.year, Some(1999));
        press(&mut app, SC_WEBOS_BACK, 5.8);
        assert!(app.browse.menu_open(), "and here Back opens the menu again");
    }

    #[test]
    fn a_section_chosen_after_a_genre_forgets_the_card() {
        let mut app = with_data();
        press(&mut app, SC_RETURN, 1.0);
        let section = MenuId::Movies.section().unwrap().index();
        let count = app.browse.feed.grids[section].items.len();
        app.item_outcome(crate::item::Outcome::Genre { id: 5, kind: "movie".into() }, 2.0);
        app.update(2.1);
        assert_eq!(app.browse.feed.grids[section].filters.genre, Some(5));
        app.browse.select(MenuId::Home, 3.0);
        app.update(3.1);
        assert!(app.nav.is_empty() && app.browse.over_card.is_none());
        let grid = &app.browse.feed.grids[section];
        assert_eq!((grid.filters.genre, grid.items.len()), (None, count), "the catalogue is as it was");
        press(&mut app, SC_WEBOS_BACK, 3.2);
        assert!(app.browse.menu_open());
    }

    #[test]
    fn a_film_plays_and_leaving_marks_the_position() {
        let mut app = with_data();
        press(&mut app, SC_RETURN, 1.0);
        let d = crate::details::parse_details(crate::details::tests::MOVIE.as_bytes()).unwrap();
        let id = app.items[0].id;
        let answer = Ok(Arc::new(Data::Details(Box::new(crate::details::Details {
            item: crate::kinopub::Item { id, ..d.item.clone() },
            ..d
        }))));
        app.page_answer(&Ticket::Details { id }, &answer, 1.5);
        press(&mut app, SC_RETURN, 2.0);
        assert_eq!(*app.top(), Screen::Player);
        assert!(app.player.as_ref().is_some_and(|p| p.phase == crate::player::Phase::Preparing));
        // Back while preparing leaves at once.
        press(&mut app, SC_WEBOS_BACK, 2.5);
        assert_eq!(*app.top(), Screen::Item);
        assert!(app.player.is_none());
    }

    #[test]
    fn remote_keys_hide_the_pointer() {
        let mut app = App::default();
        press(&mut app, SC_RIGHT, 1.0);
        assert!(app.hide_pointer, "a key hides the pointer");
        app.hide_pointer = false;
        // Once webOS says it is hidden, keys do not ask again.
        app.handle(&key(true, crate::input::SC_WEBOS_CURSOR_HIDE), 2.0, &Names);
        press(&mut app, SC_RIGHT, 2.1);
        assert!(!app.hide_pointer);
        // Moving the remote shows it; the next key hides it again.
        app.handle(&key(true, crate::input::SC_WEBOS_CURSOR_SHOW), 3.0, &Names);
        press(&mut app, SC_LEFT, 3.1);
        assert!(app.hide_pointer);
    }

    #[test]
    fn exit_button_and_quit_close_at_once() {
        let mut app = App::default();
        app.handle(&key(true, SC_WEBOS_EXIT), 1.0, &Names);
        assert_eq!(app.exit.as_deref(), Some("Exit"));
        let mut app = App::default();
        app.handle(&Event::Quit, 1.0, &Names);
        assert_eq!(app.exit.as_deref(), Some("SDL_QUIT"));
    }

    #[test]
    fn holding_ok_exits_only_on_the_probe_screen() {
        let mut app = App::default();
        open_probe(&mut app, 0.0);
        app.handle(&key(true, SC_RETURN), 10.0, &Names);
        app.update(12.9);
        assert!(app.exit.is_none());
        app.update(13.1);
        assert_eq!(app.exit.as_deref(), Some("OK held"));

        let mut app = App::default();
        open_diagnostics(&mut app, 0.0);
        app.handle(&key(true, SC_RETURN), 5.0, &Names);
        app.update(9.0);
        assert!(app.exit.is_none());
        assert_eq!(app.report_requested, Some(AskedBy::Diagnostics));
    }

    #[test]
    fn diagnostics_buttons_send_report_toggle_counter_and_open_probe() {
        let mut app = App::default();
        open_diagnostics(&mut app, 0.0);
        assert_eq!(app.diag_focus, DIAG_REPORT);
        assert_eq!(app.hud, cfg!(feature = "test-channel"), "an ordinary build starts without the counter");
        let shown = app.hud;
        press(&mut app, SC_DOWN, 3.0);
        press(&mut app, SC_RETURN, 3.1);
        assert_eq!(app.hud, !shown, "OK on the second button switches the counter");
        assert_eq!(app.report_requested, None);
        press(&mut app, SC_DOWN, 3.2);
        press(&mut app, SC_DOWN, 3.3);
        assert_eq!(app.diag_focus, DIAG_PROBE, "stops at the last button");
        press(&mut app, SC_RETURN, 3.4);
        assert_eq!(*app.top(), Screen::Probe);
        press(&mut app, SC_WEBOS_BACK, 4.0);
        assert_eq!(*app.top(), Screen::Diagnostics);
        press(&mut app, SC_WEBOS_BACK, 4.1);
        assert_eq!(*app.top(), Screen::Browse);
        assert!(app.exit.is_none());
    }

    #[test]
    fn pointer_click_is_ok() {
        let click = |down| Event::MouseButton { down, button: 1, clicks: 1, x: 10, y: 10 };
        let mut app = App::default();
        open_probe(&mut app, 0.0);
        app.handle(&click(true), 10.0, &Names);
        assert!(app.seen.find(Button::Ok).is_some());
        app.handle(&click(false), 10.2, &Names);
        assert!(app.held.is_empty());
        // Held for 3 s it is the fallback exit, as OK is.
        app.handle(&click(true), 11.0, &Names);
        app.update(14.1);
        assert_eq!(app.exit.as_deref(), Some("OK held"));
        // On diagnostics a click sends the report, as OK does.
        let mut app = App::default();
        open_diagnostics(&mut app, 0.0);
        app.handle(&click(true), 5.0, &Names);
        assert_eq!(app.report_requested, Some(AskedBy::Diagnostics));
        // Other buttons are not OK.
        let mut app = App::default();
        app.handle(&Event::MouseButton { down: true, button: 3, clicks: 1, x: 0, y: 0 }, 1.0, &Names);
        assert!(app.seen.find(Button::Ok).is_none());
    }

    #[test]
    fn releasing_ok_cancels_hold() {
        let mut app = App::default();
        app.handle(&key(true, SC_RETURN), 1.0, &Names);
        app.handle(&key(false, SC_RETURN), 2.0, &Names);
        app.update(10.0);
        assert!(app.exit.is_none());
        assert!(app.held.is_empty());
    }

    #[test]
    fn combo_opens_diagnostics_and_back_closes_screens() {
        let mut app = App::default();
        open_diagnostics(&mut app, 0.0);
        assert_eq!(*app.top(), Screen::Diagnostics);
        assert!(app.journal.entries().any(|e| e.text == "screen diagnostics opened"));
        let view = ReportView {
            id: "ABC123".into(),
            sending: Sending::Nowhere,
            pages: vec![vec!["a".into()], vec!["b".into()]],
            page: 0,
        };
        app.push(Screen::Report(view), 2.0);
        press(&mut app, SC_RIGHT, 2.1);
        press(&mut app, SC_RIGHT, 2.2);
        match app.top() {
            Screen::Report(v) => assert_eq!(v.page, 1, "stops at the last page"),
            other => panic!("{other:?}"),
        }
        press(&mut app, SC_WEBOS_BACK, 2.3);
        assert_eq!(*app.top(), Screen::Diagnostics);
        press(&mut app, SC_WEBOS_BACK, 2.4);
        assert_eq!(*app.top(), Screen::Browse);
        assert!(app.exit.is_none(), "Back on other screens does not arm the exit");
        assert!(!app.back.is_armed(2.5));
    }

    #[test]
    fn pointer_on_browsing_screens_hovers_clicks_and_scrolls() {
        use crate::browse::{ROW_CARDS_Y, Target};
        // A 1280×720 window: 1.5 base units per window pixel.
        let mut app = App { pointer_scale: (1.5, 1.5), ..with_data() };
        let b = &app.browse;
        let (x, y) = (b.card_x(1, 2, 0.0) + 20.0, b.row_y(1, 0.0) + ROW_CARDS_Y + 20.0);
        assert_eq!(b.hit(x, y, 0.0), Some(Target::HomeCard(1, 2)));
        let (wx, wy) = ((x / 1.5) as i32, (y / 1.5) as i32);
        app.handle(&Event::MouseMotion { x: 5, y: 5 }, 0.5, &Names);
        assert_eq!((app.browse.home.row, app.browse.home.col), (0, 0), "the first position is not a move");
        app.handle(&Event::MouseMotion { x: wx, y: wy }, 1.0, &Names);
        assert_eq!((app.browse.home.row, app.browse.home.col), (1, 2), "hover focuses the card");
        app.handle(&Event::MouseButton { down: true, button: 1, clicks: 1, x: wx, y: wy }, 2.0, &Names);
        assert_eq!(*app.top(), Screen::Item, "a click opens the card");
        press(&mut app, SC_WEBOS_BACK, 2.5);
        app.handle(&Event::MouseWheel { x: 0, y: -2, flipped: false }, 3.0, &Names);
        assert_eq!(app.browse.home.scroll_y.target(), app.browse.rows_scroll_for(1), "a row further");
        // A click on empty space does nothing.
        let mut app = with_data();
        app.browse.pointer_active = true;
        app.handle(&Event::MouseButton { down: true, button: 1, clicks: 1, x: 1900, y: 8 }, 1.0, &Names);
        assert!(app.browse.toast.is_none());
    }

    #[cfg(feature = "test-channel")]
    #[test]
    fn control_presses_act_but_are_not_remote_keys() {
        use crate::control::Target;
        let mut app = App::default();
        for b in DIAGNOSTICS_COMBO {
            app.press(b, 1.0);
        }
        assert_eq!(*app.top(), Screen::Diagnostics);
        assert!(app.seen.keys.is_empty(), "synthetic presses are not remote codes");
        app.press(Button::Ok, 2.0);
        assert_eq!(app.report_requested, Some(AskedBy::Diagnostics));
        app.report_requested = None;
        app.go_to(Target::Probe, 3.0);
        assert_eq!(app.screens, vec![Screen::Browse, Screen::Diagnostics, Screen::Probe]);
        app.go_to(Target::Report, 4.0);
        assert_eq!(*app.top(), Screen::Diagnostics);
        assert_eq!(app.report_requested, Some(AskedBy::Diagnostics));
        let view = ReportView { id: "ABC123".into(), sending: Sending::Nowhere, pages: vec![vec![]], page: 0 };
        app.push(Screen::Report(view), 4.5);
        app.go_to(Target::Diagnostics, 5.0);
        assert_eq!(app.screens, vec![Screen::Browse, Screen::Diagnostics]);
        app.go_to(Target::Page(crate::browse::MenuId::Movies), 5.5);
        assert_eq!(app.screens, vec![Screen::Browse]);
        assert_eq!(app.browse.page_name(), "grid");
        assert!(app.journal.entries().any(|e| e.kind == "ctrl" && e.text == "press OK"));
        // Holding is not simulated: a synthetic OK never closes the app.
        app.go_to(Target::Probe, 6.0);
        app.press(Button::Ok, 6.0);
        app.update(20.0);
        assert!(app.exit.is_none());
    }

    #[test]
    fn flash_fades_and_pointer_is_tracked() {
        let mut app = App::default();
        app.handle(&key(true, SC_UP), 5.0, &Names);
        assert!(app.flash(Button::Up, 5.0) > 0.99);
        assert_eq!(app.flash(Button::Up, 6.0), 0.0);
        assert_eq!(app.seen.keys[0].label, "82 Up · 0x0 ?");
        for i in 0..3 {
            app.handle(&Event::MouseMotion { x: 100 + i, y: 50 }, 6.0, &Names);
        }
        assert_eq!(app.cursor, Some((102, 50)));
        assert_eq!(app.log.lines.back().unwrap().repeats, 3);
    }

    #[test]
    fn a_new_folder_s_name_can_be_spoken() {
        let mut app = with_data();
        app.listener = Box::new(|_| Voice::pretend("на выходные", std::time::Duration::ZERO));
        app.browse.select(MenuId::Bookmarks, 0.5);
        app.update(0.6);
        let dialog = |app: &App| match &app.browse.pages.bookmarks.dialog {
            Some(crate::bookmarks_page::Dialog::Create { keyboard, name, .. }) => (keyboard.is_some(), name.clone()),
            d => panic!("{d:?}"),
        };
        let naming = crate::keyboard::Keyboard::new(crate::i18n::Lang::Ru, "", 60);
        app.browse.pages.bookmarks.dialog =
            Some(crate::bookmarks_page::Dialog::Create { focus: 0, keyboard: Some(naming), name: String::new() });
        press(&mut app, SC_WEBOS_GREEN, 1.0);
        assert!(app.browse.pages.bookmarks.hearing.is_some());
        let begun = std::time::Instant::now();
        while app.browse.pages.bookmarks.hearing.is_some() && begun.elapsed().as_secs() < 5 {
            app.update(1.1);
        }
        assert_eq!(dialog(&app), (true, "На выходные".to_owned()));
        assert!(app.voice.is_none() && app.text_input.is_none() && app.browse.pages.search.query.is_empty());
        // Where the TV does not let the app listen, its keyboard opens.
        app.listener = Box::new(|_| Voice::refused());
        press(&mut app, SC_WEBOS_GREEN, 2.0);
        app.update(2.1);
        assert_eq!(app.text_input, Some(true));
    }

    #[test]
    fn spoken_words_are_searched_for_and_never_logged() {
        let mut app = with_data();
        app.listener = Box::new(|_| Voice::pretend("ночной прилив", std::time::Duration::ZERO));
        app.browse.select(MenuId::Search, 0.5);
        app.update(0.6);
        // One press of the green key, wherever the focus is.
        press(&mut app, SC_WEBOS_GREEN, 1.0);
        assert!(app.browse.pages.search.hearing.is_some());
        let begun = std::time::Instant::now();
        while app.browse.pages.search.hearing.is_some() && begun.elapsed().as_secs() < 5 {
            app.update(1.1);
        }
        let page = &app.browse.pages.search;
        assert_eq!((page.query.as_str(), app.voice.is_none(), app.text_input), ("ночной прилив", true, None));
        assert!(app.journal.entries().all(|e| !e.text.contains("прилив")));
        // Found: the results take the page.
        app.browse.pages.search.tick(1.2);
        let ticket = app.browse.pages.search.wanted.pop().unwrap().1;
        let items = vec![crate::kinopub::Item { id: 7, ..Default::default() }];
        app.browse.pages.search.answer(&ticket, &Ok(Arc::new(crate::api::Data::Items(items))));
        assert!(app.browse.pages.search.wide);
        // Any key ends the listening; so does leaving for another section.
        app.listener = Box::new(|_| Voice::pretend("долго", std::time::Duration::from_secs(9)));
        for leave in [false, true] {
            press(&mut app, SC_WEBOS_GREEN, 2.0);
            app.update(2.1);
            assert!(app.voice.is_some());
            if leave {
                app.browse.select(MenuId::Home, 2.2);
            } else {
                press(&mut app, SC_WEBOS_BACK, 2.2);
            }
            app.update(2.3);
            app.update(2.4);
            assert!(app.voice.is_none() && app.browse.pages.search.hearing.is_none(), "{leave}");
        }
    }

    #[test]
    fn the_tv_s_keyboard_types_into_the_search() {
        let mut app = with_data();
        // The TV does not let the app listen by itself.
        app.listener = Box::new(|_| Voice::refused());
        app.browse.select(MenuId::Search, 0.5);
        app.update(0.6);
        // The microphone key on the on-screen keyboard's last row.
        app.browse.pages.search.keyboard.row = 4;
        app.browse.pages.search.keyboard.col = 2;
        press(&mut app, SC_RETURN, 1.0);
        app.update(1.1);
        assert_eq!(app.text_input.take(), Some(true));
        app.handle(&Event::TextInput("ma".into()), 2.0, &Names);
        assert_eq!(app.browse.pages.search.query, "ma");
        assert!(app.journal.entries().all(|e| !e.text.contains("ma\"")), "the words are not logged");
        // Leaving the words closes it.
        press(&mut app, SC_WEBOS_BACK, 3.0);
        app.update(3.1);
        assert_eq!(app.text_input.take(), Some(false));
    }

    /// A TV of 2016 with webOS 3.4.3, 1 Jan 2027: it has no service for
    /// speech, and asked for its keyboard LG's SDL ended the app.
    #[test]
    fn a_tv_that_neither_listens_nor_has_a_keyboard_says_so() {
        let mut app = with_data();
        app.tv_keyboard = false;
        app.listener = Box::new(|_| Voice::refused());
        app.browse.select(MenuId::Search, 0.5);
        app.update(0.6);
        let asked = |app: &App| app.journal.entries().filter(|e| e.text.contains("is asked to listen")).count();
        // The green key, once more when the answer is known, and the
        // microphone key.
        for (i, by_key) in [false, false, true].into_iter().enumerate() {
            let now = 1.0 + i as f64;
            if by_key {
                (app.browse.pages.search.keyboard.row, app.browse.pages.search.keyboard.col) = (4, 2);
            }
            press(&mut app, if by_key { SC_RETURN } else { SC_WEBOS_GREEN }, now);
            app.update(now + 0.1);
            app.update(now + 0.2);
            assert_eq!(app.text_input, None, "the TV's keyboard is not asked for");
            let page = &app.browse.pages.search;
            assert!(page.hearing.is_none());
            assert_eq!(page.not_heard(now + 0.2), Some("voiceNone"));
            assert_eq!(asked(&app), 1, "the TV is asked once");
        }
        // The words can be typed as before, and the page be left.
        (app.browse.pages.search.keyboard.row, app.browse.pages.search.keyboard.col) = (1, 0);
        press(&mut app, SC_RETURN, 5.0);
        assert_eq!(app.browse.pages.search.query.chars().count(), 1);
        assert_eq!(app.browse.pages.search.not_heard(5.0), None);
        app.browse.select(MenuId::Home, 6.0);
        app.update(6.1);
        assert_eq!(app.text_input, None);
    }

    #[test]
    fn recent_searches_outlive_the_app_but_not_the_user() {
        struct Nobody;
        impl Transport for Nobody {
            fn send(&self, _: &crate::net::Request) -> Result<crate::net::Response, crate::net::NetError> {
                Err(crate::net::NetError::Connection("no network in tests".into()))
            }
        }
        let dir = std::env::temp_dir().join(format!("kpuppy-signout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let started = |dir: &PathBuf| {
            let mut app = App::default();
            let base = String::from("https://api.invalid");
            let transport: Arc<dyn Transport> = Arc::new(Nobody);
            app.connect(
                Network { transport, base, dir: Some(dir.clone()), hardware: String::new(), photos: None },
                0.0,
            );
            app
        };
        started(&dir).browse.pages.search.recent.borrow_mut().add("маяк");
        let mut app = started(&dir);
        let words = |app: &App| app.browse.pages.search.recent.borrow().words.clone();
        assert_eq!(words(&app), ["маяк"]);
        // The server ended the session: the same user signs in again.
        app.sign_out(Some("sessionEnded"), 1.0);
        assert_eq!(words(&app), ["маяк"]);
        app.sign_out(None, 2.0);
        assert!(words(&app).is_empty() && words(&started(&dir)).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_tv_s_language_gives_way_to_the_chosen_one() {
        let mut app = App::default();
        app.set_tv_language(Lang::En, 1.0);
        assert_eq!(app.lang, Lang::En);
        app.browse.pages.settings.local.language = Some("ru".into());
        app.settings_changed(2.0);
        app.set_tv_language(Lang::En, 3.0);
        assert_eq!((app.lang, app.browse.lang), (Lang::Ru, Lang::Ru));
    }

    #[test]
    fn a_playback_that_failed_before_ok_is_begun_anew() {
        use crate::item::PlayRequest;
        use crate::player::{Phase, Problem};
        let mut app = App::default();
        for (phase, taken) in
            [(Phase::Loading, Phase::Loading), (Phase::Failed(Problem::NoConnection), Phase::Preparing)]
        {
            let from = crate::item::From::Ask;
            let request = PlayRequest { id: 7, season: None, episode: None, quality: None, video: Some(1), from };
            let mut ahead = Player::new(request.clone(), 0.0, &app.store);
            ahead.phase = phase;
            app.prepared = Some((ahead, 1.0));
            app.play(request, 2.0);
            assert_eq!(app.player.as_ref().unwrap().phase, taken);
        }
    }

    #[test]
    fn an_error_is_told_with_what_the_look_found() {
        struct Refusing;
        impl Transport for Refusing {
            fn send(&self, r: &crate::net::Request) -> Result<crate::net::Response, crate::net::NetError> {
                if !r.url.contains("cdn") {
                    return Err(crate::net::NetError::Timeout);
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
                Ok(crate::net::Response { status: 403, body: vec![], elapsed: Default::default() })
            }
        }
        let mut app = App::default();
        let (transport, base) = (Arc::new(Refusing), String::from("https://api.invalid"));
        app.connect(Network { transport, base, dir: None, hardware: String::new(), photos: None }, 0.0);
        let url = || "https://cdn/secret/9.m3u8".to_owned();
        let look = |app: &mut App| {
            let call = Call::Look(url(), std::time::Duration::from_secs(1));
            app.api.as_mut().unwrap().request(call, Ticket::Look(1));
        };
        let inside = |app: &mut App| app.api.as_mut().unwrap().request(Call::Inside(url()), Ticket::Inside);
        for (ask, found) in [
            (&look as &dyn Fn(&mut App), "answer the app itself: playlist 403 “” from cdn"),
            (&inside, "inside the stream: the playlist: HTTP 403"),
        ] {
            app.untold.push(("refused".into(), 1.0));
            app.update(1.0);
            ask(&mut app);
            app.update(1.1);
            assert_eq!(app.untold.len(), 1, "the look is under way");
            let begun = std::time::Instant::now();
            while app.api.as_ref().unwrap().looking() && begun.elapsed().as_secs() < 5 {
                app.network(1.2);
            }
            assert!(app.journal.entries().any(|e| e.text.ends_with(found)));
            app.update(1.3);
            assert!(app.untold.is_empty());
        }
        // One that never ends does not keep it for good.
        look(&mut app);
        app.untold.push(("refused".into(), 2.0));
        app.update(3.0);
        assert_eq!(app.untold.len(), 1);
        app.update(2.1 + LOOK_PATIENCE);
        assert!(app.untold.is_empty());
    }

    #[test]
    fn typed_text_is_not_kept() {
        let mut app = App::default();
        app.handle(&Event::TextInput("secret".into()), 1.0, &Names);
        assert_eq!(app.log.lines.back().unwrap().text, "TEXT INPUT");
        assert!(app.journal.entries().all(|e| !e.text.contains("secret")));
    }

    #[test]
    fn window_events_toggle_visibility() {
        let mut app = App::default();
        app.handle(&Event::Window { event: window_event::HIDDEN, data1: 0, data2: 0 }, 1.0, &Names);
        assert!(!app.visible);
        app.handle(&Event::Window { event: window_event::SHOWN, data1: 0, data2: 0 }, 2.0, &Names);
        assert!(app.visible);
        app.handle(&Event::Window { event: window_event::SIZE_CHANGED, data1: 1280, data2: 720 }, 3.0, &Names);
        assert!(app.size_changed);
        assert_eq!(app.log.lines.back().unwrap().text, "WINDOW SIZE_CHANGED 1280×720");
        app.handle(&Event::Other(0x103), 4.0, &Names);
        assert_eq!(app.log.lines.back().unwrap().text, "EVENT APP_WILLENTERBACKGROUND (0x103)");
        app.handle(&Event::Other(0x104), 5.0, &Names);
        assert!(app.visible, "the window's word counts");
        app.app_events = true;
        app.handle(&Event::Other(0x104), 6.0, &Names);
        assert!(!app.visible);
        app.handle(&Event::Other(0x106), 7.0, &Names);
        assert!(app.visible);
    }
}
