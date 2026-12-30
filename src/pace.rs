//! How fast to go so that the voice is always there when it is needed, and not much sooner.
//!
//! The computer of who sings and this one don't count the seconds the same, and what arrives comes
//! sooner or later. So it looks at how far the voice goes ahead of what sounds, the most and the
//! least of the last seconds, and lets the song go a little faster or slower: so little that
//! nobody hears it. When that is not enough, the song jumps.
//!
//! It has no clock: time is the sound that was given to the device.

use std::collections::VecDeque;

use crate::arrivals::MS;

/// What was given to the device and is not heard yet.
pub const GIVEN: i64 = 120 * MS;
/// How far behind the voice what is heard goes: the least and the most.
const LEAST: i64 = 400 * MS;
const MOST: i64 = 1400 * MS;
/// Further than this, the song jumps.
const TOO_FAR: i64 = 1500 * MS;
/// The voice that it needs to start.
pub const START: i64 = 600 * MS;
/// How long before it is needed the last voice has to be there.
const SPARE: i64 = 60 * MS;
/// Without a voice for this long the song waits for it.
const PATIENCE: i64 = 2000 * MS;
/// The voice that a line has.
const LINE: i64 = 100 * MS;

/// How long the parts of what it remembers are, how many there are, and how many of them say that
/// all comes late.
const PART: i64 = 250 * MS;
const PARTS: usize = 64;
const LATE: usize = 4;
/// If the voice runs out so many times in the last parts, it will go on so: it is a little late,
/// and to get it back with the speed would take a minute. Once is only something that was late.
const DRY: usize = 4;
const LATELY: usize = 12;
/// It needs to have seen so many to know something.
const ENOUGH: usize = 8;

/// The most that the speed changes: five parts in a thousand, less than a tenth of a semitone.
const FASTEST: f64 = 0.005;
/// How much it changes in a block, so that it is not heard either.
const SMOOTH: f64 = 2e-5;
/// The time in which it would be right, in samples.
const SOON: f64 = 5.0 * 1000.0 * MS as f64;
/// Closer than the first there is nothing to do, and from the second on there is.
const CLOSE: i64 = 2 * MS;
const AWAY: i64 = 10 * MS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Next {
    /// Goes on at this speed.
    Go(f64),
    /// Goes on from this place.
    Jump(i64),
    /// There is nothing to hear.
    Wait,
}

/// The least and the most that the voice was ahead of the sound that was given.
#[derive(Clone, Copy)]
struct Part {
    least: i64,
    most: i64,
    /// Where the voice ended at the start.
    newest: i64,
    /// The times that the voice ran out.
    dry: usize,
}

pub struct Pace {
    /// Samples that were given since the last jump.
    given: i64,
    parts: VecDeque<Part>,
    /// There is no voice for the next block.
    dry: bool,
    speed: f64,
    moving: bool,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            given: 0,
            parts: VecDeque::new(),
            dry: false,
            speed: 1.0,
            moving: false,
        }
    }
}

impl Pace {
    /// What to do with the next block, of so many samples, which starts at `place`. The voice is
    /// known until `newest`.
    pub fn next(&mut self, newest: i64, place: i64, block: i64) -> Next {
        let ahead = newest - place;
        if ahead < -PATIENCE {
            return Next::Wait;
        }
        // Against the sound that was given, and not the place, it doesn't matter how fast it went.
        let voice = newest - self.given;
        self.see(voice, newest);
        self.runs_out(ahead < block);
        let lead = place - self.given;
        let usual = newest - (START - GIVEN);
        if ahead > TOO_FAR - GIVEN {
            *self = Self::default();
            return Next::Jump(usual);
        }
        let late = if self.comes_late(newest, lead) {
            Some(LATE + 1)
        } else {
            self.stutters().then_some(LATELY)
        };
        if let Some(parts) = late {
            let place = self.place_of(parts).map_or(usual, |place| place.min(usual));
            *self = Self::default();
            return Next::Jump(place);
        }
        self.given += block;
        let wanted = self.wanted(lead);
        self.speed += (wanted - self.speed).clamp(-SMOOTH, SMOOTH);
        Next::Go(self.speed)
    }

    fn see(&mut self, voice: i64, newest: i64) {
        match self.parts.back_mut() {
            Some(last) if self.given % PART != 0 => {
                last.least = last.least.min(voice);
                last.most = last.most.max(voice);
            }
            _ => {
                if self.parts.len() == PARTS {
                    self.parts.pop_front();
                }
                self.parts.push_back(Part {
                    least: voice,
                    most: voice,
                    newest,
                    dry: 0,
                });
            }
        }
    }

    fn runs_out(&mut self, dry: bool) {
        if dry
            && !self.dry
            && let Some(last) = self.parts.back_mut()
        {
            last.dry += 1;
        }
        self.dry = dry;
    }

    /// Now there is voice, and now there isn't.
    fn stutters(&self) -> bool {
        let last = self.parts.iter().rev().take(LATELY);
        !self.dry && last.map(|part| part.dry).sum::<usize>() >= DRY
    }

    /// For a second the voice came, but some of each line was already over.
    fn comes_late(&self, newest: i64, lead: i64) -> bool {
        let mut last = self.parts.iter().rev().take(LATE + 1);
        let late = last.clone().all(|part| part.most - lead < LINE);
        let before = last.next_back().map_or(newest, |part| part.newest);
        self.parts.len() > LATE && late && newest - before > 5 * LINE
    }

    /// The place, against the sound that was given, where the song should be.
    fn right(&self) -> Option<i64> {
        let least = self.parts.iter().map(|part| part.least).min()?;
        let most = self.parts.iter().map(|part| part.most).max()?;
        let soonest = (least - SPARE).min(most + GIVEN - LEAST);
        Some(soonest.max(most + GIVEN - MOST))
    }

