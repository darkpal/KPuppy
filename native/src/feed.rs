//! What the browsing screens show from KinoPub, and when to ask for more:
//! the home rows (src/screens/MainScreen.tsx) and the category grids with
//! their filters and sorting (src/screens/CategoryScreen.tsx).
//!
//! Requests are collected in `wanted` and answers come back through
//! `answer`; the caller sends them with `api::Api`. Nothing here does I/O.
//!
//! Approved differences (native/STATUS.md, 21 December): the rows are on
//! screen from the start, with empty cards until their answers come
//! (proposal 5); and the home screen of the last run is kept in the app's
//! data folder and shown at once on the next start, replaced row by row as
//! fresh answers arrive (proposal 4).

use crate::api::{Answer, Call, Data, Failure, Ticket};
use crate::kinopub::{Country, Genre, Item, Meta, Query, month_ago_unix};
use std::collections::{HashMap, HashSet};

pub const HOME_PER_PAGE: u32 = 20;
pub const GRID_PER_PAGE: u32 = 48;
/// Empty cards of a row whose first page has not come.
pub const SKELETON_CARDS: usize = 8;
/// How many times a title's details are asked for when they do not come.
const DETAILS_TRIES: u8 = 4;
/// Format of the saved home screen; another number is ignored.
const SAVED_VERSION: u32 = 1;

/// The sections of the side menu that show a grid of titles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Movies,
    Series,
    Concerts,
    ThreeD,
    Docs,
    TvShows,
}

impl Section {
    pub const ALL: [Section; 6] =
        [Section::Movies, Section::Series, Section::Concerts, Section::ThreeD, Section::Docs, Section::TvShows];

    pub fn index(self) -> usize {
        Section::ALL.iter().position(|&s| s == self).unwrap_or(0)
    }

    /// The `type` of /v1/items (CATEGORY_PARAMS).
    pub fn kind(self) -> &'static str {
        match self {
            Section::Movies => "movie",
            Section::Series => "serial",
            Section::Concerts => "concert",
            Section::ThreeD => "3D",
            Section::Docs => "documovie",
            Section::TvShows => "tvshow",
        }
    }

    /// Genres offered in the filter: their `type` (genreTypeMap).
    pub fn genre_kind(self) -> &'static str {
        match self {
            Section::Concerts => "music",
            Section::Docs => "docu",
            Section::TvShows => "tvshow",
            Section::Movies | Section::Series | Section::ThreeD => "movie",
        }
    }

    /// Series types can be filtered to finished ones (SERIES_TYPES).
    pub fn has_finished_filter(self) -> bool {
        matches!(self, Section::Series | Section::TvShows)
    }
}

// ---------- Home ----------

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// "Continue watching": both lists, one page.
    Watching,
    Items(Query),
    /// /v1/items/fresh of a type.
    Fresh(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub title_key: &'static str,
    pub source: Source,
    pub items: Vec<Item>,
    /// The first page has not arrived.
    pub loading: bool,
    pub requested: bool,
    /// Pages run from 0 on the home screen.
    pub page: u32,
    pub has_more: bool,
    pub loading_more: bool,
    /// Why the first page did not come; the row is then hidden.
    pub failed: Option<Failure>,
    /// Shows the last run's cards until its fresh first page arrives.
    pub stale: bool,
    /// Turned off in the settings («Continue watching» on the home screen):
    /// neither shown nor asked for.
    pub hidden: bool,
}

impl Row {
    fn new(title_key: &'static str, source: Source) -> Row {
        let has_more = source != Source::Watching;
        Row {
            title_key,
            source,
            items: Vec::new(),
            loading: true,
            requested: false,
            page: 0,
            has_more,
            loading_more: false,
            failed: None,
            stale: false,
            hidden: false,
        }
    }

    /// Shown on screen: loading, or with cards. A row that came back empty
    /// or failed takes no space (MovieRow renders nothing).
    pub fn shown(&self) -> bool {
        !self.hidden && (self.loading || !self.items.is_empty())
    }

    /// Cards to draw: the items, or empty cards while the first page loads.
    pub fn card_count(&self) -> usize {
        if self.loading && self.items.is_empty() { SKELETON_CARDS } else { self.items.len() }
    }

