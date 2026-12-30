//! What is done with the pixels: to find what is painted, to halve it and to copy it.

use crate::characters::cells::Area;

/// Red, green, blue and how opaque it is. The colors are not multiplied by it, as in a PNG.
pub type Pixel = [u8; 4];

/// What is less opaque than this, a 3 %, is nothing. Soft brushes and erasers leave it far from the
/// drawing, nobody sees it on the stage, and with it a clean cell would seem painted to its border.
pub const SEEN: u8 = 8;

const NOTHING: Pixel = [0; 4];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub pixels: Vec<Pixel>,
}

impl Picture {
    pub fn blank(w: usize, h: usize) -> Self {
        let pixels = vec![NOTHING; w * h];
        Self { w, h, pixels }
    }

    /// With nothing where nothing is seen: neither what is almost clear nor the color that some
    /// editors keep under what was erased.
    pub fn new(w: usize, h: usize, pixels: impl Iterator<Item = Pixel>) -> Self {
        let seen = |pixel: Pixel| if pixel[3] < SEEN { NOTHING } else { pixel };
        let pixels = pixels.map(seen).collect();
        Self { w, h, pixels }
    }

    /// The lines of an area.
    fn lines(&self, area: Area) -> impl Iterator<Item = &[Pixel]> {
        let lines = self.pixels.chunks_exact(self.w).skip(area.y).take(area.h);
        lines.filter_map(move |line| line.get(area.x..area.x + area.w))
    }

    /// The smallest area with all that is painted in another one.
    pub fn painted(&self, area: Area) -> Option<Area> {
        let mut found: Option<[usize; 4]> = None;
        for (y, line) in self.lines(area).enumerate() {
            let painted = |pixel: &Pixel| *pixel != NOTHING;
            let Some(first) = line.iter().position(painted) else {
                continue;
            };
            let last = line.iter().rposition(painted).unwrap_or(first);
            let [left, top, right, _] = found.unwrap_or([first, y, last, y]);
            found = Some([left.min(first), top, right.max(last), y]);
        }
        let [left, top, right, bottom] = found?;
        let (w, h) = (right - left + 1, bottom - top + 1);
        Some(Area::new(area.x + left, area.y + top, w, h))
    }

    /// An area at half its size. Its sides have to be even.
    pub fn half(&self, area: Area) -> Self {
        let lines: Vec<&[Pixel]> = self.lines(area).collect();
        let mut pixels = Vec::with_capacity(area.w * area.h / 4);
        for [up, down] in lines.as_chunks().0 {
            let pairs = up.as_chunks().0.iter().zip(down.as_chunks().0);
            pixels.extend(pairs.map(|([a, b], [c, d])| mean([a, b, c, d])));
        }
        let (w, h) = (area.w / 2, area.h / 2);
        Self { w, h, pixels }
    }

    pub fn whole(&self) -> Area {
        Area::new(0, 0, self.w, self.h)
    }

    /// Copies another one with its corner at a place.
    pub fn put(&mut self, other: &Self, x: usize, y: usize) {
        let lines = self.pixels.chunks_exact_mut(self.w).skip(y);
        for (to, from) in lines.zip(other.pixels.chunks_exact(other.w)) {
            if let Some(to) = to.get_mut(x..x + other.w) {
                to.copy_from_slice(from);
            }
        }
    }
}

/// Four pixels as one. What is more opaque gives more of its color, so that the border of a drawing
/// does not take the one of what is clear.
fn mean(four: [&Pixel; 4]) -> Pixel {
    let sum = |value: &dyn Fn(&Pixel) -> u32| four.iter().map(|pixel| value(pixel)).sum::<u32>();
    let opaque = sum(&|pixel| u32::from(pixel[3]));
    if opaque == 0 {
        return NOTHING;
    }
    let color = |i: usize| {
        let all = sum(&|pixel| u32::from(pixel[i]) * u32::from(pixel[3]));
        byte((all + opaque / 2) / opaque)
    };
    [color(0), color(1), color(2), byte((opaque + 2) / 4)]
}

/// A mean of bytes is one too.
fn byte(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Pixel = [200, 0, 0, 255];

    fn picture(w: usize, h: usize, painted: &[(usize, usize, Pixel)]) -> Picture {
        let mut pixels = vec![NOTHING; w * h];
        for (x, y, pixel) in painted {
            pixels[y * w + x] = *pixel;
        }
        Picture::new(w, h, pixels.into_iter())
    }

    #[test]
    fn finds_what_is_painted() {
        let picture = picture(10, 8, &[(3, 2, RED), (6, 2, RED), (4, 5, RED), (9, 7, RED)]);
        let left = Area::new(0, 0, 8, 8);
        assert_eq!(picture.painted(left), Some(Area::new(3, 2, 4, 4)));
        assert_eq!(picture.painted(Area::new(0, 6, 9, 2)), None);
        let corner = picture.painted(Area::new(8, 6, 2, 2)).unwrap();
        assert_eq!(corner, Area::new(9, 7, 1, 1));
        assert!(corner.touches(picture.whole()) && !Area::new(3, 2, 4, 4).touches(left));
    }

    #[test]
    fn what_is_not_seen_is_nothing() {
        let faint = [255, 255, 255, SEEN - 1];
        let erased = [12, 34, 56, 0];
        let clean = picture(4, 4, &[(0, 0, faint), (1, 1, erased)]);
        assert_eq!(clean, Picture::blank(4, 4));
        assert_eq!(clean.painted(clean.whole()), None);
        let least = picture(4, 4, &[(2, 1, [255, 255, 255, SEEN])]);
        assert_eq!(least.painted(least.whole()), Some(Area::new(2, 1, 1, 1)));
    }

    #[test]
    fn the_border_of_a_drawing_keeps_its_color() {
        let half = picture(4, 2, &[(0, 0, RED), (1, 1, RED), (2, 0, [0, 100, 0, 51])]);
        let half = half.half(half.whole());
        assert_eq!((half.w, half.h), (2, 1));
        assert_eq!(half.pixels, [[200, 0, 0, 128], [0, 100, 0, 13]]);
        // The more opaque one weighs more.
        let two = [&[255, 0, 0, 255], &[0, 0, 255, 85], &NOTHING, &NOTHING];
        assert_eq!(mean(two), [191, 0, 64, 85]);
    }

    #[test]
    fn copies_one_in_another() {
        let mut sheet = Picture::blank(6, 5);
        sheet.put(&picture(2, 2, &[(0, 0, RED), (1, 1, RED)]), 3, 2);
        let expected = picture(6, 5, &[(3, 2, RED), (4, 3, RED)]);
        assert_eq!(sheet, expected);
    }
}
