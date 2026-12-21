//! The on-screen keyboard (native/SPEC.md, section 10: «поиск с экранной
//! клавиатурой»). The web app types with the TV's own keyboard, which a
//! native app does not get, so the app draws one: letters in alphabetical
//! order as TV apps lay them out for the remote, Russian, Ukrainian and
//! English, digits, space, delete, clear and «Done». The microphone key
//! opens the TV's own keyboard, whose voice input (the Magic Remote's
//! microphone) types into the same field (proposal 16).

use crate::browse_ui::{Painter, RED, WHITE};
use crate::gfx::Color;
use crate::i18n::{Lang, tr};
use crate::input::Button;
use crate::text::MEDIUM;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Ru,
    Uk,
    En,
}

impl Layout {
    fn rows(self) -> [&'static str; 3] {
        match self {
            Layout::Ru => ["абвгдеёжзий", "клмнопрстуф", "хцчшщъыьэюя"],
            Layout::Uk => ["абвгґдеєжзи", "іїйклмнопрс", "туфхцчшщьюя"],
            Layout::En => ["abcdefghijk", "lmnopqrstuv", "wxyz.,'!?-&"],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Layout::Ru => "RU",
            Layout::Uk => "UK",
            Layout::En => "EN",
        }
    }

    /// The app's language first, then the others.
    pub fn cycle(lang: Lang) -> [Layout; 3] {
        match lang {
            Lang::Uk => [Layout::Uk, Layout::En, Layout::Ru],
            Lang::Ru => [Layout::Ru, Layout::En, Layout::Uk],
            _ => [Layout::En, Layout::Ru, Layout::Uk],
        }
    }
}

const DIGITS: &str = "1234567890.";
const COLUMNS: usize = 11;
pub const KEY_W: f32 = 64.0;
pub const KEY_H: f32 = 54.0;
pub const GAP: f32 = 8.0;

/// The last row: what each key does and how many letter keys wide it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Layout,
    Space,
    /// The TV's keyboard, with its voice input.
    Voice,
    Backspace,
    Clear,
    Done,
}

const SPECIALS: [(Special, usize); 6] = [
    (Special::Layout, 2),
    (Special::Space, 3),
    (Special::Voice, 1),
    (Special::Backspace, 1),
    (Special::Clear, 2),
    (Special::Done, 2),
];

/// What a key on the keyboard did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyOut {
    None,
    /// The text changed.
    Typed,
    /// «Done» or Back: typing is over.
    Done,
    /// The microphone key: the TV's keyboard is wanted.
    System,
    /// The focus leaves the keyboard: up from its first row, left from its
    /// first column, down from its last row.
    Up,
    Left,
    Down,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keyboard {
    pub layouts: [Layout; 3],
    /// Which of `layouts` is shown.
    pub layout: usize,
    pub row: usize,
    pub col: usize,
    /// The text being typed, at most `max` characters.
    pub text: String,
    pub max: usize,
}

impl Keyboard {
    pub fn new(lang: Lang, text: &str, max: usize) -> Keyboard {
        Keyboard { layouts: Layout::cycle(lang), layout: 0, row: 0, col: 0, text: text.to_owned(), max }
    }

    fn row_keys(&self, row: usize) -> Vec<char> {
        match row {
            0..=2 => self.layouts[self.layout].rows()[row].chars().collect(),
            _ => DIGITS.chars().collect(),
        }
    }

    /// The last row's key under column `col` (letter key widths).
    fn special_at(col: usize) -> usize {
        let mut start = 0;
        for (i, (_, w)) in SPECIALS.iter().enumerate() {
            if col < start + w {
                return i;
            }
            start += w;
        }
        SPECIALS.len() - 1
    }

    /// First letter column of a special key.
    fn special_col(i: usize) -> usize {
        SPECIALS[..i].iter().map(|(_, w)| w).sum()
    }

