//! Subtitle files from KinoPub: SRT or WebVTT, read into timed cues that the
//! player draws over the video itself (native/SPEC.md section 7; the web
//! app converts SRT to VTT for its <track>: convertSrtUrlToVtt in
//! src/utils/subtitles.ts). Files that are not valid UTF-8 are read as
//! Windows-1251, as the web app does.

/// One subtitle: shown from `start` to `end`, seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub lines: Vec<String>,
}

/// Windows-1251, bytes 0x80–0xFF.
const CP1251: [char; 128] = [
    'Ђ', 'Ѓ', '‚', 'ѓ', '„', '…', '†', '‡', '€', '‰', 'Љ', '‹', 'Њ', 'Ќ', 'Ћ', 'Џ', 'ђ', '‘', '’', '“', '”', '•', '–',
    '—', '\u{98}', '™', 'љ', '›', 'њ', 'ќ', 'ћ', 'џ', '\u{a0}', 'Ў', 'ў', 'Ј', '¤', 'Ґ', '¦', '§', 'Ё', '©', 'Є', '«',
    '¬', '\u{ad}', '®', 'Ї', '°', '±', 'І', 'і', 'ґ', 'µ', '¶', '·', 'ё', '№', 'є', '»', 'ј', 'Ѕ', 'ѕ', 'ї', 'А', 'Б',
    'В', 'Г', 'Д', 'Е', 'Ж', 'З', 'И', 'Й', 'К', 'Л', 'М', 'Н', 'О', 'П', 'Р', 'С', 'Т', 'У', 'Ф', 'Х', 'Ц', 'Ч', 'Ш',
    'Щ', 'Ъ', 'Ы', 'Ь', 'Э', 'Ю', 'Я', 'а', 'б', 'в', 'г', 'д', 'е', 'ж', 'з', 'и', 'й', 'к', 'л', 'м', 'н', 'о', 'п',
    'р', 'с', 'т', 'у', 'ф', 'х', 'ц', 'ч', 'ш', 'щ', 'ъ', 'ы', 'ь', 'э', 'ю', 'я',
];

pub fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|&b| if b < 0x80 { b as char } else { CP1251[(b - 0x80) as usize] }).collect(),
    }
}

/// "01:02:03,456", "01:02:03.456" or "02:03.456" → seconds.
fn timestamp(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [h, m, s] => (h.parse::<f64>().ok()?, m.parse::<f64>().ok()?, s.parse::<f64>().ok()?),
        [m, s] => (0.0, m.parse::<f64>().ok()?, s.parse::<f64>().ok()?),
        _ => return None,
    };
    Some(h * 3600.0 + m * 60.0 + sec)
}

/// Text without markup: <i>, <font …>, {\an8} and the like.
fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut depth_angle = false;
    let mut depth_brace = false;
    for c in line.chars() {
        match c {
            '<' => depth_angle = true,
            '>' if depth_angle => depth_angle = false,
            '{' if !depth_angle => depth_brace = true,
            '}' if depth_brace => depth_brace = false,
            _ if depth_angle || depth_brace => {}
            _ => out.push(c),
        }
    }
    out.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").trim().to_owned()
}

/// Reads an SRT or WebVTT file. Blocks without a valid time line are
/// skipped; cues come sorted by their start.
pub fn parse(bytes: &[u8]) -> Vec<Cue> {
    let text = decode(bytes);
    let mut cues = Vec::new();
    let mut lines = text.lines().map(|l| l.trim_end_matches('\r')).peekable();
    while let Some(line) = lines.next() {
        let Some((from, rest)) = line.split_once("-->") else { continue };
        // VTT settings ("line:90% align:center") follow the end time.
        let to = rest.split_whitespace().next().unwrap_or("");
        let (Some(start), Some(end)) = (timestamp(from), timestamp(to)) else { continue };
        let mut text_lines = Vec::new();
        while let Some(next) = lines.peek() {
            if next.trim().is_empty() {
                break;
            }
            if next.contains("-->") {
                break;
            }
            let cleaned = clean(lines.next().unwrap_or_default());
            if !cleaned.is_empty() {
                text_lines.push(cleaned);
            }
        }
        if !text_lines.is_empty() && end > start {
            cues.push(Cue { start, end, lines: text_lines });
        }
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}

/// The lines to show at `t` seconds, with the track's shift applied; cues
/// that overlap are stacked.
pub fn active(cues: &[Cue], t: f64, shift: f64) -> Vec<&str> {
    let t = t - shift;
    // Cues start in order: only those that started by `t` can show.
    let end = cues.partition_point(|c| c.start <= t);
    let mut out: Vec<&str> = Vec::new();
    // Long cues are rare; look back far enough for them.
    for cue in cues[..end].iter().rev().take(16) {
        if cue.end > t {
            for line in cue.lines.iter().rev() {
                out.push(line);
            }
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRT: &str = "\u{feff}1\r\n00:00:01,000 --> 00:00:04,000\r\n<i>Привет</i>, мир\r\nВторая строка\r\n\r\n2\r\n00:00:05,500 --> 00:00:07,000\r\n{\\an8}Сверху\r\n\r\n3\r\n00:00:08,000 --> 00:00:07,000\r\nнеправильный\r\n";

    #[test]
    fn reads_srt() {
        let cues = parse(SRT.as_bytes());
        assert_eq!(cues.len(), 2);
        assert_eq!(
            cues[0],
            Cue {
                start: 1.0, end: 4.0, lines: vec!["Привет, мир".into(), "Вторая строка".into()]
            }
        );
        assert_eq!(cues[1].lines, ["Сверху"]);
        assert_eq!(active(&cues, 2.0, 0.0), ["Привет, мир", "Вторая строка"]);
        assert!(active(&cues, 4.5, 0.0).is_empty());
        assert_eq!(active(&cues, 6.0, 0.0), ["Сверху"]);
        // A shift of +2 s shows cues two seconds later.
        assert!(active(&cues, 2.0, 2.0).is_empty());
        assert_eq!(active(&cues, 3.5, 2.0).len(), 2);
    }

    #[test]
    fn reads_vtt_with_settings_and_short_times() {
        let vtt = "WEBVTT\n\nNOTE comment\n\n00:01.000 --> 00:02.500 line:90% align:center\nHello &amp; bye\n\nid-2\n01:00:00.000 --> 01:00:01.000\n<c.yellow>Late</c>\n";
        let cues = parse(vtt.as_bytes());
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].start, cues[0].end), (1.0, 2.5));
        assert_eq!(cues[0].lines, ["Hello & bye"]);
        assert_eq!(cues[1].start, 3600.0);
        assert_eq!(cues[1].lines, ["Late"]);
    }

    #[test]
    fn reads_windows_1251() {
        // "Привет" in Windows-1251.
        let bytes = b"1\n00:00:01,000 --> 00:00:02,000\n\xcf\xf0\xe8\xe2\xe5\xf2\n";
        assert_eq!(parse(bytes)[0].lines, ["Привет"]);
        assert_eq!(decode(b"\xb8\xa8"), "ёЁ");
    }

    #[test]
    fn overlapping_cues_stack() {
        let cues = vec![
            Cue { start: 0.0, end: 10.0, lines: vec!["long".into()] },
            Cue { start: 2.0, end: 3.0, lines: vec!["short".into()] },
        ];
        assert_eq!(active(&cues, 2.5, 0.0), ["long", "short"]);
    }
}
