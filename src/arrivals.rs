//! What arrives of the voice of somebody else, in order and without what makes no sense. It comes
//! from another computer, so it can be anything.
//!
//! The places are samples of 48 kHz of the song of the host.

use std::collections::VecDeque;

use crate::packets::{Packet, STEP, TOGETHER};

/// Samples in a millisecond.
pub const MS: i64 = 48;
/// The place where a line starts and the end of the one before are never the same: they are
/// measured by two clocks.
const TREMBLES: i64 = 30 * MS;
/// A line that is further than this from the last one is not what comes after it.
const FAR: i64 = 1500 * MS;
/// Lines in a row that go together somewhere else: then the singer is there.
const MOVED: usize = 3;
/// Packets that are remembered: three seconds.
const MOST: usize = 150;
/// No song is longer.
const LONGEST: i64 = 20 * 60 * 1000;

const LONG: i64 = STEP as i64;

/// The voice of 100 ms, or only the place where nobody sings.
#[derive(Debug)]
pub struct Line {
    place: i64,
    packets: Vec<Packet>,
}

impl Line {
    /// Nothing if it can't be one.
    pub fn read(ms: i64, opus: &[String]) -> Option<Self> {
        if !(0..=LONGEST).contains(&ms) || opus.len() > TOGETHER {
            return None;
        }
        let packets = opus.iter().map(|text| Packet::read(text));
        Some(Self {
            place: ms * MS,
            packets: packets.collect::<Option<_>>()?,
        })
    }

    pub fn place(&self) -> i64 {
        self.place
    }

    fn end(&self) -> i64 {
        let steps = match self.packets.len() {
            0 => TOGETHER,
            count => count,
        };
        self.place + steps as i64 * LONG
    }
}

/// 20 ms of the voice.
#[derive(Debug)]
pub struct Step {
    /// Each one that arrives has the next number.
    pub number: u64,
    pub place: i64,
    /// Nothing when it is known that nobody sings.
    pub packet: Option<Packet>,
}

#[derive(Default)]
pub struct Arrivals {
    steps: VecDeque<Step>,
    count: u64,
    /// The end of the last line.
    newest: Option<i64>,
    /// Lines that don't go after it.
    elsewhere: Vec<Line>,
}

impl Arrivals {
    pub fn take(&mut self, line: Line) {
        let follows = |end: i64| (end - TREMBLES..=end + FAR).contains(&line.place);
        if self.newest.is_none_or(follows) {
            self.elsewhere.clear();
            return self.add(line);
        }
        if !self.elsewhere.last().is_none_or(|last| follows(last.end())) {
            self.elsewhere.clear();
        }
        self.elsewhere.push(line);
        if self.elsewhere.len() < MOVED {
            return;
        }
        let lines = std::mem::take(&mut self.elsewhere);
        if let Some(first) = lines.first() {
            let there = first.place;
            self.steps.retain(|step| step.place + LONG <= there);
        }
        for line in lines {
            self.add(line);
        }
    }

    fn add(&mut self, line: Line) {
        self.newest = Some(line.end());
        let place = line.place;
        let silence = if line.packets.is_empty() { TOGETHER } else { 0 };
        let packets = line.packets.into_iter().map(Some);
        let packets = packets.chain(std::iter::repeat_with(|| None).take(silence));
        for (i, packet) in (0..).zip(packets) {
            self.count += 1;
            if self.steps.len() == MOST {
                self.steps.pop_front();
            }
            self.steps.push_back(Step {
                number: self.count,
                place: place + i * LONG,
                packet,
            });
        }
    }

    /// The place until where it is known what the voice does.
    pub fn newest(&self) -> Option<i64> {
        self.newest
    }

    /// The place of the first thing that is remembered.
    pub fn oldest(&self) -> Option<i64> {
        self.steps.front().map(|step| step.place)
    }

    /// The first step after that number that is not over at a place.
    pub fn after(&self, number: u64, place: i64) -> Option<&Step> {
        let mut steps = self.steps.iter();
        steps.find(|step| step.number > number && step.place + LONG > place)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A line of so many packets that have nothing right inside.
    pub fn line(ms: i64, packets: usize) -> Line {
        let opus = vec!["AAAA".to_owned(); packets];
        Line::read(ms, &opus).unwrap()
    }

    fn places(arrivals: &Arrivals) -> Vec<i64> {
        let places = arrivals.steps.iter().map(|step| step.place / MS);
        places.collect()
    }

    #[test]
    fn a_line_that_can_not_be_is_not_read() {
        let text = |text: &str, count| vec![text.to_owned(); count];
        assert!(Line::read(0, &text("AAAA", 5)).is_some());
        assert!(Line::read(100, &[]).is_some());
        for (ms, opus) in [
            (-1, text("AAAA", 5)),
            (i64::MIN, text("AAAA", 5)),
            (i64::MAX, text("AAAA", 5)),
            (LONGEST + 1, vec![]),
            (0, text("AAAA", 6)),
            (0, text("", 1000)),
            (0, text("AAA!", 1)),
            (0, text(&"A".repeat(4000), 1)),
        ] {
            assert!(Line::read(ms, &opus).is_none(), "{ms}");
        }
    }

    #[test]
    fn lines_go_one_after_another() {
        let mut arrivals = Arrivals::default();
        assert_eq!(arrivals.newest(), None);
        arrivals.take(line(1000, 5));
        arrivals.take(line(1101, 0));
        // One was lost, and this one is shorter.
        arrivals.take(line(1300, 2));
        assert_eq!(arrivals.newest(), Some(1340 * MS));
        let wanted = [
            1000, 1020, 1040, 1060, 1080, 1101, 1121, 1141, 1161, 1181, 1300, 1320,
        ];
        assert_eq!(places(&arrivals), wanted);
        assert!(arrivals.steps[4].packet.is_some());
        assert!(arrivals.steps[5].packet.is_none());
        let next = arrivals.after(3, 1125 * MS).unwrap();
        assert_eq!((next.number, next.place), (7, 1121 * MS));
        assert!(arrivals.after(12, 0).is_none());
    }

    #[test]
    fn what_goes_back_or_far_has_to_go_on_there() {
        let mut arrivals = Arrivals::default();
        for ms in (5000..6000).step_by(100) {
            arrivals.take(line(ms, 5));
        }
        // The same again, somewhere else, and nowhere together.
        for ms in [5900, 0, 100, 90_000, 5000, 3000, 80_000] {
            arrivals.take(line(ms, 5));
            assert_eq!(arrivals.newest(), Some(6000 * MS));
        }
        arrivals.take(line(6000, 5));
        for ms in [5800, 5900, 6000] {
            assert_eq!(arrivals.newest(), Some(6100 * MS));
            arrivals.take(line(ms, 5));
        }
        // The singer went back a little: what was before is still good.
        assert_eq!(arrivals.newest(), Some(6100 * MS));
        assert!(places(&arrivals).is_sorted_by(|a, b| b - a == 20));
        assert_eq!(arrivals.oldest(), Some(5000 * MS));
        for ms in [90_000, 90_100, 90_200] {
            arrivals.take(line(ms, 5));
        }
        assert_eq!(arrivals.newest(), Some(90_300 * MS));
    }

    #[test]
    fn it_never_remembers_much() {
        let mut arrivals = Arrivals::default();
        for i in 0..10_000 {
            arrivals.take(line(i * 100, 5));
            arrivals.take(line((i * 7919) % 1_000_000, 5));
        }
        assert!(arrivals.steps.len() <= MOST);
        assert!(arrivals.elsewhere.len() <= MOVED);
    }
}
