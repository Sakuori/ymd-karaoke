//! Changes how many samples a second has. A low-pass filter of the right width is slid over the
//! sound, so nothing is left that the new rate can't hold.
//!
//! What comes out is lined up with what goes in: sample `n` is the moment `n / to` seconds.

use std::f64::consts::PI;

/// How many times the filter crosses zero on each side. More is sharper and slower.
const CROSSINGS: f64 = 16.0;
/// Where it starts to cut, of the highest tone that fits.
const CUT: f64 = 0.92;

pub struct Resampler<const C: usize> {
    /// Out of every `down` samples that go in, `up` come out.
    up: usize,
    down: usize,
    /// The filter as seen from each of the `up` places between two samples.
    filters: Vec<Vec<f32>>,
    /// What goes in, from the first sample that the next one needs.
    waiting: Vec<[f32; C]>,
    /// The place of the next sample between two of those that go in.
    phase: usize,
    half: usize,
}

impl<const C: usize> Resampler<C> {
    pub fn new(from: u32, to: u32) -> Self {
        let common = common(from, to).max(1);
        let (up, down) = ((to / common) as usize, (from / common) as usize);
        let cut = CUT * (f64::from(to) / f64::from(from)).min(1.0);
        let half = if up == down {
            0
        } else {
            (CROSSINGS / cut).ceil() as usize
        };
        let filters = (0..if half == 0 { 0 } else { up })
            .map(|phase| filter(phase as f64 / up as f64, half, cut))
            .collect();
        Self {
            up,
            down,
            filters,
            // Before the sound there is silence.
            waiting: vec![[0.0; C]; half.saturating_sub(1)],
            phase: 0,
            half,
        }
    }

    /// Takes the next samples, and leaves in `out` those that are ready.
    pub fn push(&mut self, sound: &[[f32; C]], out: &mut Vec<[f32; C]>) {
        if self.half == 0 {
            out.extend_from_slice(sound);
            return;
        }
        self.waiting.extend_from_slice(sound);
        let mut start = 0;
        while let Some(window) = self.waiting.get(start..start + 2 * self.half) {
            let Some(filter) = self.filters.get(self.phase) else {
                break;
            };
            let mut sum = [0.0; C];
            for (sample, weight) in window.iter().zip(filter) {
                for (sum, value) in sum.iter_mut().zip(sample) {
                    *sum += value * weight;
                }
            }
            out.push(sum);
            self.phase += self.down;
            start += self.phase / self.up;
            self.phase %= self.up;
        }
        let used = start.min(self.waiting.len());
        self.waiting.drain(..used);
    }

    /// How many of the samples that went in come after the last one that came out.
    pub fn behind(&self) -> usize {
        self.waiting
            .len()
            .saturating_sub(self.half.saturating_sub(1))
    }

    /// Leaves in `out` what was waiting for more sound.
    pub fn finish(&mut self, out: &mut Vec<[f32; C]>) {
        self.push(&vec![[0.0; C]; self.half], out);
    }
}

/// Reads a sound between its samples, at any place, so that it can go a little faster or slower.
pub struct Between {
    /// The filter as seen from each of some places, and from the one after the last.
    filters: Vec<Vec<f32>>,
    /// The one for a place, which is between two of those.
    filter: Vec<f32>,
}

/// The samples that are needed on each side of a place.
pub const AROUND: usize = 18;
/// The places between two samples from where the filter is known.
const PLACES: usize = 64;

impl Default for Between {
    /// To go hardly faster than the sound.
    fn default() -> Self {
        Self::faster(1.0)
    }
}

impl Between {
    /// To go so many times faster. The tones that would not fit are left out.
    pub fn faster(times: f64) -> Self {
        let cut = CUT / times.max(1.0);
        let place = |i| filter(i as f64 / PLACES as f64, AROUND, cut);
        Self {
            filters: (0..=PLACES).map(place).collect(),
            filter: vec![0.0; 2 * AROUND],
        }
    }

