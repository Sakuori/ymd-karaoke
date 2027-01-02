//! Which note a voice sings at a moment. `melody` uses it for a whole song, and `Live` is for a
//! microphone, that can't know what comes later.
//!
//! It is YIN (de Cheveigné and Kawahara, 2002): a sound with a note looks like itself a little
//! later, and that little is the length of its wave.

use std::collections::VecDeque;

use crate::bands::{Bands, Tones};
use crate::noise::Found;
use crate::noise::learned::Curve;
use crate::noise::notes::Notes;
use crate::noise::sane;

/// The samples in a second that it wants, of a single channel.
pub const RATE: u32 = 16_000;
/// Samples between two readings of a microphone, and how many of them go in each answer: about
/// 30 answers in a second.
const LIVE_STEP: usize = 178;
const TOGETHER: usize = 3;

/// The samples that are compared with those that come later.
pub const COMPARED: usize = 1024;
/// The shortest and the longest wave, in samples: 1140 Hz and 70 Hz.
pub const SHORTEST: usize = 14;
pub const LONGEST: usize = 230;
/// The samples of a reading.
pub const WINDOW: usize = COMPARED + LONGEST + 1;
/// How different a wave can be from itself, from 0 to 1. The first wave under `CLEAR` is taken,
/// so its multiples don't win, and if there is none, the best one under `DOUBTFUL`.
const CLEAR: f32 = 0.2;
const DOUBTFUL: f32 = 0.5;
/// Under this it is silence.
const QUIET: f32 = 5e-4;

/// A moment of a voice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// In semitones, with 69 for the A of 440 Hz. Nothing if there is no clear note.
    pub note: Option<f32>,
    /// From 0, silence, to 1.
    pub level: f32,
}

/// The note that is nearest to all the others, whatever their octaves.
fn middle(notes: &[f32]) -> Option<f32> {
    let far = |note: f32| notes.iter().map(|other| apart(note, *other)).sum::<f32>();
    let nearest = notes.iter().map(|note| (*note, far(*note)));
    nearest.min_by(|a, b| a.1.total_cmp(&b.1)).map(|n| n.0)
}

/// How many semitones there are between two notes if the octave doesn't matter: 6 at most.
pub fn apart(a: f32, b: f32) -> f32 {
    let apart = (a - b).rem_euclid(12.0);
    apart.min(12.0 - apart)
}

/// What a microphone hears at a moment.
pub struct Answer<'a> {
    pub reading: Reading,
    /// How loud the tones are, with the noise.
    pub bands: &'a Bands,
    /// How loud the noise is, as far as it is known.
    pub noise: &'a Bands,
    /// Only if the noise is taken out.
    pub found: Option<Found>,
}

/// The notes of a microphone, as they come.
#[derive(Default)]
pub struct Live {
    yin: Yin,
    waiting: VecDeque<f32>,
    /// The last readings, which go in the same answer, and the tones of the middle one.
    last: Vec<Reading>,
    tones: Tones,
    bands: Bands,
    still: Bands,
    /// What takes the noise out, if it was asked, and what it found in the last readings.
    noise: Option<Notes>,
    found: Found,
}

impl Live {
    /// Takes the noise of the room out. It goes on from a curve, if there is one.
    pub fn clean(curve: Curve) -> Self {
        Self {
            noise: Some(Notes::new(curve)),
            ..Self::default()
        }
    }

    /// Forgets all that was heard. What is left is the curve of the noise, if it is taken out.
    pub fn curve(self) -> Option<Curve> {
        self.noise.map(Notes::curve)
    }

