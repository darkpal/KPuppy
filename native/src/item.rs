//! The title's card (src/screens/ItemScreen.tsx): what the screen shows and
//! how the remote and the pointer move through it. Drawing is in
//! src/item_ui.rs; requests go out through `wanted` and come back through
//! `answer`, as with the browsing screens.
//!
//! The card opens at once with what the row's card knew (the web app's
//! `preview`) and fills in when the details arrive. Its buttons, in order:
//! play (or continue an episode), the film's version, the seasons, "I'm
//! watching" (series), bookmarks, the trailer. Up from play opens the
//! quality list, down opens the full information with the similar titles.

use std::cell::{Cell, RefCell};

use crate::api::{Answer, Call, Data, Ticket};
use crate::details::{self, ContinueAction, Details, Folder, Video};
use crate::input::Button;
use crate::kinopub::Item;

/// Where the focus is on the card (FocusArea).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Play,
    Version,
    VersionSelect,
    Seasons,
    Watching,
    Watchlist,
    Trailer,
    QualitySelect,
    Genres,
    Cast,
    /// The full information without people to focus: it scrolls.
    Details,
    Similar,
}

impl Focus {
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn name(self) -> &'static str {
        match self {
            Focus::Play => "play",
            Focus::Version => "version",
            Focus::VersionSelect => "version-list",
            Focus::Seasons => "seasons",
            Focus::Watching => "watching",
            Focus::Watchlist => "bookmarks",
            Focus::Trailer => "trailer",
            Focus::QualitySelect => "quality-list",
            Focus::Genres => "genres",
            Focus::Cast => "cast",
            Focus::Details => "details",
            Focus::Similar => "similar",
        }
    }
}

/// What playing asks for (handlePlay's arguments).
#[derive(Clone, Debug, PartialEq)]
pub struct PlayRequest {
    pub id: u64,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub quality: Option<String>,
    /// A film's version, when it has several.
    pub video: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    None,
    Back,
    /// The focus goes to the side menu.
    Menu,
    Play(PlayRequest),
    Seasons,
    /// A similar title: its own card opens over this one.
    Open(Item),
    Genre {
        id: u64,
        kind: String,
    },
    /// An actor or director: a search for them (pushPersonSearch).
    Person {
        name: String,
        director: bool,
    },
    Trailer {
        url: String,
        title: String,
    },
}

/// The bookmark folders dialog (FolderDialog).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folders {
    pub list: Vec<Folder>,
    /// Folders this title is in.
    pub marked: Vec<u64>,
    pub focus: usize,
}

/// Something the pointer can reach, as drawn in the last frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Button(Focus),
    QualityHint,
    Option(usize),
    Genre(usize),
    Cast(usize),
    /// A director's name: the pointer only, as in the web app.
    Director(usize),
    Similar(usize),
    Folder(usize),
    OpenDetails,
    CloseDetails,
    /// Outside a dropdown or the dialog: closes it.
    Backdrop,
}

/// Seconds the details may take before the card shows an error (the web
/// app's safety timer).
/// The full information's slide (.item-details-page transform, 260 ms).
pub const DETAILS_SLIDE: f64 = 0.26;
const LOAD_TIMEOUT: f64 = 25.0;
/// People on the summary (the full information shows them all).
pub const SUMMARY_CAST: usize = 6;
pub const GENRES_SHOWN: usize = 8;
/// The full information scrolls by this much per step.
pub const SCROLL_STEP: f32 = 260.0;

pub struct ItemPage {
    pub id: u64,
    /// The row's card: title, year, ratings while the details load.
    pub preview: Option<Item>,
    pub details: Option<Details>,
    pub failed: Option<String>,
    pub focus: Focus,
    pub quality: Option<String>,
    /// The chosen version of a film (its number).
    pub version: u32,
    /// The highlighted line of an open list (quality or version).
    pub dropdown: usize,
    pub similar: Vec<Item>,
    similar_requested: bool,
    pub similar_focus: usize,
    /// Columns of the similar titles, as last drawn.
    pub similar_columns: Cell<usize>,
    /// The genre or person in focus.
    pub meta_focus: usize,
    pub in_watchlist: bool,
    pub watchlist_busy: bool,
    pub folders: Option<Folders>,
    pub folders_busy: bool,
    /// The two answers the dialog waits for (getBookmarkFolders, getItemFolders).
    folders_wait: (Option<Vec<Folder>>, Option<Vec<u64>>),
    /// The full information is open.
    pub expanded: bool,
    /// 0: the summary, 1: the full information; glides between them.
    pub details_anim: crate::anim::Tween,
    /// Its scroll position, base units (the drawing keeps it in range).
    pub scroll: Cell<f32>,
    pub scroll_max: Cell<f32>,
    pub wanted: Vec<(Call, Ticket)>,
    /// The media id whose files and subtitles were asked for.
    links_for: Vec<String>,
    pub opened_at: f64,
    /// Pointer targets of the last frame (base units): x, y, w, h.
    pub hits: RefCell<Vec<([f32; 4], Hit)>>,
    /// The pointer took the focus since the last key.
    pub pointer_active: bool,
    pointer_anchor: Option<(f32, f32)>,
    /// Since when the focus is on "Play" (stream preparation, proposal 13).
    pub play_focus_since: Option<f64>,
    /// When the details last came, for the fade of the banner.
    pub loaded_at: f64,
}

