//! How well the noise of a room is taken out. It hears somebody sing next to a noise as the program
//! does, with the parts of the program itself, and compares what comes out with the voice alone.
//!
//! `tests/noise.rs` uses it with voices made of arithmetic, and `examples/noise.rs` with real ones.

use std::f32::consts::TAU;

use ymd_karaoke::bands::{PIECE as LOOK, Tones};
use ymd_karaoke::gate::Gate;
use ymd_karaoke::leak::{self, Leak, Playing};
use ymd_karaoke::noise::learned::Curve;
use ymd_karaoke::noise::room::Room;
use ymd_karaoke::pitch::{self, Live, Reading, apart};
use ymd_karaoke::resample::Resampler;
use ymd_karaoke::score::{self, Difficulty, Moment, Score, USUAL, Word};

pub const RATE: usize = 48_000;
/// What goes in each time, 10 ms, and what goes out, as in `share`.
const TICK: usize = RATE / 100;
const LINE: usize = RATE / 10;
const LATE: usize = RATE * 180 / 1000;
/// What is measured at once: 30 ms.
const PIECE: usize = RATE * 30 / 1000;
/// The first seconds are not measured: nothing is known yet.
const FIRST: usize = 5 * RATE / PIECE;

/// Numbers that look like chance, and are always the same.
pub struct Chance(pub u32);