    /// Takes the next samples. Each answer comes with how many samples ago it was, counted from
    /// the last one.
    pub fn push(&mut self, sound: &[[f32; 1]], mut answer: impl FnMut(Answer<'_>, usize)) {
        let sound = sound.as_flattened().iter().copied();
        if self.noise.is_some() {
            self.waiting.extend(sound.map(sane));
        } else {
            self.waiting.extend(sound);
        }
        while self.waiting.len() >= WINDOW {
            let window = self.waiting.make_contiguous();
            if self.last.len() == TOGETHER / 2 {
                self.bands = self.tones.bands(window);
            }
            let middle = self.last.len() == TOGETHER / 2;
            let mut reading = self.yin.read(window);
            if let Some(noise) = &mut self.noise {
                let found;
                (reading, found) = noise.read(window, reading, self.yin.unlike());
                self.found.note |= found.note;
                self.found.voice |= found.voice;
                if middle {
                    self.still = noise.bands();
                }
            }
            self.last.push(reading);
            if self.last.len() == TOGETHER {
                // The middle of the middle one.
                let ago = self.waiting.len() - COMPARED / 2 + (TOGETHER / 2) * LIVE_STEP;
                let found = std::mem::take(&mut self.found);
                let heard = Answer {
                    reading: together(&self.last),
                    bands: &self.bands,
                    noise: &self.still,
                    found: self.noise.is_some().then_some(found),
                };
                answer(heard, ago);
                self.last.clear();
            }
            self.waiting.drain(..LIVE_STEP);
        }
    }
}

/// Most of the readings have to have a note.
fn together(readings: &[Reading]) -> Reading {
    let notes: Vec<f32> = readings.iter().filter_map(|r| r.note).collect();
    let most = notes.len() * 2 > readings.len();
    let level = readings.iter().map(|r| r.level).fold(0.0, f32::max);
    Reading {
        note: most.then(|| middle(&notes)).flatten(),
        level,
    }
}

/// How different a sound is from itself after each wait.
pub struct Yin {
    /// Against the shorter waits: from 0, the same, up. The first one is not used.
    differences: [f32; LONGEST + 2],
}

impl Default for Yin {
    fn default() -> Self {
        Self {
            differences: [1.0; LONGEST + 2],
        }
    }
}

impl Yin {
    /// The loudness of the start of a sound. The rest is only found out if there is some.
    pub fn listen(&mut self, sound: &[f32]) -> f32 {
        let base = sound.get(..COMPARED).unwrap_or_default();
        let loudness = (sum(base) / COMPARED as f32).sqrt();
        if loudness < QUIET {
            self.differences.fill(1.0);
            return loudness;
        }
        let mut total = 0.0;
        for (wait, slot) in self.differences.iter_mut().enumerate().skip(1) {
            let later = sound.get(wait..wait + COMPARED).unwrap_or_default();
            let difference = difference(base, later);
            total += difference;
            *slot = if total > 0.0 {
                difference * wait as f32 / total
            } else {
                1.0
            };
        }
        loudness
    }

    fn at(&self, wait: usize) -> f32 {
        self.differences.get(wait).copied().unwrap_or(1.0)
    }

    /// The waits after which it looks the most like itself for a while: how long each one is, and
    /// how different it still is.
    pub fn valleys(&self) -> impl Iterator<Item = (f32, f32)> {
        let bottom = |wait: &usize| {
            self.at(*wait) < self.at(wait - 1) && self.at(*wait) <= self.at(wait + 1)
        };
        (SHORTEST..=LONGEST)
            .filter(bottom)
            .map(|wait| self.bottom(wait))
    }

    /// The bottom of a valley is between samples: that of the parabola through three of them.
    fn bottom(&self, wait: usize) -> (f32, f32) {
        let (before, bottom, after) = (self.at(wait - 1), self.at(wait), self.at(wait + 1));
        let bend = before - 2.0 * bottom + after;
        let aside = if bend > 0.0 {
            0.5 * (before - after) / bend
        } else {
            0.0
        };
        (
            wait as f32 + aside,
            bottom - 0.25 * (before - after) * aside,
        )
    }

    /// The length of the wave, in samples, with nothing else to go by.
    fn wave(&self) -> Option<f32> {
        let first = (SHORTEST..LONGEST).find(|wait| self.at(*wait) < CLEAR);
        if let Some(first) = first {
            // Down to where it rises again.
            let wait = (first..LONGEST).find(|wait| self.at(wait + 1) > self.at(*wait));
            return wait.map(|wait| self.bottom(wait).0);
        }
        self.valleys()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, difference)| *difference < DOUBTFUL)
            .map(|(wave, _)| wave)
    }

    /// How unlike itself the sound is at its best, from 0 to 1.
    pub fn unlike(&self) -> f32 {
        self.valleys().map(|(_, unlike)| unlike).fold(1.0, f32::min)
    }

    /// Reads the start of a sound.
    pub fn read(&mut self, sound: &[f32]) -> Reading {
        let level = level(self.listen(sound));
        Reading {
            note: self.wave().map(note),
            level,
        }
    }
}

