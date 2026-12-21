//! Vector icons: thin line icons of one family for the menu, buttons and
//! hints, and the rating logos of the cards (src/assets/*.svg of the web
//! app). They are rasterized once per size into the glyph atlas.

use ab_glyph_rasterizer::{Point, Rasterizer, point};
use kurbo::{Affine, BezPath, Cap, Join, PathEl, Stroke, StrokeOpts};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Home,
    Search,
    History,
    Film,
    Tv,
    Concerts,
    Glasses,
    Docs,
    TvShows,
    Live,
    Collections,
    Bookmark,
    Bell,
    Settings,
    User,
    Imdb,
    Kinopoisk,
    ThumbUp,
    // The card's and the player's symbols (▶ ▷ ▲ ★ ≡ + − ✓): the web
    // app writes them as text, which Roboto has no glyphs for.
    Play,
    PlayOutline,
    TriangleUp,
    TriangleDown,
    Star,
    Lines,
    Plus,
    Minus,
    Check,
    /// The on-screen keyboard's delete key.
    Backspace,
    /// The on-screen keyboard's key for the TV's keyboard and its voice input.
    Mic,
    /// The card's «Full information» and its way back: the web app's
    /// rotated border chevron.
    ChevronDown,
    ChevronUp,
    ChevronLeft,
    ChevronRight,
    Catalog,
    Pause,
    Next,
    Previous,
    Trailer,
    Sort,
    Clock,
    /// IMDb as a word in a yellow box, twice as wide as high: it fills the
    /// icon's width and the middle half of its height.
    ImdbWord,
}

/// One path, filled or drawn as a line `stroke` wide; `None` colour: white,
/// to be tinted when drawn.
struct Layer {
    d: &'static str,
    color: Option<[u8; 3]>,
    stroke: Option<f64>,
}

// Struct literals (not const fn calls) so the arrays below are promoted to
// statics.
macro_rules! mono {
    ($d:expr $(,)?) => {
        Layer { d: $d, color: None, stroke: None }
    };
}

macro_rules! line {
    ($d:expr) => {
        line!($d, 2.0)
    };
    ($d:expr, $w:expr) => {
        Layer { d: $d, color: None, stroke: Some($w) }
    };
}

macro_rules! colored {
    ($d:expr, $c:expr $(,)?) => {
        Layer { d: $d, color: Some([($c as u32 >> 16) as u8, ($c as u32 >> 8) as u8, $c as u32 as u8]), stroke: None }
    };
}

impl Icon {
    /// True when the icon has its own colours (draw it with white).
    pub fn colored(self) -> bool {
        matches!(self, Icon::Imdb | Icon::ImdbWord | Icon::Kinopoisk | Icon::ThumbUp)
    }

