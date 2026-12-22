//! Text: glyphs rasterized with fontdue on first use, cached in the atlas,
//! laid out on one line with kerning and optional ellipsis.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::atlas::ShelfPacker;
use crate::gfx::{ATLAS_H, ATLAS_W, Color, Gfx, LATE_H, LATE_W, WHITE_BLOCK};
use crate::icons::{self, Icon};

pub const REGULAR: usize = 0;
pub const MEDIUM: usize = 1;
/// Weight 600: numbers of ratings and times.
pub const BOLD: usize = 2;
/// The narrow cut, weights 500 and 600: captions and ratings of posters.
pub const NARROW: usize = 3;
pub const NARROW_BOLD: usize = 4;

/// Digits all of one width, for times that count: they do not shift about.
pub fn even_digits(text: &str) -> String {
    text.chars()
        .map(|c| match c.to_digit(10).filter(|_| c.is_ascii()) {
            Some(d) => char::from_u32(0xe000 + d).unwrap_or(c),
            None => c,
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub font: usize,
    pub px: f32,
}

#[derive(Clone, Copy, Debug)]
struct Glyph {
    /// Top-left texel in the atlas; `None` for empty glyphs (space) or when
    /// the atlas is full.
    texel: Option<(i32, i32)>,
    width: i32,
    height: i32,
    xmin: i32,
    ymin: i32,
    advance: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GlyphKey {
    font: usize,
    index: u16,
    /// Pixel size × 4, so sizes are compared exactly.
    size: u32,
}

/// A glyph of a laid-out line, relative to the pen start and baseline.
#[derive(Clone, Copy, Debug)]
struct Placed {
    x: f32,
    y: f32,
    width: i32,
    height: i32,
    texel: (i32, i32),
}

#[derive(Debug)]
struct Layout {
    placed: Vec<Placed>,
    width: f32,
}

/// Laid-out lines by (font, size × 4, max width × 4), then by text. Most
/// strings repeat from frame to frame, so a frame costs one lookup per
/// string instead of kerning and fitting every glyph again (the TV build
/// has no hardware floating point yet).
/// Each entry remembers the frame it was last used in: strings that change
/// every frame (clocks, counters) are dropped after [`KEEP_FRAMES`] frames
/// instead of piling up until the whole cache has to be cleared, which on
/// the TV cost a frame of re-layout and grew memory by up to 1 MB per 10 s.
type LayoutCache = HashMap<(usize, u32, u32), FxMap<String, (Layout, u64)>>;
type WidthCache = HashMap<(usize, u32), FxMap<String, (f32, u64)>>;
/// Wrapped lines by (font, size × 4, width × 4, line limit), then by text.
type WrapCache = HashMap<(usize, u32, u32, usize), FxMap<String, (Vec<String>, u64)>>;

/// The Fx hash (Firefox, rustc): much cheaper than the standard SipHash on
/// the TV's 32-bit cores, and the keys here are the app's own strings, so
/// hash flooding is no concern. Every character of every string drawn goes
/// through these maps.
#[derive(Clone, Copy, Default)]
pub struct FxHasher {
    hash: u64,
}

impl FxHasher {
    fn add(&mut self, v: u64) {
        self.hash = (self.hash.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.add(u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut last = [0u8; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(last));
        }
    }

    fn write_u8(&mut self, v: u8) {
        self.add(v as u64);
    }

    fn write_u16(&mut self, v: u16) {
        self.add(v as u64);
    }

    fn write_u32(&mut self, v: u32) {
        self.add(v as u64);
    }

    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }

    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }

    fn finish(&self) -> u64 {
        self.hash
    }
}

pub type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;
const KEEP_FRAMES: u64 = 120;
/// Hard cap, in case one screen shows more distinct strings than this.
const CACHE_LIMIT: usize = 4096;

pub struct Text {
    fonts: Vec<fontdue::Font>,
    glyphs: FxMap<GlyphKey, Glyph>,
    packer: ShelfPacker,
    /// The small atlas, where letters go once the first ones are made.
    late: ShelfPacker,
    started: bool,
    layouts: LayoutCache,
    widths: WidthCache,
    wraps: WrapCache,
    /// Icons by size in pixels: their place in the atlas (None if it was full).
    icons: HashMap<(Icon, u32), Option<(i32, i32)>>,
    cached: usize,
    frame: u64,
    /// Set when a glyph did not fit in the atlas; the next frame starts it
    /// anew.
    pub atlas_full: bool,
    /// When the atlas was last started anew, in frames.
    renewed: u64,
    pub rasterized: usize,
    /// Layouts built because the cache had none (for frame-time notes).
    pub layouts_built: usize,
    /// Time spent laying out, wrapping and measuring text not in the caches.
    pub text_time: std::time::Duration,
}

impl Text {
    pub fn new(font_data: &[&'static [u8]]) -> Result<Text, String> {
        let mut fonts = Vec::new();
        for data in font_data {
            fonts.push(fontdue::Font::from_bytes(*data, fontdue::FontSettings::default()).map_err(|e| e.to_string())?);
        }
        Ok(Text {
            fonts,
            glyphs: FxMap::default(),
            packer: Self::empty_atlas(),
            late: ShelfPacker::new(LATE_W, LATE_H, 1),
            started: false,
            layouts: HashMap::new(),
            widths: HashMap::new(),
            wraps: HashMap::new(),
            icons: HashMap::new(),
            cached: 0,
            frame: 0,
            atlas_full: false,
            renewed: 0,
            rasterized: 0,
            layouts_built: 0,
            text_time: std::time::Duration::ZERO,
        })
    }

    fn empty_atlas() -> ShelfPacker {
        let mut packer = ShelfPacker::new(ATLAS_W, ATLAS_H, 1);
        // The white block that solid rectangles sample.
        let white = packer.alloc(WHITE_BLOCK, WHITE_BLOCK);
        debug_assert_eq!(white, Some((0, 0)));
        packer
    }

    /// Room for a letter or an icon.
    fn place(&mut self, w: i32, h: i32) -> Option<(i32, i32)> {
        let late = if self.started { self.late.alloc(w, h) } else { None };
        let place = late.map(|(x, y)| (x, ATLAS_H + y)).or_else(|| self.packer.alloc(w, h));
        self.atlas_full |= place.is_none();
        place
    }

    pub fn atlas_used_rows(&self) -> i32 {
        self.packer.used_height()
    }

    /// Rasterizes glyphs ahead of need, for `budget`: updating the atlas
    /// while it is in use makes the GPU driver copy it, so glyphs are best
    /// made during start-up rather than while the user scrolls. Returns true
    /// once every glyph of `warmup` is in the atlas.
    pub fn warm(&mut self, gfx: &mut Gfx, warmup: &mut Warmup, budget: std::time::Duration) -> bool {
        let started = std::time::Instant::now();
        while let Some(&item) = warmup.queue.get(warmup.next) {
            warmup.next += 1;
            match item {
                Warm::Glyph(style, ch) => {
                    let key = self.key(style, ch);
                    if !self.glyphs.contains_key(&key) {
                        self.glyph(key, Some(gfx));
                        warmup.made += 1;
                    }
                }
                Warm::Icon(icon, px) => {
                    if !self.icons.contains_key(&(icon, px)) {
                        self.icon_texel(gfx, icon, px);
                        warmup.made += 1;
                    }
                }
            }
            if started.elapsed() >= budget {
                break;
            }
        }
        self.started = warmup.next >= warmup.queue.len();
        self.started
    }

    /// Ascent (above the baseline) and line height for a style.
    #[cfg(test)]
    pub fn line_metrics(&self, style: Style) -> (f32, f32) {
        match self.fonts[style.font].horizontal_line_metrics(style.px) {
            Some(m) => (m.ascent, m.new_line_size),
            None => (style.px * 0.8, style.px * 1.2),
        }
    }

    /// Where the baseline sits below the top of a CSS line box of
    /// `line_height`: half the leading above the font's ascent.
    pub fn baseline_in(&self, style: Style, line_height: f32) -> f32 {
        match self.fonts[style.font].horizontal_line_metrics(style.px) {
            Some(m) => (line_height - (m.ascent - m.descent)) / 2.0 + m.ascent,
            None => line_height * 0.8,
        }
    }

    /// Draws an icon `size` pixels square with its top left at `x`, `y`.
    /// Plain icons take `color`; logos keep their own colours and take only
    /// its alpha.
    pub fn draw_icon(&mut self, gfx: &mut Gfx, icon: Icon, x: f32, y: f32, size: f32, color: Color) {
        let px = size.round().max(1.0) as u32;
        if let Some((tx, ty)) = self.icon_texel(gfx, icon, px) {
            let tint = if icon.colored() { Color([255, 255, 255, color.0[3]]) } else { color };
            let p = px as i32;
            gfx.atlas_quad(x.round(), y.round(), px as f32, px as f32, [tx, ty, tx + p, ty + p], tint);
        }
    }

    /// Where the icon at `px` pixels sits in the atlas, rasterizing it on
    /// first use.
    fn icon_texel(&mut self, gfx: &mut Gfx, icon: Icon, px: u32) -> Option<(i32, i32)> {
        if let Some(texel) = self.icons.get(&(icon, px)) {
            return *texel;
        }
        let rgba = icons::rasterize(icon, px as usize);
        let place = self.place(px as i32, px as i32);
        if let Some((tx, ty)) = place {
            gfx.upload_atlas(tx, ty, px as i32, px as i32, &rgba);
        }
        self.rasterized += 1;
        self.icons.insert((icon, px), place);
        place
    }

    /// `text` broken into at most `max_lines` lines no wider than
    /// `max_width`, the last one cut with "…" if the text does not fit (CSS
    /// -webkit-line-clamp). Cached like layouts.
    pub fn lines(&mut self, style: Style, text: &str, max_width: f32, max_lines: usize) -> Vec<String> {
        let key = (style.font, (style.px * 4.0).round() as u32, (max_width * 4.0).round().max(0.0) as u32, max_lines);
        let frame = self.frame;
        if let Some((lines, used)) = self.wraps.get_mut(&key).and_then(|m| m.get_mut(text)) {
            *used = frame;
            return lines.clone();
        }
        let started = std::time::Instant::now();
        let mut lines = self.wrap(style, text, max_width);
        if lines.len() > max_lines.max(1) {
            let keep = max_lines.max(1) - 1;
            let rest = lines[keep..].join(" ");
            lines.truncate(keep);
            let mut last = self.fit(style, &rest, max_width);
            if !last.ends_with('…') {
                last.push('…');
                last = self.fit(style, &last, max_width);
            }
            lines.push(last);
        }
        self.remember();
        self.wraps.entry(key).or_default().insert(text.to_owned(), (lines.clone(), frame));
        self.text_time += started.elapsed();
        lines
    }

    fn key(&self, style: Style, ch: char) -> GlyphKey {
        let font = &self.fonts[style.font];
        let index = match font.lookup_glyph_index(ch) {
            0 => font.lookup_glyph_index(stand_in(ch)),
            _ if ch == SOFT_HYPHEN => font.lookup_glyph_index(NOTHING),
            index => index,
        };
        GlyphKey { font: style.font, index, size: (style.px * 4.0).round() as u32 }
    }

    fn glyph(&mut self, key: GlyphKey, gfx: Option<&mut Gfx>) -> Glyph {
        // Only complete glyphs are cached (placed in the atlas, or empty).
        if let Some(g) = self.glyphs.get(&key) {
            return *g;
        }
        let font = &self.fonts[key.font];
        let px = key.size as f32 / 4.0;
        let Some(gfx) = gfx else {
            // Measuring only: metrics without rasterizing.
            let m = font.metrics_indexed(key.index, px);
            return Glyph {
                texel: None,
                width: m.width as i32,
                height: m.height as i32,
                xmin: m.xmin,
                ymin: m.ymin,
                advance: m.advance_width,
            };
        };
        let (m, coverage) = font.rasterize_indexed(key.index, px);
        self.rasterized += 1;
        let (w, h) = (m.width as i32, m.height as i32);
        let texel = if w > 0 && h > 0 { self.place(w, h) } else { None };
        if let Some((x, y)) = texel {
            let mut rgba = Vec::with_capacity(coverage.len() * 4);
            for c in coverage {
                rgba.extend_from_slice(&[255, 255, 255, c]);
            }
            gfx.upload_atlas(x, y, w, h, &rgba);
        }
        let glyph = Glyph { texel, width: w, height: h, xmin: m.xmin, ymin: m.ymin, advance: m.advance_width };
        // Cache misses caused by a full atlas are retried next time.
        if texel.is_some() || w == 0 || h == 0 {
            self.glyphs.insert(key, glyph);
        }
        glyph
    }

    /// Per-character advances; kerning with the next character is added to
    /// the advance of the previous one, as `draw` does.
    fn advances(&mut self, style: Style, text: &str) -> Vec<(char, f32)> {
        let mut out: Vec<(char, f32)> = Vec::with_capacity(text.len());
        let mut prev: Option<u16> = None;
        for ch in text.chars() {
            let key = self.key(style, ch);
            if let (Some(p), Some(last)) = (prev, out.last_mut())
                && let Some(k) = self.fonts[style.font].horizontal_kern_indexed(p, key.index, style.px)
            {
                last.1 += k;
            }
            prev = Some(key.index);
            let advance = self.glyph(key, None).advance;
            out.push((ch, advance));
        }
        out
    }

    pub fn measure(&mut self, style: Style, text: &str) -> f32 {
        let size = (style.px * 4.0).round() as u32;
        let frame = self.frame;
        if let Some((w, used)) = self.widths.get_mut(&(style.font, size)).and_then(|m| m.get_mut(text)) {
            *used = frame;
            return *w;
        }
        let started = std::time::Instant::now();
        let width = self.advances(style, text).iter().map(|(_, a)| a).sum();
        self.remember();
        self.widths.entry((style.font, size)).or_default().insert(text.to_owned(), (width, frame));
        self.text_time += started.elapsed();
        width
    }

    /// Ends a frame; every [`KEEP_FRAMES`] frames, drops cached layouts and
    /// widths that were not used during the last [`KEEP_FRAMES`] frames.
    pub fn end_frame(&mut self) {
        self.frame += 1;
        if self.atlas_full && self.frame - self.renewed > KEEP_FRAMES {
            // Letters of sizes long gone took the room: only what the
            // screens draw now is made again.
            self.packer = Self::empty_atlas();
            self.late = ShelfPacker::new(LATE_W, LATE_H, 1);
            self.glyphs.clear();
            self.icons.clear();
            self.layouts.clear();
            self.renewed = self.frame;
            self.atlas_full = false;
        }
        if !self.frame.is_multiple_of(KEEP_FRAMES) {
            return;
        }
        let oldest = self.frame - KEEP_FRAMES;
        let mut kept = 0;
        for m in self.layouts.values_mut() {
            m.retain(|_, (_, used)| *used >= oldest);
            kept += m.len();
        }
        for m in self.widths.values_mut() {
            m.retain(|_, (_, used)| *used >= oldest);
            kept += m.len();
        }
        for m in self.wraps.values_mut() {
            m.retain(|_, (_, used)| *used >= oldest);
            kept += m.len();
        }
        self.cached = kept;
    }

    #[cfg(test)]
    fn cached_entries(&self) -> usize {
        self.layouts.values().map(FxMap::len).sum::<usize>() + self.widths.values().map(FxMap::len).sum::<usize>()
    }

    /// Breaks `text` into lines no wider than `max_width`, at spaces where
    /// possible. Not cached: used once per report.
    pub fn wrap(&mut self, style: Style, text: &str, max_width: f32) -> Vec<String> {
        // A paragraph starts its own line.
        if text.contains('\n') {
            return text.split('\n').flat_map(|part| self.wrap(style, part, max_width)).collect();
        }
        // One pass over the characters: every advance is looked up once.
        let chars = self.advances(style, text);
        let total: f32 = chars.iter().map(|(_, a)| a).sum();
        if text.is_empty() || total <= max_width {
            return vec![text.to_owned()];
        }
        let mut lines = Vec::new();
        let (mut line, mut line_w) = (String::new(), 0.0f32);
        let mut i = 0;
        while i <= chars.len() {
            // The next word: chars[i..end], then a space (or the end).
            let end = chars[i..].iter().position(|&(c, _)| c == ' ').map_or(chars.len(), |p| i + p);
            let word_w: f32 = chars[i..end].iter().map(|(_, a)| a).sum();
            let space_w = if i > 0 { chars[i - 1].1 } else { 0.0 };
            let joined = if line.is_empty() { word_w } else { line_w + space_w + word_w };
            if joined <= max_width {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.extend(chars[i..end].iter().map(|&(c, _)| c));
                line_w = joined;
            } else {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    line_w = 0.0;
                }
                // A word wider than the line is split between characters.
                for &(c, a) in &chars[i..end] {
                    if line_w + a > max_width && !line.is_empty() {
                        lines.push(std::mem::take(&mut line));
                        line_w = 0.0;
                    }
                    line.push(c);
                    line_w += a;
                }
            }
            i = end + 1;
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// Bounds the caches; text that changes every frame (clocks, counters)
    /// would otherwise grow them forever.
    fn remember(&mut self) {
        self.cached += 1;
        if self.cached > CACHE_LIMIT {
            self.layouts.clear();
            self.widths.clear();
            self.wraps.clear();
            self.cached = 0;
        }
    }

    /// Text that fits `max_width`, cut with "…" if needed.
    pub fn fit(&mut self, style: Style, text: &str, max_width: f32) -> String {
        let advances = self.advances(style, text);
        let total: f32 = advances.iter().map(|(_, a)| a).sum();
        if total <= max_width {
            return text.to_owned();
        }
        let ellipsis = self.measure(style, "…");
        let mut width = 0.0;
        let mut out = String::new();
        for (ch, adv) in advances {
            if width + adv + ellipsis > max_width {
                break;
            }
            width += adv;
            out.push(ch);
        }
        out.truncate(out.trim_end().len());
        out.push('…');
        out
    }

    /// Lays out `text` (already fitted) from pen position 0, rasterizing
    /// missing glyphs. The flag is false when a glyph did not fit in the
    /// atlas; such a layout is drawn but not cached.
    fn layout(&mut self, gfx: &mut Gfx, style: Style, text: &str) -> (Layout, bool) {
        let mut placed = Vec::with_capacity(text.len());
        let mut pen = 0.0f32;
        let mut prev: Option<u16> = None;
        let mut complete = true;
        for ch in text.chars() {
            let key = self.key(style, ch);
            if let Some(p) = prev
                && let Some(k) = self.fonts[style.font].horizontal_kern_indexed(p, key.index, style.px)
            {
                pen += k;
            }
            prev = Some(key.index);
            let g = self.glyph(key, Some(gfx));
            match g.texel {
                Some(texel) => placed.push(Placed {
                    x: pen + g.xmin as f32,
                    y: -(g.ymin as f32) - g.height as f32,
                    width: g.width,
                    height: g.height,
                    texel,
                }),
                None if g.width > 0 && g.height > 0 => complete = false,
                None => {}
            }
            pen += g.advance;
        }
        (Layout { placed, width: pen }, complete)
    }

    fn emit(gfx: &mut Gfx, layout: &Layout, x: f32, baseline: f32, color: Color) {
        for p in &layout.placed {
            let (tx, ty) = p.texel;
            gfx.atlas_quad(
                (x + p.x).round(),
                (baseline + p.y).round(),
                p.width as f32,
                p.height as f32,
                [tx, ty, tx + p.width, ty + p.height],
                color,
            );
        }
    }

    /// Draws text cut to `max_width` with its baseline at `baseline`;
    /// returns the width drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_fit(
        &mut self,
        gfx: &mut Gfx,
        style: Style,
        x: f32,
        baseline: f32,
        text: &str,
        color: Color,
        max_width: f32,
    ) -> f32 {
        let key =
            (style.font, (style.px * 4.0).round() as u32, (max_width * 4.0).round().clamp(0.0, u32::MAX as f32) as u32);
        let frame = self.frame;
        if let Some((layout, used)) = self.layouts.get_mut(&key).and_then(|m| m.get_mut(text)) {
            *used = frame;
            Self::emit(gfx, layout, x, baseline, color);
            return layout.width;
        }
        self.layouts_built += 1;
        let started = std::time::Instant::now();
        let fitted = self.fit(style, text, max_width);
        let (layout, complete) = self.layout(gfx, style, &fitted);
        Self::emit(gfx, &layout, x, baseline, color);
        let width = layout.width;
        if complete {
            self.remember();
            self.layouts.entry(key).or_default().insert(text.to_owned(), (layout, frame));
        }
        self.text_time += started.elapsed();
        width
    }
}

/// Shows where a word may be divided; nothing is drawn for it.
const SOFT_HYPHEN: char = '\u{ad}';
/// The space of no width, which is drawn for marks that only steer a layout.
const NOTHING: char = '\u{200b}';

/// What is drawn for a character the fonts lack: the one closest to it.
fn stand_in(ch: char) -> char {
    match ch {
        '\t' | '\n' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => ' ',
        '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' => NOTHING,
        '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' => NOTHING,
        '\u{fe00}'..='\u{fe0f}' | '\u{feff}' => NOTHING,
        '\u{2010}' | '\u{2011}' | '\u{2043}' => '-',
        '\u{2032}' | '\u{2035}' | '\u{201b}' => '\'',
        '\u{2033}' | '\u{2036}' | '\u{201f}' => '"',
        '\u{2024}' | '\u{2027}' => '·',
        _ => ch,
    }
}

/// Glyphs and icons to make ahead of need: the characters of Russian and
/// English titles in the styles the browsing screens draw them in, and the
/// icons at the sizes they are drawn at.
pub struct Warmup {
    queue: Vec<Warm>,
    next: usize,
    /// Glyphs made by the warm-up (not already in the atlas).
    pub made: usize,
}

const LETTERS: &str = "абвгдеёжзийклмнопрстуфхцчшщъыьэюяАБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ\
                       abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,:;!?-–—«»()'\"…/&";
/// With the digits of one width (see [`even_digits`]).
const DIGITS: &str =
    "0123456789.,:%+-−— \u{e000}\u{e001}\u{e002}\u{e003}\u{e004}\u{e005}\u{e006}\u{e007}\u{e008}\u{e009}";

#[derive(Clone, Copy)]
enum Warm {
    Glyph(Style, char),
    Icon(Icon, u32),
}

impl Warmup {
    /// The app's screens at `scale` pixels per base unit, most used first: a
    /// letter made while something moves costs the frame its time.
    pub fn browsing(scale: f32, lang: crate::i18n::Lang) -> Warmup {
        use crate::i18n::Lang;
        let style = |font, px: f32| Style { font, px: (px * scale).max(6.0) };
        // Letters Russian and English do not have.
        let extra = match lang {
            Lang::Uk => "ЇїЄєІіҐґ’",
            Lang::De => "ÄäÖöÜüß",
            Lang::Ru | Lang::En => "",
        };
        let letters = format!("{LETTERS}{extra}");
        let mut queue = Vec::new();
        // The ratings' signs on posters, beside the home screen's text and
        // on a card; the menu's are drawn in the first frame anyway.
        for size in [23.0f32, 24.0, 30.0, 32.0] {
            let signs = [Icon::ImdbWord, Icon::Kinopoisk, Icon::ThumbUp];
            for (icon, side) in signs.into_iter().zip(crate::look::mark_sizes(size)) {
                queue.push(Warm::Icon(icon, (side * scale).round().max(1.0) as u32));
            }
        }
        let others = [
            (Icon::Play, 36.0),
            (Icon::Trailer, 36.0),
            (Icon::Bookmark, 36.0),
            (Icon::Plus, 36.0),
            (Icon::Check, 36.0),
            (Icon::ChevronDown, 36.0),
            (Icon::Play, 44.0),
            (Icon::Pause, 44.0),
            (Icon::ChevronDown, 28.0),
            (Icon::ChevronRight, 28.0),
            (Icon::Sort, 28.0),
            (Icon::ImdbWord, 46.0),
            (Icon::Kinopoisk, 28.0),
            (Icon::Check, 34.0),
        ];
        for (icon, side) in others {
            queue.push(Warm::Icon(icon, (side * scale).round().max(1.0) as u32));
        }
        let mut add = |s: Style, chars: &str| queue.extend(chars.chars().map(|c| Warm::Glyph(s, c)));
        add(style(NARROW, 24.0), &letters); // titles under posters of a row
        add(style(NARROW, 22.0), &letters); // year and quality, new episodes
        add(style(NARROW_BOLD, 23.0), DIGITS); // ratings on posters
        add(style(REGULAR, 28.0), &letters); // plots and most other text
        add(style(REGULAR, 56.0), &letters); // the title beside the frame
        add(style(BOLD, 30.0), DIGITS); // its ratings
        add(style(REGULAR, 60.0), &letters); // a card's title
        add(style(BOLD, 32.0), DIGITS);
        add(style(MEDIUM, 30.0), &letters); // buttons
        add(style(MEDIUM, 32.0), &letters); // names of rows, people
        add(style(NARROW, 26.0), &letters); // titles under posters of a grid
        add(style(NARROW_BOLD, 24.0), DIGITS);
        add(style(MEDIUM, 36.0), &letters); // tabs
        add(style(REGULAR, 26.0), &letters); // filters, hints, facts
        add(style(MEDIUM, 26.0), &letters); // episodes
        add(style(REGULAR, 24.0), &letters);
        add(style(REGULAR, 30.0), &letters); // lists at the right
        add(style(MEDIUM, 34.0), &letters); // the menu
        add(style(REGULAR, 48.0), &letters); // titles of pages
        add(style(MEDIUM, 28.0), &letters); // the player's buttons, history
        add(style(MEDIUM, 28.0), DIGITS);
        add(style(MEDIUM, 32.0), DIGITS);
        add(style(REGULAR, 44.0), &letters); // the player's title
        add(style(REGULAR, 26.0), DIGITS);
        add(style(REGULAR, 30.0), DIGITS); // the player's time
        add(style(MEDIUM, 92.0), &format!("{DIGITS}:")); // and while seeking
        Warmup { queue, next: 0, made: 0 }
    }

    pub fn total(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text() -> Text {
        Text::new(&crate::fonts::ALL).unwrap()
    }

    #[test]
    fn letters_made_ahead_leave_room_in_the_atlas() {
        let t = text();
        for lang in crate::i18n::Lang::ALL {
            let mut packer = Text::empty_atlas();
            let mut seen = std::collections::HashSet::new();
            for item in Warmup::browsing(1.0, lang).queue {
                let (w, h) = match item {
                    Warm::Glyph(style, ch) => {
                        let key = t.key(style, ch);
                        if !seen.insert(key) {
                            continue;
                        }
                        let m = t.fonts[key.font].metrics_indexed(key.index, key.size as f32 / 4.0);
                        (m.width as i32, m.height as i32)
                    }
                    Warm::Icon(_, px) => (px as i32, px as i32),
                };
                assert!(packer.alloc(w, h).is_some());
            }
            // Rare letters and sizes need the rest.
            assert!(packer.used_height() < crate::gfx::ATLAS_H * 4 / 5, "{lang:?}: {} rows", packer.used_height());
        }
    }

    #[test]
    fn characters_the_fonts_lack_have_a_stand_in() {
        let mut t = text();
        let s = Style { font: MEDIUM, px: 100.0 };
        for (given, drawn) in [
            ("1\u{202f}240", "1 240"),
            ("6\u{2032} 2\u{2033}", "6' 2\""),
            ("co\u{2011}op", "co-op"),
            ("сло\u{ad}во\u{200e}", "слово"),
            ("Сите.\r\nРама", "Сите. Рама"),
        ] {
            assert_eq!(t.measure(s, given), t.measure(s, drawn), "{given:?}");
        }
        assert_eq!(t.measure(s, "\u{ad}\u{200b}\u{feff}"), 0.0);
    }

    #[test]
    fn the_fonts_have_the_letters_of_titles_and_their_kerning() {
        let t = text();
        for (i, font) in t.fonts.iter().enumerate() {
            for ch in "Её Ґїєі ČšğŁÅøñß Κυνόδοντας Việt — …«»„“”’•·№™€₴₽½←→".chars()
            {
                assert_ne!(font.lookup_glyph_index(ch), 0, "font {i} has no {ch}");
            }
            // «Го» and "To" close up, equal digits do not differ.
            for (a, b) in [('Г', 'о'), ('T', 'o'), ('А', 'У')] {
                assert!(font.horizontal_kern(a, b, 100.0).is_some_and(|k| k < -1.0), "font {i}: {a}{b}");
            }
            let digits = even_digits("0123456789");
            let widths: Vec<f32> = digits.chars().map(|c| font.metrics(c, 100.0).advance_width).collect();
            assert!(widths.iter().all(|w| *w == widths[0]), "font {i}: {widths:?}");
        }
    }

    #[test]
    fn clamps_titles_to_lines_with_an_ellipsis() {
        let mut t = text();
        let s = Style { font: BOLD, px: 18.0 };
        let short = t.lines(s, "Война миров", 236.0, 2);
        assert_eq!(short, vec!["Война миров".to_owned()]);
        let two = t.lines(s, "Чудовище в студенческом городке", 236.0, 2);
        assert_eq!(two.len(), 2, "{two:?}");
        assert_eq!(two.join(" "), "Чудовище в студенческом городке");
        let long = "Невероятно уменьшающийся человек и его очень длинное название, которое не помещается";
        let cut = t.lines(s, long, 236.0, 2);
        assert_eq!(cut.len(), 2);
        assert!(cut[1].ends_with('…'), "{cut:?}");
        assert!(cut.iter().all(|l| t.measure(s, l) <= 236.0));
        assert_eq!(t.lines(s, long, 236.0, 2), cut, "cached");
    }

    #[test]
    fn baseline_sits_in_the_line_box() {
        let t = text();
        let b = t.baseline_in(Style { font: BOLD, px: 18.0 }, 22.5);
        assert!(b > 16.0 && b < 19.0, "{b}");
    }

    #[test]
    fn measures_cyrillic_and_latin() {
        let mut t = text();
        let s = Style { font: REGULAR, px: 26.0 };
        let latin = t.measure(s, "Back");
        let cyr = t.measure(s, "Назад");
        assert!(latin > 30.0 && latin < 80.0, "{latin}");
        assert!(cyr > 40.0 && cyr < 110.0, "{cyr}");
        assert_eq!(t.measure(s, ""), 0.0);
        // Larger size, wider text.
        assert!(t.measure(Style { font: REGULAR, px: 52.0 }, "Back") > latin * 1.9);
    }

    #[test]
    fn fit_cuts_with_ellipsis() {
        let mut t = text();
        let s = Style { font: REGULAR, px: 20.0 };
        let long = "scancode 482 WEBOS_BACK keycode 0x4000010e AC Back";
        let fitted = t.fit(s, long, 150.0);
        assert!(fitted.ends_with('…'), "{fitted}");
        assert!(t.measure(s, &fitted) <= 150.0);
        assert_eq!(t.fit(s, "short", 500.0), "short");
    }

    #[test]
    fn wraps_at_spaces_and_inside_long_words() {
        let mut t = text();
        let s = Style { font: REGULAR, px: 20.0 };
        let lines = t.wrap(s, "one two three four five six seven eight nine ten", 120.0);
        assert!(lines.len() > 2, "{lines:?}");
        assert!(lines.iter().all(|l| t.measure(s, l) <= 120.0));
        assert_eq!(lines.join(" "), "one two three four five six seven eight nine ten");
        let long = t.wrap(s, &"x".repeat(80), 100.0);
        assert!(long.len() > 3 && long.iter().all(|l| t.measure(s, l) <= 100.0));
        assert_eq!(long.concat(), "x".repeat(80));
        assert_eq!(t.wrap(s, "", 50.0), vec![String::new()]);
    }

    #[test]
    fn cached_widths_match_fresh_ones() {
        let mut t = text();
        let s = Style { font: MEDIUM, px: 24.0 };
        let first = t.measure(s, "Нажмите Back ещё раз");
        assert_eq!(t.measure(s, "Нажмите Back ещё раз"), first);
        assert_ne!(t.measure(Style { font: MEDIUM, px: 30.0 }, "Нажмите Back ещё раз"), first);
        for i in 0..(CACHE_LIMIT + 10) {
            t.measure(s, &i.to_string());
        }
        assert!(t.cached <= CACHE_LIMIT);
        assert_eq!(t.measure(s, "Нажмите Back ещё раз"), first);
    }

    #[test]
    fn drops_strings_not_used_recently() {
        let mut t = text();
        let s = Style { font: REGULAR, px: 20.0 };
        // A counter that changes every frame next to a fixed label.
        for frame in 0..1000u64 {
            t.measure(s, "Работает:");
            t.measure(s, &format!("{frame} кадров"));
            t.end_frame();
        }
        let entries = t.cached_entries();
        assert!(entries <= 2 * KEEP_FRAMES as usize + 1, "{entries}");
        assert!(t.widths.values().any(|m| m.contains_key("Работает:")));
        assert!(!t.widths.values().any(|m| m.contains_key("0 кадров")));
    }

    #[test]
    fn line_metrics_are_sane() {
        let t = text();
        let (ascent, line) = t.line_metrics(Style { font: MEDIUM, px: 40.0 });
        assert!(ascent > 25.0 && ascent < 45.0, "{ascent}");
        assert!(line > 40.0 && line < 60.0, "{line}");
    }
}
