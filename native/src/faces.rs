//! Where the face is in a photo of a person, so that it comes into the middle
//! of its circle (the owner's remark, 22 Dec 2026: some faces did not fit).
//! The finder is PICO, "Object detection with pixel intensity comparisons
//! organized in decision trees" by N. Markuš and others: a window of every
//! size goes over the picture, and hundreds of small trees, which only ask
//! how much brighter one point of it is than another, tell whether there is
//! a face in it. Of 400 photos of TMDB's it finds the face in 98 %.

use std::sync::OnceLock;

/// What the trees have learnt: `core/facefinder` of github.com/nenadmarkus/pico
/// at 6ed0feb (MIT licence, beside it). A head of 24 bytes, then for each tree
/// 63 pairs of points, 64 differences of brightness, 64 marks and the mark
/// under which a window is given up.
static LEARNT: &[u8] = include_bytes!("../assets/faces/facefinder");
const HEAD: usize = 24;
const TREE: usize = 448;
/// Questions on the way to a leaf, and the leaves.
const DEPTH: usize = 6;
const LEAVES: usize = 1 << DEPTH;

/// Found by so much certainty, it is a face.
const SURE: f32 = 4.0;
/// How much of its circle a face takes, from the brows to the chin, if the
/// photo allows it.
const SHARE: f32 = 0.57;
/// A smaller part of a photo, in pixels, would be too blurred.
const LEAST: f32 = 96.0;
/// The part of the spare height cut above where no face was found.
const ABOVE: f32 = 0.16;

/// A face: its middle, about the tip of the nose, its breadth and how
/// certain it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Face {
    x: f32,
    y: f32,
    size: f32,
    sure: f32,
}

/// The square of an RGB photo that goes into a circle, x, y and side: around
/// the face, nearer to it if it is small.
pub fn square(rgb: &[u8], w: usize, h: usize) -> (f64, f64, f64) {
    let whole = w.min(h) as f32;
    let (x, y, side) = match face(rgb, w, h) {
        Some(f) => {
            let side = (f.size / SHARE).clamp(LEAST.min(whole), whole);
            // The middle of the head, hair and all; if it is too large for the
            // circle, the chin stays in it rather than the hair.
            let middle = (f.y - 0.15 * f.size).max(f.y + 0.55 * f.size - 0.44 * side);
            (f.x - side / 2.0, middle - side / 2.0, side)
        }
        None => ((w as f32 - whole) / 2.0, (h as f32 - whole) * ABOVE, whole),
    };
    let within = |at: f32, room: usize| f64::from(at.clamp(0.0, room as f32 - side));
    (within(x, w), within(y, h), f64::from(side))
}

fn face(rgb: &[u8], w: usize, h: usize) -> Option<Face> {
    let light: Vec<u8> = rgb
        .chunks_exact(3)
        .map(|p| ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8) as u8)
        .collect();
    let small = |w: usize| w / 2;
    // A large face is as well seen at half the size, in a quarter of the time.
    let large = if w.min(h) >= 160 {
        let half: Vec<u8> = (0..small(h))
            .flat_map(|y| (0..small(w)).map(move |x| (2 * y * w + 2 * x, w)))
            .map(|(at, w)| {
                let sum = [at, at + 1, at + w, at + w + 1].iter().map(|i| u32::from(light[*i])).sum::<u32>();
                (sum / 4) as u8
            })
            .collect();
        find(&half, small(w), small(h), 0.35, 1.0).map(|f| Face {
            x: 2.0 * f.x,
            y: 2.0 * f.y,
            size: 2.0 * f.size,
            sure: f.sure,
        })
    } else {
        find(&light, w, h, 0.35, 1.0)
    };
    if large.is_some_and(|f| f.sure >= SURE) {
        return large;
    }
    find(&light, w, h, 0.12, 0.35).filter(|f| f.sure >= SURE)
}

/// The surest face among those as large as from `from` to `to` of the
/// shorter side of a picture given by its brightness.
fn find(light: &[u8], w: usize, h: usize, from: f32, to: f32) -> Option<Face> {
    let trees = trees();
    let shorter = w.min(h) as f32;
    let mut found: Vec<Face> = Vec::new();
    let mut size = (shorter * from).max(18.0);
    while size <= shorter * to {
        let half = size / 2.0 + 1.0;
        let step = (size * 0.1).max(1.0);
        let mut y = half;
        while y <= h as f32 - half {
            let mut x = half;
            while x <= w as f32 - half {
                if let Some(sure) = looks(trees, light, w, (x as i32, y as i32), size as i32) {
                    found.push(Face { x, y, size, sure });
                }
                x += step;
            }
            y += step;
        }
        size *= 1.1;
    }
    // A face is found many times over: windows that share much are about one.
    let mut best: Option<Face> = None;
    for one in &found {
        let same: Vec<&Face> = found.iter().filter(|f| shared(f, one) > 0.3).collect();
        let sure: f32 = same.iter().map(|f| f.sure).sum();
        if best.is_none_or(|b| sure > b.sure) {
            let mean = |of: fn(&Face) -> f32| same.iter().map(|f| of(f) * f.sure).sum::<f32>() / sure;
            best = Some(Face { x: mean(|f| f.x), y: mean(|f| f.y), size: mean(|f| f.size), sure });
        }
    }
    best
}

/// How much of what two windows cover both of them do.
fn shared(a: &Face, b: &Face) -> f32 {
    let along = |p: f32, q: f32| {
        let (from, to) = ((p - a.size / 2.0).max(q - b.size / 2.0), (p + a.size / 2.0).min(q + b.size / 2.0));
        (to - from).max(0.0)
    };
    let both = along(a.x, b.x) * along(a.y, b.y);
    both / (a.size * a.size + b.size * b.size - both)
}