    fn call(&self, page: u32) -> Call {
        match &self.source {
            Source::Watching => Call::Watching,
            Source::Items(q) => Call::Items(Query { page: Some(page), ..q.clone() }),
            Source::Fresh(kind) => Call::Shortcut { path: "fresh", kind: Some(kind), page, perpage: HOME_PER_PAGE },
        }
    }
}

/// The rows of the home screen (createHomeRowConfigs), with "Continue
/// watching" first unless the setting hides it.
pub fn home_rows(now_unix: i64, continue_watching: bool) -> Vec<Row> {
    let items = |kind: &'static str, sort: &'static str, conditions: Vec<String>| {
        Source::Items(Query {
            kind: Some(kind),
            sort: Some(sort),
            page: Some(0),
            perpage: Some(HOME_PER_PAGE),
            conditions,
            ..Query::default()
        })
    };
    let last_month = month_ago_unix(now_unix);
    let mut rows = Vec::new();
    if continue_watching {
        rows.push(Row::new("categoryContinueWatching", Source::Watching));
    }
    rows.extend([
        Row::new("popularMovies", items("movie", "views-", vec![format!("created>={last_month}")])),
        Row::new("freshMovies", Source::Fresh("movie")),
        Row::new("popularSeries", items("serial", "watchers-", vec![])),
        Row::new("freshSeries", Source::Fresh("serial")),
        Row::new("newConcerts", items("concert", "created-", vec![])),
        Row::new("newDocs", items("documovie", "created-", vec![])),
        Row::new("newDocuseries", items("docuserial", "created-", vec![])),
        Row::new("newTvShows", items("tvshow", "created-", vec![])),
    ]);
    rows
}

// ---------- Filters ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    Genre,
    Country,
    Sort,
    Year,
    Quality,
    Kinopoisk,
    Imdb,
    Finished,
}

impl FilterKind {
    pub fn label_key(self) -> &'static str {
        match self {
            FilterKind::Genre => "genre",
            FilterKind::Country => "country",
            FilterKind::Sort => "sort",
            FilterKind::Year => "year",
            FilterKind::Quality => "qualityShort",
            FilterKind::Kinopoisk => "filterKp",
            FilterKind::Imdb => "filterImdb",
            FilterKind::Finished => "filterFinished",
        }
    }
}

/// Sorting choices (SORT_OPTIONS): API value and label.
pub const SORTS: [(&str, &str); 5] = [
    ("created-", "sortNewest"),
    ("rating-", "sortRating"),
    ("views-", "sortViews"),
    ("year-", "sortYear"),
    ("title", "sortTitle"),
];

/// Minimum ratings offered (RATING_OPTIONS).
pub const RATINGS: [u8; 3] = [6, 7, 8];

/// Years offered: this year down to 1970 (YEAR_OPTIONS).
pub fn years(current: u16) -> Vec<u16> {
    (1970..=current.max(1970)).rev().collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub genre: Option<u64>,
    pub country: Option<u64>,
    /// Index into SORTS.
    pub sort: usize,
    pub year: Option<u16>,
    pub only_4k: bool,
    pub kinopoisk_from: Option<u8>,
    pub imdb_from: Option<u8>,
    pub finished: bool,
}

impl Filters {
    pub fn query(&self, section: Section, page: u32) -> Query {
        let mut conditions = Vec::new();
        if let Some(r) = self.kinopoisk_from {
            conditions.push(format!("kinopoisk_rating>={r}"));
        }
        if let Some(r) = self.imdb_from {
            conditions.push(format!("imdb_rating>={r}"));
        }
        Query {
            kind: Some(section.kind()),
            sort: Some(SORTS[self.sort.min(SORTS.len() - 1)].0),
            page: Some(page),
            perpage: Some(GRID_PER_PAGE),
            genre: self.genre,
            country: self.country,
            year: self.year,
            only_4k: self.only_4k,
            finished: section.has_finished_filter() && self.finished,
            conditions,
        }
    }
}