impl Chance {
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

pub fn sine(hertz: f32, i: usize) -> f32 {
    // In 64 bits: after a minute the other ones are not enough.
    let turns = f64::from(hertz) * i as f64 / RATE as f64;
    (TAU * turns.fract() as f32).sin()
}

/// A fan with its motor.
pub fn fan(long: usize, seed: u32) -> Vec<f32> {
    let (mut chance, mut low, mut high) = (Chance(seed), 0.0, 0.0);
    let air = |i| {
        let air = chance.next();
        low += 0.02 * (air - low);
        high += 0.25 * (air - high);
        let motor = 0.02 * sine(100.0, i) + 0.015 * sine(200.0, i) + 0.008 * sine(300.0, i);
        1.6 * low + 0.25 * high + 0.02 * air + motor
    };
    (0..long).map(air).collect()
}

/// A street, that comes and goes.
pub fn street(long: usize, seed: u32) -> Vec<f32> {
    let (mut chance, mut low, mut high) = (Chance(seed), 0.0, 0.0);
    let cars = |i| {
        let air = chance.next();
        low += 0.01 * (air - low);
        high += 0.08 * (air - high);
        (2.0 * low + 0.4 * high) * (0.55 + 0.45 * sine(0.23, i) * sine(0.071, i))
    };
    (0..long).map(cars).collect()
}

/// How much a microphone that turns itself up and down does it at each sample: up to 15 decibels in
/// the silences, in two seconds, and down at once.
pub fn turned(sound: &[f32]) -> Vec<f32> {
    let (mut gain, mut loudest) = (1.0_f32, 0.0_f32);
    let turns = |sample: &f32| {
        loudest = (loudest * 0.999_95).max(sample.abs());
        let wanted = (0.35 / loudest.max(1e-4)).min(5.6);
        let speed = if wanted < gain { 1e-3 } else { 1.0 / 60_000.0 };
        gain += (wanted - gain) * speed;
        gain
    };
    sound.iter().map(turns).collect()
}

pub fn power(sound: &[f32]) -> f32 {
    let sum: f64 = sound.iter().map(|s| f64::from(*s).powi(2)).sum();
    (sum / sound.len().max(1) as f64) as f32
}

pub fn decibels(power: f32) -> f32 {
    10.0 * power.max(1e-12).log10()
}

/// Makes a sound as loud as that, in decibels.
pub fn at(sound: &mut [f32], loud: f32) {
    let gain = 10_f32.powf((loud - decibels(power(sound))) / 20.0);
    sound.iter_mut().for_each(|sample| *sample *= gain);
}

pub fn mix(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}

fn slow(sound: &[f32]) -> Vec<f32> {
    let mut resampler = Resampler::<1>::new(RATE as u32, pitch::RATE);
    let mut slow = Vec::new();
    resampler.push(sound.as_chunks().0, &mut slow);
    slow.into_flattened()
}

/// What the program takes from a microphone.
pub struct Told {
    /// The notes for the points, each with its place.
    pub readings: Vec<(i64, Reading)>,
    /// What the others hear.
    pub sound: Vec<f32>,
}

/// The song that plays: the original voice, the music, and how loud each one is.
pub type Song<'a> = (&'a [f32], &'a [f32], [f32; 2]);

/// Hears a sound with the song in the speakers, if there is one. `clean` takes the noise out.
pub fn hear(sound: &[f32], song: Option<Song<'_>>, clean: bool) -> Told {
    let mut leak = Leak::new(clean);
    let gains = song.map_or([0.0; 2], |(_, _, gains)| gains);
    if let Some((voice, music, _)) = song {
        let (voice, music, mut tones) = (slow(voice), slow(music), Tones::default());
        for start in (0..music.len()).step_by(leak::STEP) {
            leak.plays(Playing {
                ms: (start + LOOK / 2) as i64 * 1000 / i64::from(pitch::RATE),
                voice: tones.bands(&voice[start..]),
                music: tones.bands(&music[start..]),
            });
        }
    }
    let mut live = if clean {
        Live::clean(Curve::default())
    } else {
        Live::default()
    };
    let mut resampler = Resampler::new(RATE as u32, pitch::RATE);
    let (mut gate, mut room, mut slow) = (Gate::default(), Room::default(), Vec::new());
    let (mut readings, mut out, mut heard) = (Vec::new(), Vec::new(), 0);
    for piece in sound.chunks(TICK) {
        slow.clear();
        resampler.push(piece.as_chunks().0, &mut slow);
        heard += piece.len();
        let end = heard - resampler.behind();
        live.push(&slow, |answer, ago| {
            let place = end as i64 - ago as i64 * 3;
            let left = leak.without(&answer, place / 48, gains);
            readings.push((place, left));
            match answer.found {
                Some(found) => {
                    room.reads(place, found.note);
                    if found.voice && leak.knows() && left.level > 0.0 {
                        gate.sings(place);
                    } else if left.level <= 0.0 {
                        gate.rests(place);
                    }
                }
                None => gate.hears(place, left, leak.knows()),
            }
        });
        while heard >= out.len() + LINE + LATE {
            let waits = sound[out.len()..heard].as_chunks().0;
            let mut line = if clean {
                room.clean(waits, LINE)
            } else {
                waits[..LINE].to_vec()
            };
            gate.pass(out.len() as i64, &mut line);
            out.extend(line.as_flattened());
        }
    }
    Told {
        readings,
        sound: out,
    }
}

/// Somebody who sings, and what is known of it because it is alone.
pub struct Singer {
    pub sound: Vec<f32>,
    readings: Vec<(i64, Reading)>,
    melody: Vec<Moment>,
    phrases: Vec<Vec<Word>>,
    /// The pieces where it sings, those where it has been silent for a while, and the first ones
    /// of each phrase.
    sung: Vec<usize>,
    rests: Vec<usize>,
    starts: Vec<usize>,
}

impl Singer {
    /// It has to be at -20 decibels.
    pub fn new(sound: Vec<f32>) -> Self {
        let readings = hear(&sound, None, false).readings;
        let at = |ms: usize| {
            let place = readings.partition_point(|(place, _)| *place < ms as i64 * 48);
            let reading = readings.get(place).map(|(_, reading)| reading);
            let note = reading.filter(|reading| reading.level > 0.5);
            let pitch = note.and_then(|reading| reading.note);
            let sure = f32::from(u8::from(pitch.is_some()));
            Moment { pitch, sure }
        };
        let words = (0..sound.len() as i64 / 48 / 300).map(|word| Word {
            start: word * 300,
            end: word * 300 + 300,
        });
        let loud = |word: &Word| decibels(power(&sound[word.start as usize * 48..][..14_400]));
        let words: Vec<Word> = words.filter(|word| loud(word) > -32.0).collect();
        let pieces = sound
            .as_chunks::<PIECE>()
            .0
            .iter()
            .map(|piece| decibels(power(piece)));
        let pieces: Vec<f32> = pieces.collect();
        let whole = FIRST..pieces.len() - 10;
        let under = |from: usize, to: usize, loud: f32| pieces[from..to].iter().all(|p| *p < loud);
        let starts = |i: &usize| {
            under(i - 8, *i, -45.0) && pieces[*i] >= -45.0 && !under(i + 1, i + 6, -32.0)
        };
        let sung: Vec<usize> = whole.clone().filter(|i| pieces[*i] > -32.0).collect();
        // Before the first word nothing opens the room, so it says nothing.
        let first = sung.first().copied().unwrap_or(FIRST);
        let rests = (first + 10..whole.end).filter(|i| under(i - 10, i + 11, -50.0));
        Self {
            melody: (0..sound.len() / 480).map(|m| at(m * 10)).collect(),
            phrases: words.chunks(8).map(<[Word]>::to_vec).collect(),
            rests: rests.collect(),
            starts: whole.filter(starts).collect(),
            sung,
            readings,
            sound,
        }
    }

