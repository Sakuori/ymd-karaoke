//! Finds out how late a voice comes with two devices: it plays some tones and looks for them in
//! what the microphone hears. What it hears stays in memory and goes away with the program.

use std::f32::consts::TAU;
use std::io::Write;
use std::time::Duration;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::args::Delay;
use crate::clock::{Anchor, Clock, Moment};
use crate::devices::told;
use crate::events::{Event, Failure, Kind, PROTOCOL, Speaker, Told, Why};
use crate::listen::goes_on;
use crate::microphone::Microphone;
use crate::orders::Orders;
use crate::output::{Sound, Target};
use crate::pitch::RATE;

const TICK: Duration = Duration::from_millis(10);
/// When each tone starts, in milliseconds. The waits between them are not the same, so one is
/// never taken for the next.
pub const TONES: [u32; 8] = [500, 1150, 1870, 2480, 3170, 3920, 4550, 5240];
/// How long a tone lasts, in seconds, and between which notes it goes up, in hertz. Small
/// speakers and microphones for voices are good at those.
const LONG: f32 = 0.05;
const LOW: f32 = 1000.0;
const HIGH: f32 = 3000.0;
/// How late a tone can come, in milliseconds.
const LATEST: usize = 600;
/// How much what is heard has to look like the tone, from 0 to 1.
const ALIKE: f32 = 0.4;
/// How many tones have to agree, and in how many milliseconds.
const ENOUGH: usize = 5;
const AGREE: f32 = 10.0;

pub fn delay(
    args: &Delay,
    mut orders: Orders,
    speaker: &mut Speaker<impl Write>,
) -> Result<(), Failure> {
    orders.listening(true);
    let mut microphone = Microphone::open(&args.microphone).map_err(told)?;
    let target = Target::find(&args.output).map_err(told)?;
    let (tones, mut anchors) = Tones::new(target.rate(), args.volume);
    let output = target.play(tones).map_err(told)?;
    let total = TONES.len() as u64;
    speaker.say(&Event::Ready {
        protocol: PROTOCOL,
        ms: None,
        total: Some(total),
    })?;

    let (mut clock, mut recording) = (Clock::default(), Recording::default());
    let (since, mut done) = (Moment::now(), 0);
    let end = i64::from(TONES.last().copied().unwrap_or(0)) + 1000;
    loop {
        if !goes_on(orders.next(TICK)?)? {
            return speaker.say(&Event::Done { ended: Some(false) });
        }
        while let Ok(anchor) = anchors.pop() {
            clock.anchor(anchor);
        }
        microphone
            .record(&clock, |sound, last| {
                recording.take(sound, clock.place(last))
            })
            .map_err(told)?;
        let place = clock.place(Moment::now()).map(|place| place / 1_000_000);
        let never = place.is_none() && Moment::now() > since.after(Duration::from_secs(5));
        if output.lost() || never {
            return Err(told(Why::Output).into());
        }
        let place = place.unwrap_or(0);
        let heard = TONES.iter().filter(|tone| place > i64::from(**tone) + 500);
        let now = heard.count() as u64;
        if now > done {
            done = now;
            speaker.say(&Event::Progress { done, total })?;
        }
        if place > end {
            break;
        }
    }
    drop(microphone);
    orders.listening(false);
    drop(output);
    let ms = recording.delay().ok_or_else(|| {
        let why = "the tones were not heard, or each one came at its own time";
        Told::new(Kind::Unheard, why)
    })?;
    speaker.say(&Event::Delay { ms })?;
    speaker.say(&Event::Done { ended: Some(true) })
}

/// A tone that goes up, and comes and goes softly.
pub fn tone(rate: u32) -> Vec<f32> {
    let count = (LONG * rate as f32) as usize;
    (0..count)
        .map(|i| {
            let time = i as f32 / rate as f32;
            let share = time / LONG;
            let turns = LOW * time + (HIGH - LOW) * share * time / 2.0;
            let soft = 0.5 - 0.5 * (TAU * share).cos();
            (TAU * turns).sin() * soft
        })
        .collect()
}

struct Tones {
    tone: Vec<f32>,
    volume: f32,
    rate: u32,
    next: u64,
    anchors: Producer<Anchor>,
}

impl Tones {
    fn new(rate: u32, volume: f32) -> (Self, Consumer<Anchor>) {
        let (anchors, heard) = RingBuffer::new(64);
        let tones = Self {
            tone: tone(rate),
            volume: volume * volume,
            rate,
            next: 0,
            anchors,
        };
        (tones, heard)
    }
}

impl Sound for Tones {
    fn at(&mut self, at: Moment) {
        let place = self.next.saturating_mul(1_000_000) / u64::from(self.rate.max(1)) * 1000;
        let place = i64::try_from(place).unwrap_or(i64::MAX);
        // If nobody takes them, the ones before still tell where it is.
        self.anchors.push(Anchor { place, at }).ok();
    }