// ---------- Grids ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub section: Section,
    pub items: Vec<Item>,
    pub filters: Filters,
    /// Changes with the filters; answers of older versions are dropped.
    pub version: u64,
    pub loading: bool,
    pub requested: bool,
    /// Pages run from 1 in the grids.
    pub page: u32,
    pub has_more: bool,
    pub loading_more: bool,
    pub total_items: u32,
    pub failed: Option<Failure>,
}

impl Grid {
    pub fn new(section: Section) -> Grid {
        Grid {
            section,
            items: Vec::new(),
            filters: Filters::default(),
            version: 1,
            loading: true,
            requested: false,
            page: 1,
            has_more: true,
            loading_more: false,
            total_items: 0,
            failed: None,
        }
    }

    /// New filters: starts over from page 1.
    pub fn set_filters(&mut self, filters: Filters) {
        if filters == self.filters {
            return;
        }
        self.filters = filters;
        self.version += 1;
        self.items.clear();
        self.loading = true;
        self.requested = false;
        self.page = 1;
        self.has_more = true;
        self.loading_more = false;
        self.total_items = 0;
        self.failed = None;
    }
}

// ---------- The feed ----------

/// The home screen as it is saved for the next start.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedHome {
    version: u32,
    rows: Vec<SavedRow>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedRow {
    row: String,
    items: Vec<Item>,
}

impl SavedHome {
    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

#[derive(Debug)]
pub struct Feed {
    pub rows: Vec<Row>,
    pub grids: Vec<Grid>,
    pub genres: Option<Vec<Genre>>,
    pub countries: Option<Vec<Country>>,
    genres_requested: bool,
    /// Requests to send, collected until the caller takes them.
    pub wanted: Vec<(Call, Ticket)>,
    /// Titles whose details were asked for, for their cards.
    asked: HashSet<u64>,
    /// What the details said, and the last run's cards: a row that comes
    /// again, or later, has it from the start.
    told: HashMap<u64, Meta>,
    /// Details that did not come: how many times, and whether they still
    /// have to be asked for again.
    missed: HashMap<u64, (u8, bool)>,
    /// The home rows changed since they were last saved.
    pub home_changed: bool,
}

impl Feed {
    pub fn new(now_unix: i64, continue_watching: bool) -> Feed {
        Feed {
            rows: home_rows(now_unix, continue_watching),
            grids: Section::ALL.iter().map(|&s| Grid::new(s)).collect(),
            genres: None,
            countries: None,
            genres_requested: false,
            wanted: Vec::new(),
            asked: HashSet::new(),
            told: HashMap::new(),
            missed: HashMap::new(),
            home_changed: false,
        }
    }

    /// The home rows to save in the app's data folder: the first page of
    /// each row with cards. A copy, so that a thread can write it down: that
    /// takes longer than a frame has.
    pub fn save_home(&self) -> SavedHome {
        let first_page = |r: &Row| r.items[..r.items.len().min(HOME_PER_PAGE as usize)].to_vec();
        let rows = self.rows.iter().filter(|r| !r.items.is_empty());
        SavedHome {
            version: SAVED_VERSION,
            rows: rows.map(|r| SavedRow { row: r.title_key.to_owned(), items: first_page(r) }).collect(),
        }
    }

    /// Shows a saved home screen until fresh answers replace it; rows that
    /// were empty then stay loading. Returns the rows filled.
    pub fn load_home(&mut self, saved: &str) -> usize {
        let Ok(saved) = serde_json::from_str::<SavedHome>(saved) else { return 0 };
        if saved.version != SAVED_VERSION {
            return 0;
        }
        let mut filled = 0;
        for SavedRow { row, items } in saved.rows {
            let Some(row) = self.rows.iter_mut().find(|r| r.title_key == row) else { continue };
            if !items.is_empty() && row.items.is_empty() {
                for item in &items {
                    self.told.entry(item.id).or_insert_with(|| item.meta());
                }
                row.items = items;
                row.loading = false;
                row.stale = true;
                filled += 1;
            }
        }
        filled
    }

    /// The home screen's focus rests on a title whose texts and wide frame
    /// are not known: they come from its details.
    pub fn want_story(&mut self, id: u64) {
        if self.rows.iter().flat_map(|r| &r.items).any(|i| i.id == id && i.lacks_story()) {
            self.want_details(id);
        }
    }

