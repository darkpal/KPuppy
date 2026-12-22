//! Shelf packer for the glyph atlas: letters of about one height stand on a
//! shelf, and the shelves in columns, so that one that is not full wastes
//! the rest of a column only, not of the whole width.

/// The width of a column.
const COLUMN: i32 = 512;
/// A shelf takes letters down to this share of its height: a low one on a
/// tall shelf wastes the room above it.
const LOWEST: f32 = 1.0 / 1.5;

#[derive(Debug)]
struct Shelf {
    column: usize,
    y: i32,
    height: i32,
    next_x: i32,
}

#[derive(Debug)]
pub struct ShelfPacker {
    /// The width of each column, and how far down it is taken.
    width: i32,
    taken: Vec<i32>,
    height: i32,
    padding: i32,
    shelves: Vec<Shelf>,
}

impl ShelfPacker {
    pub fn new(width: i32, height: i32, padding: i32) -> ShelfPacker {
        let columns = (width / COLUMN).max(1);
        ShelfPacker { width: width / columns, taken: vec![0; columns as usize], height, padding, shelves: Vec::new() }
    }

    /// Returns the top-left corner of a free `w`×`h` area, or `None` when
    /// the atlas is full. Areas never overlap and keep `padding` pixels
    /// between neighbours.
    pub fn alloc(&mut self, w: i32, h: i32) -> Option<(i32, i32)> {
        if w <= 0 || h <= 0 {
            return Some((0, 0));
        }
        let (pw, ph) = (w + self.padding, h + self.padding);
        if pw > self.width || ph > self.height {
            return None;
        }
        let width = self.width;
        let fits = |s: &Shelf| s.height >= ph && s.next_x + pw <= width;
        // A shelf may be a little taller than the letter, or two pixels.
        let near = |s: &Shelf| fits(s) && (ph as f32 >= s.height as f32 * LOWEST || ph >= s.height - 2);
        // With no room for another shelf, any that is tall enough.
        let i = self.lowest_shelf(near).or_else(|| self.new_shelf(ph)).or_else(|| self.lowest_shelf(fits))?;
        let shelf = &mut self.shelves[i];
        let at = (shelf.column as i32 * width + shelf.next_x, shelf.y);
        shelf.next_x += pw;
        Some(at)
    }

    /// The lowest of the shelves that fit.
    fn lowest_shelf(&self, fits: impl Fn(&Shelf) -> bool) -> Option<usize> {
        let shelves = self.shelves.iter().enumerate().filter(|(_, s)| fits(s));
        shelves.min_by_key(|(_, s)| s.height).map(|(i, _)| i)
    }

    /// Another shelf in the column that is least taken.
    fn new_shelf(&mut self, height: i32) -> Option<usize> {
        let (column, y) = self.taken.iter().copied().enumerate().min_by_key(|c| c.1)?;
        if y + height > self.height {
            return None;
        }
        self.taken[column] += height;
        self.shelves.push(Shelf { column, y, height, next_x: 0 });
        Some(self.shelves.len() - 1)
    }

    /// How far down the atlas is taken, on average.
    pub fn used_height(&self) -> i32 {
        self.taken.iter().sum::<i32>() / self.taken.len() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }

    #[test]
    fn allocations_do_not_overlap_and_stay_inside() {
        let mut packer = ShelfPacker::new(256, 256, 1);
        let mut placed = Vec::new();
        let mut seed = 7u32;
        for _ in 0..400 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let w = 3 + (seed >> 16) as i32 % 20;
            let h = 5 + (seed >> 8) as i32 % 24;
            if let Some((x, y)) = packer.alloc(w, h) {
                assert!(x >= 0 && y >= 0 && x + w <= 256 && y + h <= 256);
                for &other in &placed {
                    assert!(!overlaps((x, y, w, h), other), "{:?} overlaps {:?}", (x, y, w, h), other);
                }
                placed.push((x, y, w, h));
            }
        }
        assert!(placed.len() > 100, "packed only {}", placed.len());
    }

    #[test]
    fn reports_full_atlas() {
        let mut packer = ShelfPacker::new(32, 32, 0);
        assert_eq!(packer.alloc(32, 32), Some((0, 0)));
        assert_eq!(packer.alloc(1, 1), None);
        assert_eq!(ShelfPacker::new(16, 16, 0).alloc(17, 2), None);
    }

    #[test]
    fn reuses_shelves_for_similar_heights() {
        let mut packer = ShelfPacker::new(100, 100, 0);
        assert_eq!(packer.alloc(10, 10), Some((0, 0)));
        assert_eq!(packer.alloc(10, 9), Some((10, 0)));
        assert_eq!(packer.alloc(10, 30), Some((0, 10)));
        assert_eq!(packer.used_height(), 40);
    }
}
