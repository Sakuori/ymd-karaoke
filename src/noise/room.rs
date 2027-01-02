//! Takes the noise out of the voice that others hear.
//!
//! A tone is compared with the noise together with what it is a little before and a little after,
//! so the start of a word is not lost. That is why it has to know `AHEAD` samples more than those
//! it gives. They are no delay: the voice already waits for longer than that.
//!
//! Here the tones are so wide that a low voice is always in some of them, whatever its note, as a
//! machine is. That is why it needs to know from `notes` when somebody sings.

use std::collections::VecDeque;
use std::f32::consts::PI;

use crate::fft::{Transform, Wave};
use crate::noise::learned::{Curve, Learned, Pace};
use crate::noise::{Found, NOTHING, power, sane};

/// The samples of a piece at 48 kHz, and those from one to the next.
const SIZE: usize = 1024;
const HOP: usize = 256;
const TONES: usize = SIZE / 2 + 1;
const PACE: Pace = Pace {
    tones: TONES,
    quiet: 10,
    long: 24,
    wide: 1,
    group: 8,
    speed: 0.05,
};

/// The pieces at each side that a tone is looked at with.
const NEAR: usize = 3;
/// The samples that have to be known after the ones it gives: 37 ms.
pub const AHEAD: usize = NEAR * HOP + SIZE;
/// No tone goes down more than this, as power: 17 decibels.
const LEAST: f32 = 0.02;
/// From the place of an answer to the end of its last window.
const OVER: i64 = 2763;

struct Piece {
    tones: Vec<Wave>,
    power: Vec<f32>,
}

pub struct Room {
    transform: Transform,
    window: Vec<f32>,
    learned: Learned,
    /// How much of the noise is there.
    now: f32,
    /// The pieces around the one that is made next, and which one that is.
    pieces: VecDeque<Piece>,
    middle: usize,
    /// The place of the next sample that it gives.
    place: i64,
    /// Before this place there is a silence that is not the room.
    since: i64,
    /// Where the piece that is made next starts.
    next: i64,
    /// What is made of the sound from `place` on. The last ones still miss some pieces.
    made: VecDeque<f32>,
    /// What there was at each place.
    notes: VecDeque<(i64, Found)>,
    work: Vec<Wave>,
    near: Vec<f32>,
    gains: Vec<f32>,
}

impl Default for Room {
    fn default() -> Self {
        Self::new(Curve::default())
    }
}

impl Room {
    /// It goes on from a curve, if there is one.
    fn new(curve: Curve) -> Self {
        let angle = |i: usize| (PI * i as f32 / SIZE as f32).sin();
        let mut room = Self {
            transform: Transform::new(SIZE),
            window: (0..SIZE).map(angle).collect(),
            learned: Learned::new(PACE, curve),
            now: 1.0,
            pieces: VecDeque::new(),
            middle: 0,
            place: 0,
            since: 0,
            next: 0,
            made: VecDeque::new(),
            notes: VecDeque::new(),
            work: Vec::new(),
            near: vec![0.0; TONES],
            gains: vec![1.0; TONES],
        };
        room.jump(0);
        room
    }

    /// Nothing of before this place is in what it gives from now on. It goes on knowing the noise.
    pub fn jump(&mut self, place: i64) {
        self.place = place;
        self.since = place;
        // Each sample is in four pieces, also the first one.
        self.next = place - (SIZE - HOP) as i64;
        self.pieces.clear();
        self.middle = 0;
        self.made.clear();
        self.notes.clear();
    }

    /// What comes before this place was not heard: it was made silence.
    pub fn starts(&mut self, place: i64) {
        self.since = place;
    }

    /// The microphone closes: it forgets all but the curve of the noise.
    pub fn rest(&mut self) {
        *self = Self::new(std::mem::take(self).learned.curve());
    }

    /// Takes what there was at a place. They have to come in order.
    pub fn reads(&mut self, at: i64, found: Found) {
        self.notes.push_back((at, found));
    }

    /// Gives the first samples of a sound without the noise. The sound starts where the last ones
    /// ended, and has to have `AHEAD` more.
    pub fn clean(&mut self, sound: &[[f32; 1]], count: usize) -> Vec<[f32; 1]> {
        let end = self.place + count as i64;
        while self.next < end {
            while self.pieces.len() <= self.middle + NEAR {
                let from = self.next + ((self.pieces.len() - self.middle) * HOP) as i64;
                self.look(sound, from);
            }
            self.make();
            self.next += HOP as i64;
            if self.middle == NEAR {
                self.pieces.pop_front();
            } else {
                self.middle += 1;
            }
        }
        self.place = end;
        let made = self.made.drain(..count.min(self.made.len()));
        made.map(|sample| [sample]).collect()
    }

    /// Finds the tones of the piece that starts at a place.
    fn look(&mut self, sound: &[[f32; 1]], from: i64) {
        let at = |i: usize| {
            let place = usize::try_from(from + i as i64 - self.place).ok()?;
            sound.get(place).map(|[sample]| sane(*sample))
        };
        let window = self.window.iter().enumerate();
        let seen = window.map(|(i, window)| [at(i).unwrap_or(0.0) * window, 0.0]);
        let mut tones = Vec::new();
        self.transform.run(seen, &mut tones);
        let power: Vec<f32> = power(&tones).collect();
        // The last answer that was over with this piece.
        let over = |at: i64| at + OVER <= from + SIZE as i64;
        while self.notes.get(1).is_some_and(|(at, _)| over(*at)) {
            self.notes.pop_front();
        }
        let note = self.notes.front().filter(|(at, _)| over(*at));
        if from >= self.since {
            let found = note.map_or_else(Found::default, |(_, found)| *found);
            self.learned.learn(&power, found);
        }
        self.now = self.learned.now(&power);
        self.pieces.push_back(Piece { tones, power });
    }

