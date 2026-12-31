//! Which moment of the song is heard now, and which one was heard when somebody sang.
//!
//! The device that plays says, each time it asks for sound, when what it is given will be heard.
//! The one that listens says when each sample was caught. Both use the same clock, so a voice
//! falls on its place of the song even if both devices are late.

use std::collections::VecDeque;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// A moment, in nanoseconds since the program looked at the clock for the first time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(pub i64);

impl Moment {
    pub fn now() -> Self {
        static START: OnceLock<Instant> = OnceLock::new();
        Self(nanos(START.get_or_init(Instant::now).elapsed()))
    }

    pub fn after(self, wait: Duration) -> Self {
        Self(self.0.saturating_add(nanos(wait)))
    }

    pub fn before(self, wait: Duration) -> Self {
        Self(self.0.saturating_sub(nanos(wait)))
    }
}

fn nanos(time: Duration) -> i64 {
    i64::try_from(time.as_nanos()).unwrap_or(i64::MAX)
}

/// What a device that plays says: that place of the song is heard at that moment.
#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    /// In nanoseconds since the start of the song.
    pub place: i64,
    pub at: Moment,
}

/// Two anchors that differ in more than this are a jump, and not the clock of the device being
/// a little early or late.
const JUMP: i64 = 30_000_000;
/// How much each anchor counts.
const WEIGHT: i64 = 16;
/// A device that has done nothing for this long never will.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// The cuts of the sound that are remembered. What was heard before one is asked for a little
/// after it, and a busy computer has some in a row.
const CUTS: usize = 8;

/// A part of the song that sounded without a cut.
struct Stretch {
    /// The moment when the song would have started.
    start: i64,
    /// Since when that is true.
    since: Moment,
}

impl Stretch {
    /// The place where it starts to sound.
    fn first(&self) -> i64 {
        self.since.0 - self.start
    }
}

#[derive(Default)]
pub struct Clock {
    /// The last one is what sounds now.
    stretches: VecDeque<Stretch>,
    /// The last moment that the device told.
    last: Option<Moment>,
}

impl Clock {
    /// Whether the device stopped asking for sound, or never did since that moment.
    pub fn stopped(&self, since: Moment) -> bool {
        Moment::now() > self.last.unwrap_or(since).after(PATIENCE)
    }

    pub fn anchor(&mut self, anchor: Anchor) {
        self.last = Some(anchor.at);
        let start = anchor.at.0 - anchor.place;
        match self.stretches.back_mut() {
            Some(now) if (start - now.start).abs() < JUMP => {
                now.start += (start - now.start) / WEIGHT;
            }
            _ => {
                if self.stretches.len() > CUTS {
                    self.stretches.pop_front();
                }
                let since = anchor.at;
                self.stretches.push_back(Stretch { start, since });
            }
        }
    }

    /// The place of the song that was heard at that moment, if it sounded.
    pub fn place(&self, at: Moment) -> Option<i64> {
        let mut next = i64::MAX;
        for stretch in self.stretches.iter().rev() {
            let place = at.0 - stretch.start;
            if at >= stretch.since {
                // Between two of them there was a cut.
                return (place < next).then_some(place);
            }
            next = stretch.first();
        }
        None
    }

    /// When a place of the song is heard, or was, if it sounds.
    pub fn moment(&self, place: i64) -> Option<Moment> {
        let mut stretches = self.stretches.iter().rev();
        let there = stretches.find(|stretch| place >= stretch.first());
        let there = there.or_else(|| self.stretches.front())?;
        Some(Moment(there.start.saturating_add(place)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    fn at(ms: i64) -> Moment {
        Moment(ms * MS)
    }

    #[test]
    fn knows_the_place_of_each_moment() {
        let mut clock = Clock::default();
        assert_eq!(clock.place(at(0)), None);
        assert_eq!(clock.moment(0), None);
        clock.anchor(Anchor {
            place: 5000 * MS,
            at: at(100),
        });
        assert_eq!(clock.place(at(100)), Some(5000 * MS));
        assert_eq!(clock.place(at(350)), Some(5250 * MS));
        // Nothing sounded yet.
        assert_eq!(clock.place(at(99)), None);
        assert_eq!(clock.moment(5250 * MS), Some(at(350)));
    }

    #[test]
    fn a_device_that_trembles_does_not_move_the_song() {
        let mut clock = Clock::default();
        for i in 0..200 {
            let tremble = [0, 6, -5, 2, -3][i % 5];
            let place = i as i64 * 10 * MS;
            let at = at(place / MS + tremble);
            clock.anchor(Anchor { place, at });
        }
        let place = clock.place(at(2000)).unwrap();
        assert!((place - 2000 * MS).abs() < 2 * MS, "{place}");
    }

    #[test]
    fn notices_a_device_that_stops() {
        let now = Moment::now();
        let long_ago = Moment(now.0 - 6000 * MS);
        let mut clock = Clock::default();
        assert!(!clock.stopped(now));
        assert!(clock.stopped(long_ago));
        clock.anchor(Anchor { place: 0, at: now });
        assert!(!clock.stopped(long_ago));
        let at = long_ago;
        clock.anchor(Anchor { place: 0, at });
        assert!(clock.stopped(now));
    }

    #[test]
    fn follows_a_jump_at_once() {
        let mut clock = Clock::default();
        let mut anchor = |place: i64, ms: i64| {
            clock.anchor(Anchor {
                place: place * MS,
                at: at(ms),
            });
            clock.place(at(ms + 10))
        };
        assert_eq!(anchor(0, 0), Some(10 * MS));
        // The sound was cut for half a second.
        assert_eq!(anchor(10, 510), Some(20 * MS));
    }

    #[test]
    fn remembers_what_was_heard_before_a_cut() {
        let mut clock = Clock::default();
        let mut anchor = |place: i64, ms: i64| {
            clock.anchor(Anchor {
                place: place * MS,
                at: at(ms),
            });
        };
        // Cut at 1000 for 200 ms, and at 1100 for 50 ms.
        anchor(0, 0);
        anchor(1000, 1200);
        anchor(1100, 1350);
        for (ms, place) in [
            (-1, None),
            (0, Some(0)),
            (999, Some(999)),
            (1000, None),
            (1199, None),
            (1200, Some(1000)),
            (1299, Some(1099)),
            (1300, None),
            (1350, Some(1100)),
            (9000, Some(8750)),
        ] {
            assert_eq!(clock.place(at(ms)), place.map(|ms| ms * MS), "{ms}");
            if let Some(place) = place {
                assert_eq!(clock.moment(place * MS), Some(at(ms)), "{place}");
            }
        }
        // However many there are, it doesn't grow.
        for i in 0..1000 {
            clock.anchor(Anchor {
                place: i * MS,
                at: at(10_000 + i * 100),
            });
        }
        assert_eq!(clock.stretches.len(), CUTS + 1);
        assert_eq!(clock.place(at(109_900)), Some(999 * MS));
    }
}
