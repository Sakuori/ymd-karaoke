//! What is done with the pixels: to find what is painted, to halve it and to copy it.

use serde::Serialize;

/// Red, green, blue and how opaque it is. The colors are not multiplied by it, as in a PNG.
pub type Pixel = [u8; 4];

/// What is less opaque than this, a 3 %, is nothing. Soft brushes and erasers leave it far from the
/// drawing, nobody sees it on the stage, and with it a clean cell would seem painted to its border.
pub const SEEN: u8 = 8;

/// Nobody sees what is behind something as opaque as this, a 98 %.
const OPAQUE: u8 = 250;

const NOTHING: Pixel = [0; 4];

/// Some pixels of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Area {
    pub const fn new(x: usize, y: usize, w: usize, h: usize) -> Self {
        Self { x, y, w, h }
    }

    /// Whether this one, that is inside the other, gets to its border.
    pub fn touches(self, around: Self) -> bool {
        self.x == around.x
            || self.y == around.y
            || self.x + self.w == around.x + around.w
            || self.y + self.h == around.y + around.h
    }
}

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

    /// Whether nothing is seen behind an area.
    pub fn is_opaque(&self, area: Area) -> bool {
        self.lines(area)
            .flatten()
            .all(|[.., opaque]| *opaque >= OPAQUE)
    }

    /// An opaque area at another size, with nothing clear. Each pixel is the mean of what it covers,
    /// and of one that it shares with the next it takes only its part.
    pub fn solid(&self, area: Area, (w, h): (usize, usize)) -> Self {
        let across = shares(area.w, w);
        // Each line is made shorter, and then each new one is what it takes of those.
        let shorter = self.lines(area).map(|line| {
            let take = |share: &Share| {
                let mut sum = [0; 3];
                for ([color @ .., _], part) in line.iter().skip(share.first).zip(&share.parts) {
                    add(&mut sum, color.map(usize::from), *part);
                }
                sum
            };
            across.iter().map(take).collect()
        });
        let shorter: Vec<Vec<Sum>> = shorter.collect();
        let all = (area.w * area.h).max(1);
        let mut pixels = Vec::with_capacity(w * h);
        for share in shares(area.h, h) {
            let mut sums = vec![[0; 3]; w];
            for (line, part) in shorter.iter().skip(share.first).zip(&share.parts) {
                for (sum, color) in sums.iter_mut().zip(line) {
                    add(sum, *color, *part);
                }
            }
            pixels.extend(sums.into_iter().map(|sum| {
                let [r, g, b] = sum.map(|value| byte((value + all / 2) / all));
                [r, g, b, u8::MAX]
            }));
        }
        Self { w, h, pixels }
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
fn byte(value: impl TryInto<u8>) -> u8 {
    value.try_into().unwrap_or(u8::MAX)
}

/// The red, the green and the blue of many pixels.
type Sum = [usize; 3];

fn add(sum: &mut Sum, color: Sum, times: usize) {
    for (sum, value) in sum.iter_mut().zip(color) {
        *sum += value * times;
    }
}

/// What a new pixel takes of those of a line: the first one, and how much of it and of the next
/// ones. All of it is as much as the line is long.
struct Share {
    first: usize,
    parts: Vec<usize>,
}

/// The shares when `from` pixels become `to`. An old one is divided in `to` parts, and so each new
/// one has `from` of them.
fn shares(from: usize, to: usize) -> Vec<Share> {
    let share = |i: usize| {
        let (start, end) = (i * from, (i + 1) * from);
        let first = start / to;
        let parts =
            (first..end.div_ceil(to)).map(|old| end.min((old + 1) * to) - start.max(old * to));
        Share {
            first,
            parts: parts.collect(),
        }
    };
    (0..to).map(share).collect()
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
    fn an_opaque_one_can_have_any_size() {
        for (from, to) in [
            (1600, 1060),
            (900, 596),
            (720, 432),
            (900, 540),
            (5, 5),
            (3, 7),
        ] {
            let mut taken = vec![0; from];
            for Share { first, parts } in shares(from, to) {
                assert_eq!(parts.iter().sum::<usize>(), from);
                for (taken, part) in taken[first..].iter_mut().zip(parts) {
                    *taken += part;
                }
            }
            // No pixel counts more than another one.
            assert_eq!(taken, vec![to; from]);
        }
        // Three pixels in two: each one takes a half of the one in the middle.
        let gray = |shade| [shade, shade, shade, 255];
        let line = [gray(0), gray(90), [240, 240, 240, 250]];
        let sky = Picture::new(3, 2, line.into_iter().chain(line));
        assert!(sky.is_opaque(sky.whole()));
        let solid = sky.solid(sky.whole(), (2, 1));
        assert_eq!(solid.pixels, [gray(30), gray(190)]);
        assert_eq!((solid.w, solid.h), (2, 1));
        let part = sky.solid(Area::new(1, 0, 2, 2), (1, 1));
        assert_eq!(part.pixels, [gray(165)]);
        let clear = picture(2, 1, &[(0, 0, RED), (1, 0, [200, 0, 0, OPAQUE - 1])]);
        assert!(!clear.is_opaque(clear.whole()) && clear.is_opaque(Area::new(0, 0, 1, 1)));
    }

    #[test]
    fn copies_one_in_another() {
        let mut sheet = Picture::blank(6, 5);
        sheet.put(&picture(2, 2, &[(0, 0, RED), (1, 1, RED)]), 3, 2);
        let expected = picture(6, 5, &[(3, 2, RED), (4, 3, RED)]);
        assert_eq!(sheet, expected);
    }
}