    /// A title's details for its cards, once.
    fn want_details(&mut self, id: u64) {
        if self.asked.insert(id) {
            self.wanted.push((Call::Meta(id), Ticket::Meta { id }));
        }
    }

    /// The titles of «Continue watching»: the list has neither ratings nor
    /// quality (enrichMovieItemsMeta), and a film's details also give its
    /// progress bar (proposal 6), so each of them is asked.
    fn want_watching_details(&mut self) {
        let rows = self.rows.iter().filter(|r| r.source == Source::Watching && !r.stale);
        let ids: Vec<u64> = rows.flat_map(|r| &r.items).map(|i| i.id).collect();
        for id in ids {
            self.want_details(id);
        }
    }

    /// Some cards' details did not come and are worth asking for again.
    pub fn details_missed(&self) -> bool {
        self.missed.values().any(|&(times, wait)| wait && times < DETAILS_TRIES)
    }

    /// The home screen is open: rows load three at a time, as the web app's
    /// loadRowsWithConcurrency (the API runs three requests at once).
    pub fn want_home(&mut self) {
        for (i, row) in self.rows.iter_mut().enumerate() {
            if !row.requested && !row.hidden {
                row.requested = true;
                self.wanted.push((row.call(row.page), Ticket::Row { row: i, page: row.page }));
            }
        }
    }

    /// Next page of a home row when the focus nears its end (onRight).
    pub fn want_more_row(&mut self, row: usize, col: usize) {
        let Some(r) = self.rows.get_mut(row) else { return };
        if r.loading || !r.has_more || r.loading_more || col + 3 < r.items.len() {
            return;
        }
        r.loading_more = true;
        let page = r.page + 1;
        self.wanted.push((r.call(page), Ticket::Row { row, page }));
    }

    /// A grid is open: its first page, and the genres and countries of the
    /// filters.
    pub fn want_grid(&mut self, section: Section) {
        let g = &mut self.grids[section.index()];
        if !g.requested {
            g.requested = true;
            let query = g.filters.query(section, g.page);
            self.wanted.push((
                Call::Items(query),
                Ticket::Grid { section: section.index(), page: g.page, version: g.version },
            ));
        }
        if !self.genres_requested {
            self.genres_requested = true;
            self.wanted.push((Call::Genres, Ticket::Genres));
            self.wanted.push((Call::Countries, Ticket::Countries));
        }
    }

    /// Next grid page when the focus reaches the last two rows.
    pub fn want_more_grid(&mut self, section: Section, focused_row: usize, rows: usize) {
        let g = &mut self.grids[section.index()];
        if g.loading || !g.has_more || g.loading_more || focused_row + 2 < rows {
            return;
        }
        g.loading_more = true;
        let page = g.page + 1;
        let query = g.filters.query(section, page);
        self.wanted.push((Call::Items(query), Ticket::Grid { section: section.index(), page, version: g.version }));
    }

    /// Takes an answer meant for the feed; returns false for other tickets.
    pub fn answer(&mut self, ticket: &Ticket, answer: &Answer) -> bool {
        match ticket {
            Ticket::Row { row, page } => {
                self.row_answer(*row, *page, answer);
                true
            }
            Ticket::Meta { id } => {
                if let Ok(Data::Details(details)) = answer.as_deref() {
                    let meta = details.meta();
                    for item in self.rows.iter_mut().flat_map(|r| &mut r.items).filter(|i| i.id == *id) {
                        self.home_changed |= item.fill_meta(&meta);
                    }
                    self.told.insert(*id, meta);
                    self.missed.remove(id);
                } else {
                    let missed = self.missed.entry(*id).or_default();
                    *missed = (missed.0 + 1, true);
                }
                true
            }
            Ticket::Grid { section, page, version } => {
                self.grid_answer(*section, *page, *version, answer);
                true
            }
            Ticket::Genres => {
                if let Ok(Data::Genres(g)) = answer.as_deref() {
                    self.genres = Some(g.clone());
                } else {
                    self.genres_requested = false;
                }
                true
            }
            Ticket::Countries => {
                if let Ok(Data::Countries(c)) = answer.as_deref() {
                    self.countries = Some(c.clone());
                }
                true
            }
            _ => false,
        }
    }