fn is_series_kind(kind: &str) -> bool {
    matches!(kind, "serial" | "docuserial" | "tvshow")
}

impl ItemPage {
    pub fn new(id: u64, preview: Option<Item>, now: f64) -> ItemPage {
        let mut page = ItemPage {
            id,
            preview,
            details: None,
            failed: None,
            focus: Focus::Play,
            quality: None,
            version: 1,
            dropdown: 0,
            similar: Vec::new(),
            similar_requested: false,
            similar_focus: 0,
            similar_columns: Cell::new(6),
            meta_focus: 0,
            in_watchlist: false,
            watchlist_busy: false,
            folders: None,
            folders_busy: false,
            folders_wait: (None, None),
            expanded: false,
            details_anim: crate::anim::Tween::new(0.0),
            scroll: Cell::new(0.0),
            scroll_max: Cell::new(0.0),
            wanted: Vec::new(),
            links_for: Vec::new(),
            opened_at: now,
            hits: RefCell::new(Vec::new()),
            pointer_active: false,
            pointer_anchor: None,
            play_focus_since: Some(now),
            loaded_at: now,
        };
        page.wanted.push((Call::Details(id), Ticket::Details { id }));
        page
    }

    /// Asks for the details again (after playing: progress changed).
    pub fn reload(&mut self) {
        self.wanted.push((Call::Details(self.id), Ticket::Details { id: self.id }));
    }

    pub fn update(&mut self, now: f64) {
        if self.details.is_none() && self.failed.is_none() && now - self.opened_at > LOAD_TIMEOUT {
            self.failed = Some("timeout".into());
        }
    }

    pub fn title(&self) -> &str {
        self.details
            .as_ref()
            .map(|d| d.item.title.as_str())
            .or(self.preview.as_ref().map(|p| p.title.as_str()))
            .unwrap_or("")
    }

    pub fn kind(&self) -> &str {
        self.details
            .as_ref()
            .map(|d| d.item.kind.as_str())
            .or(self.preview.as_ref().map(|p| p.kind.as_str()))
            .unwrap_or("")
    }

    pub fn has_seasons(&self) -> bool {
        match &self.details {
            Some(d) => d.is_series(),
            None => is_series_kind(self.kind()),
        }
    }

    pub fn versions(&self) -> &[Video] {
        self.details.as_ref().map_or(&[], |d| d.versions())
    }

    /// The film's chosen version, or its only video, or the first episode
    /// (videoData).
    pub fn video(&self) -> Option<&Video> {
        let d = self.details.as_ref()?;
        details::find_video(&d.videos, Some(self.version))
            .or_else(|| d.seasons.first().and_then(|s| s.episodes.first()))
    }