    pub fn press(&mut self, b: Button) -> KeyOut {
        let last = 4;
        match b {
            Button::Up if self.row == 0 => return KeyOut::Up,
            Button::Up => {
                if self.row == last {
                    self.col = Self::special_col(self.col);
                }
                self.row -= 1;
            }
            Button::Down if self.row == last => return KeyOut::Down,
            Button::Down => {
                self.row += 1;
                if self.row == last {
                    self.col = Self::special_at(self.col);
                }
            }
            Button::Left if self.col == 0 => return KeyOut::Left,
            Button::Left => self.col -= 1,
            Button::Right => {
                let len = if self.row == last { SPECIALS.len() } else { COLUMNS };
                self.col = (self.col + 1).min(len - 1);
            }
            Button::Ok => return self.activate(),
            Button::Back => return KeyOut::Done,
            _ => return KeyOut::None,
        }
        KeyOut::None
    }

    fn activate(&mut self) -> KeyOut {
        if self.row == 4 {
            return match SPECIALS[self.col.min(SPECIALS.len() - 1)].0 {
                Special::Layout => {
                    self.layout = (self.layout + 1) % self.layouts.len();
                    KeyOut::None
                }
                Special::Space => self.type_char(' '),
                Special::Voice => KeyOut::System,
                Special::Backspace => {
                    self.text.pop();
                    KeyOut::Typed
                }
                Special::Clear => {
                    self.text.clear();
                    KeyOut::Typed
                }
                Special::Done => KeyOut::Done,
            };
        }
        match self.row_keys(self.row).get(self.col) {
            Some(&c) => self.type_char(c),
            None => KeyOut::None,
        }
    }

    /// The focus on «Done» (after the TV's keyboard was opened).
    pub fn focus_done(&mut self) {
        self.row = 4;
        self.col = SPECIALS.iter().position(|(s, _)| *s == Special::Done).unwrap_or(0);
    }

    /// Text from the TV's keyboard (typed or spoken): added as if typed
    /// here, without line breaks. Returns whether the text changed.
    pub fn insert(&mut self, text: &str) -> bool {
        let mut changed = false;
        for c in text.chars() {
            let c = if c.is_whitespace() { ' ' } else { c };
            if !c.is_control() && self.type_char(c) == KeyOut::Typed {
                changed = true;
            }
        }
        changed
    }

    fn type_char(&mut self, c: char) -> KeyOut {
        if self.text.chars().count() >= self.max {
            return KeyOut::None;
        }
        // No double spaces, no space at the start.
        if c == ' ' && (self.text.is_empty() || self.text.ends_with(' ')) {
            return KeyOut::None;
        }
        self.text.push(c);
        KeyOut::Typed
    }

    /// Width and height of the keyboard, base units.
    pub fn size() -> (f32, f32) {
        (COLUMNS as f32 * (KEY_W + GAP) - GAP, 5.0 * (KEY_H + GAP) - GAP)
    }

    /// The key boxes as drawn (for the pointer): (row, col, box).
    pub fn boxes(&self, x: f32, y: f32) -> Vec<(usize, usize, [f32; 4])> {
        let mut out = Vec::new();
        for row in 0..4 {
            for col in 0..self.row_keys(row).len() {
                let kx = x + col as f32 * (KEY_W + GAP);
                let ky = y + row as f32 * (KEY_H + GAP);
                out.push((row, col, [kx, ky, KEY_W, KEY_H]));
            }
        }
        let ky = y + 4.0 * (KEY_H + GAP);
        for (i, (_, w)) in SPECIALS.iter().enumerate() {
            let kx = x + Self::special_col(i) as f32 * (KEY_W + GAP);
            let kw = *w as f32 * (KEY_W + GAP) - GAP;
            out.push((4, i, [kx, ky, kw, KEY_H]));
        }
        out
    }