    fn row_answer(&mut self, index: usize, page: u32, answer: &Answer) {
        let Some(row) = self.rows.get_mut(index) else { return };
        let first = page == 0 && (row.loading || row.stale);
        if answer.is_ok() && first {
            self.home_changed = true;
        }
        // What is already known about a title is on its card at once.
        let told = &self.told;
        let known = |item: &Item| {
            let mut item = item.clone();
            if let Some(meta) = told.get(&item.id) {
                item.fill_meta(meta);
            }
            item
        };
        match answer.as_deref() {
            Ok(Data::Items(items)) => {
                row.items = items.iter().map(known).collect();
                row.loading = false;
                row.stale = false;
                row.has_more = false;
                self.want_watching_details();
            }
            Ok(Data::Page(p)) => {
                if first {
                    row.items = p.items.iter().map(known).collect();
                    row.loading = false;
                    row.stale = false;
                    row.page = 0;
                } else if page == row.page + 1 {
                    // Appended without repeats (loadMoreForRow).
                    let seen: HashSet<u64> = row.items.iter().map(|i| i.id).collect();
                    row.items.extend(p.items.iter().filter(|i| !seen.contains(&i.id)).map(known));
                    row.page = page;
                    row.loading_more = false;
                } else {
                    return;
                }
                row.has_more = page + 1 < p.pagination.total;
            }
            // A failed row is hidden (loading false, no items), unless it
            // shows the last run's cards; a failed next page stops the row
            // from asking again.
            _ => {
                if first {
                    row.loading = false;
                    row.failed = Some(answer.clone().err().unwrap_or(Failure::Bad("unexpected answer".into())));
                } else {
                    row.loading_more = false;
                    row.has_more = false;
                }
            }
        }
    }

    fn grid_answer(&mut self, section: usize, page: u32, version: u64, answer: &Answer) {
        let Some(g) = self.grids.get_mut(section) else { return };
        if version != g.version {
            return;
        }
        match answer.as_deref() {
            Ok(Data::Page(p)) => {
                if page == 1 && g.loading {
                    g.items = p.items.clone();
                    g.loading = false;
                } else if page == g.page + 1 {
                    g.items.extend(p.items.iter().cloned());
                    g.page = page;
                    g.loading_more = false;
                } else {
                    return;
                }
                g.failed = None;
                g.total_items = p.pagination.total_items;
                g.has_more = page < p.pagination.total;
            }
            Err(e) => {
                if g.loading {
                    g.loading = false;
                    g.failed = Some(e.clone());
                } else {
                    g.loading_more = false;
                }
            }
            Ok(_) => {}
        }
    }

    /// "Continue watching" asks again (playing changed it); its cards stay
    /// until the answer, and their details are asked for again.
    pub fn refresh_watching(&mut self) {
        for row in self.rows.iter_mut().filter(|r| r.source == Source::Watching) {
            row.requested = false;
            row.failed = None;
        }
        self.asked.clear();
        self.missed.clear();
    }

    /// Nothing to show on the home screen because rows failed (no network):
    /// the screen offers to try again.
    pub fn home_failed(&self) -> Option<&Failure> {
        if self.rows.iter().any(Row::shown) {
            return None;
        }
        self.rows.iter().find_map(|r| r.failed.as_ref())
    }

