//! The light of a picture: a film's wide frame colours the screen around it,
//! as a lamp behind the TV would, and a poster gives its strip and the page
//! behind it their tone. Computed once on the image threads, small, and
//! stretched when drawn.
//!
//! Colours are mixed in OKLab, where a change of lightness keeps the hue;
//! dark yellow is turned towards amber, as it would look olive.

/// Size of a light picture; the GPU stretches it over the screen.
pub const LIGHT_W: usize = 240;
pub const LIGHT_H: usize = 135;

/// Where the light comes from, in 1920×1080 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Around the frame of the home screen, top right.
    Home,
    /// The whole screen in the frame's own dark colours (the details page).
    Deep,
    /// Around a poster shown whole at the right (a card without a frame).
    Poster,
}

/// The home screen's frame.
pub const HOME_FRAME: [f32; 4] = [1080.0, 0.0, 840.0, 472.0];
/// The whole poster of a card without a wide frame.
pub const POSTER_FRAME: [f32; 4] = [1350.0, 40.0, 460.0, 690.0];

type Lab = [f32; 3];

fn linear_table() -> [f32; 256] {
    std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    })
}

fn srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

fn to_lab(r: f32, g: f32, b: f32) -> Lab {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Back to sRGB, 0 to 1.
fn from_lab([l, a, b]: Lab) -> [f32; 3] {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        srgb(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        srgb(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_),
        srgb(-0.004_196_086 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
    ]
}

/// Dark yellow (hues around 110°) turned towards amber.
fn warm(a: f32, b: f32) -> (f32, f32) {
    const FROM: [f32; 7] = [0.0, 60.0, 100.0, 112.0, 126.0, 142.0, 360.0];
    const TO: [f32; 7] = [0.0, 58.0, 62.0, 74.0, 108.0, 142.0, 360.0];
    let chroma = a.hypot(b);
    if chroma < 1e-5 {
        return (a, b);
    }
    let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
    let i = (1..FROM.len()).find(|&i| hue <= FROM[i]).unwrap_or(FROM.len() - 1);
    let t = (hue - FROM[i - 1]) / (FROM[i] - FROM[i - 1]);
    let hue = (TO[i - 1] + (TO[i] - TO[i - 1]) * t).to_radians();
    (chroma * hue.cos(), chroma * hue.sin())
}

/// A colour of lightness `l` with the hue of `lab` and at most `most` of
/// its saturation.
fn toned(lab: Lab, l: f32, most: f32, gain: f32) -> [u8; 3] {
    let (a, b) = warm(lab[1], lab[2]);
    let chroma = a.hypot(b);
    let k = (chroma * gain).min(most) / chroma.max(1e-6);
    from_lab([l, a * k, b * k]).map(|v| (v * 255.0).round() as u8)
}

/// The tone of a poster's strip and of the page behind it: the average of
/// the poster's lower part, dark.
pub fn poster_tone(rgba: &[u8], width: usize, height: usize) -> [u8; 3] {
    let [l, a, b] = lower_part(rgba, width, height);
    toned([l, a, b], 0.27, 0.062, 1.15)
}

/// The shade under the text over a wide frame: the same, almost black.
pub fn frame_ground(rgba: &[u8], width: usize, height: usize) -> [u8; 3] {
    toned(lower_part(rgba, width, height), 0.14, 0.030, 1.0)
}

/// The average colour of a picture's lower part.
fn lower_part(rgba: &[u8], width: usize, height: usize) -> [f32; 3] {
    let table = linear_table();
    let (mut sum, mut n) = ([0.0f32; 3], 0.0f32);
    for y in (height * 55 / 100..height).step_by(4) {
        for x in (0..width).step_by(4) {
            let i = (y * width + x) * 4;
            let Some(p) = rgba.get(i..i + 3) else { continue };
            for c in 0..3 {
                sum[c] += table[p[c] as usize];
            }
            n += 1.0;
        }
    }
    let n = n.max(1.0);
    to_lab(sum[0] / n, sum[1] / n, sum[2] / n)
}

/// Three box blurs one after another come close to a bell curve.
fn blur(px: &mut Vec<[f32; 3]>, w: usize, h: usize, sigma: f32) {
    let r = ((sigma * sigma * 4.0 + 1.0).sqrt() / 2.0 - 0.5).round().max(1.0) as isize;
    let mut out = vec![[0.0f32; 3]; px.len()];
    for _ in 0..3 {
        run_blur(px, &mut out, w, h, 1, w, r);
        run_blur(&out, px, h, w, w, 1, r);
    }
}

/// One box blur along lines of `len` cells `step` apart; the edge repeats.
fn run_blur(src: &[[f32; 3]], dst: &mut [[f32; 3]], len: usize, lines: usize, step: usize, line_step: usize, r: isize) {
    let k = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let at = |i: isize| src[line * line_step + i.clamp(0, len as isize - 1) as usize * step];
        let mut sum = [0.0f32; 3];
        for i in -r..=r {
            let v = at(i);
            for c in 0..3 {
                sum[c] += v[c];
            }
        }
        for i in 0..len as isize {
            dst[line * line_step + i as usize * step] = sum.map(|v| v * k);
            let (new, old) = (at(i + r + 1), at(i - r));
            for c in 0..3 {
                sum[c] += new[c] - old[c];
            }
        }
    }
}

/// The picture shrunk to `w` × `h` by averaging, linear light.
fn shrink(rgb: &[u8], sw: usize, sh: usize, w: usize, h: usize) -> Vec<[f32; 3]> {
    let table = linear_table();
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let (y0, y1) = (y * sh / h, ((y + 1) * sh / h).max(y * sh / h + 1).min(sh));
        for x in 0..w {
            let (x0, x1) = (x * sw / w, ((x + 1) * sw / w).max(x * sw / w + 1).min(sw));
            let (mut sum, mut n) = ([0.0f32; 3], 0.0f32);
            for sy in (y0..y1).step_by(((y1 - y0) / 3).max(1)) {
                for sx in (x0..x1).step_by(((x1 - x0) / 3).max(1)) {
                    let i = (sy * sw + sx) * 3;
                    for c in 0..3 {
                        sum[c] += table[rgb[i + c] as usize];
                    }
                    n += 1.0;
                }
            }
            out.push(sum.map(|v| v / n.max(1.0)));
        }
    }
    out
}