    /// The pointer on a key takes the focus there.
    pub fn point(&mut self, x: f32, y: f32, at: (f32, f32)) -> bool {
        match self
            .boxes(at.0, at.1)
            .into_iter()
            .find(|(_, _, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
        {
            Some((row, col, _)) => {
                self.row = row;
                self.col = col;
                true
            }
            None => false,
        }
    }

    pub fn draw(&self, p: &mut Painter, x: f32, y: f32, has_focus: bool, lang: Lang) {
        let key_bg = Color([255, 255, 255, 26]);
        let special_bg = Color([255, 255, 255, 46]);
        for (row, col, r) in self.boxes(x, y) {
            let focused = has_focus && row == self.row && col == self.col;
            let (label, bg) = if row == 4 {
                let label = match SPECIALS[col].0 {
                    Special::Layout => self.layouts[(self.layout + 1) % self.layouts.len()].name().to_owned(),
                    Special::Space => tr(lang, "keySpace").to_owned(),
                    Special::Voice | Special::Backspace => String::new(),
                    Special::Clear => tr(lang, "keyClear").to_owned(),
                    Special::Done => tr(lang, "keyDone").to_owned(),
                };
                (label, special_bg)
            } else {
                let c = self.row_keys(row)[col];
                (c.to_uppercase().collect::<String>(), key_bg)
            };
            p.round_rect(r[0], r[1], r[2], r[3], 8.0, if focused { RED } else { bg });
            let icon = match (row, SPECIALS[col.min(SPECIALS.len() - 1)].0) {
                (4, Special::Backspace) => Some(crate::icons::Icon::Backspace),
                (4, Special::Voice) => Some(crate::icons::Icon::Mic),
                _ => None,
            };
            if let Some(icon) = icon {
                p.icon(icon, r[0] + (r[2] - 28.0) / 2.0, r[1] + (r[3] - 28.0) / 2.0, 28.0, WHITE);
            } else {
                p.text_centred(
                    MEDIUM,
                    if row == 4 { 20.0 } else { 26.0 },
                    r[3],
                    r[0] + r[2] / 2.0,
                    r[1],
                    &label,
                    WHITE,
                );
            }
        }
    }

    #[cfg_attr(not(feature = "test-channel"), allow(dead_code))]
    pub fn focus_name(&self) -> String {
        if self.row == 4 {
            format!("{:?}", SPECIALS[self.col.min(SPECIALS.len() - 1)].0).to_lowercase()
        } else {
            format!("key {} {}", self.row, self.col)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_moves_and_leaves() {
        let mut k = Keyboard::new(Lang::Ru, "", 20);
        assert_eq!(k.press(Button::Ok), KeyOut::Typed);
        assert_eq!(k.text, "а");
        k.press(Button::Right);
        k.press(Button::Ok);
        assert_eq!(k.text, "аб");
        // Down to the digits, then the last row lands on the key below.
        k.press(Button::Down);
        k.press(Button::Down);
        k.press(Button::Down);
        k.press(Button::Ok);
        assert_eq!(k.text, "аб2");
        k.press(Button::Down);
        assert_eq!((k.row, k.col), (4, 0), "column 1 is under the layout key");
        k.press(Button::Right);
        assert_eq!(k.press(Button::Ok), KeyOut::Typed, "space");
        assert_eq!(k.press(Button::Ok), KeyOut::None, "no double space");
        k.press(Button::Right);
        assert_eq!(k.press(Button::Ok), KeyOut::System, "the microphone: the TV's keyboard");
        k.press(Button::Right);
        k.press(Button::Ok);
        assert_eq!(k.text, "аб2", "backspace took the space");
        assert_eq!(k.press(Button::Down), KeyOut::Down);
        k.press(Button::Up);
        assert_eq!((k.row, k.col), (3, 6), "the backspace key's column");
        // What the TV's keyboard sends: one line, no double spaces.
        assert!(k.insert("  ve\nry"));
        assert_eq!(k.text, "аб2 ve ry");
        // Layouts: Russian, English, Ukrainian.
        k.row = 4;
        k.col = 0;
        k.press(Button::Ok);
        assert_eq!(k.layouts[k.layout], Layout::En);
        k.row = 0;
        k.col = 0;
        k.press(Button::Ok);
        assert_eq!(k.text, "аб2 ve rya");
        assert_eq!(k.press(Button::Left), KeyOut::Left);
        assert_eq!(k.press(Button::Up), KeyOut::Up);
        assert_eq!(k.press(Button::Back), KeyOut::Done);
        // Every letter row has eleven keys.
        for l in [Layout::Ru, Layout::Uk, Layout::En] {
            assert!(l.rows().iter().all(|r| r.chars().count() == COLUMNS), "{l:?}");
        }
    }
}
