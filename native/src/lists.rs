//! KinoPub requests of stage 5's screens (native/SPEC.md, section 10):
//! search, history, bookmark folders and their titles, collections, the
//! content types and the TV channels, as the web app makes them
//! (src/api/kinopub.ts).

use serde_json::{Value, json};

use crate::kinopub::{Item, Page, num, parse, parse_page, text, title_of};
use crate::net::{Body, Request, encode};

/// One title of /v1/history with the episode it ended on, if a series.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryEntry {
    pub item: Item,
    /// Season and episode of a series (getHistory's `episodeInfo`); KinoPub
    /// calls a film season 0.
    pub episode: Option<(u32, u32)>,
    /// When it was watched last, Unix seconds (`watchedAt`); 0 unknown.
    pub seen: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    /// Pages in all.
    pub total: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collection {
    pub id: u64,
    pub title: String,
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CollectionsPage {
    pub items: Vec<Collection>,
    pub total: u32,
}

/// A content type of the search filter (/v1/types): its id is a string
/// ("movie", "serial", …).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContentType {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub logo: String,
}

/// The series types of the history (HISTORY_SERIES_TYPES).
pub fn is_series_type(kind: &str) -> bool {
    matches!(kind, "serial" | "docuserial" | "tvshow")
}

// ---------- Requests ----------

pub fn history_request(base: &str, page: u32, perpage: u32) -> Request {
    Request::get(format!("{base}/v1/history?page={page}&perpage={}", perpage.clamp(1, 50)))
}

pub fn clear_history_request(base: &str, id: u64) -> Request {
    Request::post(format!("{base}/v1/history/clear-for-item"), Body::Json(json!({ "id": id }).to_string()))
}

pub fn bookmark_items_request(base: &str, folder: u64, page: u32, perpage: u32) -> Request {
    Request::get(format!("{base}/v1/bookmarks/{folder}?page={page}&perpage={perpage}"))
}

pub fn create_folder_request(base: &str, title: &str) -> Request {
    Request::post(format!("{base}/v1/bookmarks/create"), Body::Json(json!({ "title": title }).to_string()))
}

pub fn remove_folder_request(base: &str, folder: u64) -> Request {
    Request::post(format!("{base}/v1/bookmarks/remove-folder"), Body::Json(json!({ "folder": folder }).to_string()))
}

pub fn collections_request(base: &str, page: u32, perpage: u32) -> Request {
    Request::get(format!("{base}/v1/collections?page={page}&perpage={perpage}"))
}

pub fn collection_items_request(base: &str, id: u64) -> Request {
    Request::get(format!("{base}/v1/collections/view?id={id}"))
}

pub fn types_request(base: &str) -> Request {
    Request::get(format!("{base}/v1/types"))
}

/// searchItems: the words, then the field and the type when chosen.
pub fn search_request(base: &str, q: &str, field: Option<&str>, kind: Option<&str>, perpage: u32) -> Request {
    let mut url = format!("{base}/v1/items/search?q={}", encode(q));
    if let Some(f) = field {
        url.push_str(&format!("&field={}", encode(f)));
    }
    if let Some(t) = kind {
        url.push_str(&format!("&type={}", encode(t)));
    }
    url.push_str(&format!("&perpage={perpage}"));
    Request::get(url)
}

pub fn tv_request(base: &str) -> Request {
    Request::get(format!("{base}/v1/tv"))
}

// ---------- Answers ----------

pub fn parse_history(body: &[u8]) -> Result<HistoryPage, String> {
    let v = parse(body)?;
    let list = v.get("items").filter(|i| i.is_array()).or_else(|| v.get("history")).unwrap_or(&Value::Null);
    let entries = list
        .as_array()
        .map(|a| {
            a.iter()
                .map(|entry| {
                    let item = entry.get("item").filter(|i| i.is_object()).unwrap_or(entry);
                    let media = &entry["media"];
                    let item = Item::from_json(item);
                    let episode = media
                        .get("snumber")
                        .filter(|s| !s.is_null() && is_series_type(&item.kind))
                        .map(|s| (num(s) as u32, num(&media["number"]) as u32));
                    // `time` may be a place in the film: only a date counts.
                    let times = [&entry["last_seen"], &entry["watched_at"], &entry["time"]];
                    let seen = times.map(|t| num(t) as i64).into_iter().find(|t| *t > 1_000_000_000).unwrap_or(0);
                    HistoryEntry { item, episode, seen }
                })
                .collect()
        })
        .unwrap_or_default();
    let p = &v["pagination"];
    Ok(HistoryPage { entries, total: if p.is_null() { 1 } else { num(&p["total"]) as u32 } })
}

