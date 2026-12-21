//! Test data for stage 1: the home rows and the category grids, built from
//! real posters and titles (testdata/catalog.tsv) with made-up quality,
//! ratings and episodes. Stage 2 replaces this with KinoPub.

use std::path::{Path, PathBuf};

static CATALOG: &str = include_str!("../testdata/catalog.tsv");

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Unique per card, as KinoPub item ids are; posters are cached by it.
    pub id: u64,
    /// "Local / Original", as KinoPub writes titles.
    pub title: String,
    pub year: u16,
    /// Vertical resolution of the best stream; 0 when unknown.
    pub quality: u16,
    pub imdb: f32,
    pub kinopoisk: f32,
    /// Share of positive votes, 0 when there are none.
    pub percent: u8,
    /// File name of the poster in testdata/posters, without ".jpg".
    pub poster: &'static str,
    /// Season and episode, for the continue-watching row.
    pub episode: Option<(u16, u16)>,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub title: &'static str,
    pub items: Vec<Item>,
}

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

    /// Category titles of the Russian interface (src/i18n/translations.ts).
    pub fn title(self) -> &'static str {
        match self {
            Section::Movies => "Фильмы",
            Section::Series => "Сериалы",
            Section::Concerts => "Концерты",
            Section::ThreeD => "3D",
            Section::Docs => "Документальные",
            Section::TvShows => "ТВ-шоу",
        }
    }

    pub fn index(self) -> usize {
        Section::ALL.iter().position(|&s| s == self).unwrap_or(0)
    }
}

struct Film {
    poster: &'static str,
    year: u16,
    title: &'static str,
}

fn films() -> Vec<Film> {
    CATALOG
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let poster = parts.next()?;
            let year = parts.next()?.parse().ok()?;
            let title = parts.next()?;
            Some(Film { poster, year, title })
        })
        .collect()
}

/// Stable pseudo-random numbers per item (splitmix64), so every run and
/// every test sees the same cards.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn item(id: u64, film: &Film, episode: Option<(u16, u16)>) -> Item {
    let r = mix(id);
    let pick = |shift: u32, n: u64| (r >> shift) % n;
    let rating = |shift: u32| if pick(shift, 10) == 0 { 0.0 } else { 4.5 + pick(shift + 4, 45) as f32 / 10.0 };
    let quality = match pick(40, 20) {
        0..=9 => 1080,
        10..=14 => 2160,
        15..=17 => 720,
        _ => 0,
    };
    let percent = if pick(48, 8) == 0 { 0 } else { 20 + pick(52, 80) as u8 };
    Item {
        id,
        title: film.title.to_owned(),
        year: film.year,
        quality,
        imdb: rating(8),
        kinopoisk: rating(20),
        percent,
        poster: film.poster,
        episode,
    }
}

