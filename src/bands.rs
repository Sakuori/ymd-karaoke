//! How loud a sound is in each group of tones, from low to high, as an ear tells them apart.

use crate::fft::Fft;
use crate::pitch::RATE;

pub const BANDS: usize = 16;
/// The tones that count, in hertz: those of a voice.
const LOW: f32 = 90.0;
const HIGH: f32 = 6000.0;
/// The samples whose tones are looked at.
pub const PIECE: usize = 1024;

/// How loud each group is, as power.
pub type Bands = [f32; BANDS];

/// The place where a tone is added up, if it counts.
pub fn band(bands: &mut Bands, hertz: f32) -> Option<&mut f32> {
    let high = (hertz / LOW).log2() / (HIGH / LOW).log2();
    let counts = (0.0..1.0).contains(&high);
    bands
        .get_mut((high * BANDS as f32) as usize)
        .filter(|_| counts)
}

pub struct Tones {
    fft: Fft,
}

impl Default for Tones {
    fn default() -> Self {
        Self {
            fft: Fft::new(PIECE),
        }
    }
}

impl Tones {
    /// Looks at the first samples of a sound.
    pub fn bands(&mut self, sound: &[f32]) -> Bands {
        let mut bands = [0.0; BANDS];
        let hertz = RATE as f32 / PIECE as f32;
        for (tone, loud) in self.fft.loudness(sound).enumerate() {
            if let Some(band) = band(&mut bands, tone as f32 * hertz) {
                // A loud wave of a single tone is worth what its power is.
                *band += loud * loud * 16.0 / (3.0 * (PIECE * PIECE) as f32);
            }
        }
        bands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_is_in_its_group_with_its_power() {
        for (hertz, place) in [(100.0, 0), (850.0, 8), (5200.0, 15)] {
            let wave = (0..PIECE).map(|i| {
                let turn = hertz * i as f32 / RATE as f32;
                (std::f32::consts::TAU * turn).sin() * 0.2
            });
            let bands = Tones::default().bands(&wave.collect::<Vec<_>>());
            let all: f32 = bands.iter().sum();
            assert!(bands[place] > all * 0.9, "{hertz}: {bands:?}");
            assert!((all - 0.02).abs() < 0.002 || place == 0, "{hertz}: {all}");
        }
    }

    #[test]
    fn what_no_voice_has_does_not_count() {
        let mut bands = [0.0; BANDS];
        for hertz in [0.0, 89.0, 6000.0, 8000.0] {
            assert!(band(&mut bands, hertz).is_none(), "{hertz}");
        }
    }
}