    /// How much each sample around a place counts. The first one is `AROUND - 1` before it.
    pub fn at(&mut self, place: f64) -> &[f32] {
        let place = place.fract() * PLACES as f64;
        let (i, share) = (place as usize, place.fract() as f32);
        if let Some([low, high]) = self.filters.get(i..i + 2) {
            for ((slot, low), high) in self.filter.iter_mut().zip(low).zip(high) {
                *slot = low + (high - low) * share;
            }
        }
        &self.filter
    }
}

/// A sinc under a Blackman window, seen from `place` between two samples. It adds up to one.
fn filter(place: f64, half: usize, cut: f64) -> Vec<f32> {
    let weights: Vec<f64> = (0..2 * half)
        .map(|i| {
            let x = i as f64 - (half as f64 - 1.0) - place;
            let angle = PI * x * cut;
            let sinc = if angle.abs() < 1e-9 {
                1.0
            } else {
                angle.sin() / angle
            };
            let turn = PI * x / half as f64;
            sinc * (0.42 + 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos())
        })
        .collect();
    let sum: f64 = weights.iter().sum();
    weights.iter().map(|weight| (weight / sum) as f32).collect()
}

fn common(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { common(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, seconds: f64) -> Vec<[f32; 1]> {
        let count = (f64::from(rate) * seconds) as usize;
        (0..count)
            .map(|i| [(2.0 * PI * hz * i as f64 / f64::from(rate)).sin() as f32 * 0.5])
            .collect()
    }

    /// The same sound in pieces of `piece`.
    fn change(sound: &[[f32; 1]], from: u32, to: u32, piece: usize) -> Vec<[f32; 1]> {
        let (mut resampler, mut out) = (Resampler::new(from, to), Vec::new());
        for piece in sound.chunks(piece) {
            resampler.push(piece, &mut out);
        }
        resampler.finish(&mut out);
        out
    }

    #[test]
    fn keeps_the_tones_and_their_time() {
        for (from, to) in [
            (44_100, 48_000),
            (48_000, 44_100),
            (44_100, 16_000),
            (48_000, 16_000),
            (8_000, 16_000),
            (48_000, 48_000),
            (48_000, 192_000),
        ] {
            let out = change(&tone(from, 1000.0, 0.5), from, to, 441);
            let wanted = tone(to, 1000.0, 0.5);
            assert!(out.len().abs_diff(wanted.len()) <= 1, "{from} to {to}");
            // The first and the last moments are next to a silence that the tone doesn't have.
            let edge = to as usize / 100;
            let worst = out
                .iter()
                .zip(&wanted)
                .skip(edge)
                .take(wanted.len() - 2 * edge)
                .map(|([a], [b])| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 0.001, "{from} to {to}: {worst}");
        }
    }

    #[test]
    fn goes_a_little_faster_or_slower() {
        let sound = tone(48_000, 5000.0, 0.5);
        let mut between = Between::default();
        for speed in [0.995, 1.0, 1.002] {
            let mut worst = 0.0_f32;
            for i in 0..20_000 {
                let place = 100.0 + f64::from(i) * speed;
                let first = place as usize + 1 - AROUND;
                let window = &sound[first..first + 2 * AROUND];
                let weights = between.at(place).iter().zip(window);
                let read: f32 = weights.map(|(weight, [sample])| weight * sample).sum();
                let wanted = (2.0 * PI * 5000.0 * place / 48_000.0).sin() * 0.5;
                worst = worst.max((read - wanted as f32).abs());
            }
            assert!(worst < 0.001, "{speed}: {worst}");
        }
    }

    #[test]
    fn leaves_out_what_does_not_fit() {
        // At 16 kHz, a tone of 9 kHz would sound as one of 7.
        let out = change(&tone(48_000, 9000.0, 0.2), 48_000, 16_000, 480);
        let loudest = out.iter().skip(160).take(2800).map(|[s]| s.abs());
        assert!(loudest.fold(0.0, f32::max) < 0.001);
    }

    #[test]
    fn the_size_of_the_pieces_does_not_matter() {
        let sound = tone(44_100, 300.0, 0.1);
        let whole = change(&sound, 44_100, 16_000, sound.len());
        assert_eq!(change(&sound, 44_100, 16_000, 7), whole);
        assert_eq!(change(&sound, 44_100, 16_000, 1), whole);
    }
}