    /// Size of the SVG viewBox and the layers, bottom first.
    fn source(self) -> (f64, &'static [Layer]) {
        match self {
            Icon::Home => (24.0, &[line!("M4 11.2 12 4l8 7.2V20h-5.4v-5.6H9.4V20H4z", 2.0)]),
            Icon::Search => (
                24.0,
                &[
                    line!("M4.2 10.6a6.4 6.4 0 1 0 12.8 0a6.4 6.4 0 1 0 -12.8 0z", 2.0),
                    line!("M15.4 15.4 20.4 20.4", 2.0),
                ],
            ),
            Icon::History => (
                24.0,
                &[mono!(
                    "M13 3c-4.97 0-9 4.03-9 9H1l3.89 3.89.07.14L9 12H6c0-3.87 3.13-7 7-7s7 3.13 7 7-3.13 7-7 7c-1.93 0-3.68-.79-4.94-2.06l-1.42 1.42C8.27 19.99 10.51 21 13 21c4.97 0 9-4.03 9-9s-4.03-9-9-9zm-1 5v5l4.28 2.54.72-1.21-3.5-2.08V8H12z",
                )],
            ),
            Icon::Film => (
                24.0,
                &[mono!(
                    "M18 4l2 4h-3l-2-4h-2l2 4h-3l-2-4H8l2 4H7L5 4H4c-1.1 0-1.99.9-1.99 2L2 18c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V4h-4z",
                )],
            ),
            Icon::Tv => (
                24.0,
                &[mono!(
                    "M21 3H3c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h5v2h8v-2h5c1.1 0 1.99-.9 1.99-2L23 5c0-1.1-.9-2-2-2zm0 14H3V5h18v12z",
                )],
            ),
            Icon::Concerts => (
                24.0,
                &[mono!(
                    "M20 2H8c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h12c1.1 0 2-.9 2-2V4c0-1.1-.9-2-2-2zm-2 5h-3v5.5c0 1.38-1.12 2.5-2.5 2.5S10 13.88 10 12.5s1.12-2.5 2.5-2.5c.57 0 1.08.19 1.5.51V5h4v2zM2 6v14c0 1.1.9 2 2 2h14v-2H4V6H2z",
                )],
            ),
            Icon::Glasses => (
                24.0,
                &[mono!(
                    "M21.98 14H22c0-3.35-1.76-6.27-4.39-7.87l.88-2.63-1.9-.63-.91 2.74A9.973 9.973 0 0 0 12 5c-1.53 0-2.97.35-4.28.96l-.91-2.74-1.9.63.88 2.63C3.76 7.73 2 10.65 2 14h.02c-.01.17-.02.33-.02.5 0 2.49 2.01 4.5 4.5 4.5s4.5-2.01 4.5-4.5c0-.17-.01-.33-.02-.5h5.04c-.01.17-.02.33-.02.5 0 2.49 2.01 4.5 4.5 4.5s4.5-2.01 4.5-4.5c0-.17-.01-.33-.02-.5zM6.5 16.5c-1.1 0-2-.9-2-2s.9-2 2-2 2 .9 2 2-.9 2-2 2zm11 0c-1.1 0-2-.9-2-2s.9-2 2-2 2 .9 2 2-.9 2-2 2z",
                )],
            ),
            Icon::Docs => (
                24.0,
                &[mono!(
                    "M20.54 5.23l-1.39-1.68C18.88 3.21 18.47 3 18 3H6c-.47 0-.88.21-1.16.55L3.46 5.23C3.17 5.57 3 6.02 3 6.5V19c0 1.1.9 2 2 2h14c1.1 0 2-.9 2-2V6.5c0-.48-.17-.93-.46-1.27zM12 17.5 6.5 12H10v-2h4v2h3.5L12 17.5zM5.12 5l.81-1h12l.94 1H5.12z",
                )],
            ),
            Icon::TvShows => (
                24.0,
                &[mono!(
                    "M21 6h-7.59l3.29-3.29L16 2l-4 4-4-4-.71.71L10.59 6H3c-1.1 0-2 .89-2 2v12c0 1.1.9 2 2 2h18c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2zm0 14H3V8h18v12zM9 10v8l7-4z",
                )],
            ),
            Icon::Live => (24.0, &[line!("M3.6 8.2h16.8v11.4H3.6zM8 3.6l4 4.6 4-4.6", 2.0)]),
            Icon::Collections => (
                24.0,
                &[mono!("M3 13h2v-2H3v2zm0 4h2v-2H3v2zm0-8h2V7H3v2zm4 4h14v-2H7v2zm0 4h14v-2H7v2zM7 7v2h14V7H7z")],
            ),
            Icon::Bookmark => (24.0, &[line!("M6.4 4h11.2v16.4L12 16.4l-5.6 4z", 2.0)]),
            Icon::Bell => (
                24.0,
                &[mono!(
                    "M12 22c1.1 0 2-.9 2-2h-4c0 1.1.89 2 2 2zm6-6v-5c0-3.07-1.64-5.64-4.5-6.32V4c0-.83-.67-1.5-1.5-1.5s-1.5.67-1.5 1.5v.68C7.63 5.36 6 7.92 6 11v5l-2 2v1h16v-1l-2-2z",
                )],
            ),
            Icon::Settings => (
                24.0,
                &[
                    line!("M4 7.4h7.8M17 7.4h3M4 16.6h3M12.2 16.6H20", 2.0),
                    line!("M11.8 7.4a2.6 2.6 0 1 0 5.2 0a2.6 2.6 0 1 0 -5.2 0z", 2.0),
                    line!("M7 16.6a2.6 2.6 0 1 0 5.2 0a2.6 2.6 0 1 0 -5.2 0z", 2.0),
                ],
            ),
            Icon::User => (
                24.0,
                &[
                    line!("M8 8.4a4 4 0 1 0 8 0a4 4 0 1 0 -8 0z", 2.0),
                    line!("M4.6 20.4c.8-4 3.7-6 7.4-6s6.6 2 7.4 6", 2.0),
                ],
            ),
            Icon::Imdb => (
                512.0,
                &[
                    colored!(
                        "M436.714 26.001H75.287c-27.21 0-49.285 22.075-49.285 49.286v361.427c0 27.211 22.075 49.285 49.285 49.285h361.427c27.211 0 49.284-22.074 49.284-49.285V75.287c0-27.211-22.073-49.286-49.284-49.286z",
                        0xfbbf14,
                    ),
                    colored!(
                        "M91.716 190.287h33.883v131.222H91.716zM241.831 321.509h-29.469v-88.714l-11.912 88.714H179.3l-12.528-86.763v86.763h-29.776V190.287h43.947c3.39 20.329 6.16 40.968 8.934 61.504l7.803-61.504h44.152v131.222zM330.544 236.8c0-8.317.31-17.25-1.438-25.055-4.414-23.102-32.24-21.458-50.311-21.458h-25.261v131.222c88.408.103 77.01 6.16 77.01-84.709zm-43.022 61.913v-85.94c12.219 0 10.576 6.47 10.576 16.428v50.622c.001 9.958 1.951 19.199-10.576 18.89zM395.949 223.656c-9.137 0-15.298 2.773-21.457 9.447v-42.816h-32.55v131.222h30.597l1.953-8.317c5.852 6.982 12.218 10.063 21.457 10.063 20.331 0 22.795-15.607 22.795-31.729v-36.963c0-17.763-.821-30.907-22.795-30.907zm-16.427 80.706c-1.642 0-3.081-.823-3.902-2.465-2.26-5.237-1.128-45.281-1.128-45.897 0-3.901-1.132-13.04 5.03-13.04 7.496 0 6.364 7.496 6.364 13.04v33.574c.001 5.546 1.644 14.788-6.364 14.788z",
                        0x273238,
                    ),
                ],
            ),
            Icon::Kinopoisk => (
                16.0,
                &[colored!(
                    "M15.518 10.736A8 8 0 11.482 5.264a8 8 0 0115.036 5.472zM8.94 8.342a1 1 0 10-1.88-.684 1 1 0 001.88.684zm-2.906 2.135A2 2 0 102.275 9.11a2 2 0 003.76 1.368zM8.086 4.84A2 2 0 104.328 3.47a2 2 0 003.758 1.368zm5.639 2.052a2 2 0 10-3.76-1.368 2 2 0 003.76 1.368zm-2.053 5.638a2 2 0 10-3.758-1.368 2 2 0 003.758 1.368z",
                    0xff7a1f,
                )],
            ),
            Icon::Play => (24.0, &[mono!("M7.5 4.8v14.4L19 12z"), line!("M7.5 4.8v14.4L19 12z", 2.0)]),
            // Outer triangle one way, the hole the other (non-zero winding).
            Icon::PlayOutline => (24.0, &[mono!("M10 8.64 15.27 12 10 15.36V8.64M8 5v14l11-7L8 5z")]),
            Icon::TriangleUp => (24.0, &[mono!("M12 5.5 20 18.5H4z")]),
            Icon::TriangleDown => (24.0, &[mono!("M12 18.5 4 5.5h16z")]),
            // Arms about 3 units thick, as the web app's 3 px borders.
            Icon::ChevronDown => (24.0, &[line!("M5 9l7 7 7-7", 2.0)]),
            Icon::ChevronUp => (24.0, &[line!("M5 15l7-7 7 7", 2.0)]),
            Icon::Star => (
                24.0,
                &[mono!("M12 17.27 18.18 21l-1.64-7.03L22 9.24l-7.19-.61L12 2 9.19 8.63 2 9.24l5.46 4.73L5.82 21z")],
            ),
            Icon::Lines => (24.0, &[mono!("M3 18h18v-2H3v2zm0-5h18v-2H3v2zm0-7v2h18V6H3z")]),
            Icon::Plus => (24.0, &[line!("M12 5v14M5 12h14", 2.0)]),
            Icon::Minus => (24.0, &[line!("M5 12h14", 2.0)]),
            Icon::Check => (24.0, &[line!("M4.5 12.6l5 5L19.6 7", 2.0)]),
            Icon::Backspace => (24.0, &[line!("M9 5.6h11.4v12.8H9L3 12zM12 9.6l4.8 4.8M16.8 9.6L12 14.4", 2.0)]),
            Icon::Mic => (
                24.0,
                &[
                    line!("M12 3.6h0a3 3 0 0 1 3 3v4.8a3 3 0 0 1 -3 3h-0a3 3 0 0 1 -3 -3v-4.8a3 3 0 0 1 3 -3z", 2.0),
                    line!("M5.6 11.6a6.4 6.4 0 0 0 12.8 0M12 18v2.8", 2.0),
                ],
            ),
            Icon::ChevronLeft => (24.0, &[line!("M15 5l-7 7 7 7", 2.0)]),
            Icon::ChevronRight => (24.0, &[line!("M9 5l7 7-7 7", 2.0)]),
            Icon::Catalog => {
                (24.0, &[line!("M4 4h6.4v7.2H4zM13.6 4H20v7.2h-6.4zM4 14h6.4v6.2H4zM13.6 14H20v6.2h-6.4z", 2.0)])
            }
            Icon::Pause => (24.0, &[line!("M8 5v14M16 5v14", 4.0)]),
            Icon::Next => {
                (24.0, &[mono!("M6 5.4v13.2L15 12z"), line!("M6 5.4v13.2L15 12z", 2.0), line!("M18.4 5v14", 2.0)])
            }
            Icon::Previous => {
                (24.0, &[mono!("M18 5.4v13.2L9 12z"), line!("M18 5.4v13.2L9 12z", 2.0), line!("M5.6 5v14", 2.0)])
            }
            Icon::Trailer => (
                24.0,
                &[line!("M3.6 6h16.8v12H3.6z", 2.0), mono!("M10 9.2v5.6l4.8-2.8z"), line!("M10 9.2v5.6l4.8-2.8z", 2.0)],
            ),
            Icon::Sort => (24.0, &[line!("M7 4.6v14.8M3.6 16l3.4 3.4L10.4 16M13.4 6h7M13.4 11h5.4M13.4 16h3.8", 2.0)]),
            Icon::Clock => (
                24.0,
                &[line!("M3.8 12a8.2 8.2 0 1 0 16.4 0a8.2 8.2 0 1 0 -16.4 0z", 2.0), line!("M12 7.4V12l3.2 2", 2.0)],
            ),
            Icon::ImdbWord => (
                380.0,
                &[
                    colored!(
                        "M102 158H410a36 36 0 0 1 36 36V318a36 36 0 0 1-36 36H102a36 36 0 0 1-36-36V194a36 36 0 0 1 36-36z",
                        0xf5c518
                    ),
                    colored!(
                        "M91.716 190.287h33.883v131.222H91.716zM241.831 321.509h-29.469v-88.714l-11.912 88.714H179.3l-12.528-86.763v86.763h-29.776V190.287h43.947c3.39 20.329 6.16 40.968 8.934 61.504l7.803-61.504h44.152v131.222zM330.544 236.8c0-8.317.31-17.25-1.438-25.055-4.414-23.102-32.24-21.458-50.311-21.458h-25.261v131.222c88.408.103 77.01 6.16 77.01-84.709zm-43.022 61.913v-85.94c12.219 0 10.576 6.47 10.576 16.428v50.622c.001 9.958 1.951 19.199-10.576 18.89zM395.949 223.656c-9.137 0-15.298 2.773-21.457 9.447v-42.816h-32.55v131.222h30.597l1.953-8.317c5.852 6.982 12.218 10.063 21.457 10.063 20.331 0 22.795-15.607 22.795-31.729v-36.963c0-17.763-.821-30.907-22.795-30.907zm-16.427 80.706c-1.642 0-3.081-.823-3.902-2.465-2.26-5.237-1.128-45.281-1.128-45.897 0-3.901-1.132-13.04 5.03-13.04 7.496 0 6.364 7.496 6.364 13.04v33.574c.001 5.546 1.644 14.788-6.364 14.788z",
                        0x17181a,
                    ),
                ],
            ),
            Icon::ThumbUp => (
                24.0,
                &[colored!(
                    "M2 20h2V10H2v10zm19.83-7.12c.11-.25.17-.52.17-.8V11a2 2 0 0 0-2-2h-5.31l.95-4.57.03-.32a1.5 1.5 0 0 0-.44-1.06L14.17 2 7.59 8.59A2 2 0 0 0 7 10v8a2 2 0 0 0 2 2h7.69a2 2 0 0 0 1.86-1.26l3.28-6.86z",
                    0x4fcf87,
                )],
            ),
        }
    }
}

