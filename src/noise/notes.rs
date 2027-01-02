//! Takes the noise out of a window where a note is looked for, and says whether somebody sings in
//! it. It needs nothing of what comes later, so a note is known as soon as without it.

use crate::bands::{BANDS, Bands, band};
use crate::fft::{Transform, Wave};
use crate::noise::learned::{Curve, Learned, Pace};
use crate::noise::{NOTHING, power};
use crate::pitch::{RATE, Reading, WINDOW, Yin, apart, level};

/// A window is followed by silence up to this, which gives twice as many tones.
const SIZE: usize = 2048;
const TONES: usize = SIZE / 2 + 1;
/// Hertz between two tones.
const HERTZ: f32 = RATE as f32 / SIZE as f32;
const PACE: Pace = Pace {
    tones: TONES,
    quiet: 5,
    long: 12,
    wide: 2,
    group: 16,
    speed: 0.1,
};

/// A tone never goes down more than this, and how much of the gain of a window comes from the one
/// before.
const LEAST: f32 = 0.1;
const KEPT: f32 = 0.9;

/// How unlike itself a sound can be to have a note, from 0 to 1: one that is not learned as noise,
/// and that of a voice before and after the noise is out. That makes notes out of anything.
const NOTE: f32 = 0.35;
const BEFORE: f32 = 0.65;
const AFTER: f32 = 0.35;
/// The tones where a voice is looked for, in hertz. Under them a rumble looks like a low note.
const LOW: f32 = 150.0;
const HIGH: f32 = 3500.0;
/// What is left of them has to be this much of what there was.
const SHARE: f32 = 0.2;
/// A voice has most of it between these, and this much of that in its note and its multiples.
const VOICE: [f32; 2] = [70.0, 2800.0];
const HISS: f32 = 7900.0;
const SUNG: f32 = 0.3;
/// The tones at each side of a multiple that are of it.
const AROUND: f32 = 3.0;
/// How far the note of a voice can go in a window, in semitones. That of a noise jumps.
const STEP: f32 = 1.0;
/// In silence it has to be at least as loud as this.
const QUIET: f32 = 0.3;

/// Somebody sings if so many of the last windows have a voice, and for so many more: 0.8 s.
const SURE: usize = 3;
const LAST: usize = 8;
const HOLD: usize = 70;

/// What was found out of a moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Found {
    /// There is a note, of somebody or of a machine.
    pub note: bool,
    /// Somebody sings.
    pub voice: bool,
}

pub struct Notes {
    transform: Transform,
    learned: Learned,
    yin: Yin,
    tones: Vec<Wave>,
    work: Vec<Wave>,
    power: Vec<f32>,
    gains: Vec<f32>,
    /// What each tone had over the noise in the window before.
    before: Vec<f32>,
    /// What is left of each tone.
    left: Vec<f32>,
    sound: Vec<f32>,
    /// The note of the window before.
    was: Option<f32>,
    /// Which of the last windows have a voice, and how many ago there were enough.
    last: [bool; LAST],
    ago: usize,
}

impl Notes {
    /// It goes on from a curve, if there is one.
    pub fn new(curve: Curve) -> Self {
        Self {
            transform: Transform::new(SIZE),
            learned: Learned::new(PACE, curve),
            yin: Yin::default(),
            tones: Vec::new(),
            work: Vec::new(),
            power: vec![0.0; TONES],
            gains: vec![1.0; TONES],
            before: vec![1.0; TONES],
            left: vec![0.0; TONES],
            sound: vec![0.0; WINDOW],
            was: None,
            last: [false; LAST],
            ago: usize::MAX,
        }
    }

    /// Forgets all but the curve.
    pub fn curve(self) -> Curve {
        self.learned.curve()
    }

    /// How loud the noise is in each group of tones.
    pub fn bands(&self) -> Bands {
        let mut bands = [0.0; BANDS];
        for (tone, noise) in self.learned.noise().iter().enumerate() {
            if let Some(band) = band(&mut bands, tone as f32 * HERTZ) {
                *band += noise;
            }
        }
        bands.map(loudness)
    }

