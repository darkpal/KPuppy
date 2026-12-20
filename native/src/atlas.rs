//! Shelf packer for the glyph atlas.

#[derive(Debug)]
struct Shelf {
    y: i32,
    height: i32,
    next_x: i32,
}

#[derive(Debug)]
pub struct ShelfPacker {
    width: i32,
    height: i32,
    padding: i32,
    shelves: Vec<Shelf>,
}

impl ShelfPacker {
    pub fn new(width: i32, height: i32, padding: i32) -> ShelfPacker {
        ShelfPacker { width, height, padding, shelves: Vec::new() }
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
        // Best fit: the lowest shelf that is tall enough and has room.
        let mut best: Option<usize> = None;
        for (i, shelf) in self.shelves.iter().enumerate() {
            if shelf.height >= ph && shelf.next_x + pw <= self.width {
                let better = match best {
                    Some(b) => shelf.height < self.shelves[b].height,
                    None => true,
                };
                // Avoid wasting a tall shelf on a tiny glyph.
                if better && shelf.height <= ph * 2 {
                    best = Some(i);
                }
            }
        }
        if let Some(i) = best {
            let shelf = &mut self.shelves[i];
            let pos = (shelf.next_x, shelf.y);
            shelf.next_x += pw;
            return Some(pos);
        }
        let y = self.shelves.last().map_or(0, |s| s.y + s.height);
        if y + ph > self.height {
            return None;
        }
        self.shelves.push(Shelf { y, height: ph, next_x: pw });
        Some((0, y))
    }

    pub fn used_height(&self) -> i32 {
        self.shelves.last().map_or(0, |s| s.y + s.height)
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
