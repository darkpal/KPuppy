//! Text: glyphs rasterized with fontdue on first use, cached in the atlas,
//! laid out on one line with kerning and optional ellipsis.

use std::collections::HashMap;

use crate::atlas::ShelfPacker;
use crate::gfx::{ATLAS_SIZE, Color, Gfx, WHITE_BLOCK};

pub const REGULAR: usize = 0;
pub const MEDIUM: usize = 1;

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
type LayoutCache = HashMap<(usize, u32, u32), HashMap<String, (Layout, u64)>>;
type WidthCache = HashMap<(usize, u32), HashMap<String, (f32, u64)>>;
const KEEP_FRAMES: u64 = 120;
/// Hard cap, in case one screen shows more distinct strings than this.
const CACHE_LIMIT: usize = 4096;

pub struct Text {
    fonts: Vec<fontdue::Font>,
    glyphs: HashMap<GlyphKey, Glyph>,
    packer: ShelfPacker,
    layouts: LayoutCache,
    widths: WidthCache,
    cached: usize,
    frame: u64,
    /// Set when a glyph did not fit in the atlas.
    pub atlas_full: bool,
    pub rasterized: usize,
    /// Layouts built because the cache had none (for frame-time notes).
    pub layouts_built: usize,
}

impl Text {
    pub fn new(font_data: &[&'static [u8]]) -> Result<Text, String> {
        let mut fonts = Vec::new();
        for data in font_data {
            fonts.push(fontdue::Font::from_bytes(*data, fontdue::FontSettings::default()).map_err(|e| e.to_string())?);
        }
        let mut packer = ShelfPacker::new(ATLAS_SIZE, ATLAS_SIZE, 1);
        // The white block that solid rectangles sample.
        let white = packer.alloc(WHITE_BLOCK, WHITE_BLOCK);
        debug_assert_eq!(white, Some((0, 0)));
        Ok(Text {
            fonts,
            glyphs: HashMap::new(),
            packer,
            layouts: HashMap::new(),
            widths: HashMap::new(),
            cached: 0,
            frame: 0,
            atlas_full: false,
            rasterized: 0,
            layouts_built: 0,
        })
    }

    pub fn atlas_used_rows(&self) -> i32 {
        self.packer.used_height()
    }

    /// Ascent (above the baseline) and line height for a style.
    #[cfg(test)]
    pub fn line_metrics(&self, style: Style) -> (f32, f32) {
        match self.fonts[style.font].horizontal_line_metrics(style.px) {
            Some(m) => (m.ascent, m.new_line_size),
            None => (style.px * 0.8, style.px * 1.2),
        }
    }

    fn key(&self, style: Style, ch: char) -> GlyphKey {
        GlyphKey {
            font: style.font,
            index: self.fonts[style.font].lookup_glyph_index(ch),
            size: (style.px * 4.0).round() as u32,
        }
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
        let mut texel = None;
        if w > 0 && h > 0 {
            match self.packer.alloc(w, h) {
                Some((x, y)) => {
                    let mut rgba = Vec::with_capacity(coverage.len() * 4);
                    for c in coverage {
                        rgba.extend_from_slice(&[255, 255, 255, c]);
                    }
                    gfx.upload_atlas(x, y, w, h, &rgba);
                    texel = Some((x, y));
                }
                None => self.atlas_full = true,
            }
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
        let width = self.advances(style, text).iter().map(|(_, a)| a).sum();
        self.remember();
        self.widths.entry((style.font, size)).or_default().insert(text.to_owned(), (width, frame));
        width
    }

    /// Ends a frame; every [`KEEP_FRAMES`] frames, drops cached layouts and
    /// widths that were not used during the last [`KEEP_FRAMES`] frames.
    pub fn end_frame(&mut self) {
        self.frame += 1;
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
        self.cached = kept;
    }

    #[cfg(test)]
    fn cached_entries(&self) -> usize {
        self.layouts.values().map(HashMap::len).sum::<usize>() + self.widths.values().map(HashMap::len).sum::<usize>()
    }

    /// Breaks `text` into lines no wider than `max_width`, at spaces where
    /// possible. Not cached: used once per report.
    pub fn wrap(&mut self, style: Style, text: &str, max_width: f32) -> Vec<String> {
        let width = |t: &mut Text, s: &str| -> f32 { t.advances(style, s).iter().map(|(_, a)| a).sum() };
        if text.is_empty() || width(self, text) <= max_width {
            return vec![text.to_owned()];
        }
        let mut lines = Vec::new();
        let mut current = String::new();
        for word in text.split(' ') {
            let candidate = if current.is_empty() { word.to_owned() } else { format!("{current} {word}") };
            if width(self, &candidate) <= max_width {
                current = candidate;
                continue;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            // A word wider than the line is split between characters.
            for ch in word.chars() {
                current.push(ch);
                if width(self, &current) > max_width && current.chars().count() > 1 {
                    current.pop();
                    lines.push(std::mem::take(&mut current));
                    current.push(ch);
                }
            }
        }
        if !current.is_empty() {
            lines.push(current);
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
        let fitted = self.fit(style, text, max_width);
        let (layout, complete) = self.layout(gfx, style, &fitted);
        Self::emit(gfx, &layout, x, baseline, color);
        let width = layout.width;
        if complete {
            self.remember();
            self.layouts.entry(key).or_default().insert(text.to_owned(), (layout, frame));
        }
        width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text() -> Text {
        Text::new(&[crate::fonts::REGULAR_TTF, crate::fonts::MEDIUM_TTF]).unwrap()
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
