//! Tells a voice from the song itself, that comes out of the speakers and into the microphone.
//! Without this, a person in silence would have points, and all of them with the original voice
//! turned on.
//!
//! What plays is known, so all there is to learn is how much of it arrives: a room and a
//! microphone let through some tones more than others, but always the same ones. In each group of
//! tones, the little that always arrives against what is playing is the leak. The voice is what
//! goes over it.

use std::collections::VecDeque;

use crate::fft::Fft;
use crate::pitch::{RATE, Reading, level};

/// Groups of tones that are looked at apart.
const BANDS: usize = 16;
/// The tones that count, in hertz: those of a voice.
const LOW: f32 = 90.0;
const HIGH: f32 = 6000.0;
/// The samples whose tones are looked at.
pub const PIECE: usize = 1024;
/// Samples between two looks at the song.
pub const STEP: usize = 256;

/// The answers of the microphone that are remembered, some 9 seconds, and those that are needed
/// to know something.
const MEMORY: usize = 256;
const FEWEST: usize = 15;
/// One of so many has only the leak: nobody sings all the time in all the tones.
const ALONE: usize = 5;
/// How much louder than that a leak can be at a moment.
const MARGIN: f32 = 4.0;
/// How much of what is heard has to be a voice, from 0 to 1.
const VOICE: f32 = 0.3;
/// How long before and after a moment the song is looked at, in milliseconds: a room goes on
/// sounding, and the delay is never exact.
const BEFORE: i64 = 140;
const AFTER: i64 = 40;
/// Under this nothing is playing.
const NOTHING: f32 = 1e-7;

/// How loud each group of tones is, as power.
pub type Bands = [f32; BANDS];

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
            let high = (tone as f32 * hertz / LOW).log2() / (HIGH / LOW).log2();
            if (0.0..1.0).contains(&high)
                && let Some(band) = bands.get_mut((high * BANDS as f32) as usize)
            {
                // A loud wave of a single tone is worth what its power is.
                *band += loud * loud * 16.0 / (3.0 * (PIECE * PIECE) as f32);
            }
        }
        bands
    }
}

/// What plays at a moment.
pub struct Playing {
    /// The place of the song.
    pub ms: i64,
    pub voice: Bands,
    pub music: Bands,
}

#[derive(Default)]
pub struct Leak {
    playing: VecDeque<Playing>,
    /// How much of what played arrived, for each group.
    arrived: [VecDeque<f32>; BANDS],
}

impl Leak {
    /// The song will play this. It comes before it is heard.
    pub fn plays(&mut self, playing: Playing) {
        self.playing.push_back(playing);
    }

    /// The song goes on from another place.
    pub fn jump(&mut self) {
        self.playing.clear();
    }

    /// What is left of a reading without the song. `gains` are those of the voice and the music.
    pub fn without(
        &mut self,
        reading: Reading,
        heard: &Bands,
        ms: i64,
        gains: [f32; 2],
    ) -> Reading {
        let old = |playing: &mut Playing| playing.ms < ms - BEFORE;
        while self.playing.pop_front_if(old).is_some() {}
        let [voice_gain, music_gain] = gains.map(|gain| gain * gain);
        let near = self.playing.iter();
        let near = near.take_while(|playing| playing.ms <= ms + AFTER);
        let (mut sums, mut loudest) = ([0.0_f32; BANDS], [0.0_f32; BANDS]);
        let mut count = 0.0_f32;
        for playing in near {
            count += 1.0;
            let tones = playing.voice.iter().zip(&playing.music);
            for (((voice, music), sum), loudest) in tones.zip(&mut sums).zip(&mut loudest) {
                let power = voice * voice_gain + music * music_gain;
                *sum += power;
                *loudest = loudest.max(power);
            }
        }

        let (mut all, mut left) = (0.0, 0.0);
        let song = sums.iter().zip(loudest);
        for ((heard, (sum, loudest)), arrived) in heard.iter().zip(song).zip(&mut self.arrived) {
            let song = sum / count.max(1.0);
            let mut leak = 0.0;
            if song > NOTHING {
                if arrived.len() == MEMORY {
                    arrived.pop_front();
                }
                arrived.push_back(heard / song);
                leak = usual(arrived) * loudest * MARGIN;
            }
            all += heard;
            left += (heard - leak).max(0.0);
        }
        if left < all * VOICE {
            return Reading {
                note: None,
                level: 0.0,
            };
        }
        Reading {
            note: reading.note,
            level: reading.level.min(level(left.sqrt())),
        }
    }
}

