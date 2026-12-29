//! A song made of arithmetic, for the tests and for whoever wants to try the program: a canon
//! that is of everybody, with a voice that never breathes and a band of three.

// The tests and the example each use a part of it.
#![allow(dead_code)]

use std::f32::consts::TAU;

/// Frames in a second, as `prepare` wants them.
pub const RATE: usize = 44_100;
/// Seconds of a beat, and those before the first phrase.
const BEAT: f32 = 0.5;
const INTRO: f32 = 2.0;

/// A syllable or a word: what it says, its note and its beats.
type Sung = (&'static str, f32, f32);

pub struct Tune {
    pub phrases: &'static [&'static [Sung]],
}

/// «Martinillo», which others know as «Frère Jacques». Nobody knows who wrote it.
pub const MARTINILLO: Tune = Tune {
    phrases: &[
        &[
            ("Mar", 60.0, 1.0),
            ("ti", 62.0, 1.0),
            ("ni", 64.0, 1.0),
            ("llo,", 60.0, 1.0),
        ],
        &[
            ("Mar", 60.0, 1.0),
            ("ti", 62.0, 1.0),
            ("ni", 64.0, 1.0),
            ("llo,", 60.0, 1.0),
        ],
        &[
            ("¿dón", 64.0, 1.0),
            ("de es", 65.0, 1.0),
            ("tá?", 67.0, 2.0),
        ],
        &[
            ("¿dón", 64.0, 1.0),
            ("de es", 65.0, 1.0),
            ("tá?", 67.0, 2.0),
        ],
        &[
            ("To", 67.0, 0.5),
            ("ca", 69.0, 0.5),
            ("la", 67.0, 0.5),
            ("cam", 65.0, 0.5),
            ("pa", 64.0, 1.0),
            ("na,", 60.0, 1.0),
        ],
        &[
            ("to", 67.0, 0.5),
            ("ca", 69.0, 0.5),
            ("la", 67.0, 0.5),
            ("cam", 65.0, 0.5),
            ("pa", 64.0, 1.0),
            ("na:", 60.0, 1.0),
        ],
        &[
            ("din,", 60.0, 1.0),
            ("don,", 55.0, 1.0),
            ("dan,", 60.0, 2.0),
        ],
        &[
            ("din,", 60.0, 1.0),
            ("don,", 55.0, 1.0),
            ("dan.", 60.0, 2.0),
        ],
    ],
};

/// «Estrellita», which is of everybody too. The voice of another song, for the tests.
pub const ESTRELLITA: Tune = Tune {
    phrases: &[
        &[
            ("Es", 60.0, 1.0),
            ("tre", 60.0, 1.0),
            ("lli", 67.0, 1.0),
            ("ta,", 67.0, 1.0),
        ],
        &[
            ("¿dón", 69.0, 1.0),
            ("de es", 69.0, 1.0),
            ("tás?", 67.0, 2.0),
        ],
        &[
            ("Me", 65.0, 1.0),
            ("pre", 65.0, 1.0),
            ("gun", 64.0, 1.0),
            ("to", 64.0, 1.0),
        ],
        &[("quién", 62.0, 1.0), ("se", 62.0, 1.0), ("rás.", 60.0, 2.0)],
        &[
            ("En", 67.0, 1.0),
            ("el", 67.0, 1.0),
            ("cie", 65.0, 1.0),
            ("lo", 65.0, 1.0),
        ],
        &[("y en", 64.0, 1.0), ("el", 64.0, 1.0), ("mar,", 62.0, 2.0)],
        &[
            ("un", 67.0, 1.0),
            ("dia", 67.0, 1.0),
            ("man", 65.0, 1.0),
            ("te", 65.0, 1.0),
        ],
        &[("de", 64.0, 1.0), ("ver", 64.0, 1.0), ("dad.", 62.0, 2.0)],
    ],
};

/// A word of a phrase, in milliseconds.
pub struct Timed {
    pub text: &'static str,
    pub start: i64,
    pub end: i64,
}

