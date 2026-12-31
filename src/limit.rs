//! Keeps a song in another key from being louder than what fits. Its waves meet in other places
//! than when it was made, and one that was already as loud as it can be would be cut there.

use crate::player::Both;

/// The frames that are looked at together: some 5 ms.
const PIECE: usize = 256;
/// How much of its volume it gets back in each piece: all of it in a quarter of a second.
const BACK: f32 = 0.02;

/// It lowers the sound little by little before what is too loud, so it is always a piece late.
pub struct Limiter {
    /// What is not a whole piece yet.
    coming: Vec<Both>,
    /// The piece that waits to know the next one, and how much of its volume fits.
    held: Vec<Both>,
    fits: f32,
    /// How much of its volume it starts with.
    now: f32,
}

impl Default for Limiter {
    fn default() -> Self {
        Self {
            coming: Vec::new(),
            held: Vec::new(),
            fits: 1.0,
            now: 1.0,
        }
    }
}

impl Limiter {
    /// Takes the frames that come next, and leaves in `out` those that are ready. `gains` are
    /// those of the voice and the music: what is quiet enough stays as it is.
    pub fn push(&mut self, sound: &[Both], gains: [f32; 2], out: &mut Vec<Both>) {
        self.coming.extend_from_slice(sound);
        let coming = std::mem::take(&mut self.coming);
        let (pieces, rest) = coming.as_chunks::<PIECE>();
        for piece in pieces {
            self.piece(piece, gains, out);
        }
        self.coming = rest.to_vec();
    }

    /// Leaves in `out` what was waiting.
    pub fn finish(&mut self, gains: [f32; 2], out: &mut Vec<Both>) {
        let rest = std::mem::take(&mut self.coming);
        self.piece(&rest, gains, out);
        self.piece(&[], gains, out);
    }

    fn piece(&mut self, piece: &[Both], gains: [f32; 2], out: &mut Vec<Both>) {
        let fits = fits(piece, gains);
        let start = self.now.min(self.fits);
        let end = (start + BACK).min(self.fits).min(fits);
        let step = (end - start) / PIECE as f32;
        let quieter = |(i, frame): (usize, Both)| {
            let gain = start + step * i as f32;
            frame.map(|sample| sample * gain)
        };
        out.extend(self.held.drain(..).enumerate().map(quieter));
        self.held.extend_from_slice(piece);
        (self.now, self.fits) = (end, fits);
    }
}

/// How much of its volume a piece can have.
fn fits(piece: &[Both], [voice, music]: [f32; 2]) -> f32 {
    let sides = piece
        .iter()
        .flat_map(|[a, b, c, d]| [a * voice + c * music, b * voice + d * music]);
    1.0 / sides.map(f32::abs).fold(1.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn limit(sound: &[Both], gains: [f32; 2], piece: usize) -> Vec<Both> {
        let (mut limiter, mut out) = (Limiter::default(), Vec::new());
        for piece in sound.chunks(piece) {
            limiter.push(piece, gains, &mut out);
        }
        limiter.finish(gains, &mut out);
        out
    }

    /// A tone in both tracks, that loud from a third of it to two thirds.
    fn swell(loud: f32) -> Vec<Both> {
        let tone = |i: usize| {
            let loud = if (8000..16_000).contains(&i) {
                loud
            } else {
                0.3
            };
            [(TAU * 220.0 * i as f32 / 48_000.0).sin() * loud / 2.0; 4]
        };
        (0..24_000).map(tone).collect()
    }

    #[test]
    fn what_fits_stays_as_it_is() {
        for (loud, gains) in [(1.0, [1.0, 1.0]), (1.5, [0.5, 0.8]), (9.0, [0.0, 0.0])] {
            let sound = swell(loud);
            assert_eq!(limit(&sound, gains, 960), sound);
        }
        assert_eq!(limit(&[], [1.0; 2], 960), [] as [Both; 0]);
        assert_eq!(limit(&[[0.1; 4]; 300], [1.0; 2], 7), [[0.1; 4]; 300]);
    }

    #[test]
    fn what_is_too_loud_is_lowered_little_by_little() {
        let sound = swell(1.6);
        let limited = limit(&sound, [1.0; 2], 960);
        assert_eq!(limited.len(), sound.len());
        let together = |[a, _, c, _]: &Both| (a + c).abs();
        let loudest = limited.iter().map(together).fold(0.0, f32::max);
        assert!((0.99..1.0001).contains(&loudest), "{loudest}");
        // It is as it was far from there, and it never changes at once.
        assert_eq!(limited[..7000], sound[..7000]);
        let gain = |i: usize| (sound[i][0].abs() > 0.05).then(|| limited[i][0] / sound[i][0]);
        let steps = (1..sound.len()).filter_map(|i| Some((gain(i)? - gain(i - 1)?).abs()));
        assert!(steps.fold(0.0, f32::max) < 0.002);
        let last = (0..sound.len()).rev().find_map(gain).unwrap();
        assert!((last - 1.0).abs() < 0.001, "{last}");
        // It is the same in pieces of any size.
        assert_eq!(limit(&sound, [1.0; 2], 1), limited);
        assert_eq!(limit(&sound, [1.0; 2], 24_000), limited);
    }
}