    /// Reads a window again. `raw` is what was read with the noise, and `unlike` how much it was
    /// unlike itself.
    pub fn read(&mut self, window: &[f32], raw: Reading, unlike: f32) -> (Reading, Found) {
        let sound = window.iter().take(WINDOW).map(|sample| [*sample, 0.0]);
        self.transform.run(sound, &mut self.tones);
        self.power.clear();
        self.power.extend(power(&self.tones));
        let note = raw.note.is_some() && unlike < NOTE;
        self.learned.learn(&self.power, note);

        let noise = loudness(self.learned.noise().iter().sum());
        let (reading, voice) = if noise > NOTHING {
            self.without(unlike)
        } else {
            // There is nothing to take out: all is as it was heard.
            self.left.copy_from_slice(&self.power);
            let note = raw.note.filter(|note| self.looks_sung(*note));
            self.was = note.filter(|_| raw.level > QUIET);
            self.believe(self.was.is_some());
            self.ago = 0;
            (raw, self.was.is_some())
        };
        let found = Found { note, voice };
        if self.ago > HOLD {
            let silence = Reading {
                note: None,
                level: 0.0,
            };
            return (silence, found);
        }
        (reading, found)
    }

    /// Reads the window without the noise.
    fn without(&mut self, unlike: f32) -> (Reading, bool) {
        let now = self.learned.now(&self.power);
        let tones = self.power.iter().zip(self.learned.noise());
        let gains = self.gains.iter_mut().zip(&mut self.before);
        for ((power, noise), (gain, before)) in tones.zip(gains) {
            *gain = through(*power, noise * now, before);
        }
        let tones = self.power.iter().zip(&self.gains);
        for (left, (power, gain)) in self.left.iter_mut().zip(tones) {
            *left = power * gain * gain;
        }
        let level = level(loudness(self.left.iter().sum()).sqrt());

        let (mut kept, mut all) = (0.0, 0.0);
        for (tone, (gain, power)) in self.gains.iter_mut().zip(&self.power).enumerate() {
            let hertz = tone as f32 * HERTZ;
            *gain *= if hertz > HIGH {
                0.0
            } else {
                (hertz / LOW).min(1.0)
            };
            if (LOW..=HIGH).contains(&hertz) {
                kept += power * *gain * *gain;
                all += power;
            }
        }
        let turned = self
            .transform
            .back(&self.tones, &self.gains, &mut self.work);
        self.sound.clear();
        self.sound.extend(turned.take(WINDOW));
        let note = self.yin.read(&self.sound).note;

        let clear = note.filter(|_| self.yin.unlike() < AFTER);
        let goes_on = |note: f32| self.was.is_some_and(|was| apart(was, note) < STEP);
        let voice = clear.is_some_and(|note| self.looks_sung(note) && goes_on(note))
            && unlike < BEFORE
            && kept > all * SHARE;
        self.was = clear;
        self.believe(voice);
        (Reading { note, level }, voice)
    }

    fn believe(&mut self, voice: bool) {
        self.last.rotate_left(1);
        if let Some(last) = self.last.last_mut() {
            *last = voice;
        }
        let voices = self.last.iter().filter(|voice| **voice).count();
        self.ago = if voices >= SURE {
            0
        } else {
            self.ago.saturating_add(1)
        };
    }

    /// Whether what is left is where a voice has it, and in this note.
    fn looks_sung(&self, note: f32) -> bool {
        let between = |from: f32, to: f32| {
            let tones = (from / HERTZ) as usize..(to / HERTZ) as usize;
            self.left.get(tones).unwrap_or_default().iter().sum::<f32>()
        };
        let [low, high] = VOICE;
        let voice = between(low, high);
        let hertz = 440.0 * ((note - 69.0) / 12.0).exp2();
        let multiples = (1_u8..).map(|times| f32::from(times) * hertz);
        let multiples = multiples.take_while(|hertz| *hertz < high);
        // The half is to round to the nearest tone.
        let around = |hertz: f32| {
            let from = hertz - (AROUND - 0.5) * HERTZ;
            between(from, from + 2.0 * AROUND * HERTZ)
        };
        multiples.map(around).sum::<f32>() > voice * SUNG && between(high, HISS) < voice
    }
}

/// How loud a window is, as power, from that of all its tones.
fn loudness(tones: f32) -> f32 {
    tones * 2.0 / (SIZE * WINDOW) as f32
}