/// What arrives when nobody sings.
fn usual(arrived: &VecDeque<f32>) -> f32 {
    if arrived.len() < FEWEST {
        return 0.0;
    }
    let mut sorted: Vec<f32> = arrived.iter().copied().collect();
    let place = sorted.len() / ALONE;
    *sorted.select_nth_unstable_by(place, f32::total_cmp).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::{Live, apart};
    use std::f32::consts::TAU;

    fn wave(midi: f32, i: usize) -> f32 {
        let turn = TAU * 440.0 * ((midi - 69.0) / 12.0).exp2() * i as f32 / RATE as f32;
        (1..5).map(|h| (turn * h as f32).sin() / h as f32).sum()
    }

    /// Ten seconds of a band: a note each half a second, and each one goes away.
    fn band() -> Vec<f32> {
        let note = |i: usize| [48.0, 55.0, 52.0, 57.0][i / 8000 % 4];
        let loud = |i: usize| (-((i % 8000) as f32) / 3000.0).exp() * 0.2;
        (0..160_000).map(|i| wave(note(i), i) * loud(i)).collect()
    }

    /// Somebody who sings an A and breathes, each second.
    fn singer(loud: f32) -> Vec<f32> {
        let open = |i: usize| if i % 16_000 < 10_000 { loud } else { 0.0 };
        (0..160_000).map(|i| wave(57.5, i) * open(i)).collect()
    }

    /// What is told when `sound` gets to the microphone while the band plays.
    fn told(sound: &[f32], gains: [f32; 2]) -> Vec<Reading> {
        let (mut live, mut leak, mut tones) = (Live::default(), Leak::default(), Tones::default());
        let band = band();
        for start in (0..band.len()).step_by(STEP) {
            let music = tones.bands(&band[start..]);
            let ms = (start + PIECE / 2) as i64 / 16;
            leak.plays(Playing {
                ms,
                voice: [0.0; BANDS],
                music,
            });
        }
        let mut told = Vec::new();
        for (i, piece) in sound.chunks(160).enumerate() {
            let piece: Vec<[f32; 1]> = piece.iter().map(|s| [*s]).collect();
            live.push(&piece, |reading, bands, ago| {
                let ms = ((i + 1) * 160 - ago) as i64 / 16;
                told.push(leak.without(reading, bands, ms, gains));
            });
        }
        told
    }

    fn notes(told: &[Reading]) -> usize {
        told.iter().filter(|reading| reading.note.is_some()).count()
    }

    #[test]
    fn the_music_of_the_speakers_is_not_a_voice() {
        // It arrives a little later, and from the wall again.
        for quieter in [3.0, 10.0, 30.0] {
            let band = band();
            let at = |i: usize, late: usize| i.checked_sub(late).map_or(0.0, |i| band[i]);
            let room = |i| (at(i, 500) + 0.4 * at(i, 1100)) / quieter;
            let room: Vec<f32> = (0..band.len()).map(room).collect();
            let told = told(&room, [0.0, 1.0]);
            // At the start there is nothing to compare with.
            let after = &told[FEWEST + 5..];
            assert!(notes(after) * 15 < after.len(), "{}", notes(after));
        }
    }

    #[test]
    fn a_voice_is_heard_with_the_speakers_and_without() {
        for leak in [0.0, 0.2] {
            let both = singer(0.15);
            let both: Vec<f32> = both.iter().zip(band()).map(|(s, b)| s + b * leak).collect();
            let told = told(&both, [0.0, 1.0]);
            let right = told.iter().filter(|reading| {
                let note = reading.note.filter(|note| apart(*note, 57.5) < 0.5);
                note.is_some() && reading.level > 0.6
            });
            // Five of each eight moments it sings.
            let share = right.count() as f32 / told.len() as f32;
            assert!(share > 0.55, "with {leak}: {share}");
        }
    }

    #[test]
    fn with_the_song_in_silence_all_is_a_voice() {
        let told = told(&singer(0.1), [0.0, 0.0]);
        assert!(notes(&told) as f32 > 0.6 * told.len() as f32);
    }
}
