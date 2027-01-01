//! The report the owner sends from the TV (native/SPEC.md, section 8): one
//! sanitized document with the app and device summary, the remote keys
//! seen, platform facts and the journal. Until the report relay is deployed
//! it is shown on screen page by page; `to_json` is the format the relay
//! accepts (native/report-relay/README.md).

use crate::journal::sanitize;

pub const SCHEMA: u32 = 1;
pub const APP_ID: &str = if cfg!(feature = "mirror-plus") { "com.kpuppy.session" } else { "com.kpuppy.native" };
/// The relay rejects bodies over 64 KiB; stay below with room to spare.
pub const MAX_JSON_BYTES: usize = 60 * 1024;
pub const MAX_LINE_CHARS: usize = 400;

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub id: String,
    pub created_unix: u64,
    pub version: String,
    pub build: String,
    pub sections: Vec<Section>,
}

/// Six characters of Crockford base32 (no I, L, O, U), easy to read off a
/// photo.
pub fn short_id(seed: u64) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    // Mix the seed so consecutive seeds give unrelated ids (splitmix64).
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (0..6).map(|i| ALPHABET[((z >> (i * 5)) & 31) as usize] as char).collect()
}

/// `2026-12-20T21:30:05Z` from Unix seconds (the TV clock may be wrong).
pub fn iso_utc(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let rem = unix % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn clean_line(line: &str) -> String {
    let line = sanitize(line);
    if line.chars().count() <= MAX_LINE_CHARS {
        line
    } else {
        let mut cut: String = line.chars().take(MAX_LINE_CHARS - 1).collect();
        cut.push('…');
        cut
    }
}

pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

impl Report {
    pub fn new(id: String, created_unix: u64, version: &str, build: &str) -> Report {
        Report { id, created_unix, version: version.to_owned(), build: build.to_owned(), sections: Vec::new() }
    }

    /// Adds a section; every line is sanitized and capped in length.
    pub fn section(&mut self, title: &str, lines: impl IntoIterator<Item = String>) {
        let lines = lines.into_iter().map(|l| clean_line(&l)).collect();
        self.sections.push(Section { title: title.to_owned(), lines });
    }

    pub fn to_json(&self) -> String {
        let mut out = format!(
            "{{\"schema\":{SCHEMA},\"app\":\"{APP_ID}\",\"version\":\"{}\",\"build\":\"{}\",\"id\":\"{}\",\"created\":\"{}\",\"sections\":[",
            json_escape(&self.version),
            json_escape(&self.build),
            json_escape(&self.id),
            iso_utc(self.created_unix)
        );
        for (i, section) in self.sections.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("{{\"title\":\"{}\",\"lines\":[", json_escape(&section.title)));
            for (j, line) in section.lines.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                out.push('"');
                out.push_str(&json_escape(line));
                out.push('"');
            }
            out.push_str("]}");
        }
        out.push_str("]}");
        out
    }

    /// Drops the oldest lines of the longest section until the JSON fits
    /// [`MAX_JSON_BYTES`]; journals are long, everything else is short.
    pub fn fit_size(&mut self) {
        let mut dropped = vec![0usize; self.sections.len()];
        while self.to_json().len() > MAX_JSON_BYTES {
            let Some((i, _)) = self.sections.iter().enumerate().max_by_key(|(_, s)| s.lines.len()) else { break };
            if self.sections[i].lines.len() <= 1 {
                break;
            }
            let n = (self.sections[i].lines.len() / 10).max(1);
            self.sections[i].lines.drain(..n);
            dropped[i] += n;
        }
        for (section, n) in self.sections.iter_mut().zip(dropped) {
            if n > 0 {
                section.lines.insert(0, format!("… {n} older lines left out to fit the size limit"));
            }
        }
    }

    /// The report as plain lines for the on-screen pager.
    pub fn text_lines(&self) -> Vec<String> {
        let mut lines = vec![
            format!(
                "Report {} · {} {} ({}) · {}",
                self.id,
                APP_ID,
                self.version,
                self.build,
                iso_utc(self.created_unix)
            ),
            String::new(),
        ];
        for section in &self.sections {
            lines.push(format!("## {}", section.title));
            lines.extend(section.lines.iter().cloned());
            lines.push(String::new());
        }
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines
    }
}