    /// Asks again for what failed: a grid's first page, or the home rows.
    pub fn retry(&mut self, section: Option<Section>) {
        match section {
            Some(s) => {
                let g = &mut self.grids[s.index()];
                if g.failed.is_some() {
                    g.failed = None;
                    g.loading = true;
                    g.requested = false;
                }
            }
            None => {
                for row in self.rows.iter_mut().filter(|r| r.failed.is_some()) {
                    row.failed = None;
                    row.loading = row.items.is_empty();
                    row.requested = false;
                }
                for (id, (times, wait)) in &mut self.missed {
                    if *times < DETAILS_TRIES && std::mem::take(wait) {
                        self.asked.remove(id);
                    }
                }
                self.want_watching_details();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinopub::{Page, Pagination};
    use std::sync::Arc;

    fn item(id: u64) -> Item {
        Item { id, title: format!("T{id}"), year: 2020, quality: 1080, imdb: 7.0, ..Item::default() }
    }

    fn page(ids: std::ops::Range<u64>, current: u32, total: u32) -> Answer {
        Ok(Arc::new(Data::Page(Page {
            items: ids.map(item).collect(),
            pagination: Pagination { current, total, total_items: total * 20, perpage: 20 },
        })))
    }

    #[test]
    fn home_rows_match_the_web_app() {
        let rows = home_rows(1_766_300_000, true);
        let keys: Vec<&str> = rows.iter().map(|r| r.title_key).collect();
        assert_eq!(
            keys,
            [
                "categoryContinueWatching",
                "popularMovies",
                "freshMovies",
                "popularSeries",
                "freshSeries",
                "newConcerts",
                "newDocs",
                "newDocuseries",
                "newTvShows"
            ]
        );
        match &rows[1].source {
            Source::Items(q) => {
                assert_eq!((q.kind, q.sort, q.page, q.perpage), (Some("movie"), Some("views-"), Some(0), Some(20)));
                assert!(q.conditions[0].starts_with("created>="));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(home_rows(1_766_300_000, false).len(), 8, "the setting hides Continue watching");
    }

    #[test]
    fn rows_load_once_and_page_on_demand() {
        let mut feed = Feed::new(1_766_300_000, false);
        feed.want_home();
        assert_eq!(feed.wanted.len(), 8);
        feed.wanted.clear();
        feed.want_home();
        assert!(feed.wanted.is_empty(), "asked once");
        // Popular movies: 20 cards of 3 pages.
        assert!(feed.answer(&Ticket::Row { row: 0, page: 0 }, &page(0..20, 0, 3)));
        assert!(!feed.rows[0].loading && feed.rows[0].has_more);
        feed.want_more_row(0, 10);
        assert!(feed.wanted.is_empty(), "far from the end");
        feed.want_more_row(0, 17);
        assert_eq!(feed.wanted.len(), 1);
        feed.want_more_row(0, 18);
        assert_eq!(feed.wanted.len(), 1, "one page at a time");
        // The next page repeats one card: it is not added twice.
        feed.answer(&Ticket::Row { row: 0, page: 1 }, &page(19..40, 1, 3));
        assert_eq!(feed.rows[0].items.len(), 40);
        assert!(feed.rows[0].has_more);
        feed.answer(&Ticket::Row { row: 1, page: 0 }, &page(0..0, 0, 1));
        assert!(!feed.rows[1].shown(), "an empty row takes no space");
    }

    #[test]
    fn continue_watching_fills_missing_ratings() {
        let mut feed = Feed::new(1_766_300_000, true);
        let mut bare = item(5);
        bare.quality = 0;
        bare.imdb = 0.0;
        feed.answer(&Ticket::Row { row: 0, page: 0 }, &Ok(Arc::new(Data::Items(vec![bare, item(6)]))));
        assert!(!feed.rows[0].has_more);
        let metas: Vec<&Ticket> = feed.wanted.iter().map(|(_, t)| t).collect();
        // The complete card too: a film's progress comes with its details.
        assert_eq!(metas, [&Ticket::Meta { id: 5 }, &Ticket::Meta { id: 6 }]);
        let mut details = crate::details::Details::default();
        details.item = Item { imdb: 8.0, kinopoisk: 7.5, percent: 90, quality: 2160, year: 2019, ..item(5) };
        details.videos = vec![crate::details::Video {
            number: 1,
            duration: 1000,
            watching: Some(crate::details::Watching { status: Some(0), time: Some(250.0) }),
            ..Default::default()
        }];
        feed.answer(&Ticket::Meta { id: 5 }, &Ok(Arc::new(Data::Details(Box::new(details)))));
        assert_eq!(feed.rows[0].items[0].quality, 2160);
        assert_eq!(feed.rows[0].items[0].year, 2020, "kept");
        assert_eq!(feed.rows[0].items[0].watched, 0.25, "a film's progress bar");
    }

    fn told(id: u64) -> Answer {
        let mut details = crate::details::Details { plot: "Plot".into(), ..Default::default() };
        details.item = Item { imdb: 8.0, quality: 2160, year: 2019, ..item(id) };
        Ok(Arc::new(Data::Details(Box::new(details))))
    }

    /// The first card of the last run's home has the focus, so its details
    /// are asked for and may come before the fresh list does: the list,
    /// which says little, must not leave the card empty.
    #[test]
    fn a_fresh_list_keeps_what_the_cards_already_tell() {
        let bare = |id| Item { id, title: format!("T{id}"), ..Item::default() };
        let mut last = Feed::new(1_766_300_000, true);
        last.answer(&Ticket::Row { row: 0, page: 0 }, &Ok(Arc::new(Data::Items(vec![bare(5), item(6)]))));
        let saved = last.save_home().json();

        let mut feed = Feed::new(1_766_400_000, true);
        feed.load_home(&saved);
        feed.want_home();
        feed.want_story(5);
        feed.want_story(5);
        let asked = |feed: &Feed, id| feed.wanted.iter().filter(|(_, t)| *t == Ticket::Meta { id }).count();
        assert_eq!(asked(&feed, 5), 1);
        feed.answer(&Ticket::Meta { id: 5 }, &told(5));
        let list = Ok(Arc::new(Data::Items(vec![bare(5), bare(6), bare(7)])));
        feed.answer(&Ticket::Row { row: 0, page: 0 }, &list);
        let cards = &feed.rows[0].items;
        assert_eq!((cards[0].year, cards[0].quality, cards[0].plot.as_str()), (2019, 2160, "Plot"));
        assert_eq!(cards[1].year, 2020, "from the last run, until its details come");
        assert_eq!(cards[2].year, 0);
        assert_eq!([5, 6, 7].map(|id| asked(&feed, id)), [1, 1, 1]);
        // An answer on its way when the list comes fills the new card.
        feed.answer(&Ticket::Meta { id: 6 }, &told(6));
        assert_eq!((feed.rows[0].items[1].year, feed.rows[0].items[1].imdb), (2019, 8.0));

        // Asked again after watching: nothing goes blank meanwhile.
        feed.refresh_watching();
        feed.wanted.clear();
        feed.answer(&Ticket::Row { row: 0, page: 0 }, &list);
        assert_eq!(feed.rows[0].items[0].plot, "Plot");
        assert_eq!([5, 6, 7].map(|id| asked(&feed, id)), [1, 1, 1]);
    }

    #[test]
    fn details_that_did_not_come_are_asked_for_again() {
        let mut feed = Feed::new(1_766_300_000, true);
        let bare = Item { id: 5, title: "T5".into(), ..Item::default() };
        feed.answer(&Ticket::Row { row: 0, page: 0 }, &Ok(Arc::new(Data::Items(vec![bare]))));
        for time in 1..=DETAILS_TRIES {
            assert_eq!(feed.wanted.len(), 1, "time {time}");
            feed.wanted.clear();
            assert!(!feed.details_missed());
            feed.answer(&Ticket::Meta { id: 5 }, &Err(Failure::Offline("timeout".into())));
            feed.want_story(5);
            assert!(feed.wanted.is_empty(), "not at once");
            assert_eq!(feed.details_missed(), time < DETAILS_TRIES);
            feed.retry(None);
        }
        assert!(feed.wanted.is_empty(), "not for ever");
        feed.refresh_watching();
        feed.want_story(5);
        feed.answer(&Ticket::Meta { id: 5 }, &told(5));
        assert_eq!(feed.rows[0].items[0].year, 2019);
    }

    #[test]
    fn grids_page_and_drop_answers_of_old_filters() {
        let mut feed = Feed::new(1_766_300_000, true);
        feed.want_grid(Section::Series);
        let calls: Vec<&Call> = feed.wanted.iter().map(|(c, _)| c).collect();
        assert!(
            matches!(calls[0], Call::Items(q) if q.kind == Some("serial") && q.page == Some(1) && q.perpage == Some(48))
        );
        assert!(calls.contains(&&Call::Genres) && calls.contains(&&Call::Countries));
        feed.wanted.clear();
        let s = Section::Series.index();
        feed.answer(&Ticket::Grid { section: s, page: 1, version: 1 }, &page(0..48, 1, 5));
        assert_eq!(feed.grids[s].items.len(), 48);
        feed.want_more_grid(Section::Series, 5, 8);
        assert!(feed.wanted.is_empty());
        feed.want_more_grid(Section::Series, 6, 8);
        assert_eq!(feed.wanted.len(), 1);
        // The filters change while page 2 is on its way: it is dropped.
        let filters = Filters { only_4k: true, finished: true, kinopoisk_from: Some(7), ..Filters::default() };
        feed.grids[s].set_filters(filters);
        feed.answer(&Ticket::Grid { section: s, page: 2, version: 1 }, &page(48..96, 2, 5));
        assert!(feed.grids[s].items.is_empty() && feed.grids[s].loading);
        feed.wanted.clear();
        feed.want_grid(Section::Series);
        match &feed.wanted[0].0 {
            Call::Items(q) => {
                assert!(q.only_4k && q.finished);
                assert_eq!(q.conditions, vec!["kinopoisk_rating>=7".to_owned()]);
            }
            other => panic!("{other:?}"),
        }
        // Movies have no "finished" filter.
        assert!(!Filters { finished: true, ..Filters::default() }.query(Section::Movies, 1).finished);
    }

    #[test]
    fn the_last_home_shows_at_once_and_fresh_rows_replace_it() {
        let mut feed = Feed::new(1_766_300_000, true);
        feed.answer(&Ticket::Row { row: 1, page: 0 }, &page(0..20, 0, 3));
        feed.answer(&Ticket::Row { row: 0, page: 0 }, &Ok(Arc::new(Data::Items(vec![item(7)]))));
        assert!(feed.home_changed);
        let saved = feed.save_home().json();
        let mut next = Feed::new(1_766_400_000, true);
        assert_eq!(next.load_home(&saved), 2);
        assert!(next.rows[1].stale && !next.rows[1].loading && next.rows[1].items.len() == 20);
        assert!(next.rows[2].loading, "rows empty last time still load");
        next.want_home();
        assert_eq!(next.wanted.len(), 9, "stale rows are asked for again");
        // No network: the old cards stay.
        next.answer(&Ticket::Row { row: 1, page: 0 }, &Err(Failure::Offline("timeout".into())));
        assert_eq!(next.rows[1].items.len(), 20);
        next.retry(None);
        next.want_home();
        next.answer(&Ticket::Row { row: 1, page: 0 }, &page(100..120, 0, 3));
        assert!(!next.rows[1].stale);
        assert_eq!(next.rows[1].items[0].id, 100);
        assert_eq!(Feed::new(0, true).load_home("{\"version\":99}"), 0);
        assert_eq!(Feed::new(0, true).load_home("not json"), 0);
    }

    #[test]
    fn a_home_without_network_can_try_again() {
        let mut feed = Feed::new(1_766_300_000, false);
        feed.want_home();
        feed.wanted.clear();
        for row in 0..8 {
            feed.answer(&Ticket::Row { row, page: 0 }, &Err(Failure::Offline("timeout".into())));
        }
        assert!(matches!(feed.home_failed(), Some(Failure::Offline(_))));
        feed.retry(None);
        assert!(feed.home_failed().is_none());
        feed.want_home();
        assert_eq!(feed.wanted.len(), 8);
    }

    #[test]
    fn a_grid_without_network_can_try_again() {
        let mut feed = Feed::new(1_766_300_000, true);
        feed.want_grid(Section::Movies);
        feed.answer(&Ticket::Grid { section: 0, page: 1, version: 1 }, &Err(Failure::Offline("timeout".into())));
        assert!(feed.grids[0].failed.is_some());
        feed.wanted.clear();
        feed.retry(Some(Section::Movies));
        feed.want_grid(Section::Movies);
        assert_eq!(feed.wanted.len(), 1);
    }

    #[test]
    fn years_from_now_to_1970() {
        let y = years(2026);
        assert_eq!((y[0], *y.last().unwrap(), y.len()), (2026, 1970, 57));
    }
}