/// How much of a tone goes through (Ephraim and Malah, 1984). `before` is what it had over the
/// noise in the window before.
fn through(power: f32, noise: f32, before: &mut f32) -> f32 {
    if noise <= f32::MIN_POSITIVE {
        return 1.0;
    }
    let over = power / noise;
    let likely = KEPT * *before + (1.0 - KEPT) * (over - 1.0).max(0.0);
    let gain = (1.0 - 1.0 / (1.0 + likely)).max(LEAST);
    *before = gain * gain * over;
    gain
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const STEP: usize = 178;
    const SECOND: usize = RATE as usize;
    const SILENCE: Reading = Reading {
        note: None,
        level: 0.0,
    };

    fn voice(hertz: f32, i: usize) -> f32 {
        let turn = |h: u8| TAU * f32::from(h) * (hertz * i as f32 / RATE as f32).fract();
        (1..8).map(|h| turn(h).sin() / f32::from(h)).sum::<f32>() * 0.1
    }

    struct Air(u32);
    impl Air {
        fn next(&mut self, loud: f32) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((self.0 >> 16) as f32 / 32_768.0 - 1.0) * loud
        }
    }

    /// What is found in each window of a sound.
    fn read(notes: &mut Notes, sound: &[f32]) -> Vec<(Reading, Found)> {
        let mut yin = Yin::default();
        let windows = sound.windows(WINDOW).step_by(STEP);
        let each = windows.map(|window| {
            let raw = yin.read(window);
            notes.read(window, raw, yin.unlike())
        });
        each.collect()
    }

    #[test]
    fn in_a_silent_room_all_is_as_it_was_heard() {
        let sound: Vec<f32> = (0..SECOND).map(|i| voice(220.0, i)).collect();
        let mut yin = Yin::default();
        let found = read(&mut Notes::new(Curve::default()), &sound);
        for (window, (reading, found)) in sound.windows(WINDOW).step_by(STEP).zip(found) {
            assert_eq!(reading, yin.read(window));
            assert!(found.voice && found.note);
        }
    }

    #[test]
    fn a_voice_is_told_from_the_air() {
        let mut air = Air(7);
        // Three seconds of air, two with somebody, and two more.
        let sings = 3 * SECOND..5 * SECOND;
        let sample = |i: usize| {
            let voice = if sings.contains(&i) {
                voice(220.0, i)
            } else {
                0.0
            };
            voice + air.next(0.06)
        };
        let sound: Vec<f32> = (0..7 * SECOND).map(sample).collect();
        let mut notes = Notes::new(Curve::default());
        let found = read(&mut notes, &sound);
        let at = |second: f32| (second * RATE as f32) as usize / STEP;
        // The air is not known at first, and it is as loud as somebody.
        assert!(found[0].0.level > 0.4);
        for (reading, found) in &found[at(1.5)..at(2.9)] {
            assert_eq!((*reading, found.voice), (SILENCE, false));
        }
        let sung = &found[at(3.1)..at(4.9)];
        assert!(sung.iter().all(|(_, found)| found.voice));
        for (reading, _) in sung {
            assert!((reading.note.unwrap() - 57.0).abs() < 0.2, "{reading:?}");
        }
        // For a while it may still be a word.
        assert!(found[at(5.2)].0.level > 0.0);
        assert!(
            found[at(6.0)..]
                .iter()
                .all(|(reading, _)| *reading == SILENCE)
        );

        // After a pause it knows the air from the start.
        let mut notes = Notes::new(notes.curve());
        let found = read(&mut notes, &sound[..SECOND]);
        assert!(found.iter().all(|(reading, _)| *reading == SILENCE));
    }

    #[test]
    fn a_whistle_over_the_voice_is_not_one() {
        // All it has is over the tones of a voice, and its waves fit in those of a low note.
        let sound = (0..SECOND).map(|i| {
            let turn = TAU * (3300.0 * i as f32 / RATE as f32).fract();
            turn.sin() * 0.2
        });
        let sound: Vec<f32> = sound.collect();
        let found = read(&mut Notes::new(Curve::default()), &sound);
        assert!(found.iter().all(|(_, found)| !found.voice));
    }
}
