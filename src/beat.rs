//! The beat of a song, for the body of who sings to follow, and how loud the music is at each
//! moment, for when the beat is not clear.
//!
//! Something starts to sound at each beat. So first comes how much starts at each moment, then
//! which wait repeats the most, and at last the row of moments that keeps that wait and falls
//! where the most starts (Ellis, 2007).

use crate::fft::Fft;
use crate::pitch::RATE;

/// Samples between two moments: 10 ms.
const STEP: usize = 160;
/// The samples whose tones are looked at.
const PIECE: usize = 512;
/// Groups of tones that the ear tells apart, more or less.
const BANDS: usize = 20;
/// The waits that can be a beat, in moments: from 200 to 60 in a minute.
const FASTEST: usize = 30;
const SLOWEST: usize = 100;
/// The usual wait, and how many octaves around it are as usual.
const USUAL: f32 = 52.0;
const SPREAD: f32 = 0.8;
/// How much an uneven beat costs.
const EVEN: f32 = 100.0;
/// How much of what starts has to come back after the wait for the beat to be clear, from 0 to 1.
const CLEAR: f32 = 0.12;
/// A song has at least this many beats.
const FEWEST: usize = 8;

#[derive(Debug, PartialEq)]
pub struct Beat {
    pub bpm: f32,
    /// When each one is, in milliseconds.
    pub beats: Vec<u32>,
}

/// The beat of a sound of a single channel at `RATE`. Nothing if it is not clear.
pub fn beat(sound: &[f32]) -> Option<Beat> {
    let starts = starts(sound);
    let (wait, clarity) = wait(&starts)?;
    if clarity < CLEAR {
        return None;
    }
    let beats = follow(&starts, wait);
    if beats.len() < FEWEST {
        return None;
    }
    let ms = |moment: usize| u32::try_from(moment * 10).unwrap_or(u32::MAX);
    Some(Beat {
        bpm: (6000.0 / wait * 10.0).round() / 10.0,
        beats: beats.into_iter().map(ms).collect(),
    })
}

/// How loud the sound is ten times in a second, against its loud parts.
pub fn loudness(sound: &[f32]) -> Vec<f32> {
    let power = |piece: &[f32]| piece.iter().map(|s| s * s).sum::<f32>() / piece.len() as f32;
    let tenths = sound.chunks(RATE as usize / 10);
    let loudness: Vec<f32> = tenths.map(|piece| power(piece).sqrt()).collect();
    let mut sorted = loudness.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let loud = sorted.get(sorted.len() * 95 / 100).copied();
    // What is always this quiet is silence.
    let loud = loud.unwrap_or(0.0).max(1e-3);
    let share = |l: f32| ((l / loud).min(1.0) * 100.0).round() / 100.0;
    loudness.into_iter().map(share).collect()
}

/// How much starts to sound at each moment, against what is usual around it.
fn starts(sound: &[f32]) -> Vec<f32> {
    let mut fft = Fft::new(PIECE);
    let mut before = [0.0; BANDS];
    // The middle of the first piece is the first moment.
    let mut padded = vec![0.0; PIECE / 2];
    padded.extend_from_slice(sound);
    let mut starts: Vec<f32> = (0..sound.len().div_ceil(STEP))
        .map(|i| {
            let mut bands = [0.0; BANDS];
            let piece = padded.get(i * STEP..).unwrap_or_default();
            for (tone, loud) in fft.loudness(piece).enumerate().skip(1) {
                if let Some(band) = bands.get_mut(band(tone)) {
                    *band += loud;
                }
            }
            let mut more = 0.0;
            for (band, before) in bands.iter().zip(&mut before) {
                let loud = (1.0 + band).ln();
                more += (loud - *before).max(0.0);
                *before = loud;
            }
            more
        })
        .collect();
    // The first one is all that sounds.
    if let Some(first) = starts.first_mut() {
        *first = 0.0;
    }
    against_usual(&starts)
}

/// Every tone of the transform falls in a band, wider as they are higher.
fn band(tone: usize) -> usize {
    let octaves = (tone as f32).log2() / (PIECE as f32 / 2.0).log2();
    ((octaves * BANDS as f32) as usize).min(BANDS - 1)
}

fn against_usual(starts: &[f32]) -> Vec<f32> {
    const AROUND: usize = 50;
    let mut sums = vec![0.0_f64];
    sums.extend(starts.iter().scan(0.0, |sum, start| {
        *sum += f64::from(*start);
        Some(*sum)
    }));
    let sum = |place: usize| sums.get(place).copied().unwrap_or(0.0);
    let more: Vec<f32> = starts
        .iter()
        .enumerate()
        .map(|(i, start)| {
            let (from, to) = (i.saturating_sub(AROUND), (i + AROUND).min(starts.len()));
            let usual = (sum(to) - sum(from)) / (to - from).max(1) as f64;
            (start - usual as f32).max(0.0)
        })
        .collect();
    let power = more.iter().map(|m| m * m).sum::<f32>() / more.len().max(1) as f32;
    let size = power.sqrt().max(1e-6);
    more.into_iter().map(|m| m / size).collect()
}

