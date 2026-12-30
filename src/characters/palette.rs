//! A picture with few colors, for one that has to weigh little.
//!
//! The colors are divided in groups, always the one with the most different ones and by the value
//! that changes the most in it, and then each group takes the ones that are nearer to it than to
//! the others.

use crate::characters::pixels::Pixel;

/// More pixels than these would not change the colors that are chosen.
const LOOKED: usize = 1 << 16;
/// Times that the groups are put right.
const TIMES: usize = 6;

/// The colors, the clearer ones first, and the one of each pixel.
#[derive(Debug)]
pub struct Reduced {
    pub palette: Vec<Pixel>,
    pub places: Vec<u8>,
}

/// A color as it is seen: the clearer it is, the less its red, its green and its blue matter.
type Color = [f32; 4];

fn color([r, g, b, opaque]: Pixel) -> Color {
    let seen = |value: u8| f32::from(value) * f32::from(opaque) / 255.0;
    [seen(r), seen(g), seen(b), f32::from(opaque)]
}

fn pixel([r, g, b, opaque]: Color) -> Pixel {
    // `as` keeps a number between 0 and 255 by itself.
    let whole = |value: f32| (value * 255.0 / opaque.max(1.0)).round() as u8;
    [whole(r), whole(g), whole(b), opaque.round() as u8]
}

fn far(a: &Color, b: &Color) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum()
}

fn mean<'a>(colors: impl Iterator<Item = &'a Color>) -> Color {
    let (mut sum, mut many) = ([0.0_f64; 4], 0.0);
    for color in colors {
        for (sum, value) in sum.iter_mut().zip(color) {
            *sum += f64::from(*value);
        }
        many += 1.0;
    }
    sum.map(|sum| (sum / f64::max(many, 1.0)) as f32)
}

/// Some colors, and how different they are.
struct Group {
    colors: Vec<Color>,
    /// The value that changes the most, where to cut it, and how much it changes in all of them.
    widest: usize,
    middle: f32,
    spread: f32,
}

impl Group {
    fn new(colors: Vec<Color>) -> Self {
        let middle = mean(colors.iter());
        let mut spread = [0.0_f32; 4];
        for color in &colors {
            for ((spread, value), middle) in spread.iter_mut().zip(color).zip(middle) {
                *spread += (value - middle) * (value - middle);
            }
        }
        let widest = spread.iter().zip(middle).enumerate();
        let widest = widest.max_by(|(_, (a, _)), (_, (b, _))| a.total_cmp(b));
        let (widest, (spread, middle)) = widest.unwrap_or((0, (&0.0, 0.0)));
        Self {
            widest,
            middle,
            spread: *spread,
            colors,
        }
    }

    fn cut(self) -> (Self, Self) {
        let Self {
            colors,
            widest,
            middle,
            ..
        } = self;
        let low = |color: &Color| color.get(widest).is_some_and(|value| *value <= middle);
        let (low, high) = colors.into_iter().partition(low);
        (Self::new(low), Self::new(high))
    }
}

/// The color that is the nearest to another one, and its place.
fn nearest(colors: &[Color], to: &Color) -> usize {
    let mut best = (0, f32::INFINITY);
    for (i, color) in colors.iter().enumerate() {
        let far = far(color, to);
        if far < best.1 {
            best = (i, far);
        }
    }
    best.0
}

/// Paints the same with 256 colors at most, or with fewer.
pub fn reduce(pixels: &[Pixel], most: usize) -> Reduced {
    let step = pixels.len().div_ceil(LOOKED).max(1);
    let seen = pixels.iter().filter(|pixel| pixel[3] > 0).step_by(step);
    let seen: Vec<Color> = seen.map(|pixel| color(*pixel)).collect();
    let mut groups = vec![Group::new(seen.clone())];
    // One color is for what is clear.
    while groups.len() + 1 < most.min(256) {
        let widest = groups.iter().enumerate();
        let widest = widest.max_by(|(_, a), (_, b)| a.spread.total_cmp(&b.spread));
        let Some((widest, _)) = widest.filter(|(_, group)| group.spread > 0.0) else {
            break;
        };
        let (low, high) = groups.swap_remove(widest).cut();
        groups.extend([low, high]);
    }
    let mut colors: Vec<Color> = groups
        .iter()
        .map(|group| mean(group.colors.iter()))
        .collect();
    for _ in 0..TIMES {
        let mut near = vec![Vec::new(); colors.len()];
        for color in &seen {
            if let Some(near) = near.get_mut(nearest(&colors, color)) {
                near.push(*color);
            }
        }
        near.retain(|near| !near.is_empty());
        colors = near.iter().map(|near| mean(near.iter())).collect();
    }
    let mut palette = vec![[0; 4]];
    palette.extend(colors.iter().map(|color| pixel(*color)));
    palette.sort_by_key(|[r, g, b, opaque]| {
        (
            *opaque,
            u32::from(*r) * 2 + u32::from(*g) * 5 + u32::from(*b),
        )
    });
    palette.dedup();
    let colors: Vec<Color> = palette.iter().map(|pixel| color(*pixel)).collect();
    let mut places = Vec::with_capacity(pixels.len());
    // A pixel is often the same as the one before.
    let mut last = ([0; 4], 0);
    for pixel in pixels {
        if *pixel != last.0 {
            let place = nearest(&colors, &color(*pixel));
            last = (*pixel, u8::try_from(place).unwrap_or(0));
        }
        places.push(last.1);
    }
    Reduced { palette, places }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(reduced: &Reduced) -> Vec<Pixel> {
        let color = |place: &u8| reduced.palette[usize::from(*place)];
        reduced.places.iter().map(color).collect()
    }

    #[test]
    fn few_colors_stay_as_they_are() {
        let pixels = [
            [0, 0, 0, 0],
            [255, 0, 0, 255],
            [0, 128, 0, 255],
            [255, 255, 255, 128],
            [0, 0, 0, 0],
            [255, 0, 0, 255],
        ];
        let reduced = reduce(&pixels, 256);
        assert_eq!(painted(&reduced), pixels);
        assert_eq!(reduced.palette.len(), 4);
        assert_eq!(painted(&reduce(&[[0; 4]; 9], 256)), [[0; 4]; 9]);
        assert!(reduce(&[], 256).places.is_empty());
    }

    #[test]
    fn many_colors_become_near_ones() {
        let all = (0..=255_u8).flat_map(|a| (0..=255_u8).map(move |b| [a, b, a ^ b, a | 1]));
        let all: Vec<Pixel> = all.collect();
        for (most, limit) in [(2, 15_000.0), (16, 3000.0), (64, 1000.0), (256, 400.0)] {
            let reduced = reduce(&all, most);
            assert!(reduced.palette.len() <= most, "{most}");
            assert!(reduced.palette.is_sorted_by_key(|pixel| pixel[3]));
            let pairs = painted(&reduced).into_iter().zip(&all);
            let all_far = pairs.map(|(one, other)| far(&color(one), &color(*other)));
            let far = all_far.sum::<f32>() / all.len() as f32;
            assert!(far < limit, "{most}: {far}");
        }
    }
}