/// The light picture of a frame (tightly packed RGB rows), as RGBA.
pub fn light(rgb: &[u8], sw: usize, sh: usize, kind: Kind) -> Vec<u8> {
    match kind {
        Kind::Home => around(rgb, sw, sh, HOME_FRAME),
        Kind::Poster => around(rgb, sw, sh, POSTER_FRAME),
        Kind::Deep => deep(rgb, sw, sh),
    }
}

/// The frame's edge colours carried outwards, fading with the distance.
fn around(rgb: &[u8], sw: usize, sh: usize, frame: [f32; 4]) -> Vec<u8> {
    let scale = LIGHT_W as f32 / 1920.0;
    let [fx, fy, fw, fh] = frame.map(|v| (v * scale).round() as usize);
    let small = shrink(rgb, sw, sh, fw.max(1), fh.max(1));
    let mut px = Vec::with_capacity(LIGHT_W * LIGHT_H);
    for y in 0..LIGHT_H {
        for x in 0..LIGHT_W {
            let sx = x.saturating_sub(fx).min(fw - 1);
            let sy = y.saturating_sub(fy).min(fh - 1);
            px.push(small[sy * fw + sx]);
        }
    }
    blur(&mut px, LIGHT_W, LIGHT_H, 19.0);
    let mut out = Vec::with_capacity(LIGHT_W * LIGHT_H * 4);
    for y in 0..LIGHT_H {
        let down = y as f32 / LIGHT_H as f32;
        let far = 0.165 - 0.035 * ((down - 0.55) / 0.45).clamp(0.0, 1.0);
        let dy = (fy as f32 - y as f32).max(y as f32 - (fy + fh) as f32).max(0.0) / LIGHT_W as f32;
        for x in 0..LIGHT_W {
            let dx = (fx as f32 - x as f32).max(x as f32 - (fx + fw) as f32).max(0.0) / LIGHT_W as f32;
            let distance = (dx * dx + (dy * 1.25) * (dy * 1.25)).sqrt();
            let falloff = (-(distance / 0.52 * 1.55).powf(1.25)).exp();
            let p = px[y * LIGHT_W + x];
            let lab = to_lab(p[0], p[1], p[2]);
            let l = far + (lab[0].clamp(0.26, 0.60) * 0.80 - far) * falloff;
            let (a, b) = warm(lab[1], lab[2]);
            let chroma = a.hypot(b);
            let k = (chroma.max(0.012) * 1.15).min(0.30 * l) / chroma.max(1e-5);
            let c = from_lab([l, a * k, b * k]);
            out.extend_from_slice(&[
                (c[0] * 255.0).round() as u8,
                (c[1] * 255.0).round() as u8,
                (c[2] * 255.0).round() as u8,
                255,
            ]);
        }
    }
    out
}

