//! Interface strings in the four languages of the web app (native/SPEC.md,
//! section 6). assets/i18n.tsv is copied from src/i18n/translations.ts by
//! scripts/import-translations.py; assets/i18n-native.tsv holds the strings
//! the web app does not have (approved differences, service texts). A key
//! missing from both shows as itself, and a test checks that every key the
//! app uses is there.

use std::collections::HashMap;
use std::sync::OnceLock;

static TABLE: &str = include_str!("../assets/i18n.tsv");
static NATIVE: &str = include_str!("../assets/i18n-native.tsv");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    En,
    Ru,
    Uk,
    De,
}

impl Lang {
    pub const ALL: [Lang; 4] = [Lang::En, Lang::Ru, Lang::Uk, Lang::De];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
            Lang::Uk => "uk",
            Lang::De => "de",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code() == code)
    }

    /// A BCP-47 or webOS locale ("ru-RU", "de_DE", "en") as an interface
    /// language (mapLocaleToLanguage in src/i18n/systemLanguage.ts).
    pub fn from_locale(locale: &str) -> Option<Lang> {
        let primary = locale.trim().to_ascii_lowercase().replace('_', "-");
        Lang::from_code(primary.split('-').next().unwrap_or(""))
    }

    fn column(self) -> usize {
        match self {
            Lang::En => 0,
            Lang::Ru => 1,
            Lang::Uk => 2,
            Lang::De => 3,
        }
    }

    /// Russian and Ukrainian show the local half of "Local / Original"
    /// titles, the other languages the original (cardTitleForLanguage).
    pub fn prefers_local_titles(self) -> bool {
        matches!(self, Lang::Ru | Lang::Uk)
    }
}

type Strings = HashMap<&'static str, [String; 4]>;

fn strings() -> &'static Strings {
    static STRINGS: OnceLock<Strings> = OnceLock::new();
    STRINGS.get_or_init(|| {
        let mut map = HashMap::new();
        let rows = TABLE.lines().chain(NATIVE.lines()).filter(|l| !l.starts_with('#') && !l.is_empty());
        for line in rows.filter(|l| !l.starts_with("key\t")) {
            let mut parts = line.split('\t');
            let Some(key) = parts.next() else { continue };
            let mut values: [String; 4] = Default::default();
            for value in &mut values {
                *value = unescape(parts.next().unwrap_or(""));
            }
            map.insert(key, values);
        }
        map
    })
}

