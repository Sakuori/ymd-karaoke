//! The tones that a piece of sound has: a Fourier transform of a power of two.

use std::f32::consts::PI;

pub struct Fft {
    /// A Hann window, so the edges of the piece don't sound as tones.
    window: Vec<f32>,
    /// One turn around the circle, in as many steps as samples.
    turn: Vec<[f32; 2]>,
    work: Vec<[f32; 2]>,
}

impl Fft {
    /// For pieces of `size` samples, rounded up to a power of two.
    pub fn new(size: usize) -> Self {
        let size = size.next_power_of_two();
        let angle = |i: usize| 2.0 * PI * i as f32 / size as f32;
        Self {
            window: (0..size).map(|i| 0.5 - 0.5 * angle(i).cos()).collect(),
            turn: (0..size)
                .map(|i| [angle(i).cos(), -angle(i).sin()])
                .collect(),
            work: vec![[0.0; 2]; size],
        }
    }

    /// How loud each tone is, from the lowest to half the rate. What is missing is silence.
    pub fn loudness(&mut self, sound: &[f32]) -> impl Iterator<Item = f32> {
        let size = self.work.len();
        let bits = size.trailing_zeros();
        for (i, window) in self.window.iter().enumerate() {
            let place = i.reverse_bits() >> (usize::BITS - bits.max(1));
            let sample = sound.get(i).copied().unwrap_or(0.0);
            if let Some(work) = self.work.get_mut(place) {
                *work = [sample * window, 0.0];
            }
        }
        let mut half = 1;
        while half < size {
            let step = size / (2 * half);
            for block in self.work.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                let turns = self.turn.iter().step_by(step);
                for ((a, b), [cos, sin]) in low.iter_mut().zip(high).zip(turns) {
                    let turned = [b[0] * cos - b[1] * sin, b[0] * sin + b[1] * cos];
                    *b = [a[0] - turned[0], a[1] - turned[1]];
                    *a = [a[0] + turned[0], a[1] + turned[1]];
                }
            }
            half *= 2;
        }
        let tones = self.work.iter().take(size / 2 + 1);
        tones.map(|[re, im]| (re * re + im * im).sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