/// The frame's own colours, dark and far out of focus, darker downwards.
fn deep(rgb: &[u8], sw: usize, sh: usize) -> Vec<u8> {
    let mut px = shrink(rgb, sw, sh, LIGHT_W, LIGHT_H);
    blur(&mut px, LIGHT_W, LIGHT_H, 22.0);
    let labs: Vec<Lab> = px
        .iter()
        .map(|p| {
            let lab = to_lab(p[0], p[1], p[2]);
            let (a, b) = warm(lab[1], lab[2]);
            [lab[0], a, b]
        })
        .collect();
    let n = labs.len() as f32;
    let mean = labs.iter().fold([0.0f32; 3], |m, l| [m[0] + l[0] / n, m[1] + l[1] / n, m[2] + l[2] / n]);
    let mut out = Vec::with_capacity(LIGHT_W * LIGHT_H * 4);
    for (i, lab) in labs.iter().enumerate() {
        let down = (i / LIGHT_W) as f32 / LIGHT_H as f32;
        let near: Lab = std::array::from_fn(|c| mean[c] + (lab[c] - mean[c]) * 0.75);
        let l = (0.215 - 0.07 * down) * (0.75 + 0.5 * (near[0] / 0.45).clamp(0.4, 1.2));
        let chroma = near[1].hypot(near[2]);
        let k = chroma.min(0.28 * l) / chroma.max(1e-5);
        let c = from_lab([l, near[1] * k, near[2] * k]);
        out.extend_from_slice(&[
            (c[0] * 255.0).round() as u8,
            (c[1] * 255.0).round() as u8,
            (c[2] * 255.0).round() as u8,
            255,
        ]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(rgb: [u8; 3], w: usize, h: usize) -> Vec<u8> {
        rgb.iter().copied().cycle().take(w * h * 3).collect()
    }

    fn at(light: &[u8], x: usize, y: usize) -> [i32; 3] {
        let i = (y * LIGHT_W + x) * 4;
        [light[i] as i32, light[i + 1] as i32, light[i + 2] as i32]
    }

    #[test]
    fn oklab_goes_there_and_back() {
        let table = linear_table();
        for c in [[229u8, 9, 20], [79, 207, 135], [17, 17, 19], [255, 255, 255]] {
            let lab = to_lab(table[c[0] as usize], table[c[1] as usize], table[c[2] as usize]);
            let back = from_lab(lab).map(|v| (v * 255.0).round() as i32);
            for i in 0..3 {
                assert!((back[i] - c[i] as i32).abs() <= 1, "{c:?} came back as {back:?}");
            }
        }
    }

    #[test]
    fn the_light_has_the_frame_s_colour_and_fades_away_from_it() {
        let blue = flat([40, 80, 200], 320, 180);
        let light = light(&blue, 320, 180, Kind::Home);
        assert_eq!(light.len(), LIGHT_W * LIGHT_H * 4);
        let (near, far) = (at(&light, 200, 20), at(&light, 4, 130));
        assert!(near[2] > near[0] + 20, "blue near the frame: {near:?}");
        assert!(near[2] > far[2] + 40, "darker away from it: {near:?} {far:?}");
        assert!(far.iter().all(|&c| c < 40), "nearly black in the far corner: {far:?}");
    }

    #[test]
    fn a_yellow_poster_s_tone_is_amber_not_olive() {
        let yellow: Vec<u8> = [240u8, 220, 40, 255].iter().copied().cycle().take(40 * 60 * 4).collect();
        let [r, g, b] = poster_tone(&yellow, 40, 60);
        assert!(r > g && g > b, "{r} {g} {b}");
        assert!(r < 90, "dark enough for white text");
    }
}
