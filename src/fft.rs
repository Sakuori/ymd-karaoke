//! The tones that a piece of sound has: a Fourier transform of a power of two.

use std::f32::consts::PI;

/// A number of two parts, as the tones are: how loud, and where in its turn.
pub type Wave = [f32; 2];

/// Goes from a sound to its tones.
pub struct Transform {
    size: usize,
    /// Half a turn around the circle for each round, in twice as many steps as the one before.
    rounds: Vec<Vec<Wave>>,
}

impl Transform {
    /// For pieces of `size` samples, rounded up to a power of two.
    pub fn new(size: usize) -> Self {
        let size = size.next_power_of_two();
        let round = |bits: u32| {
            let half = 1 << bits;
            let angle = |i: usize| PI * i as f32 / half as f32;
            let turn = |i| [angle(i).cos(), -angle(i).sin()];
            (0..half).map(turn).collect()
        };
        Self {
            size,
            rounds: (0..size.trailing_zeros()).map(round).collect(),
        }
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// Leaves in `tones` those of a sound. What is missing is silence.
    pub fn run(&self, sound: impl IntoIterator<Item = Wave>, tones: &mut Vec<Wave>) {
        let size = self.size();
        tones.clear();
        tones.resize(size, [0.0; 2]);
        let bits = size.trailing_zeros();
        for (i, sample) in sound.into_iter().take(size).enumerate() {
            let place = i.reverse_bits() >> (usize::BITS - bits.max(1));
            if let Some(tone) = tones.get_mut(place) {
                *tone = sample;
            }
        }
        for round in &self.rounds {
            let half = round.len();
            for block in tones.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                for ((a, b), [cos, sin]) in low.iter_mut().zip(high).zip(round) {
                    let turned = [b[0] * cos - b[1] * sin, b[0] * sin + b[1] * cos];
                    *b = [a[0] - turned[0], a[1] - turned[1]];
                    *a = [a[0] + turned[0], a[1] + turned[1]];
                }
            }
        }
    }
}

impl Transform {
    /// The sound of some tones, each one as loud as its gain says. There are gains up to half the
    /// rate: the other half of the tones of a sound says the same again. `work` is where it is
    /// made.
    pub fn back<'a>(
        &self,
        tones: &[Wave],
        gains: &[f32],
        work: &'a mut Vec<Wave>,
    ) -> impl Iterator<Item = f32> + use<'a> {
        let size = self.size();
        // With its two parts changed, the same turn goes the other way.
        let changed = tones.iter().enumerate().map(|(tone, [re, im])| {
            let gain = gains.get(tone.min(size - tone)).copied().unwrap_or(0.0);
            [im * gain, re * gain]
        });
        self.run(changed, work);
        work.iter().map(move |[_, sample]| sample / size as f32)
    }
}

/// A Hann window, so the edges of a piece don't sound as tones.
pub fn window(size: usize) -> Vec<f32> {
    let angle = |i: usize| 2.0 * PI * i as f32 / size as f32;
    (0..size).map(|i| 0.5 - 0.5 * angle(i).cos()).collect()
}

pub struct Fft {
    transform: Transform,
    window: Vec<f32>,
    work: Vec<Wave>,
}

impl Fft {
    /// For pieces of `size` samples, rounded up to a power of two.
    pub fn new(size: usize) -> Self {
        let transform = Transform::new(size);
        Self {
            window: window(transform.size()),
            transform,
            work: Vec::new(),
        }
    }

    /// How loud each tone is, from the lowest to half the rate. What is missing is silence.
    pub fn loudness(&mut self, sound: &[f32]) -> impl Iterator<Item = f32> {
        let seen = sound.iter().zip(&self.window);
        let seen = seen.map(|(sample, window)| [sample * window, 0.0]);
        self.transform.run(seen, &mut self.work);
        let tones = self.work.iter().take(self.work.len() / 2 + 1);
        tones.map(|[re, im]| (re * re + im * im).sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_there_and_back() {
        let sound: Vec<f32> = (0..60).map(|i| (i as f32 * 0.7).sin() * 0.3).collect();
        let transform = Transform::new(64);
        let (mut tones, mut work) = (Vec::new(), Vec::new());
        transform.run(sound.iter().map(|sample| [*sample, 0.0]), &mut tones);
        for gain in [1.0, 0.5] {
            let back = transform.back(&tones, &[gain; 33], &mut work);
            let wanted = sound.iter().copied().chain([0.0; 4]);
            for (back, wanted) in back.zip(wanted) {
                assert!((back - wanted * gain).abs() < 1e-6, "{back} {wanted}");
            }
        }
        assert!(
            transform
                .back(&tones, &[0.0; 33], &mut work)
                .all(|s| s == 0.0)
        );
    }

    #[test]
    fn finds_the_tone() {
        for bin in [3, 20, 100] {
            let tone = |i| (2.0 * PI * bin as f32 * i as f32 / 512.0).sin();
            let sound: Vec<f32> = (0..512).map(tone).collect();
            let loudness: Vec<f32> = Fft::new(512).loudness(&sound).collect();
            assert_eq!(loudness.len(), 257);
            // A window of Hann keeps half of it, and a real tone is half here and half there.
            assert!((loudness[bin] - 128.0).abs() < 0.1, "{}", loudness[bin]);
            assert!((loudness[bin + 1] - 64.0).abs() < 0.1);
            assert!(loudness[bin + 5] < 0.1);
        }
        assert!(Fft::new(500).loudness(&[]).all(|loud| loud == 0.0));
    }
}