pub fn parse_bookmark_items(body: &[u8], page: u32, perpage: u32) -> Result<Page, String> {
    parse_page(body, page, perpage)
}

/// The folder made by /v1/bookmarks/create.
pub fn parse_created_folder(body: &[u8], title: &str) -> Result<crate::details::Folder, String> {
    let v = parse(body)?;
    let f = if v["folder"].is_object() { &v["folder"] } else { &v };
    let id = num(&f["id"]) as u64;
    if id == 0 {
        return Err("no folder id".into());
    }
    let named = text(&f["title"]);
    Ok(crate::details::Folder { id, title: if named.is_empty() { title.to_owned() } else { named }, count: 0 })
}

pub fn parse_collections(body: &[u8]) -> Result<CollectionsPage, String> {
    let v = parse(body)?;
    let items = v["items"]
        .as_array()
        .ok_or("no items")?
        .iter()
        .map(|c| Collection {
            id: num(&c["id"]) as u64,
            title: text(&c["title"]),
            count: [&c["count"], &c["total"], &c["items_count"]]
                .iter()
                .map(|n| num(n))
                .find(|n| *n > 0.0)
                .unwrap_or(0.0) as u32,
        })
        .filter(|c| c.id != 0)
        .collect();
    let p = &v["pagination"];
    Ok(CollectionsPage { items, total: if p.is_null() { 1 } else { num(&p["total"]) as u32 } })
}

pub fn parse_types(body: &[u8]) -> Result<Vec<ContentType>, String> {
    let v = parse(body)?;
    Ok(v["items"]
        .as_array()
        .ok_or("no items")?
        .iter()
        .map(|t| ContentType { id: text(&t["id"]), title: title_of(t) })
        .filter(|t| !t.id.is_empty())
        .collect())
}

pub fn parse_channels(body: &[u8]) -> Result<Vec<Channel>, String> {
    let v = parse(body)?;
    let list = v.get("items").filter(|i| i.is_array()).or_else(|| v.get("channels")).unwrap_or(&Value::Null);
    Ok(list
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .map(|(i, c)| {
                    let logos = &c["logos"];
                    let logo = [text(&logos["s"]), text(&logos["m"]), text(&c["logo"])]
                        .into_iter()
                        .find(|l| !l.is_empty())
                        .unwrap_or_default();
                    let id = num(&c["id"]) as u64;
                    let title = [text(&c["title"]), text(&c["name"])].into_iter().find(|t| !t.is_empty());
                    let url = [text(&c["stream"]), text(&c["url"])].into_iter().find(|u| !u.is_empty());
                    Channel {
                        id: if id == 0 { i as u64 + 1 } else { id },
                        title: title.unwrap_or_default(),
                        url: url.unwrap_or_default(),
                        logo,
                    }
                })
                .collect()
        })
        .unwrap_or_default())
}

