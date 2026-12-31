//! Finds the blows of a sound: a drum, a string that is plucked, the first sound of a word. The
//! high tones show them best, so what is looked at is how much a sample differs from the one
//! before it.

use std::collections::VecDeque;

use crate::pcm::Frame;

/// The samples that are looked at together.
const PIECE: usize = 128;
/// The pieces before one that say how loud the sound was, and how many times louder than them it
/// has to be.
const BEFORE: usize = 8;
const LOUDER: f32 = 8.0;
/// The least that is a blow, as the power of a sample: a noise 60 decibels under the loudest.
const QUIET: f32 = 2e-6;
/// Two blows are never closer than this, in samples.
const APART: i64 = 1200;
/// What a compressed track puts before a blow, in the same packet, looks like one too. If the
/// sound gets that much louder again so soon, that is the blow.
const SETTLES: i64 = 960;
/// After so many samples more, a blow is where it is.
pub const SETTLED: i64 = SETTLES + PIECE as i64;

pub struct Blows {
    /// Those that were found and are not used yet.
    places: VecDeque<i64>,
    last: Option<i64>,
    /// The loudest piece since it.
    loudest: f32,
    /// How loud each of the last pieces was.
    before: [f32; BEFORE],
    /// The piece that is not whole yet, and the sample before the next one.
    now: f32,
    count: usize,
    sample: Frame,
    /// Until where it looked.
    looked: i64,
}

impl Default for Blows {
    fn default() -> Self {
        Self {
            places: VecDeque::new(),
            last: None,
            loudest: 0.0,
            before: [0.0; BEFORE],
            now: 0.0,
            count: 0,
            sample: [0.0; 2],
            looked: 0,
        }
    }
}

impl Blows {
    /// Looks at the samples that come next.
    pub fn look(&mut self, sound: &[Frame]) {
        for sample in sound {
            let steps = sample.iter().zip(self.sample);
            self.now += steps
                .map(|(now, before)| (now - before).powi(2))
                .sum::<f32>();
            self.sample = *sample;
            self.count += 1;
            if self.count == PIECE {
                self.piece();
            }
        }
    }

    fn piece(&mut self) {
        let usual = self.before.iter().sum::<f32>() / BEFORE as f32;
        let least = QUIET * 2.0 * PIECE as f32;
        let since = self.last.map_or(i64::MAX, |last| self.looked - last);
        if since > APART {
            if self.now > usual * LOUDER + least {
                self.places.push_back(self.looked);
                self.last = Some(self.looked);
                self.loudest = self.now;
            }
        } else if since <= SETTLES {
            if self.now > self.loudest * LOUDER
                && let Some(blow) = self.places.back_mut()
            {
                *blow = self.looked;
            }
            self.loudest = self.loudest.max(self.now);
        }
        self.before.rotate_left(1);
        if let Some(last) = self.before.last_mut() {
            *last = self.now;
        }
        self.now = 0.0;
        self.count = 0;
        self.looked += PIECE as i64;
    }

    /// The blows before this place are known, though the last ones can still move.
    pub fn looked(&self) -> i64 {
        self.looked
    }

    /// The first one after a place, if it is not after the other. Those before it are forgotten.
    pub fn take(&mut self, after: i64, until: i64) -> Option<i64> {
        while self.places.pop_front_if(|place| *place <= after).is_some() {}
        self.places.pop_front_if(|place| *place <= until)
    }

    /// The first one after a place.
    pub fn after(&self, place: i64) -> Option<i64> {
        self.places.iter().copied().find(|blow| *blow > place)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A noise that starts at each place and goes away, that loud.
    fn sound(blows: &[(usize, f32)], length: usize) -> Vec<Frame> {
        let mut seed = 3_u32;
        let mut sound = vec![[0.0; 2]; length];
        for (start, loud) in blows {
            for (i, frame) in sound.iter_mut().skip(*start).take(6000).enumerate() {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 16) as f32 / 32_768.0 - 1.0;
                let sample = noise * loud * (-(i as f32) / 400.0).exp();
                *frame = frame.map(|side| side + sample);
            }
        }
        sound
    }

    fn found(sound: &[Frame], piece: usize) -> Vec<i64> {
        let mut blows = Blows::default();
        for piece in sound.chunks(piece) {
            blows.look(piece);
        }
        let mut last = i64::MIN;
        let next = || {
            last = blows.take(last, i64::MAX)?;
            Some(last)
        };
        std::iter::from_fn(next).collect()
    }

    /// Each one is in the piece where it starts, or in the next one if it is at its very end.
    fn are_there(found: &[i64], wanted: &[usize]) {
        assert_eq!(found.len(), wanted.len(), "{found:?}");
        for (found, wanted) in found.iter().zip(wanted) {
            let early = *wanted as i64 - found;
            assert!((-20..PIECE as i64).contains(&early), "{found} {wanted}");
        }
    }

    #[test]
    fn finds_each_one_however_loud_the_song_is() {
        let places = [100, 9_000, 10_900, 30_001, 47_000];
        for loud in [0.9, 0.1, 0.01] {
            let sound = sound(&places.map(|place| (place, loud)), 60_000);
            let blows = found(&sound, 960);
            are_there(&blows, &places);
            assert_eq!(found(&sound, 1), blows);
            assert_eq!(found(&sound, 60_000), blows);
        }
    }

    #[test]
    fn a_tone_and_a_silence_have_none() {
        let tone = |i: usize| [(i as f32 * 0.03).sin() * (i as f32 / 5000.0).min(1.0); 2];
        let tone: Vec<Frame> = (0..48_000).map(tone).collect();
        assert!(found(&tone, 960).is_empty());
        assert!(found(&[[0.0; 2]; 48_000], 960).is_empty());
        // A noise that nobody hears.
        assert!(found(&sound(&[(9000, 0.000_5)], 48_000), 960).is_empty());
    }

    #[test]
    fn what_comes_just_before_a_blow_is_not_it() {
        for early in [200, 500, 900] {
            let place = 20_000;
            let sound = sound(&[(place - early, 0.01), (place, 0.5)], 48_000);
            are_there(&found(&sound, 960), &[place]);
        }
    }

    #[test]
    fn those_that_are_over_are_forgotten() {
        let places = [5_000, 15_000, 25_000, 35_000];
        let mut blows = Blows::default();
        blows.look(&sound(&places.map(|place| (place, 0.5)), 48_000));
        let after = |place| blows.after(place).map(|blow| blow / 10_000);
        assert_eq!(
            [0, 10_000, 30_000, 40_000].map(after),
            [Some(0), Some(1), Some(3), None]
        );
        assert_eq!(blows.take(0, 4000), None);
        assert_eq!(blows.take(10_000, 12_000), None);
        assert_eq!(blows.places.len(), 3);
        assert_eq!(blows.take(20_000, 30_000).map(|blow| blow / 5000), Some(4));
        assert_eq!(blows.places.len(), 1);
    }
}