    fn frame(&mut self) -> [f32; 2] {
        let sample = TONES.iter().find_map(|start| {
            let start = u64::from(*start) * u64::from(self.rate) / 1000;
            let place = usize::try_from(self.next.checked_sub(start)?).ok()?;
            self.tone.get(place)
        });
        self.next += 1;
        [sample.copied().unwrap_or(0.0) * self.volume; 2]
    }
}

/// What the microphone heard.
#[derive(Default)]
struct Recording {
    sound: Vec<f32>,
    /// How far each piece is from where it would be if the first sample had been heard with the
    /// first of the tones, in nanoseconds.
    shifts: Vec<i64>,
}

impl Recording {
    /// `last` is the place of the tones where its last sample was heard. Before they start there
    /// is none.
    fn take(&mut self, sound: &[[f32; 1]], last: Option<i64>) {
        let Some(last) = last else {
            return;
        };
        self.sound.extend(sound.as_flattened());
        let long = self.sound.len() as u64 * 1_000_000_000 / u64::from(RATE);
        self.shifts
            .push(last - i64::try_from(long).unwrap_or(i64::MAX));
    }

    /// How late the tones came, in milliseconds.
    fn delay(mut self) -> Option<i64> {
        let middle = self.shifts.len() / 2;
        if self.shifts.is_empty() {
            return None;
        }
        let shift = *self.shifts.select_nth_unstable(middle).1 / 1_000_000;
        let tone = tone(RATE);
        let mut late: Vec<f32> = TONES
            .iter()
            .filter_map(|start| {
                let start = usize::try_from(i64::from(*start) - shift).ok()?;
                let from = start * RATE as usize / 1000;
                let window = LATEST * RATE as usize / 1000 + tone.len();
                let there = self.sound.get(from..)?;
                find(&tone, there.get(..window).unwrap_or(there))
            })
            .map(|samples| samples as f32 * 1000.0 / RATE as f32)
            .collect();
        late.sort_unstable_by(f32::total_cmp);
        let middle = *late.get(late.len() / 2)?;
        let agree = late
            .iter()
            .filter(|ms| (*ms - middle).abs() < AGREE)
            .count();
        (agree >= ENOUGH).then_some(middle.round() as i64)
    }
}

/// Where the sound looks the most like the tone, if it does.
fn find(tone: &[f32], sound: &[f32]) -> Option<usize> {
    let power = |sound: &[f32]| sound.iter().map(|s| s * s).sum::<f32>();
    let whole = power(tone);
    let alike = |piece: &[f32]| {
        let both: f32 = piece.iter().zip(tone).map(|(a, b)| a * b).sum();
        // A room can turn the wave upside down. What is too quiet is only the noise of the
        // microphone.
        both.abs() / (power(piece) * whole).sqrt().max(1e-3)
    };
    let places = sound.windows(tone.len()).map(alike).enumerate();
    let (place, best) = places.max_by(|a, b| a.1.total_cmp(&b.1))?;
    (best > ALIKE).then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a microphone hears when the tones come so many milliseconds late.
    fn room(late: impl Fn(usize) -> u32, loud: f32) -> Vec<[f32; 1]> {
        let mut seed = 3_u32;
        let mut sound: Vec<[f32; 1]> = (0..RATE as usize * 7)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                [((seed >> 16) as f32 / 32_768.0 - 1.0) * 0.01]
            })
            .collect();
        for (i, start) in TONES.iter().enumerate() {
            let from = (start + late(i)) as usize * RATE as usize / 1000;
            // The wall sends it back a little later.
            for (at, loud) in [(from, loud), (from + 300, loud * 0.4)] {
                for ([slot], tone) in sound[at..].iter_mut().zip(tone(RATE)) {
                    *slot += tone * loud;
                }
            }
        }
        sound
    }

    fn measure(sound: &[[f32; 1]]) -> Option<i64> {
        let mut recording = Recording::default();
        let mut place = 0;
        for piece in sound.chunks(160) {
            place += piece.len() as i64 * 1_000_000_000 / i64::from(RATE);
            recording.take(piece, Some(place));
        }
        recording.delay()
    }

    #[test]
    fn finds_how_late_the_tones_come() {
        for late in [0, 37, 180, 420] {
            for loud in [0.5, 0.03] {
                let found = measure(&room(|_| late, loud)).unwrap();
                assert!((found - i64::from(late)).abs() <= 1, "{late}: {found}");
            }
        }
    }

    #[test]
    fn says_nothing_if_it_is_not_sure() {
        // With headphones the microphone hears nothing.
        assert_eq!(measure(&room(|_| 50, 0.0)), None);
        // Each one at its own time.
        assert_eq!(measure(&room(|i| i as u32 * 40, 0.5)), None);
        assert_eq!(measure(&[]), None);
    }

    #[test]
    fn the_tones_are_as_loud_as_asked() {
        for (volume, wanted) in [(0.0, 0.0), (0.5, 0.25), (1.0, 1.0)] {
            let (mut tones, _anchors) = Tones::new(48_000, volume);
            let loudest = (0..48_000 * 6).map(|_| tones.frame()[0].abs());
            let loudest = loudest.fold(0.0, f32::max);
            assert!((loudest - wanted).abs() < 0.01, "{volume}: {loudest}");
        }
    }
}