impl Tune {
    /// When each word is sung.
    pub fn words(&self) -> Vec<Vec<Timed>> {
        let mut now = INTRO;
        let ms = |seconds: f32| (seconds * 1000.0).round() as i64;
        let phrases = self.phrases.iter().map(|phrase| {
            let words = phrase.iter().map(|(text, _, beats)| {
                let start = now;
                now += beats * BEAT;
                Timed {
                    text,
                    start: ms(start),
                    end: ms(now),
                }
            });
            words.collect()
        });
        phrases.collect()
    }

    fn seconds(&self) -> f32 {
        let beats: f32 = self
            .phrases
            .iter()
            .flat_map(|p| p.iter())
            .map(|s| s.2)
            .sum();
        INTRO + beats * BEAT + 1.0
    }

    /// Somebody who sings it, so many semitones higher.
    pub fn voice(&self, higher: f32) -> Vec<f32> {
        let mut voice = vec![0.0; (self.seconds() * RATE as f32) as usize];
        let mut noise = Noise(1);
        let mut from = INTRO;
        let mut turn = 0.0_f32;
        let mut pitch = None;
        for (_, note, beats) in self.phrases.iter().flat_map(|phrase| phrase.iter()) {
            let long = beats * BEAT;
            let start = (from * RATE as f32) as usize;
            let glide = pitch.unwrap_or(*note);
            for i in 0..(long * RATE as f32) as usize {
                let time = i as f32 / RATE as f32;
                // From the last note to this one, and then it trembles.
                let arrived = (time / 0.05).min(1.0);
                let tremble = 0.25 * (TAU * 5.5 * time).sin() * (time / 0.3).min(1.0);
                let now = glide + (note - glide) * arrived + tremble + higher;
                turn = (turn + 440.0 * ((now - 69.0) / 12.0).exp2() / RATE as f32).fract();
                let vowel = (1..12).map(|h| {
                    let h = h as f32;
                    // Two places where a mouth sounds louder.
                    let hertz = h * 220.0;
                    let mouth = near(hertz, 650.0) + 0.6 * near(hertz, 1200.0) + 0.1;
                    (TAU * turn * h).sin() * mouth / h.sqrt()
                });
                let consonant = noise.next() * (1.0 - time / 0.04).max(0.0);
                let open = (time / 0.03).min(1.0) * ((long - time) / 0.06).clamp(0.0, 1.0);
                if let Some(slot) = voice.get_mut(start + i) {
                    *slot = 0.12 * vowel.sum::<f32>() * open + 0.05 * consonant;
                }
            }
            pitch = Some(*note);
            from += long;
        }
        voice
    }

    /// A drum, a bass and two notes of a chord.
    pub fn music(&self) -> Vec<f32> {
        let mut noise = Noise(9);
        (0..(self.seconds() * RATE as f32) as usize)
            .map(|i| {
                let time = i as f32 / RATE as f32;
                let since = time % BEAT;
                let beat = (time / BEAT) as usize;
                let string = |midi: f32| {
                    let hertz = 440.0 * ((midi - 69.0) / 12.0).exp2();
                    (TAU * hertz * time).sin() + 0.3 * (TAU * 2.0 * hertz * time).sin()
                };
                let drum = if beat.is_multiple_of(2) {
                    (TAU * 60.0 * since).sin() * (-since * 18.0).exp()
                } else {
                    noise.next() * (-since * 30.0).exp() * 0.5
                };
                let bass = string([36.0, 43.0][beat / 2 % 2]) * (-since * 4.0).exp();
                let chord = string(52.0) + string(55.0);
                0.35 * drum + 0.12 * bass + 0.03 * chord
            })
            .collect()
    }
}

fn near(hertz: f32, center: f32) -> f32 {
    let far = (hertz - center) / 300.0;
    (-far * far).exp()
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as f32 / 32_768.0 - 1.0
    }
}

/// The same on both sides, as `ymd-separate` leaves it.
pub fn pcm(sound: &[f32]) -> Vec<u8> {
    let sample = |s: &f32| ((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes();
    sound
        .iter()
        .flat_map(|s| [sample(s), sample(s)])
        .flatten()
        .collect()
}