/// sortMovieItems: rating (IMDb, then KP, then likes), newest first on ties;
/// or year, newest first, then rating.
pub fn sort_rating(item: &Item) -> f32 {
    if item.imdb > 0.0 {
        item.imdb
    } else if item.kinopoisk > 0.0 {
        item.kinopoisk
    } else if item.percent > 0 {
        item.percent as f32 / 10.0
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Default,
    Year,
    Rating,
}

impl Sort {
    /// Pressing the same key again goes back to the server's order.
    pub fn toggle(self, to: Sort) -> Sort {
        if self == to { Sort::Default } else { to }
    }
}

/// The order to show `items` in: indices into it.
pub fn sorted(items: &[Item], sort: Sort) -> Vec<usize> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    let by = |a: &Item, b: &Item| match sort {
        Sort::Rating => sort_rating(b).total_cmp(&sort_rating(a)).then(b.year.cmp(&a.year)),
        Sort::Year => b.year.cmp(&a.year).then(sort_rating(b).total_cmp(&sort_rating(a))),
        Sort::Default => std::cmp::Ordering::Equal,
    };
    if sort != Sort::Default {
        order.sort_by(|&a, &b| by(&items[a], &items[b]));
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_history_with_episodes_and_types() {
        let body = br#"{"items":[
            {"item":{"id":7,"title":"S","type":"serial","year":2020,"posters":{"medium":"https://p/7.jpg"}},
             "media":{"snumber":2,"number":5,"title":"E","thumbnail":"https://t/7-2-5.jpg"},
             "time":1200,"last_seen":1766000000},
            {"item":{"id":8,"title":"M","type":"movie","posters":{"medium":"https://p/8.jpg"}},
             "media":{"id":1,"number":2,"snumber":0,"title":"","thumbnail":"https://t/8.jpg"},"time":1200}
        ],"pagination":{"total":3,"current":1}}"#;
        let h = parse_history(body).unwrap();
        assert_eq!(h.total, 3);
        assert_eq!((h.entries[0].episode, h.entries[0].seen), (Some((2, 5)), 1_766_000_000));
        assert_eq!(h.entries[0].item.poster, "https://p/7.jpg");
        // A film has no season, though KinoPub calls it 0; where it was left
        // is not a date.
        assert_eq!((h.entries[1].episode, h.entries[1].seen), (None, 0));
        assert_eq!(h.entries[1].item.poster, "https://p/8.jpg");
        assert!(is_series_type(&h.entries[0].item.kind) && !is_series_type(&h.entries[1].item.kind));
    }

    #[test]
    fn reads_collections_types_channels_and_new_folders() {
        let c = parse_collections(
            br#"{"items":[{"id":3,"title":"A","items_count":12},{"id":0}],"pagination":{"total":2}}"#,
        )
        .unwrap();
        assert_eq!(c.items, vec![Collection { id: 3, title: "A".into(), count: 12 }]);
        assert_eq!(c.total, 2);
        let t = parse_types(br#"{"items":[{"id":"movie","title":"Movies"},{"id":"","title":"x"}]}"#).unwrap();
        assert_eq!(t, vec![ContentType { id: "movie".into(), title: "Movies".into() }]);
        let ch = parse_channels(
            br#"{"channels":[{"id":4,"name":"One","url":"https://s/1.m3u8","logos":{"m":"https://l/1.png"}}]}"#,
        )
        .unwrap();
        assert_eq!(ch[0].title, "One");
        assert_eq!(ch[0].logo, "https://l/1.png");
        assert_eq!(ch[0].url, "https://s/1.m3u8");
        let f = parse_created_folder(br#"{"folder":{"id":9}}"#, "New").unwrap();
        assert_eq!((f.id, f.title.as_str()), (9, "New"));
        assert!(parse_created_folder(b"{}", "x").is_err());
    }

    #[test]
    fn requests_carry_what_the_web_app_sends() {
        let r = search_request("https://api", "две бабы", Some("actor"), Some("serial"), 48);
        assert_eq!(
            r.url,
            "https://api/v1/items/search?q=%D0%B4%D0%B2%D0%B5%20%D0%B1%D0%B0%D0%B1%D1%8B&field=actor&type=serial&perpage=48"
        );
        assert_eq!(history_request("https://api", 2, 80).url, "https://api/v1/history?page=2&perpage=50");
        let r = remove_folder_request("https://api", 5);
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://api/v1/bookmarks/remove-folder"));
        assert_eq!(collection_items_request("https://api", 4).url, "https://api/v1/collections/view?id=4");
    }

    #[test]
    fn sorts_like_the_web_app() {
        let item = |id, year, imdb| Item { id, year, imdb, ..Item::default() };
        let items = vec![item(1, 2001, 7.0), item(2, 2010, 5.0), item(3, 2010, 8.0), item(4, 1990, 0.0)];
        assert_eq!(sorted(&items, Sort::Default), vec![0, 1, 2, 3]);
        assert_eq!(sorted(&items, Sort::Year), vec![2, 1, 0, 3]);
        assert_eq!(sorted(&items, Sort::Rating), vec![2, 0, 1, 3]);
        assert_eq!(Sort::Year.toggle(Sort::Year), Sort::Default);
        assert_eq!(Sort::Default.toggle(Sort::Rating), Sort::Rating);
    }
}