fn unescape(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The string for `key` in `lang`; the key itself if the table lacks it.
pub fn tr(lang: Lang, key: &'static str) -> &'static str {
    match strings().get(key) {
        Some(values) => values[lang.column()].as_str(),
        None => key,
    }
}

/// `key` in `lang` with `{n}` and `{total}` (or any `{name}`) replaced.
pub fn tr_with(lang: Lang, key: &'static str, values: &[(&str, &str)]) -> String {
    let mut out = tr(lang, key).to_owned();
    for (name, value) in values {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// A count with thousands grouped as the language writes them: "1 240"
/// (narrow no-break space) in Russian and Ukrainian, "1,240" in English,
/// "1.240" in German.
pub fn group_digits(n: u64, lang: Lang) -> String {
    let digits = n.to_string();
    if digits.len() <= 3 {
        return digits;
    }
    let sep = match lang {
        Lang::En => ",",
        Lang::De => ".",
        Lang::Ru | Lang::Uk => "\u{202f}",
    };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(sep);
        }
        out.push(c);
    }
    out
}

/// What is counted, for [`counted`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    NewEpisodes,
    Seasons,
    Films,
    Channels,
    Days,
}

/// The form of a word after a number: one, a few (Russian and Ukrainian
/// 2–4), many.
fn plural(n: u64, lang: Lang) -> usize {
    match lang {
        Lang::En | Lang::De => usize::from(n != 1) * 2,
        Lang::Ru | Lang::Uk => match (n % 10, n % 100) {
            (1, h) if h != 11 => 0,
            (2..=4, h) if !(12..=14).contains(&h) => 1,
            _ => 2,
        },
    }
}

/// "3 new episodes" in the language's grammar.
pub fn counted(n: u64, what: Counted, lang: Lang) -> String {
    use Counted::*;
    let words: [&str; 3] = match (what, lang) {
        (NewEpisodes, Lang::En) => ["new episode", "", "new episodes"],
        (NewEpisodes, Lang::Ru) => ["новая серия", "новые серии", "новых серий"],
        (NewEpisodes, Lang::Uk) => ["нова серія", "нові серії", "нових серій"],
        (NewEpisodes, Lang::De) => ["neue Folge", "", "neue Folgen"],
        (Seasons, Lang::En) => ["season", "", "seasons"],
        (Seasons, Lang::Ru) => ["сезон", "сезона", "сезонов"],
        (Seasons, Lang::Uk) => ["сезон", "сезони", "сезонів"],
        (Seasons, Lang::De) => ["Staffel", "", "Staffeln"],
        (Films, Lang::En) => ["title", "", "titles"],
        (Films, Lang::Ru) => ["фильм", "фильма", "фильмов"],
        (Films, Lang::Uk) => ["фільм", "фільми", "фільмів"],
        (Films, Lang::De) => ["Titel", "", "Titel"],
        (Channels, Lang::En) => ["channel", "", "channels"],
        (Channels, Lang::Ru) => ["канал", "канала", "каналов"],
        (Channels, Lang::Uk) => ["канал", "канали", "каналів"],
        (Channels, Lang::De) => ["Sender", "", "Sender"],
        (Days, Lang::En) => ["day", "", "days"],
        (Days, Lang::Ru) => ["день", "дня", "дней"],
        (Days, Lang::Uk) => ["день", "дні", "днів"],
        (Days, Lang::De) => ["Tag", "", "Tage"],
    };
    format!("{} {}", group_digits(n, lang), words[plural(n, lang)])
}

/// "Season 2".
pub fn season_name(season: u32, lang: Lang) -> String {
    match lang {
        Lang::En => format!("Season {season}"),
        Lang::Ru | Lang::Uk => format!("{season} сезон"),
        Lang::De => format!("Staffel {season}"),
    }
}

/// "Season 2, episode 4".
pub fn episode_place(season: u32, episode: u32, lang: Lang) -> String {
    match lang {
        Lang::En => format!("Season {season}, episode {episode}"),
        Lang::Ru => format!("{season} сезон, {episode} серия"),
        Lang::Uk => format!("{season} сезон, {episode} серія"),
        Lang::De => format!("Staffel {season}, Folge {episode}"),
    }
}

/// The line under a title of the lists: "3 {new}" is a number of new
/// episodes, "S2E5" an episode; anything else stays.
pub fn note(badge: &str, lang: Lang) -> String {
    if let Some(n) = badge.strip_suffix(" {new}").and_then(|n| n.parse().ok()) {
        return counted(n, Counted::NewEpisodes, lang);
    }
    let place = badge.strip_prefix('S').and_then(|r| r.split_once('E'));
    match place.and_then(|(s, e)| Some((s.parse().ok()?, e.parse().ok()?))) {
        Some((s, e)) => episode_place(s, e, lang),
        None => badge.to_owned(),
    }
}

/// "Local / Original" as the card shows it in `lang`.
pub fn card_title(title: &str, lang: Lang) -> &str {
    match title.split_once('/') {
        None => title.trim(),
        Some((local, original)) => {
            let (local, original) = (local.trim(), original.trim());
            let (first, second) = if lang.prefers_local_titles() { (local, original) } else { (original, local) };
            if first.is_empty() { second } else { first }
        }
    }
}

/// Keys of the strings the app draws; checked against the table in tests.
#[cfg(test)]
pub const USED_KEYS: &[&str] = &[
    "menuHome",
    "menuSearch",
    "menuHistory",
    "menuMovies",
    "menuSeries",
    "menuConcerts",
    "menu3D",
    "menuDocs",
    "menuTvShows",
    "menuLiveTV",
    "menuCollections",
    "menuBookmarks",
    "menuWatching",
    "menuSettings",
    "menuProfile",
    "categoryMovies",
    "categorySeries",
    "categoryConcerts",
    "category3D",
    "categoryDocs",
    "categoryTvShows",
    "categoryContinueWatching",
    "popularMovies",
    "freshMovies",
    "popularSeries",
    "freshSeries",
    "newConcerts",
    "newDocs",
    "newDocuseries",
    "newTvShows",
    "loading",
    "loadingContent",
    "loadingMore",
    "errorNoItems",
    "authTitle",
    "authInstructions",
    "authVisit",
    "authEnterCode",
    "authWaiting",
    "genre",
    "country",
    "sort",
    "year",
    "quality",
    "filterKp",
    "filterImdb",
    "filterFinished",
    "allGenres",
    "allCountries",
    "allYears",
    "allQualities",
    "filter4k",
    "ratingAny",
    "ratingFrom6",
    "ratingFrom7",
    "ratingFrom8",
    "finishedAny",
    "finishedOnly",
    "sortNewest",
    "sortRating",
    "sortViews",
    "sortYear",
    "sortTitle",
    "profile",
    "logout",
    "subscription",
    "subscriptionActive",
    "subscriptionInactive",
    "expires",
    "daysLeft",
    "errorLoading",
    "retry",
    "positionOf",
    "reset",
    "noConnection",
    "retrying",
    "scanCode",
    "codeRenewed",
    "sessionEnded",
    "openLater",
    "sectionLater",
    "exitAgain",
    "lostMarked",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_notes_read_naturally() {
        use Counted::*;
        assert_eq!(counted(1, NewEpisodes, Lang::Ru), "1 новая серия");
        assert_eq!(counted(3, NewEpisodes, Lang::Ru), "3 новые серии");
        assert_eq!(counted(11, NewEpisodes, Lang::Ru), "11 новых серий");
        assert_eq!(counted(22, Films, Lang::Uk), "22 фільми");
        assert_eq!(counted(1, Seasons, Lang::En), "1 season");
        assert_eq!(counted(2, Seasons, Lang::De), "2 Staffeln");
        assert_eq!(note("8 {new}", Lang::Ru), "8 новых серий");
        assert_eq!(note("S2E4", Lang::Ru), "2 сезон, 4 серия");
        assert_eq!(note("Summer", Lang::Ru), "Summer");
    }

    #[test]
    fn reads_all_four_languages() {
        assert_eq!(tr(Lang::En, "authTitle"), "Sign In");
        assert_eq!(tr(Lang::Ru, "authTitle"), "Вход");
        assert_eq!(tr(Lang::Uk, "authTitle"), "Вхід");
        assert_eq!(tr(Lang::De, "authTitle"), "Anmelden");
        assert_eq!(tr(Lang::Ru, "noSuchKey"), "noSuchKey");
    }

    #[test]
    fn every_key_the_app_uses_is_in_the_table() {
        for key in USED_KEYS {
            assert!(strings().contains_key(key), "{key} is in neither assets/i18n.tsv nor assets/i18n-native.tsv");
            for lang in Lang::ALL {
                assert!(!tr(lang, key).is_empty(), "{key} is empty in {lang:?}");
            }
        }
    }

    #[test]
    fn fills_placeholders_and_groups_digits() {
        assert_eq!(tr_with(Lang::Ru, "positionOf", &[("n", "37"), ("total", "1 240")]), "37 из 1 240");
        assert_eq!(group_digits(1240, Lang::Ru), "1\u{202f}240");
        assert_eq!(group_digits(1_234_567, Lang::En), "1,234,567");
        assert_eq!(group_digits(1240, Lang::De), "1.240");
        assert_eq!(group_digits(999, Lang::Uk), "999");
    }

    #[test]
    fn maps_locales() {
        assert_eq!(Lang::from_locale("ru-RU"), Some(Lang::Ru));
        assert_eq!(Lang::from_locale("uk_UA"), Some(Lang::Uk));
        assert_eq!(Lang::from_locale("DE"), Some(Lang::De));
        assert_eq!(Lang::from_locale("en-GB"), Some(Lang::En));
        assert_eq!(Lang::from_locale("fr-FR"), None);
        assert_eq!(Lang::from_locale(""), None);
    }

    #[test]
    fn card_titles_follow_the_language() {
        assert_eq!(card_title("Чужой / Alien", Lang::Ru), "Чужой");
        assert_eq!(card_title("Чужой / Alien", Lang::Uk), "Чужой");
        assert_eq!(card_title("Чужой / Alien", Lang::En), "Alien");
        assert_eq!(card_title("Чужой / ", Lang::De), "Чужой");
        assert_eq!(card_title("Без перевода", Lang::En), "Без перевода");
    }
}