/// `count` items for one row or grid, walking the films in an order of its
/// own so that rows do not look alike.
fn items(films: &[Film], first_id: u64, count: usize, salt: u64) -> Vec<Item> {
    let n = films.len().max(1);
    // A step coprime with n visits every film before repeating one.
    let mut step = (mix(salt) % n as u64) as usize | 1;
    while gcd(step, n) != 1 {
        step += 2;
    }
    let start = (mix(salt ^ 0xabcd) % n as u64) as usize;
    (0..count).map(|i| item(first_id + i as u64, &films[(start + i * step) % n], None)).collect()
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The home screen rows, in the web app's order (createHomeRowConfigs).
pub fn home_rows() -> Vec<Row> {
    let films = films();
    let mut watching = items(&films, 1_000, 8, 1);
    for (i, item) in watching.iter_mut().enumerate() {
        if i % 2 == 1 {
            item.episode = Some((1 + (i as u16 % 3), 2 + (i as u16 * 3) % 9));
        }
    }
    let row = |title, n: u64, count, salt| Row { title, items: items(&films, 1_000 * n, count, salt) };
    vec![
        Row { title: "Продолжить просмотр", items: watching },
        row("Популярные фильмы", 2, 40, 2),
        row("Свежие фильмы", 3, 40, 3),
        row("Популярные сериалы", 4, 40, 4),
        row("Свежие сериалы", 5, 40, 5),
        row("Новые концерты", 6, 20, 6),
        row("Новые документальные", 7, 20, 7),
        row("Новые докусериалы", 8, 20, 8),
        row("Новые ТВ-шоу", 9, 20, 9),
    ]
}

/// The titles of a category grid: several pages, as if the user had kept
/// scrolling.
pub fn category(section: Section) -> Vec<Item> {
    let films = films();
    let count = if section == Section::Movies { 240 } else { 120 };
    items(&films, 100_000 + 10_000 * section.index() as u64, count, 100 + section.index() as u64)
}

/// The part of a "Local / Original" title the card shows: the local one in
/// the Russian and Ukrainian interfaces (cardTitleForLanguage).
pub fn card_title(title: &str) -> &str {
    match title.split_once('/') {
        Some((local, original)) => {
            let local = local.trim();
            if local.is_empty() { original.trim() } else { local }
        }
        None => title.trim(),
    }
}

/// "4K", "HD" or nothing, as on the web card.
pub fn quality_label(quality: u16) -> Option<&'static str> {
    match quality {
        2160.. => Some("4K"),
        720..=2159 => Some("HD"),
        _ => None,
    }
}

pub fn rating_text(value: f32) -> String {
    if value > 0.0 { format!("{value:.1}") } else { "—".to_owned() }
}

/// Where the test posters are: next to the executable in the package, or in
/// the source tree for desktop builds.
pub fn poster_dir() -> Option<PathBuf> {
    let beside_exe = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("testdata/posters")));
    let source_tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/posters");
    [beside_exe, Some(source_tree)].into_iter().flatten().find(|d| d.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_lists_every_poster_file() {
        let films = films();
        assert!(films.len() >= 40, "{}", films.len());
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/posters");
        for film in &films {
            assert!(dir.join(format!("{}.jpg", film.poster)).is_file(), "{}", film.poster);
            assert!(film.title.contains(" / "), "{}", film.title);
            assert!((1900..2030).contains(&film.year));
        }
        let files = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(files, films.len(), "every file is in the catalog");
    }

    #[test]
    fn ids_are_unique_and_data_is_stable() {
        let rows = home_rows();
        assert_eq!(rows.len(), 9);
        assert_eq!(rows[0].title, "Продолжить просмотр");
        let mut ids = HashSet::new();
        for row in &rows {
            for item in &row.items {
                assert!(ids.insert(item.id), "duplicate id {}", item.id);
            }
        }
        for section in Section::ALL {
            for item in category(section) {
                assert!(ids.insert(item.id), "duplicate id {}", item.id);
            }
        }
        assert_eq!(home_rows()[1].items, rows[1].items, "the same every time");
        // Neighbouring cards in a row show different films.
        assert!(rows[1].items.windows(2).all(|w| w[0].poster != w[1].poster));
        assert!(rows[0].items.iter().any(|i| i.episode.is_some()));
        assert!(rows[1].items.iter().all(|i| i.episode.is_none()));
        let movies = category(Section::Movies);
        assert_eq!(movies.len(), 240);
        assert!(movies.iter().any(|i| i.quality == 2160) && movies.iter().any(|i| i.imdb == 0.0));
    }

    #[test]
    fn card_titles_and_labels_follow_the_web_card() {
        assert_eq!(card_title("Война миров / The War of the Worlds"), "Война миров");
        assert_eq!(card_title(" / Vertigo"), "Vertigo");
        assert_eq!(card_title("Тарантул"), "Тарантул");
        assert_eq!(quality_label(2160), Some("4K"));
        assert_eq!(quality_label(1080), Some("HD"));
        assert_eq!(quality_label(720), Some("HD"));
        assert_eq!(quality_label(480), None);
        assert_eq!(rating_text(7.0), "7.0");
        assert_eq!(rating_text(0.0), "—");
    }
}