    /// The points of what was heard, in Normal.
    pub fn points(&self, heard: &[(i64, Reading)]) -> f32 {
        let mut score = Score::new(
            &self.phrases,
            self.melody.clone(),
            Difficulty::Normal,
            USUAL,
        );
        for (place, Reading { note, level }) in heard {
            let (ms, note, level) = (place / 48, *note, *level);
            score.hear(score::Heard { ms, note, level });
        }
        score.points() as f32
    }

    /// Measures what was heard of it, and what was heard when it was silent. `voice` is what got
    /// to the microphone of the voice, and `noise` all the rest.
    pub fn measure(&self, told: &Told, silent: &Told, voice: &[f32], noise: &[f32]) -> Measures {
        let mut all = Measures::default();
        all.sings.add(self.points(&told.readings));
        all.silent.add(self.points(&silent.readings));
        for ((place, alone), (_, heard)) in self.readings.iter().zip(&told.readings) {
            let sung = alone.note.filter(|_| alone.level > 0.5);
            if let Some(note) = sung.filter(|_| *place > (FIRST * PIECE) as i64) {
                let same = heard.note.is_some_and(|heard| apart(heard, note) < 0.6);
                all.notes.count(same && heard.level > 0.2);
            }
        }
        let long = told.sound.len() / PIECE;
        // How much of the voice is there in what comes out.
        let share = |from: usize, pieces: usize| {
            let (out, voice) = (
                &told.sound[from * PIECE..][..pieces * PIECE],
                &voice[from * PIECE..][..pieces * PIECE],
            );
            let both: f32 = out.iter().zip(voice).map(|(a, b)| a * b).sum();
            both / voice.iter().map(|s| s * s).sum::<f32>().max(1e-12)
        };
        for piece in self.sung.iter().filter(|piece| **piece < long) {
            all.lost.count(share(*piece, 1) < 0.5);
        }
        for piece in self.rests.iter().filter(|piece| **piece < long) {
            let left = power(&told.sound[piece * PIECE..][..PIECE]);
            all.rest.add(left);
            all.open.count(left > 1e-6);
        }
        for piece in self.starts.iter().filter(|piece| *piece + 2 < long) {
            // Under the noise nobody can tell.
            let of = |sound: &[f32]| power(&sound[piece * PIECE..][..2 * PIECE]);
            if of(voice) > of(noise) {
                all.starts.add(share(*piece, 2).clamp(0.0, 1.0) * 100.0);
            }
        }
        all
    }
}

/// A sum, and of how many.
#[derive(Debug, Default, Clone, Copy)]
pub struct Mean(f32, f32);

impl Mean {
    fn add(&mut self, much: f32) {
        self.0 += much;
        self.1 += 1.0;
    }

    fn count(&mut self, is: bool) {
        self.add(if is { 100.0 } else { 0.0 });
    }

    pub fn get(self) -> f32 {
        self.0 / self.1.max(1.0)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Measures {
    /// The points of who sings and of who is silent, of 10,000.
    pub sings: Mean,
    pub silent: Mean,
    /// The notes that are read as without the noise, out of each hundred.
    pub notes: Mean,
    /// The moments of the voice that go down more than 6 decibels for the others, and what they
    /// hear of the start of each phrase.
    pub lost: Mean,
    pub starts: Mean,
    /// How loud what the others hear is when nobody sings, as power, and how many of those moments
    /// are not silence.
    pub rest: Mean,
    pub open: Mean,
}

impl Measures {
    pub fn join(&mut self, other: &Self) {
        for (all, one) in [
            (&mut self.sings, other.sings),
            (&mut self.silent, other.silent),
            (&mut self.notes, other.notes),
            (&mut self.lost, other.lost),
            (&mut self.starts, other.starts),
            (&mut self.rest, other.rest),
            (&mut self.open, other.open),
        ] {
            all.0 += one.0;
            all.1 += one.1;
        }
    }
}