    pub fn qualities(&self) -> Vec<&'static str> {
        self.video().map_or(Vec::new(), |v| details::qualities(&v.files))
    }

    pub fn continue_action(&self) -> Option<ContinueAction> {
        self.details.as_ref().and_then(|d| details::continue_action(&d.seasons))
    }

    pub fn genres(&self) -> &[crate::kinopub::Genre] {
        self.details.as_ref().map_or(&[], |d| &d.genres[..d.genres.len().min(GENRES_SHOWN)])
    }

    /// The people shown now: six on the summary, all on the full page.
    pub fn cast(&self) -> &[String] {
        let all = self.details.as_ref().map_or(&[][..], |d| &d.actors[..]);
        if self.expanded { all } else { &all[..all.len().min(SUMMARY_CAST)] }
    }

    /// The search for the actor shown `i`-th.
    fn person(&self, i: usize) -> Outcome {
        match self.cast().get(i) {
            Some(name) => Outcome::Person { name: name.clone(), director: false },
            None => Outcome::None,
        }
    }

    fn has_trailer(&self) -> bool {
        self.details.as_ref().is_some_and(|d| !d.trailer.is_empty())
    }

    /// The quality to start with: the one remembered for this title
    /// (proposal 9), else the best available.
    fn pick_quality(&self, remembered: Option<&str>) -> Option<String> {
        let available = self.qualities();
        remembered.filter(|q| available.contains(q)).map(str::to_owned).or(available.first().map(|q| (*q).to_owned()))
    }

    /// Takes an answer meant for this card; `remembered` is the quality
    /// chosen for the title before. Returns whether it was for this card.
    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer, remembered: Option<&str>, now: f64) -> bool {
        match ticket {
            Ticket::Details { id } if *id == self.id => {
                match answer.as_deref() {
                    Ok(Data::Details(d)) => self.set_details((**d).clone(), remembered, now),
                    Ok(_) => {}
                    Err(e) => {
                        if self.details.is_none() {
                            self.failed = Some(e.to_string());
                        }
                    }
                }
                true
            }
            Ticket::MediaLinks { media_id } if self.links_for.contains(media_id) => {
                if let Ok(Data::MediaLinks(links)) = answer.as_deref()
                    && let Some(d) = &mut self.details
                {
                    let video = d
                        .videos
                        .iter_mut()
                        .chain(d.seasons.iter_mut().flat_map(|s| s.episodes.iter_mut()))
                        .find(|v| &v.media_id == media_id);
                    if let Some(v) = video {
                        if !links.files.is_empty() {
                            v.files = links.files.clone();
                        }
                        if !links.subtitles.is_empty() {
                            v.subtitles = links.subtitles.clone();
                        }
                    }
                    // A quality not offered any more falls back (UPDATE_MEDIA).
                    let available = self.qualities();
                    if self.quality.as_deref().is_none_or(|q| !available.contains(&q)) {
                        self.quality = self.pick_quality(remembered);
                    }
                }
                true
            }
            Ticket::Similar { id } if *id == self.id => {
                if let Ok(Data::Items(items)) = answer.as_deref() {
                    self.similar = items.clone();
                } else {
                    self.similar_requested = false;
                }
                true
            }
            Ticket::WatchingSerials => {
                if let Ok(Data::Items(items)) = answer.as_deref() {
                    self.in_watchlist = items.iter().any(|i| i.id == self.id);
                }
                false
            }
            Ticket::ToggleWatchlist { id } if *id == self.id => {
                self.watchlist_busy = false;
                if answer.is_ok() {
                    self.in_watchlist = !self.in_watchlist;
                }
                true
            }
            Ticket::Folders if self.folders_busy => {
                match answer.as_deref() {
                    Ok(Data::Folders(f)) => self.folders_wait.0 = Some(f.clone()),
                    _ => self.folders_busy = false,
                }
                self.open_folders_when_ready();
                false
            }
            Ticket::ItemFolders { id } if *id == self.id && self.folders_busy => {
                // A failure counts as "in no folder", as the web app.
                let marked = match answer.as_deref() {
                    Ok(Data::Folders(f)) => f.iter().map(|f| f.id).collect(),
                    _ => Vec::new(),
                };
                self.folders_wait.1 = Some(marked);
                self.open_folders_when_ready();
                true
            }
            Ticket::Bookmark { item, folder, add } if *item == self.id => {
                self.folders_busy = false;
                if answer.is_ok()
                    && let Some(f) = &mut self.folders
                {
                    if *add {
                        f.marked.push(*folder);
                    } else {
                        f.marked.retain(|m| m != folder);
                    }
                    if let Some(entry) = f.list.iter_mut().find(|e| e.id == *folder) {
                        entry.count = if *add { entry.count + 1 } else { entry.count.saturating_sub(1) };
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn set_details(&mut self, d: Details, remembered: Option<&str>, now: f64) {
        let first = self.details.is_none();
        let series = d.is_series();
        let default_number = details::default_video(&d.videos).map(|v| v.number);
        let keep_version = !first && d.videos.iter().any(|v| v.number == self.version);
        self.details = Some(d);
        self.failed = None;
        if !keep_version {
            self.version = default_number.unwrap_or(1);
        }
        if first {
            self.loaded_at = now;
            self.quality = self.pick_quality(remembered);
            if series {
                self.wanted.push((Call::WatchingSerials, Ticket::WatchingSerials));
            }
        } else if self.quality.as_deref().is_none_or(|q| !self.qualities().contains(&q)) {
            self.quality = self.pick_quality(remembered);
        }
        self.want_links();
    }

    /// The full file and subtitle list of the video the card shows
    /// (media-links: the details can be incomplete).
    fn want_links(&mut self) {
        let Some(v) = self.video() else { return };
        let mid = v.media_id.clone();
        if mid.is_empty() || self.links_for.contains(&mid) {
            return;
        }
        self.links_for.push(mid.clone());
        self.wanted.push((Call::MediaLinks(mid.clone()), Ticket::MediaLinks { media_id: mid }));
    }

    fn open_folders_when_ready(&mut self) {
        if let (Some(list), Some(marked)) = (&self.folders_wait.0, &self.folders_wait.1) {
            self.folders = Some(Folders { list: list.clone(), marked: marked.clone(), focus: 0 });
            self.folders_busy = false;
            self.folders_wait = (None, None);
        } else if !self.folders_busy {
            self.folders_wait = (None, None);
        }
    }

    fn open_folders(&mut self) {
        if self.folders_busy {
            return;
        }
        self.folders_busy = true;
        self.folders_wait = (None, None);
        self.wanted.push((Call::Folders, Ticket::Folders));
        self.wanted.push((Call::ItemFolders(self.id), Ticket::ItemFolders { id: self.id }));
    }

    fn toggle_folder(&mut self, index: usize) {
        let Some(f) = &mut self.folders else { return };
        let Some(folder) = f.list.get(index) else { return };
        if self.folders_busy {
            return;
        }
        f.focus = index;
        let add = !f.marked.contains(&folder.id);
        self.folders_busy = true;
        self.wanted.push((
            Call::Bookmark { item: self.id, folder: folder.id, add },
            Ticket::Bookmark { item: self.id, folder: folder.id, add },
        ));
    }

    fn toggle_watchlist(&mut self) {
        if self.watchlist_busy {
            return;
        }
        self.watchlist_busy = true;
        self.wanted.push((Call::ToggleWatchlist(self.id), Ticket::ToggleWatchlist { id: self.id }));
    }

    /// The main button (handleContinuePlay).
    fn play(&self) -> Outcome {
        if self.details.is_none() {
            if self.preview.is_none() {
                return Outcome::None;
            }
            return if self.has_seasons() { Outcome::Seasons } else { Outcome::Play(self.request(None, None)) };
        }
        match self.continue_action() {
            Some(ContinueAction::Completed) => Outcome::Seasons,
            Some(ContinueAction::Start { season, episode } | ContinueAction::Continue { season, episode }) => {
                Outcome::Play(self.request(Some(season), Some(episode)))
            }
            None => Outcome::Play(self.request(None, None)),
        }
    }

    fn request(&self, season: Option<u32>, episode: Option<u32>) -> PlayRequest {
        PlayRequest {
            id: self.id,
            season,
            episode,
            quality: self.quality.clone(),
            video: (self.versions().len() > 1).then_some(self.version),
        }
    }

    fn select_version(&mut self, number: u32, remembered: Option<&str>) {
        let Some(d) = &self.details else { return };
        let Some(video) = d.videos.iter().find(|v| v.number == number) else { return };
        let available = details::qualities(&video.files);
        self.version = number;
        if self.quality.as_deref().is_none_or(|q| !available.contains(&q)) {
            self.quality = remembered
                .filter(|q| available.contains(q))
                .map(str::to_owned)
                .or(available.first().map(|q| (*q).to_owned()));
        }
        self.focus = Focus::Version;
        self.want_links();
    }

    fn open_details(&mut self, now: f64) {
        self.expanded = true;
        // .item-details-page slides up as .item-summary fades (260 ms).
        self.details_anim.go(1.0, now, DETAILS_SLIDE);
        self.scroll.set(0.0);
        if self.cast().is_empty() {
            self.focus = Focus::Details;
        } else {
            self.focus = Focus::Cast;
            self.meta_focus = 0;
        }
        if !self.similar_requested {
            self.similar_requested = true;
            self.wanted.push((Call::Similar(self.id), Ticket::Similar { id: self.id }));
        }
    }

    fn close_details(&mut self, now: f64) {
        self.expanded = false;
        self.details_anim.go(0.0, now, DETAILS_SLIDE);
        self.scroll.set(0.0);
        self.set_focus(Focus::Play, None);
    }

    fn set_focus(&mut self, focus: Focus, now: Option<f64>) {
        if focus != self.focus {
            self.focus = focus;
            self.play_focus_since = if focus == Focus::Play { now.or(Some(f64::NEG_INFINITY)) } else { None };
        }
    }

    /// A remote button; `remembered` is the quality remembered for the
    /// title.
    pub fn press(&mut self, b: Button, remembered: Option<&str>, now: f64) -> Outcome {
        self.pointer_active = false;
        self.pointer_anchor = None;
        let before = self.focus;
        let outcome = self.press_inner(b, remembered, now);
        if self.focus != before {
            self.play_focus_since = (self.focus == Focus::Play).then_some(now);
        }
        outcome
    }

    fn press_inner(&mut self, b: Button, remembered: Option<&str>, now: f64) -> Outcome {
        if self.details.is_none() && self.preview.is_none() {
            return if b == Button::Back { Outcome::Back } else { Outcome::None };
        }
        if let Some(f) = &mut self.folders {
            match b {
                Button::Back => self.folders = None,
                Button::Up => f.focus = f.focus.saturating_sub(1),
                Button::Down => f.focus = (f.focus + 1).min(f.list.len().saturating_sub(1)),
                Button::Ok => {
                    let i = f.focus;
                    self.toggle_folder(i);
                }
                _ => {}
            }
            return Outcome::None;
        }
        let series = self.has_seasons();
        let versions = self.versions().len();
        let has_versions = versions > 1;
        let genres = self.genres().len();
        let cast = self.cast().len();
        match self.focus {
            Focus::VersionSelect => {
                match b {
                    Button::Up => self.dropdown = self.dropdown.saturating_sub(1),
                    Button::Down => self.dropdown = (self.dropdown + 1).min(versions.saturating_sub(1)),
                    Button::Ok => {
                        let number = self.versions().get(self.dropdown).map(|v| v.number);
                        if let Some(n) = number {
                            self.select_version(n, remembered);
                        }
                    }
                    Button::Back | Button::Red => self.focus = Focus::Version,
                    _ => {}
                }
                Outcome::None
            }
            Focus::QualitySelect => {
                let qualities = self.qualities();
                match b {
                    Button::Up => self.dropdown = self.dropdown.saturating_sub(1),
                    Button::Down => self.dropdown = (self.dropdown + 1).min(qualities.len().saturating_sub(1)),
                    Button::Ok => {
                        if let Some(q) = qualities.get(self.dropdown) {
                            self.quality = Some((*q).to_owned());
                        }
                        self.focus = Focus::Play;
                    }
                    Button::Back | Button::Red => self.focus = Focus::Play,
                    _ => {}
                }
                Outcome::None
            }
            Focus::Genres => match b {
                Button::Back => Outcome::Back,
                Button::Left if self.meta_focus > 0 => {
                    self.meta_focus -= 1;
                    Outcome::None
                }
                Button::Left => Outcome::Menu,
                Button::Right => {
                    self.meta_focus = (self.meta_focus + 1).min(genres.saturating_sub(1));
                    Outcome::None
                }
                Button::Up | Button::Down => {
                    self.focus = Focus::Play;
                    Outcome::None
                }
                Button::Ok => match self.genres().get(self.meta_focus) {
                    Some(g) => Outcome::Genre { id: g.id, kind: self.kind().to_owned() },
                    None => Outcome::None,
                },
                _ => Outcome::None,
            },
            Focus::Cast => match b {
                Button::Back if self.expanded => {
                    self.close_details(now);
                    Outcome::None
                }
                Button::Back => Outcome::Back,
                Button::Left if self.meta_focus > 0 => {
                    self.meta_focus -= 1;
                    Outcome::None
                }
                Button::Left => Outcome::Menu,
                Button::Right => {
                    self.meta_focus = (self.meta_focus + 1).min(cast.saturating_sub(1));
                    Outcome::None
                }
                Button::Up => {
                    if self.expanded {
                        self.close_details(now);
                    } else if genres > 0 {
                        self.focus = Focus::Genres;
                        self.meta_focus = 0;
                    } else {
                        self.focus = Focus::Play;
                    }
                    Outcome::None
                }
                Button::Down => {
                    if !self.expanded {
                        self.open_details(now);
                    } else if !self.similar.is_empty() {
                        self.focus = Focus::Similar;
                        self.similar_focus = 0;
                    } else {
                        self.scroll.set(self.scroll.get() + SCROLL_STEP);
                    }
                    Outcome::None
                }
                Button::Ok => self.person(self.meta_focus),
                _ => Outcome::None,
            },
            Focus::Similar => {
                let count = self.similar.len();
                let cols = self.similar_columns.get().max(1);
                let i = self.similar_focus;
                match b {
                    Button::Back if self.expanded => {
                        self.close_details(now);
                        Outcome::None
                    }
                    Button::Back => Outcome::Back,
                    Button::Left if i.is_multiple_of(cols) => Outcome::Menu,
                    Button::Left => {
                        self.similar_focus = i - 1;
                        Outcome::None
                    }
                    Button::Right => {
                        if i % cols + 1 < cols && i + 1 < count {
                            self.similar_focus = i + 1;
                        }
                        Outcome::None
                    }
                    Button::Up if i >= cols => {
                        self.similar_focus = i - cols;
                        Outcome::None
                    }
                    Button::Up => {
                        if cast > 0 {
                            self.focus = Focus::Cast;
                            self.meta_focus = 0;
                        } else if self.expanded {
                            self.focus = Focus::Details;
                        } else if genres > 0 {
                            self.focus = Focus::Genres;
                            self.meta_focus = 0;
                        } else {
                            self.focus = Focus::Play;
                        }
                        self.scroll.set(0.0);
                        Outcome::None
                    }
                    Button::Down => {
                        // The next row, or its last card when the row is short.
                        if (i / cols + 1) * cols < count {
                            self.similar_focus = (i + cols).min(count - 1);
                        }
                        Outcome::None
                    }
                    Button::Ok => self.similar.get(i).map_or(Outcome::None, |item| Outcome::Open(item.clone())),
                    _ => Outcome::None,
                }
            }
            Focus::Details => {
                match b {
                    Button::Back => self.close_details(now),
                    Button::Up if self.scroll.get() > 0.0 => {
                        self.scroll.set((self.scroll.get() - SCROLL_STEP).max(0.0))
                    }
                    Button::Up => self.close_details(now),
                    Button::Down if !self.similar.is_empty() => {
                        self.focus = Focus::Similar;
                        self.similar_focus = 0;
                    }
                    Button::Down => self.scroll.set(self.scroll.get() + SCROLL_STEP),
                    _ => {}
                }
                Outcome::None
            }
            // The row of buttons.
            focus => match b {
                Button::Back => Outcome::Back,
                Button::Up => {
                    if focus == Focus::Play && !series && self.qualities().len() > 1 {
                        let current = self.quality.as_deref();
                        self.dropdown = self.qualities().iter().position(|q| Some(*q) == current).unwrap_or(0);
                        self.focus = Focus::QualitySelect;
                    } else if focus == Focus::Version && has_versions {
                        self.dropdown = self.versions().iter().position(|v| v.number == self.version).unwrap_or(0);
                        self.focus = Focus::VersionSelect;
                    } else if genres > 0 {
                        self.focus = Focus::Genres;
                        self.meta_focus = 0;
                    }
                    Outcome::None
                }
                Button::Down => {
                    self.open_details(now);
                    Outcome::None
                }
                Button::Left => {
                    self.focus = match focus {
                        Focus::Trailer => Focus::Watchlist,
                        Focus::Watchlist if series => Focus::Watching,
                        Focus::Watchlist if has_versions => Focus::Version,
                        Focus::Watchlist => Focus::Play,
                        Focus::Watching => Focus::Seasons,
                        Focus::Seasons if has_versions => Focus::Version,
                        Focus::Seasons | Focus::Version => Focus::Play,
                        _ => return Outcome::Menu,
                    };
                    Outcome::None
                }
                Button::Right => {
                    self.focus = match focus {
                        Focus::Play if has_versions => Focus::Version,
                        Focus::Play | Focus::Version if series => Focus::Seasons,
                        Focus::Play | Focus::Version => Focus::Watchlist,
                        Focus::Seasons => Focus::Watching,
                        Focus::Watching => Focus::Watchlist,
                        Focus::Watchlist if self.has_trailer() => Focus::Trailer,
                        other => other,
                    };
                    Outcome::None
                }
                Button::Ok => match focus {
                    Focus::Watching => {
                        self.toggle_watchlist();
                        Outcome::None
                    }
                    Focus::Watchlist => {
                        self.open_folders();
                        Outcome::None
                    }
                    Focus::Trailer => self.trailer(),
                    Focus::Seasons => Outcome::Seasons,
                    Focus::Version => {
                        self.dropdown = self.versions().iter().position(|v| v.number == self.version).unwrap_or(0);
                        self.focus = Focus::VersionSelect;
                        Outcome::None
                    }
                    _ => self.play(),
                },
                Button::Yellow => {
                    self.open_folders();
                    Outcome::None
                }
                _ => {
                    let _ = now;
                    Outcome::None
                }
            },
        }
    }

    fn trailer(&self) -> Outcome {
        match &self.details {
            Some(d) if !d.trailer.is_empty() => {
                Outcome::Trailer { url: d.trailer.clone(), title: d.item.title.clone() }
            }
            _ => Outcome::None,
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        // Drawn last means on top: search from the end.
        self.hits
            .borrow()
            .iter()
            .rev()
            .find(|([hx, hy, hw, hh], _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(_, h)| *h)
    }

    /// The pointer moved: once it has moved enough since the last key, the
    /// element under it takes the focus (src/hooks: the pointer does not
    /// steal the focus from the keys).
    pub fn pointer_moved(&mut self, x: f32, y: f32, now: f64) {
        match self.pointer_anchor {
            None => {
                self.pointer_anchor = Some((x, y));
                if !self.pointer_active {
                    return;
                }
            }
            Some((ax, ay)) if !self.pointer_active => {
                if (x - ax).hypot(y - ay) < crate::browse::POINTER_WAKE {
                    return;
                }
                self.pointer_active = true;
            }
            Some(_) => {}
        }
        let Some(hit) = self.hit_at(x, y) else { return };
        let before = self.focus;
        match hit {
            Hit::Button(f)
                if self.folders.is_none() && !matches!(self.focus, Focus::QualitySelect | Focus::VersionSelect) =>
            {
                self.focus = f
            }
            Hit::Option(i) => self.dropdown = i,
            Hit::Genre(i) => {
                self.focus = Focus::Genres;
                self.meta_focus = i;
            }
            Hit::Cast(i) => {
                self.focus = Focus::Cast;
                self.meta_focus = i;
            }
            Hit::Similar(i) => {
                self.focus = Focus::Similar;
                self.similar_focus = i;
            }
            Hit::Folder(i) => {
                if let Some(f) = &mut self.folders {
                    f.focus = i;
                }
            }
            _ => {}
        }
        if self.focus != before {
            self.play_focus_since = (self.focus == Focus::Play).then_some(now);
        }
    }

    /// A click (the wheel pressed while the pointer shows).
    pub fn click(&mut self, x: f32, y: f32, remembered: Option<&str>, now: f64) -> Outcome {
        let Some(hit) = self.hit_at(x, y) else { return Outcome::None };
        match hit {
            Hit::Backdrop => {
                if self.folders.is_some() {
                    self.folders = None;
                } else if self.focus == Focus::QualitySelect {
                    self.focus = Focus::Play;
                } else if self.focus == Focus::VersionSelect {
                    self.focus = Focus::Version;
                }
                Outcome::None
            }
            Hit::Folder(i) => {
                self.toggle_folder(i);
                Outcome::None
            }
            Hit::Option(i) => {
                self.dropdown = i;
                self.press(Button::Ok, remembered, now)
            }
            Hit::QualityHint => {
                self.focus = Focus::Play;
                self.press(Button::Up, remembered, now)
            }
            Hit::OpenDetails => {
                self.open_details(now);
                Outcome::None
            }
            Hit::CloseDetails => {
                self.close_details(now);
                Outcome::None
            }
            Hit::Button(f) => {
                self.focus = f;
                self.press(Button::Ok, remembered, now)
            }
            Hit::Genre(i) => {
                self.focus = Focus::Genres;
                self.meta_focus = i;
                self.press(Button::Ok, remembered, now)
            }
            Hit::Cast(i) => self.person(i),
            Hit::Director(i) => match self.details.as_ref().and_then(|d| d.directors.get(i)) {
                Some(name) => Outcome::Person { name: name.clone(), director: true },
                None => Outcome::None,
            },
            Hit::Similar(i) => self.similar.get(i).map_or(Outcome::None, |item| Outcome::Open(item.clone())),
        }
    }

    /// The wheel: down opens the full information, up at its top closes it.
    pub fn wheel(&mut self, notches: i32, now: f64) {
        if self.folders.is_some() || matches!(self.focus, Focus::QualitySelect | Focus::VersionSelect) {
            return;
        }
        if notches < 0 && !self.expanded && self.details.is_some() {
            self.open_details(now);
        } else if self.expanded {
            if notches > 0 && self.scroll.get() <= 0.0 {
                self.close_details(now);
            } else {
                let max = self.scroll_max.get().max(0.0);
                self.scroll.set((self.scroll.get() - notches as f32 * 120.0).clamp(0.0, max));
            }
        }
    }

    /// A short description of the focus for the journal and tests (no
    /// titles).
    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn focus_text(&self) -> String {
        let index = match self.focus {
            Focus::Genres | Focus::Cast => format!(" {}", self.meta_focus),
            Focus::Similar => format!(" {}", self.similar_focus),
            Focus::QualitySelect | Focus::VersionSelect => format!(" {}", self.dropdown),
            _ => String::new(),
        };
        format!("card {}{index}", self.focus.name())
    }

    /// For stream preparation: the request "Play" would make, once the
    /// details are here.
    pub fn play_request(&self) -> Option<PlayRequest> {
        self.details.as_ref()?;
        match self.play() {
            Outcome::Play(r) => Some(r),
            _ => None,
        }
    }

    pub fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn page_with(json: &str) -> ItemPage {
        let mut p = ItemPage::new(77, None, 0.0);
        let d = details::parse_details(json.as_bytes()).unwrap();
        let id = d.item.id;
        p.id = id;
        p.answer(&Ticket::Details { id }, &Ok(Arc::new(Data::Details(Box::new(d)))), None, 0.0);
        p
    }

    #[test]
    fn a_series_continues_the_first_unfinished_episode() {
        let mut p = page_with(details::tests::SERIES);
        assert!(p.has_seasons());
        // The first episode's qualities; the series list is asked for.
        assert_eq!(p.quality.as_deref(), Some("1080p"));
        assert!(p.wanted.iter().any(|(_, t)| *t == Ticket::WatchingSerials));
        match p.press(Button::Ok, None, 1.0) {
            Outcome::Play(r) => assert_eq!((r.season, r.episode, r.video), (Some(1), Some(2), None)),
            o => panic!("{o:?}"),
        }
        // Right: seasons, watching, bookmarks, trailer; then nothing.
        let mut seen = Vec::new();
        for _ in 0..5 {
            p.press(Button::Right, None, 1.0);
            seen.push(p.focus);
        }
        assert_eq!(seen, [Focus::Seasons, Focus::Watching, Focus::Watchlist, Focus::Trailer, Focus::Trailer]);
        assert_eq!(
            p.press(Button::Ok, None, 1.0),
            Outcome::Trailer { url: "https://t/x.mp4".into(), title: "Сериал / Series".into() }
        );
        // Up from the buttons goes to the genres; Left from the first is the menu.
        p.press(Button::Up, None, 1.0);
        assert_eq!(p.focus, Focus::Genres);
        assert_eq!(p.press(Button::Left, None, 1.0), Outcome::Menu);
        assert_eq!(p.press(Button::Ok, None, 1.0), Outcome::Genre { id: 5, kind: "serial".into() });
        p.press(Button::Down, None, 1.0);
        assert_eq!(p.focus, Focus::Play);
        // Series: Up from Play does not open an invisible quality list.
        p.press(Button::Up, None, 1.0);
        assert_eq!(p.focus, Focus::Genres);
    }

    #[test]
    fn a_film_chooses_quality_and_version() {
        let mut p = page_with(details::tests::MOVIE);
        assert!(!p.has_seasons());
        // The version in progress is chosen; its files are not known yet.
        assert_eq!(p.version, 2);
        assert!(p.wanted.iter().any(|(_, t)| *t == Ticket::MediaLinks { media_id: "502".into() }));
        let links = details::MediaLinks {
            files: vec![
                details::File { quality: "720p".into(), hls4: "a".into(), ..Default::default() },
                details::File { quality: "1080p".into(), hls4: "b".into(), ..Default::default() },
            ],
            subtitles: vec![],
        };
        p.answer(
            &Ticket::MediaLinks { media_id: "502".into() },
            &Ok(Arc::new(Data::MediaLinks(links))),
            Some("720p"),
            0.0,
        );
        // The remembered quality wins over the best (proposal 9).
        assert_eq!(p.quality.as_deref(), Some("720p"));
        p.press(Button::Up, None, 1.0);
        assert_eq!((p.focus, p.dropdown), (Focus::QualitySelect, 1));
        p.press(Button::Up, None, 1.0);
        p.press(Button::Ok, None, 1.0);
        assert_eq!((p.focus, p.quality.as_deref()), (Focus::Play, Some("1080p")));
        // Version list: Right, OK, Up, OK chooses the first version.
        p.press(Button::Right, None, 1.0);
        assert_eq!(p.focus, Focus::Version);
        p.press(Button::Ok, None, 1.0);
        assert_eq!((p.focus, p.dropdown), (Focus::VersionSelect, 1));
        p.press(Button::Up, None, 1.0);
        p.press(Button::Ok, None, 1.0);
        assert_eq!((p.focus, p.version), (Focus::Version, 1));
        p.press(Button::Left, None, 1.0);
        match p.press(Button::Ok, None, 1.0) {
            Outcome::Play(r) => assert_eq!((r.video, r.season, r.quality), (Some(1), None, None)),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn the_full_information_and_similar_titles() {
        let mut p = page_with(details::tests::SERIES);
        p.press(Button::Down, None, 1.0);
        assert!(p.expanded);
        assert_eq!(p.focus, Focus::Cast);
        assert!(p.wanted.iter().any(|(_, t)| *t == Ticket::Similar { id: 77 }));
        let items: Vec<Item> = (1..=8).map(|id| Item { id, ..Default::default() }).collect();
        p.answer(&Ticket::Similar { id: 77 }, &Ok(Arc::new(Data::Items(items))), None, 1.0);
        p.similar_columns.set(6);
        p.press(Button::Down, None, 1.0);
        assert_eq!((p.focus, p.similar_focus), (Focus::Similar, 0));
        p.press(Button::Down, None, 1.0);
        assert_eq!(p.similar_focus, 6);
        p.press(Button::Right, None, 1.0);
        p.press(Button::Right, None, 1.0);
        assert_eq!(p.similar_focus, 7, "the row ends with the list");
        assert_eq!(p.press(Button::Ok, None, 1.0), Outcome::Open(Item { id: 8, ..Default::default() }));
        p.press(Button::Up, None, 1.0);
        p.press(Button::Up, None, 1.0);
        assert_eq!(p.focus, Focus::Cast);
        p.press(Button::Back, None, 1.0);
        assert!(!p.expanded);
        assert_eq!(p.focus, Focus::Play);
        assert_eq!(p.press(Button::Back, None, 1.0), Outcome::Back);
    }

    #[test]
    fn bookmarks_and_watchlist() {
        let mut p = page_with(details::tests::SERIES);
        p.press(Button::Yellow, None, 1.0);
        assert!(p.folders_busy && p.folders.is_none());
        let folders =
            vec![Folder { id: 1, title: "A".into(), count: 2 }, Folder { id: 2, title: "B".into(), count: 0 }];
        p.answer(&Ticket::Folders, &Ok(Arc::new(Data::Folders(folders))), None, 1.0);
        assert!(p.folders.is_none(), "waits for the title's folders");
        let marked = vec![Folder { id: 2, title: "B".into(), count: 0 }];
        p.answer(&Ticket::ItemFolders { id: 77 }, &Ok(Arc::new(Data::Folders(marked))), None, 1.0);
        assert_eq!(p.folders.as_ref().map(|f| f.marked.clone()), Some(vec![2]));
        p.press(Button::Ok, None, 1.0);
        let t = Ticket::Bookmark { item: 77, folder: 1, add: true };
        assert!(p.wanted.iter().any(|(_, w)| *w == t));
        p.answer(&t, &Ok(Arc::new(Data::Done)), None, 1.0);
        let f = p.folders.as_ref().unwrap();
        assert_eq!((f.marked.clone(), f.list[0].count), (vec![2, 1], 3));
        p.press(Button::Back, None, 1.0);
        assert!(p.folders.is_none());
        // "I'm watching": the list says no; OK adds.
        p.answer(&Ticket::WatchingSerials, &Ok(Arc::new(Data::Items(vec![]))), None, 1.0);
        p.focus = Focus::Watching;
        p.press(Button::Ok, None, 1.0);
        p.answer(&Ticket::ToggleWatchlist { id: 77 }, &Ok(Arc::new(Data::Done)), None, 1.0);
        assert!(p.in_watchlist && !p.watchlist_busy);
    }

    #[test]
    fn the_preview_plays_before_the_details_arrive() {
        let preview = Item { id: 5, kind: "movie".into(), ..Default::default() };
        let mut p = ItemPage::new(5, Some(preview), 0.0);
        assert!(matches!(p.press(Button::Ok, None, 1.0), Outcome::Play(_)));
        let series = Item { id: 6, kind: "serial".into(), ..Default::default() };
        let mut p = ItemPage::new(6, Some(series), 0.0);
        assert_eq!(p.press(Button::Ok, None, 1.0), Outcome::Seasons);
        let mut p = ItemPage::new(7, None, 0.0);
        assert_eq!(p.press(Button::Ok, None, 1.0), Outcome::None);
        p.update(30.0);
        assert_eq!(p.failure(), Some("timeout"));
        assert_eq!(p.press(Button::Back, None, 30.0), Outcome::Back);
    }
}
