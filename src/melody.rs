//! What the voice of a song sings at each moment, and how sure it is.
//!
//! A single moment can be misread: a wave also looks like itself after two turns, or three. So
//! each moment gives all the waves that it could have, and what is chosen is the whole row of
//! notes that explains them with the least effort: a voice stays where it is, or goes a short
//! way. The octave is left out of that, since it does not matter for who sings.

use std::cmp::Ordering;

use crate::pitch::{COMPARED, RATE, WINDOW, Yin, note};

/// Milliseconds between two moments.
pub const STEP: usize = 10;
const SAMPLES: usize = RATE as usize * STEP / 1000;

/// The waves that a moment keeps, and how different from itself one of them can be.
const KEPT: usize = 6;
const HOPELESS: f32 = 0.8;
/// The notes of an octave that are told apart, four for each semitone.
const NOTES: usize = 48;
const FINE: f32 = NOTES as f32 / 12.0;
/// What a moment costs if it has no note. A wave has to be better than this.
const NO_NOTE: f32 = 0.55;
/// What a longer wave costs, for each octave, against the shortest that is about as good.
const LONGER: f32 = 0.12;
const AS_GOOD: f32 = 0.1;
/// What it costs to be aside of the note, for each quarter of a semitone.
const ASIDE: f32 = 0.05;
/// What it costs to move, for each semitone, and at most.
const MOVE: f32 = 1.0;
const JUMP: f32 = 3.0;
/// How much quieter than the loud parts a voice can be, in decibels.
const QUIETER: f32 = 26.0;
/// The moments without a note that are only a consonant: the voice stays where it was.
const HELD: usize = 30;

/// A moment of the voice.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sung {
    /// In semitones, with its octave if it is known. Nothing where the voice rests.
    pub pitch: Option<f32>,
    /// From 0, there is no note here, to 1.
    pub sure: f32,
}

/// A wave that a moment could have: its note, how long it is, and how different from itself.
type Wave = (f32, f32, f32);

/// The melody of a voice of a single channel at `RATE`, one moment for each `STEP`.
pub fn melody(sound: &[f32]) -> Vec<Sung> {
    let moments = listen(sound);
    let costs: Vec<_> = moments.iter().map(|waves| costs(waves)).collect();
    let mut row = cheapest(&costs).into_iter();
    let (mut octave, mut without) = (None, HELD);
    moments
        .iter()
        .map(|waves| {
            let place = row.next()? as f32 / FINE;
            let sure = best(waves).map_or(0.0, |difference| 1.0 - difference);
            if sure > 0.0 {
                without = 0;
            } else {
                without += 1;
                if without > HELD {
                    return None;
                }
            }
            let near = named(waves, place);
            octave = near.map(|note| note - place).or(octave);
            let pitch = near.unwrap_or(place + octave.unwrap_or(60.0));
            let pitch = Some(pitch);
            Some(Sung { pitch, sure })
        })
        .map(Option::unwrap_or_default)
        .collect()
}

/// The wave that made a moment be this note: it says the octave, and it is more exact. A wave of
/// two turns looks as good as one, and is an octave lower, so it is the shortest.
fn named(waves: &[Wave], place: f32) -> Option<f32> {
    let good = best(waves)? + AS_GOOD;
    let near = waves.iter().filter(|(note, _, _)| {
        let aside = (note - place).rem_euclid(12.0);
        aside.min(12.0 - aside) < 0.5
    });
    let rank = |wave: &&Wave| (wave.2 >= good, wave.1);
    near.min_by(|a, b| rank(a).partial_cmp(&rank(b)).unwrap_or(Ordering::Equal))
        .map(|(note, _, _)| *note)
}

/// The waves of each moment, the best first. None where it is too quiet or nothing is clear.
fn listen(sound: &[f32]) -> Vec<Vec<Wave>> {
    // The first reading is of the first moment, so half of it is before the song.
    let mut padded = vec![0.0; COMPARED / 2];
    padded.extend_from_slice(sound);
    padded.resize(padded.len() + WINDOW, 0.0);
    let mut yin = Yin::default();
    let mut moments: Vec<(f32, Vec<Wave>)> = (0..sound.len().div_ceil(SAMPLES))
        .map(|i| {
            let loudness = yin.listen(padded.get(i * SAMPLES..).unwrap_or_default());
            let valleys = yin.valleys().filter(|(_, d)| *d < HOPELESS);
            let mut waves: Vec<Wave> = valleys.map(|(wave, d)| (note(wave), wave, d)).collect();
            waves.sort_by(|a, b| a.2.total_cmp(&b.2));
            waves.truncate(KEPT);
            (loudness, waves)
        })
        .collect();
    let mut loud: Vec<f32> = moments.iter().map(|(loudness, _)| *loudness).collect();
    loud.sort_unstable_by(f32::total_cmp);
    let loud = loud.get(loud.len() * 9 / 10).copied().unwrap_or(0.0);
    let quiet = loud * 10_f32.powf(-QUIETER / 20.0);
    for (loudness, waves) in &mut moments {
        if *loudness <= quiet || best(waves).is_none() {
            waves.clear();
        }
    }
    moments.into_iter().map(|(_, waves)| waves).collect()
}

/// How different from itself the best wave is, if it is good enough to be a note.
fn best(waves: &[Wave]) -> Option<f32> {
    let best = waves.first().map(|(_, _, difference)| *difference);
    best.filter(|difference| *difference < NO_NOTE)
}