    /// Adds the next piece to what is made.
    fn make(&mut self) {
        let noise = self.learned.noise();
        let loudness = noise.iter().sum::<f32>() * 4.0 / (SIZE * SIZE) as f32;
        if loudness > NOTHING {
            self.near.fill(0.0);
            let mut all = 0.0;
            for (i, piece) in self.pieces.iter().enumerate() {
                let weight = 1.0 / (1 + i.abs_diff(self.middle)) as f32;
                all += weight;
                for (near, power) in self.near.iter_mut().zip(&piece.power) {
                    *near += power * weight;
                }
            }
            for (tone, gain) in self.gains.iter_mut().enumerate() {
                let around = tone.saturating_sub(1)..(tone + 2).min(TONES);
                let sum = |of: &[f32]| {
                    of.get(around.clone())
                        .unwrap_or_default()
                        .iter()
                        .sum::<f32>()
                };
                let share = sum(noise) * self.now * all / sum(&self.near).max(f32::MIN_POSITIVE);
                *gain = (1.0 - share).max(LEAST).sqrt();
            }
        } else {
            self.gains.fill(1.0);
        }
        let Some(piece) = self.pieces.get(self.middle) else {
            return;
        };
        let sound = self
            .transform
            .back(&piece.tones, &self.gains, &mut self.work);
        // Before the first place there is nothing to give.
        let before = usize::try_from(self.place - self.next).unwrap_or(0);
        let from = usize::try_from(self.next - self.place).unwrap_or(0);
        let long = (from + SIZE).saturating_sub(before);
        if self.made.len() < long {
            self.made.resize(long, 0.0);
        }
        let windowed = sound.zip(&self.window).map(|(s, window)| s * window * 0.5);
        for (made, sample) in self.made.iter_mut().skip(from).zip(windowed.skip(before)) {
            *made += sample;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = 48_000;
    const VOICE: Found = Found {
        note: true,
        voice: true,
    };

    /// Air at -34 decibels, always the same.
    fn air(long: usize) -> Vec<[f32; 1]> {
        let mut seed = 5_u32;
        let sample = |_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            [((seed >> 16) as f32 / 32_768.0 - 1.0) * 0.035]
        };
        (0..long).map(sample).collect()
    }

    fn tone(hertz: f32, i: usize) -> f32 {
        (2.0 * PI * hertz * i as f32 / SECOND as f32).sin() * 0.3
    }

    fn loud(sound: &[[f32; 1]]) -> f32 {
        let sum: f32 = sound.iter().map(|[s]| s * s).sum();
        10.0 * (sum / sound.len() as f32).max(1e-12).log10()
    }

    /// All of a sound but what has to wait, so many samples each time.
    fn clean(room: &mut Room, sound: &[[f32; 1]], each: usize) -> Vec<[f32; 1]> {
        let mut out = Vec::new();
        while out.len() + each + AHEAD <= sound.len() {
            let more = room.clean(&sound[out.len()..], each);
            assert_eq!(more.len(), each);
            out.extend(more);
        }
        out
    }

    #[test]
    fn in_a_silent_room_nothing_changes() {
        let quiet = air(SECOND).into_iter().enumerate();
        let sound = quiet.map(|(i, [air])| [tone(220.0, i) + air * 0.001]);
        let sound: Vec<[f32; 1]> = sound.collect();
        let mut room = Room::default();
        room.reads(0, VOICE);
        let out = clean(&mut room, &sound, 480);
        for ([out], [sample]) in out.iter().zip(&sound) {
            assert!((out - sample).abs() < 1e-5, "{out} {sample}");
        }
    }

    #[test]
    fn what_is_always_there_goes_down() {
        let sound = air(3 * SECOND);
        let out = clean(&mut Room::default(), &sound, 4800);
        // At first it is not known.
        assert!((loud(&out[..4800]) - loud(&sound[..4800])).abs() < 1.0);
        // And then it is less than half as loud. `gate` does the rest when nobody sings.
        let down = loud(&sound[SECOND..]) - loud(&out[SECOND..]);
        assert!(down > 6.5, "{down}");
    }

    #[test]
    fn how_much_it_is_asked_each_time_does_not_matter() {
        let sound = air(2 * SECOND);
        let wanted = clean(&mut Room::default(), &sound, 4800);
        for each in [1, 255, 960, 9600] {
            let out = clean(&mut Room::default(), &sound[..SECOND], each);
            assert_eq!(out, wanted[..out.len()], "{each}");
        }
    }

    #[test]
    fn nothing_of_before_a_jump_comes_out() {
        let mut room = Room::default();
        let sound: Vec<[f32; 1]> = (0..SECOND).map(|i| [tone(220.0, i)]).collect();
        room.reads(0, VOICE);
        clean(&mut room, &sound, 100);
        room.jump(777);
        let out = room.clean(&[[0.0]; 4800 + AHEAD], 4800);
        assert_eq!(out, [[0.0]; 4800]);
    }

    #[test]
    fn after_a_pause_it_still_knows_the_noise() {
        let mut room = Room::default();
        let sound = air(2 * SECOND);
        clean(&mut room, &sound, 4800);
        room.rest();
        let out = clean(&mut room, &sound, 4800);
        assert!(loud(&out[..4800]) < loud(&sound[..4800]) - 6.5);
    }
}