/// How much a window around a point looks like a face, if it does at all.
fn looks(trees: &[Tree], light: &[u8], w: usize, (x, y): (i32, i32), size: i32) -> Option<f32> {
    let at = |[dy, dx]: [i8; 2]| {
        let (y, x) = (y + ((i32::from(dy) * size) >> 8), x + ((i32::from(dx) * size) >> 8));
        i32::from(light[y as usize * w + x as usize])
    };
    let mut mark = 0;
    let mut least = 0;
    for tree in trees {
        let mut node = 1;
        for _ in 0..DEPTH {
            let [one, other] = tree.points[node];
            node = 2 * node + usize::from(at(one) - at(other) <= i32::from(tree.differ[node]));
        }
        mark += i32::from(tree.marks[node - LEAVES]);
        least = tree.least;
        if mark <= least {
            return None;
        }
    }
    Some((mark - least) as f32 / 4096.0)
}

struct Tree {
    /// Two points of a window for each question, y and x of each in 256ths
    /// of its size from its middle; the first question is number one.
    points: [[[i8; 2]; 2]; LEAVES],
    differ: [i8; LEAVES],
    marks: [i16; LEAVES],
    least: i32,
}

fn trees() -> &'static [Tree] {
    static TREES: OnceLock<Vec<Tree>> = OnceLock::new();
    TREES.get_or_init(|| {
        let tree = |t: &[u8]| {
            let point = |i: usize| [t[i] as i8, t[i + 1] as i8];
            Tree {
                points: std::array::from_fn(|n| match n {
                    0 => [[0; 2]; 2],
                    n => [point(4 * (n - 1)), point(4 * (n - 1) + 2)],
                }),
                differ: std::array::from_fn(|n| t[252 + n] as i8),
                marks: std::array::from_fn(|n| i16::from_le_bytes([t[316 + 2 * n], t[317 + 2 * n]])),
                least: i32::from_le_bytes([t[444], t[445], t[446], t[447]]),
            }
        };
        LEARNT[HEAD..].chunks_exact(TREE).map(tree).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drawn face, `size` from the brows to the chin, on a grey ground.
    fn drawn(w: usize, h: usize, (cx, cy): (f32, f32), size: f32) -> Vec<u8> {
        let k = size / 100.0;
        // Middle, half axes, brightness: hair, face, brows, eyes, nose, mouth.
        let parts = [
            (0.0, -22.0, 52.0, 62.0, 40.0),
            (0.0, 0.0, 43.0, 60.0, 190.0),
            (-18.0, -19.0, 11.0, 3.0, 70.0),
            (18.0, -19.0, 11.0, 3.0, 70.0),
            (-18.0, -8.0, 10.0, 6.0, 235.0),
            (18.0, -8.0, 10.0, 6.0, 235.0),
            (-18.0, -8.0, 5.0, 6.0, 30.0),
            (18.0, -8.0, 5.0, 6.0, 30.0),
            (0.0, 18.0, 9.0, 2.0, 110.0),
            (0.0, 33.0, 16.0, 5.0, 95.0),
        ];
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let mut light = 90.0f32;
                for (px, py, a, b, c) in parts {
                    let (dx, dy) = ((x as f32 - cx) / k - px, (y as f32 - cy) / k - py);
                    let edge = (1.0 - ((dx / a).powi(2) + (dy / b).powi(2)).sqrt()) * a.min(b) * k + 0.5;
                    light += (c - light) * edge.clamp(0.0, 1.0);
                }
                rgb.extend([light as u8; 3]);
            }
        }
        rgb
    }

    #[test]
    fn what_was_learnt_is_whole() {
        assert_eq!(LEARNT.len(), HEAD + 468 * TREE);
        assert_eq!(LEARNT[..4], 6i32.to_le_bytes(), "the version whose layout this reads");
        assert_eq!(trees().len(), 468);
    }

    #[test]
    fn a_face_low_in_the_photo_is_whole_in_the_circle() {
        // Close, as many of TMDB's photos are: 185 × 278, the chin at 230.
        let (x, y, side) = square(&drawn(185, 278, (92.0, 150.0), 135.0), 185, 278);
        assert_eq!((x, side), (0.0, 185.0), "no part of its width to spare");
        assert!((50.0..70.0).contains(&y), "{y}");
        assert!(y + side > 230.0, "the chin is seen");
        // In its place already.
        let (_, y, _) = square(&drawn(185, 278, (92.0, 100.0), 110.0), 185, 278);
        assert!(y < 12.0, "{y}");
    }

    #[test]
    fn a_small_face_comes_nearer_and_into_the_middle() {
        let (cx, cy) = (180.0, 70.0);
        let (x, y, side) = square(&drawn(250, 330, (cx, cy), 48.0), 250, 330);
        assert!((90.0..130.0).contains(&side), "{side}");
        assert!((x + side / 2.0 - f64::from(cx)).abs() < 6.0, "{x} {side}");
        assert!((y + side / 2.0 - f64::from(cy)).abs() < 14.0, "{y} {side}");
        // At the edge the circle stays within the photo.
        let (x, _, side) = square(&drawn(250, 330, (222.0, 90.0), 50.0), 250, 330);
        assert!(x + side <= 250.0 && x > 100.0, "{x} {side}");
    }

    #[test]
    fn without_a_face_the_upper_part_is_shown() {
        assert_eq!(square(&vec![120; 185 * 278 * 3], 185, 278), (0.0, f64::from(93.0 * ABOVE), 185.0));
        assert_eq!(square(&vec![120; 300 * 200 * 3], 300, 200), (50.0, 0.0, 200.0));
        assert_eq!(square(&[7; 3 * 4], 2, 2), (0.0, 0.0, 2.0), "no room for one");
    }
}