/// Splits wrapped lines into pages of `per_page`, avoiding a page that
/// starts with a blank line.
pub fn paginate(lines: Vec<String>, per_page: usize) -> Vec<Vec<String>> {
    let per_page = per_page.max(1);
    let mut pages: Vec<Vec<String>> = Vec::new();
    let mut page: Vec<String> = Vec::new();
    for line in lines {
        if page.is_empty() && line.is_empty() {
            continue;
        }
        page.push(line);
        if page.len() == per_page {
            pages.push(std::mem::take(&mut page));
        }
    }
    if !page.is_empty() || pages.is_empty() {
        pages.push(page);
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Report {
        let mut r = Report::new(short_id(42), 1_766_266_205, "0.1.0", "abc1234 2026-12-20");
        r.section("Summary", ["previous run ended normally".to_owned(), "frames 60 fps".to_owned()]);
        r.section(
            "Journal",
            [
                "    1.000 key   KEY scancode 482 WEBOS_BACK".to_owned(),
                "token=s3cretTok https://api.example.com/v1/x".to_owned(),
            ],
        );
        r
    }

    #[test]
    fn ids_are_short_readable_and_vary() {
        let a = short_id(1);
        assert_eq!(a.len(), 6);
        assert!(a.chars().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase()));
        assert!(!a.contains(['I', 'L', 'O', 'U']));
        assert_ne!(short_id(1), short_id(2));
        assert_eq!(short_id(7), short_id(7));
    }

    #[test]
    fn formats_utc_dates() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_766_266_205), "2025-12-20T21:30:05Z");
    }

    #[test]
    fn json_has_the_relay_fields_and_no_secrets() {
        let json = sample().to_json();
        let json = json.replace(APP_ID, "com.kpuppy.native");
        assert!(json.starts_with(
            r#"{"schema":1,"app":"com.kpuppy.native","version":"0.1.0","build":"abc1234 2026-12-20","id":""#
        ));
        assert!(json.contains(r#""created":"2025-12-20T21:30:05Z""#));
        assert!(json.contains(r#"{"title":"Journal","lines":["    1.000 key   KEY scancode 482 WEBOS_BACK","token=<redacted> https://api.example.com/…"]}"#));
        assert!(!json.contains("s3cretTok"));
        assert!(!json.contains("/v1/x"));
    }

    #[test]
    fn escapes_json_strings() {
        assert_eq!(json_escape("a\"b\\c\nd\u{1}"), "a\\\"b\\\\c\\nd\\u0001");
        assert_eq!(json_escape("Кнопка · ×2"), "Кнопка · ×2");
    }

    #[test]
    fn long_lines_and_large_reports_are_capped() {
        let mut r = Report::new("X".into(), 0, "0.1.0", "b");
        r.section("Long", ["é".repeat(1000)]);
        assert_eq!(r.sections[0].lines[0].chars().count(), MAX_LINE_CHARS);
        r.section("Journal", (0..2000).map(|i| format!("line {i} {}", "x".repeat(60))));
        assert!(r.to_json().len() > MAX_JSON_BYTES);
        r.fit_size();
        assert!(r.to_json().len() <= MAX_JSON_BYTES);
        let journal = &r.sections[1].lines;
        assert!(journal[0].starts_with("… ") && journal[0].contains("older lines left out"));
        assert!(journal.last().unwrap().starts_with("line 1999 "), "newest lines are kept");
    }

    #[test]
    fn text_lines_and_pages() {
        let lines = sample().text_lines();
        assert!(lines[0].starts_with("Report ") && lines[0].contains("0.1.0"));
        assert!(lines.contains(&"## Journal".to_owned()));
        let pages = paginate(lines.clone(), 3);
        assert!(pages.iter().all(|p| p.len() <= 3 && !p[0].is_empty()));
        // Every non-blank line appears once, in order.
        let flat: Vec<&String> = pages.iter().flatten().filter(|l| !l.is_empty()).collect();
        let expected: Vec<&String> = lines.iter().filter(|l| !l.is_empty()).collect();
        assert_eq!(flat, expected);
        // A blank line that would open a page is dropped.
        let pages = paginate(vec!["a".into(), "".into(), "b".into()], 1);
        assert_eq!(pages, vec![vec!["a".to_owned()], vec!["b".to_owned()]]);
        assert_eq!(paginate(Vec::new(), 5), vec![Vec::<String>::new()]);
    }
}