fn pt(p: kurbo::Point) -> Point {
    point(p.x as f32, p.y as f32)
}

/// Coverage of one path at `scale`, as non-zero winding (the SVG default)
/// would fill it: overlapping contours of one direction stay filled, holes
/// drawn the other way are cut out.
fn coverage(path: &BezPath, scale: f64, size: usize) -> Vec<f32> {
    let path = Affine::scale(scale) * path.clone();
    let mut r = Rasterizer::new(size, size);
    let (mut start, mut last) = (kurbo::Point::ORIGIN, kurbo::Point::ORIGIN);
    let mut open = false;
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                if open && last != start {
                    r.draw_line(pt(last), pt(start));
                }
                (start, last, open) = (p, p, true);
            }
            PathEl::LineTo(p) => {
                r.draw_line(pt(last), pt(p));
                last = p;
            }
            PathEl::QuadTo(p1, p2) => {
                r.draw_quad(pt(last), pt(p1), pt(p2));
                last = p2;
            }
            PathEl::CurveTo(p1, p2, p3) => {
                r.draw_cubic(pt(last), pt(p1), pt(p2), pt(p3));
                last = p3;
            }
            PathEl::ClosePath => {
                if last != start {
                    r.draw_line(pt(last), pt(start));
                }
                last = start;
                open = false;
            }
        }
    }
    if open && last != start {
        r.draw_line(pt(last), pt(start));
    }
    let mut out = vec![0.0; size * size];
    r.for_each_pixel(|i, a| out[i] = a.clamp(0.0, 1.0));
    out
}