/// The note of a wave of so many samples.
pub fn note(wave: f32) -> f32 {
    69.0 + 12.0 * (RATE as f32 / wave / 440.0).log2()
}

/// From 60 decibels under the loudest to the loudest.
pub fn level(loudness: f32) -> f32 {
    (1.0 + loudness.max(1e-9).log10() / 3.0).clamp(0.0, 1.0)
}

/// Adds eight at a time, which is what lets the processor do them together.
fn sum(sound: &[f32]) -> f32 {
    let mut sums = [0.0; 8];
    for piece in sound.as_chunks::<8>().0 {
        for (sum, sample) in sums.iter_mut().zip(piece) {
            *sum += sample * sample;
        }
    }
    sums.iter().sum()
}

fn difference(a: &[f32], b: &[f32]) -> f32 {
    let ((a, _), (b, _)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let mut sums = [0.0; 8];
    for (a, b) in a.iter().zip(b) {
        for ((sum, a), b) in sums.iter_mut().zip(a).zip(b) {
            let apart = a - b;
            *sum += apart * apart;
        }
    }
    sums.iter().sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const SILENCE: Reading = Reading {
        note: None,
        level: 0.0,
    };

    /// Something like a voice: a wave with its harmonics.
    fn voice(hz: f32, seconds: f32, loud: f32) -> Vec<f32> {
        let sample = |i: usize| {
            let turn = TAU * hz * i as f32 / RATE as f32;
            let harmonics = (1..6).map(|h| (turn * h as f32).sin() / h as f32);
            harmonics.sum::<f32>() * loud
        };
        (0..(RATE as f32 * seconds) as usize).map(sample).collect()
    }

    #[test]
    fn finds_the_note_of_a_voice() {
        for midi in [40.0, 45.3, 57.0, 60.5, 69.0, 76.9, 84.0] {
            let hz = 440.0 * ((midi - 69.0) / 12.0_f32).exp2();
            let reading = Yin::default().read(&voice(hz, 0.1, 0.2));
            let note = reading.note.unwrap();
            assert!((note - midi).abs() < 0.1, "{midi}: {note}");
        }
    }

    #[test]
    fn noise_and_silence_have_no_note() {
        let mut seed = 1_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 16) as f32 / 32_768.0 - 1.0) * 0.3
        };
        let noise: Vec<f32> = (0..WINDOW).map(|_| next()).collect();
        assert_eq!(Yin::default().read(&noise).note, None);
        assert_eq!(Yin::default().read(&[0.0; WINDOW]), SILENCE);
        assert_eq!(Yin::default().read(&[]), SILENCE);
    }

    #[test]
    fn a_microphone_gives_the_same_notes_some_moments_later() {
        let mut sound = vec![0.0; 8000];
        sound.extend(voice(220.0, 1.0, 0.2));
        let mut live = Live::default();
        let mut answers = Vec::new();
        for (i, piece) in sound.chunks(100).enumerate() {
            let piece: Vec<[f32; 1]> = piece.iter().map(|s| [*s]).collect();
            live.push(&piece, |heard, ago| {
                answers.push(((i + 1) * 100 - ago, heard.reading));
                // A twentieth of a second, and what the system takes, are under a tenth.
                assert!(ago < RATE as usize / 15, "{ago}");
            });
        }
        assert!((40..=46).contains(&answers.len()), "{}", answers.len());
        for (place, reading) in answers {
            match place {
                0..7000 => assert_eq!(reading, SILENCE),
                9000..23_000 => {
                    assert!((reading.note.unwrap() - 57.0).abs() < 0.1);
                    assert!((0.6..0.9).contains(&reading.level), "{}", reading.level);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn the_octave_does_not_separate_notes() {
        for (a, b, wanted) in [
            (60.0, 60.0, 0.0),
            (60.0, 72.5, 0.5),
            (48.0, 71.0, 1.0),
            (60.0, 66.0, 6.0),
            (61.0, 40.0, 3.0),
        ] {
            assert_eq!(apart(a, b), wanted);
            assert_eq!(apart(b, a), wanted);
        }
    }
}