/// What each note of the octave costs at a moment.
fn costs(waves: &[Wave]) -> [f32; NOTES] {
    let mut costs = [NO_NOTE; NOTES];
    let Some(best) = best(waves) else {
        return costs;
    };
    let good = waves.iter().filter(|(_, _, d)| *d < best + AS_GOOD);
    let first = good.map(|(_, wave, _)| *wave).fold(f32::MAX, f32::min);
    for (note, wave, difference) in waves.iter().filter(|(_, _, d)| *d <= NO_NOTE) {
        let cost = difference + LONGER * (wave / first).log2().abs();
        let place = note.rem_euclid(12.0) * FINE;
        for near in -1..=2 {
            let near = place.floor() + near as f32;
            let slot = costs.get_mut(near.rem_euclid(NOTES as f32) as usize);
            if let Some(slot) = slot {
                *slot = slot.min(cost + ASIDE * (near - place).abs());
            }
        }
    }
    costs
}

/// The row of notes that costs the least, counting what it costs to move from one to the next
/// (Viterbi).
fn cheapest(costs: &[[f32; NOTES]]) -> Vec<u8> {
    const REACH: usize = (JUMP / MOVE * FINE) as usize;
    let mut sums = [0.0_f32; NOTES];
    // For each moment and note, the one before.
    let mut before: Vec<[u8; NOTES]> = Vec::with_capacity(costs.len());
    for costs in costs {
        let (jump, cheapest) = lowest(&sums);
        let mut next = [0.0; NOTES];
        let mut from = [0; NOTES];
        for (i, ((next, from), cost)) in next.iter_mut().zip(&mut from).zip(costs).enumerate() {
            let mut best = (cheapest + JUMP, jump);
            for step in 0..=2 * REACH {
                let place = (i + NOTES + step - REACH) % NOTES;
                let away = step.abs_diff(REACH) as f32 / FINE * MOVE;
                let sum = sums.get(place).copied().unwrap_or(f32::MAX) + away;
                if sum < best.0 {
                    best = (sum, place);
                }
            }
            *next = best.0 + cost;
            *from = u8::try_from(best.1).unwrap_or(0);
        }
        // Only the differences matter, and this way they never grow.
        let (_, cheapest) = lowest(&next);
        sums = next.map(|sum| sum - cheapest);
        before.push(from);
    }
    let mut place = u8::try_from(lowest(&sums).0).unwrap_or(0);
    let mut row: Vec<u8> = before
        .iter()
        .rev()
        .map(|from| {
            let now = place;
            place = from.get(usize::from(now)).copied().unwrap_or(0);
            now
        })
        .collect();
    row.reverse();
    row
}

fn lowest(sums: &[f32; NOTES]) -> (usize, f32) {
    let sums = sums.iter().copied().enumerate();
    sums.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::apart;
    use std::f32::consts::TAU;

    /// A voice that sings these notes, half a second each. Zero is a silence.
    fn voice(notes: &[f32]) -> Vec<f32> {
        let mut turn = 0.0_f32;
        let mut sound = Vec::new();
        for midi in notes {
            for _ in 0..RATE / 2 {
                turn = (turn + 440.0 * ((midi - 69.0) / 12.0).exp2() / RATE as f32).fract();
                let harmonics = (1..6).map(|h| (TAU * turn * h as f32).sin() / h as f32);
                let loud = if *midi > 0.0 { 0.2 } else { 0.0 };
                sound.push(harmonics.sum::<f32>() * loud);
            }
        }
        sound
    }

    #[test]
    fn follows_a_voice_with_its_octave() {
        let notes = [57.0, 59.0, 48.0, 76.5, 57.0];
        let melody = melody(&voice(&notes));
        assert_eq!(melody.len(), 250);
        for (i, note) in notes.iter().enumerate() {
            for sung in &melody[i * 50 + 5..i * 50 + 45] {
                let pitch = sung.pitch.unwrap();
                assert!((pitch - note).abs() < 0.2, "{note}: {pitch}");
                assert!(sung.sure > 0.9);
            }
        }
    }

    #[test]
    fn a_consonant_is_held_and_a_silence_is_not() {
        let mut sound = voice(&[60.0, 60.0]);
        sound[RATE as usize / 2..][..RATE as usize / 5].fill(0.0);
        let held = melody(&sound);
        assert!(held.iter().all(|sung| sung.pitch.is_some()));
        assert_eq!(held[60].sure, 0.0);
        assert!(apart(held[60].pitch.unwrap(), 60.0) < 0.3);

        let silence = melody(&voice(&[60.0, 0.0, 0.0, 62.0]));
        assert!(silence[90..145].iter().all(|sung| sung.pitch.is_none()));
        assert!(silence[160..195].iter().all(|sung| sung.pitch.is_some()));
    }

    #[test]
    fn a_misread_moment_does_not_win() {
        let mut sound = voice(&[60.0, 60.0]);
        // For a moment, another voice is louder.
        let other = voice(&[65.5]);
        for (slot, other) in sound[8000..8400].iter_mut().zip(&other) {
            *slot = 0.5 * *slot + other;
        }
        for sung in &melody(&sound)[5..95] {
            assert!(apart(sung.pitch.unwrap(), 60.0) < 1.0, "{sung:?}");
        }
    }

    #[test]
    fn nobody_sings_in_silence_nor_in_noise() {
        assert!(melody(&[]).is_empty());
        assert!(melody(&[0.0; 16_000]).iter().all(|s| *s == Sung::default()));
        let mut seed = 5_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 16) as f32 / 32_768.0 - 1.0) * 0.3
        };
        let noise: Vec<f32> = (0..16_000).map(|_| next()).collect();
        assert!(melody(&noise).iter().all(|sung| sung.sure < 0.5));
    }
}