    fn wanted(&mut self, lead: i64) -> f64 {
        let right = self.right().filter(|_| self.parts.len() >= ENOUGH);
        let away = right.map_or(0, |right| right - lead);
        self.moving = away.abs() > if self.moving { CLOSE } else { AWAY };
        if !self.moving {
            return 1.0;
        }
        1.0 + (away as f64 / SOON).clamp(-FASTEST, FASTEST)
    }

    /// Where the song should be by what was seen in the last parts alone.
    fn place_of(&mut self, last: usize) -> Option<i64> {
        let old = self.parts.len().saturating_sub(last);
        self.parts.drain(..old);
        self.right().map(|right| self.given + right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: i64 = 10 * MS;

    /// Somebody who sings for some seconds, with lines that come `late(line)` milliseconds later
    /// than they should, and a device that goes at `speed`. Gives how far behind the last voice
    /// what is heard went, for each block, and the jumps.
    fn follow(seconds: i64, speed: f64, late: impl Fn(i64) -> Option<i64>) -> (Vec<i64>, usize) {
        let (mut pace, mut jumps, mut behind) = (Pace::default(), 0, Vec::new());
        let mut place = 0.0;
        let start = START - GIVEN;
        let mut line = 0;
        let mut newest = start;
        for block in 0..seconds * 100 {
            // How much was sung since the start by the clock of the singer.
            let now = (block as f64 * 10.0 / speed) as i64;
            while late(line).is_none_or(|late| line * 100 + 100 + late <= now) {
                if late(line).is_some() {
                    newest = start + (line + 1) * LINE;
                }
                line += 1;
            }
            match pace.next(newest, place as i64, BLOCK) {
                Next::Go(speed) => {
                    assert!((speed - 1.0).abs() < FASTEST + 1e-9);
                    place += BLOCK as f64 * speed;
                }
                Next::Jump(to) => {
                    jumps += 1;
                    place = to as f64;
                }
                Next::Wait => panic!("it waits at {block}"),
            }
            behind.push((newest - place as i64 + GIVEN) / MS);
        }
        (behind, jumps)
    }

    fn between(behind: &[i64]) -> (i64, i64) {
        let least = behind.iter().min().unwrap();
        (*least, *behind.iter().max().unwrap())
    }

    #[test]
    fn two_clocks_that_differ_never_get_apart() {
        // 20 minutes, in which they would be 240 ms apart.
        for speed in [1.0, 1.0002, 0.9998] {
            let (behind, jumps) = follow(1200, speed, |_| Some(0));
            assert_eq!(jumps, 0);
            assert!((580..=610).contains(&behind[0]), "{}", behind[0]);
            let (least, most) = between(&behind[60_000..]);
            assert!((280..=320).contains(&least), "{speed}: {least}");
            assert!((385..=415).contains(&most), "{speed}: {most}");
        }
    }

    #[test]
    fn waits_longer_for_what_trembles() {
        // Half of the lines come up to 500 ms later.
        let late = |line: i64| Some(if line % 2 == 0 { 0 } else { line * 7919 % 500 });
        let (behind, _) = follow(120, 1.0, late);
        let (least, most) = between(&behind[6000..]);
        assert!(least - GIVEN / MS >= 0, "{least}");
        assert!((600..900).contains(&most), "{most}");
    }

    #[test]
    fn if_all_starts_to_come_late_it_goes_back() {
        for more in [450, 700, 1200] {
            let late = |line: i64| Some(if line < 100 { 0 } else { more });
            let (behind, jumps) = follow(60, 1.0, late);
            assert_eq!(jumps, 1, "{more}");
            // A second and a half later there is voice again.
            let (least, _) = between(&behind[1000 + more as usize / 10 + 150..]);
            assert!(least > GIVEN / MS, "{more}: {least}");
        }
    }

    #[test]
    fn if_the_voice_runs_out_again_and_again_it_goes_back() {
        // Who sings was cut for a moment, and the road trembles: only some of the lines are late.
        for (tremble, more) in [(250, 250), (400, 300)] {
            let late = |line: i64| {
                let tremble = line * 7919 % tremble;
                Some(tremble + if line < 100 { 0 } else { more })
            };
            let (behind, jumps) = follow(60, 1.0, late);
            assert_eq!(jumps, 1, "{tremble} {more}");
            let out = |behind: &[i64]| behind.iter().filter(|ms| **ms < GIVEN / MS).count();
            let now = out(&behind[1000..1500]);
            assert!(now < 100, "{tremble} {more}: {now}");
            assert_eq!(out(&behind[1500..]), 0, "{tremble} {more}");
        }

        // What is late once doesn't move the song.
        let once = |line: i64| Some(if line == 100 { 900 } else { 0 });
        assert_eq!(follow(60, 1.0, once).1, 0);
    }

    #[test]
    fn a_voice_that_is_far_ahead_makes_it_jump() {
        let mut pace = Pace::default();
        assert_eq!(pace.next(1300 * MS, 0, BLOCK), Next::Go(1.0));
        let jump = pace.next(5000 * MS, 10 * MS, BLOCK);
        assert_eq!(jump, Next::Jump(4520 * MS));
        assert_eq!(pace.next(5000 * MS, 4520 * MS, BLOCK), Next::Go(1.0));
    }

    #[test]
    fn without_a_voice_it_waits_after_two_seconds() {
        let mut pace = Pace::default();
        let blocks = (0..1000).take_while(|block| {
            let next = pace.next(480 * MS, block * BLOCK, BLOCK);
            matches!(next, Next::Go(_))
        });
        assert_eq!(blocks.count(), 249);
    }
}