/// The wait that repeats the most, in moments, and how much it does, from 0 to 1.
fn wait(starts: &[f32]) -> Option<(f32, f32)> {
    let mean = starts.iter().sum::<f32>() / starts.len().max(1) as f32;
    let even: Vec<f32> = starts.iter().map(|start| start - mean).collect();
    let again = |wait: usize| {
        let later = even.get(wait..).unwrap_or_default();
        even.iter().zip(later).map(|(a, b)| a * b).sum::<f32>()
    };
    let whole = again(0);
    if whole <= 0.0 {
        return None;
    }
    let shares: Vec<f32> = (0..=2 * SLOWEST + 1).map(|w| again(w) / whole).collect();
    let share = |wait: usize| shares.get(wait).copied().unwrap_or(0.0);
    let likely = |wait: usize| {
        let octaves = (wait as f32 / USUAL).log2() / SPREAD;
        // A beat also repeats after two waits.
        let twice = (2 * wait - 1..=2 * wait + 1).map(share).fold(0.0, f32::max);
        (share(wait) + 0.5 * twice) * (-0.5 * octaves * octaves).exp()
    };
    let best = (FASTEST..=SLOWEST).max_by(|a, b| likely(*a).total_cmp(&likely(*b)))?;
    let (before, top, after) = (share(best - 1), share(best), share(best + 1));
    let bend = before - 2.0 * top + after;
    let aside = if bend < 0.0 {
        (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some((best as f32 + aside, top))
}

/// The moments that keep the wait and fall where the most starts.
fn follow(starts: &[f32], wait: f32) -> Vec<usize> {
    let (nearest, farthest) = ((wait / 2.0) as usize, (wait * 2.0) as usize);
    let cost = |gap: usize| {
        let uneven = (gap as f32 / wait).ln();
        EVEN * uneven * uneven
    };
    let costs: Vec<f32> = (0..=farthest).map(|gap| cost(gap.max(1))).collect();
    // The best row that ends at each moment, and its beat before.
    let mut rows: Vec<(f32, Option<usize>)> = Vec::with_capacity(starts.len());
    for (i, start) in starts.iter().enumerate() {
        let before = (nearest..=farthest).filter_map(|gap| {
            let place = i.checked_sub(gap)?;
            Some((rows.get(place)?.0 - costs.get(gap)?, place))
        });
        let best = before.max_by(|a, b| a.0.total_cmp(&b.0));
        rows.push(match best {
            Some((row, place)) if row > 0.0 => (row + start, Some(place)),
            _ => (*start, None),
        });
    }
    let last = rows.len().saturating_sub(farthest);
    let ends = rows.iter().enumerate().skip(last);
    let mut place = ends
        .max_by(|a, b| a.1.0.total_cmp(&b.1.0))
        .map(|(place, _)| place);
    let mut beats = Vec::new();
    while let Some(beat) = place {
        beats.push(beat);
        place = rows.get(beat).and_then(|(_, before)| *before);
    }
    beats.reverse();
    beats
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn noise(count: usize) -> Vec<f32> {
        let mut seed = 7_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 32_768.0 - 1.0
        };
        (0..count).map(|_| next()).collect()
    }

    /// Hits every `gap` seconds over a chord that doesn't move.
    fn drums(bpm: f32, first: f32, seconds: f32) -> Vec<f32> {
        let noise = noise((seconds * RATE as f32) as usize);
        let hit = |(i, noise): (usize, &f32)| {
            let time = i as f32 / RATE as f32;
            let since = (time - first).rem_euclid(60.0 / bpm);
            let chord = (TAU * 220.0 * time).sin() + (TAU * 330.0 * time).sin();
            let hit = if time < first {
                0.0
            } else {
                (-since * 40.0).exp()
            };
            0.05 * chord + 0.4 * noise * hit
        };
        noise.iter().enumerate().map(hit).collect()
    }

    #[test]
    fn finds_the_beat_of_the_drums() {
        for bpm in [70.0, 96.0, 121.5, 150.0] {
            let found = beat(&drums(bpm, 0.3, 20.0)).unwrap();
            assert!((found.bpm - bpm).abs() < 1.0, "{bpm}: {}", found.bpm);
            let gap = 60_000.0 / bpm;
            let wanted = (19_700.0 / gap) as usize;
            assert!(found.beats.len().abs_diff(wanted) <= 2);
            for beat in &found.beats {
                let late = (*beat as f32 - 300.0).rem_euclid(gap);
                let late = late.min(gap - late);
                assert!(late < 25.0, "{bpm}: {beat} is {late} ms away");
            }
        }
    }

    #[test]
    fn a_song_without_a_clear_beat_follows_its_volume() {
        let mut chord: Vec<f32> = (0..RATE as usize * 20)
            .map(|i| {
                let time = i as f32 / RATE as f32;
                (TAU * 220.0 * time).sin() * (0.1 + time / 40.0)
            })
            .collect();
        assert_eq!(beat(&chord), None);
        let loudness = loudness(&chord);
        assert_eq!(loudness.len(), 200);
        assert!(loudness[10] < 0.4 && loudness[199] == 1.0);
        assert!(loudness.windows(2).all(|pair| pair[0] <= pair[1]));

        chord.truncate(1000);
        assert_eq!(beat(&chord), None);
        assert_eq!(beat(&noise(RATE as usize * 20)), None);
        assert_eq!(beat(&[0.0; 16_000 * 20]), None);
        assert_eq!(beat(&[]), None);
        assert_eq!(super::loudness(&[0.0; 3200]), [0.0, 0.0]);
        assert!(super::loudness(&[]).is_empty());
    }
}