/// The icon as straight-alpha RGBA, `size` × `size` pixels. Plain icons are
/// white (tinted when drawn); logos keep their colours.
pub fn rasterize(icon: Icon, size: usize) -> Vec<u8> {
    let (view_box, layers) = icon.source();
    let scale = size as f64 / view_box;
    // Premultiplied accumulation, layers composited "over" in order.
    let mut acc = vec![[0.0f32; 4]; size * size];
    for layer in layers {
        let Ok(mut path) = BezPath::from_svg(layer.d) else { continue };
        if icon == Icon::ImdbWord {
            path.apply_affine(Affine::translate((-66.0, -66.0)));
        }
        if let Some(width) = layer.stroke {
            let style = Stroke::new(width).with_caps(Cap::Round).with_join(Join::Round);
            path = kurbo::stroke(path, &style, &StrokeOpts::default(), 0.02);
        }
        let [r, g, b] = layer.color.unwrap_or([255, 255, 255]).map(|c| c as f32 / 255.0);
        for (px, a) in acc.iter_mut().zip(coverage(&path, scale, size)) {
            let keep = 1.0 - a;
            *px = [r * a + px[0] * keep, g * a + px[1] * keep, b * a + px[2] * keep, a + px[3] * keep];
        }
    }
    let mut rgba = Vec::with_capacity(size * size * 4);
    for [r, g, b, a] in acc {
        // Rounding leaves a trace of coverage inside holes: treat as empty.
        if a < 1.0 / 512.0 {
            rgba.extend_from_slice(&[255, 255, 255, 0]);
            continue;
        }
        let c = |v: f32| ((v / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        rgba.extend_from_slice(&[c(r), c(g), c(b), (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8]);
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Icon; 41] = [
        Icon::Home,
        Icon::Search,
        Icon::History,
        Icon::Film,
        Icon::Tv,
        Icon::Concerts,
        Icon::Glasses,
        Icon::Docs,
        Icon::TvShows,
        Icon::Live,
        Icon::Collections,
        Icon::Bookmark,
        Icon::Bell,
        Icon::Settings,
        Icon::User,
        Icon::Imdb,
        Icon::Kinopoisk,
        Icon::ThumbUp,
        Icon::Play,
        Icon::PlayOutline,
        Icon::TriangleUp,
        Icon::TriangleDown,
        Icon::Star,
        Icon::Lines,
        Icon::Plus,
        Icon::Minus,
        Icon::Check,
        Icon::Backspace,
        Icon::Mic,
        Icon::ChevronDown,
        Icon::ChevronUp,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::Catalog,
        Icon::Pause,
        Icon::Next,
        Icon::Previous,
        Icon::Trailer,
        Icon::Sort,
        Icon::Clock,
        Icon::ImdbWord,
    ];

    fn alpha(rgba: &[u8], size: usize, x: usize, y: usize) -> u8 {
        rgba[(y * size + x) * 4 + 3]
    }

    #[test]
    fn every_path_parses_and_draws_something() {
        for icon in ALL {
            let (_, layers) = icon.source();
            for layer in layers {
                assert!(BezPath::from_svg(layer.d).is_ok(), "{icon:?}");
            }
            let rgba = rasterize(icon, 36);
            let covered = rgba.chunks(4).filter(|p| p[3] > 128).count();
            // Thin symbols (−, +, ✓) cover a few per cent; the rest more.
            assert!(covered > 36 * 36 / 40 && covered < 36 * 36, "{icon:?}: {covered}");
        }
    }

    #[test]
    fn holes_stay_open() {
        // The search lens is a ring: its centre is empty, the ring is filled.
        let size = 48;
        let rgba = rasterize(Icon::Search, size);
        assert_eq!(alpha(&rgba, size, 19, 19), 0, "inside the lens");
        assert_eq!(alpha(&rgba, size, 19, 8), 255, "on the ring");
        // The Kinopoisk reel has five holes in an orange disc.
        let rgba = rasterize(Icon::Kinopoisk, size);
        assert_eq!(alpha(&rgba, size, 24, 24), 0, "centre hole");
        let disc = (6 * size + 24) * 4;
        assert_eq!(&rgba[disc..disc + 4], &[0xff, 0x7a, 0x1f, 255], "orange disc");
    }

    #[test]
    fn logos_keep_their_colours() {
        let size = 64;
        let rgba = rasterize(Icon::Imdb, size);
        // Yellow box, dark letters over it.
        let px = |x: usize, y: usize| &rgba[(y * size + x) * 4..(y * size + x) * 4 + 4];
        assert_eq!(px(6, 32), &[0xfb, 0xbf, 0x14, 255]);
        assert_eq!(px(13, 32), &[0x27, 0x32, 0x38, 255], "the I of IMDb");
        assert_eq!(px(1, 1)[3], 0, "rounded corner");
        let rgba = rasterize(Icon::ThumbUp, size);
        assert_eq!(
            &rgba[(48 * size + 7) * 4..(48 * size + 7) * 4 + 4],
            &[0x4f, 0xcf, 0x87, 255],
            "the green of scheme A"
        );
        assert!(!Icon::Home.colored() && Icon::Imdb.colored());
    }
}
