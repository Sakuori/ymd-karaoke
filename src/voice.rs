//! The voice of somebody else as sound, each packet in its place of the song. What was lost is
//! made up for a moment, and then there is silence. It never makes a noise that hurts.

use crate::arrivals::{Arrivals, MS};
use crate::events::Told;
use crate::packets::{STEP, Unpacker};
use crate::reel::Reel;
use crate::tracks::RATE;

/// A packet goes right after the one before if its place is not further than this. After anything
/// that was not the voice it goes to its exact place, so this is all that it can be out of it.
const TREMBLES: i64 = 10 * MS;
/// The packets that are made up when they are lost, each one quieter.
const MADE_UP: u32 = 5;
/// The decoder needs some of what was before a place to be right in it.
const WARM: i64 = 60 * MS;
/// Samples in which a sound that was cut joins what comes after.
const JOIN: usize = 240;

const LONG: i64 = STEP as i64;

pub struct Voice {
    unpacker: Unpacker,
    limiter: Limiter,
    sound: Reel<1>,
    /// The last sample of it, before it was made less loud.
    last: f32,
    /// The number of the last step that was used.
    used: u64,
    /// Packets that were made up since the last good one.
    lost: u32,
}

impl Voice {
    pub fn new() -> Result<Self, Told> {
        Ok(Self {
            unpacker: Unpacker::new()?,
            limiter: Limiter::default(),
            sound: Reel::new(0),
            last: 0.0,
            used: 0,
            lost: MADE_UP,
        })
    }

    /// Goes on from another place, with what is remembered.
    pub fn jump(&mut self, place: i64) -> Result<(), Told> {
        self.unpacker = Unpacker::new()?;
        self.sound = Reel::new(place - WARM);
        self.last = 0.0;
        self.used = 0;
        self.lost = MADE_UP;
        Ok(())
    }

    pub fn sound(&self) -> &Reel<1> {
        &self.sound
    }

    pub fn forget(&mut self, before: i64) {
        self.sound.forget(before);
    }

    /// Makes sure that there is sound until a place. What arrives later for it is not used.
    pub fn until(&mut self, place: i64, arrivals: &Arrivals) -> Result<(), Told> {
        while self.sound.end() < place {
            let end = self.sound.end();
            let Some(step) = arrivals.after(self.used, end) else {
                self.make_up(STEP)?;
                continue;
            };
            let away = step.place - end;
            let trembles = if self.lost == 0 { TREMBLES } else { 0 };
            if away > trembles {
                self.make_up(usize::try_from(away).map_or(STEP, |away| away.min(STEP)))?;
                continue;
            }
            self.used = step.number;
            let Some(packet) = &step.packet else {
                let long = usize::try_from(away + LONG).unwrap_or(0);
                self.silence(long);
                continue;
            };
            let Some(sound) = self.unpacker.sound(packet)? else {
                self.make_up(STEP)?;
                continue;
            };
            // The start of one that came late is over.
            let over = if away < -trembles { -away } else { 0 };
            let over = usize::try_from(over).unwrap_or(0);
            let cut = over > 0 || self.lost > 0;
            self.lost = 0;
            self.add(sound.get(over..).unwrap_or_default(), cut);
        }
        Ok(())
    }

    fn silence(&mut self, long: usize) {
        let cut = self.lost < MADE_UP;
        self.lost = MADE_UP;
        self.add(&vec![0.0; long], cut);
    }

    fn make_up(&mut self, long: usize) -> Result<(), Told> {
        if self.lost >= MADE_UP {
            self.silence(long);
            return Ok(());
        }
        let mut sound = self.unpacker.guess()?.unwrap_or([0.0; STEP]);
        for (i, sample) in sound.iter_mut().enumerate() {
            let gone = self.lost as f32 + i as f32 / STEP as f32;
            *sample *= 1.0 - gone / MADE_UP as f32;
        }
        self.lost += 1;
        self.add(sound.get(..long).unwrap_or(&sound), false);
        Ok(())
    }

    /// What was cut joins what was before, so that it doesn't click.
    fn add(&mut self, sound: &[f32], cut: bool) {
        let step = match sound.first() {
            Some(first) if cut => self.last - sane(*first),
            _ => 0.0,
        };
        let (last, limiter) = (&mut self.last, &mut self.limiter);
        self.sound.add(sound.iter().enumerate().map(|(i, sample)| {
            let left = JOIN.saturating_sub(i) as f32 / JOIN as f32;
            *last = sane(sane(*sample) + step * left);
            // After it is joined: two sounds together can be louder than both.
            [limiter.limit(*last)]
        }));
    }
}

/// The decoder never gives anything else, but if it did it would stay in the power of the limiter,
/// and nobody would hear anything more.
fn sane(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Keeps a sound from being loud: neither a sample nor some of them together go over a limit. A
/// voice is hardly ever there.
#[derive(Default)]
struct Limiter {
    /// The loudest of the last samples, and their power.
    peak: f32,
    power: f32,
}

/// The most that a sample is, and the most for all of them: -12 decibels, as a loud song.
const PEAK: f32 = 0.6;
const LOUD: f32 = 0.25;
/// How long the loudest sample is remembered, and those that are looked at together, in samples.
const REMEMBERS: f32 = 0.1 * RATE as f32;
const TOGETHER: f32 = 0.03 * RATE as f32;

impl Limiter {
    fn limit(&mut self, sample: f32) -> f32 {
        let sample = sane(sample);
        self.peak = sample.abs().max(self.peak * (1.0 - 1.0 / REMEMBERS));
        self.power += (sample * sample - self.power) / TOGETHER;
        let peak = PEAK / self.peak.max(PEAK);
        let loud = LOUD / self.power.sqrt().max(LOUD);
        sample * peak.min(loud)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrivals::Line;
    use crate::arrivals::tests::line;
    use crate::packets::Packet;
    use crate::share::encoder;
    use std::f32::consts::TAU;

    /// Lines of somebody who sings, from the start of the song on.
    fn sung(sample: impl Fn(usize) -> f32, lines: usize) -> Vec<(i64, Vec<String>)> {
        let mut encoder = encoder().unwrap();
        let mut packet = |step: usize| {
            let sound: Vec<f32> = (0..STEP).map(|i| sample(step * STEP + i)).collect();
            let mut bytes = [0; 400];
            let size = encoder.encode_float(&sound, &mut bytes).unwrap();
            let text = serde_json::to_value(Packet::new(&bytes[..size]).unwrap()).unwrap();
            text.as_str().unwrap().to_owned()
        };
        (0..lines)
            .map(|line| {
                (
                    line as i64 * 100,
                    (0..5).map(|i| packet(line * 5 + i)).collect(),
                )
            })
            .collect()
    }

    /// A vowel.
    fn tone(i: usize) -> f32 {
        let turn = TAU * 220.0 * i as f32 / RATE as f32;
        let tones = (1..8).map(|h| (turn * h as f32).sin() / h as f32);
        tones.sum::<f32>() * 0.25
    }

    fn arrive(lines: &[(i64, Vec<String>)], skip: impl Fn(i64) -> bool) -> Arrivals {
        let mut arrivals = Arrivals::default();
        for (ms, opus) in lines.iter().filter(|(ms, _)| !skip(*ms)) {
            arrivals.take(Line::read(*ms, opus).unwrap());
        }
        arrivals
    }

    fn play(arrivals: &Arrivals, ms: i64) -> Vec<f32> {
        let mut voice = Voice::new().unwrap();
        voice.jump(0).unwrap();
        voice.until(ms * MS, arrivals).unwrap();
        let sound = (0..ms * MS).map(|place| voice.sound().sum(place, &[1.0]));
        sound.collect::<Vec<_>>().into_flattened()
    }

    fn loud(sound: &[f32], from: usize, to: usize) -> f32 {
        let part = &sound[from * MS as usize..to * MS as usize];
        (part.iter().map(|s| s * s).sum::<f32>() / part.len() as f32).sqrt()
    }

    /// The largest step between two samples.
    fn click(sound: &[f32]) -> f32 {
        let steps = sound.windows(2).map(|pair| (pair[0] - pair[1]).abs());
        steps.fold(0.0, f32::max)
    }

    #[test]
    fn what_is_lost_is_made_up_and_then_there_is_silence() {
        let lines = sung(tone, 20);
        let whole = play(&arrive(&lines, |_| false), 2000);
        assert!((loud(&whole, 200, 2000) - 0.212).abs() < 0.03);
        // A line, and many of them.
        let sound = play(
            &arrive(&lines, |ms| ms == 500 || (1000..1600).contains(&ms)),
            2000,
        );
        assert!(loud(&sound, 500, 540) > 0.05);
        assert!(loud(&sound, 620, 1000) > 0.18);
        assert!(loud(&sound, 1000, 1040) > 0.05);
        assert_eq!(loud(&sound, 1120, 1580), 0.0);
        assert!(loud(&sound, 1650, 2000) > 0.18);
        assert!(click(&sound) < 2.0 * click(&whole), "{}", click(&sound));
    }

    #[test]
    fn a_line_with_nothing_is_silence_at_once() {
        let mut lines = sung(tone, 10);
        let usual = click(&play(&arrive(&lines, |_| false), 1000));
        for (_, opus) in &mut lines[5..] {
            opus.clear();
        }
        let sound = play(&arrive(&lines, |_| false), 1000);
        assert!(loud(&sound, 400, 500) > 0.18);
        // Only what it takes not to click.
        assert_eq!(loud(&sound, 505, 1000), 0.0);
        assert!(click(&sound) < 1.2 * usual, "{}", click(&sound));
    }

    #[test]
    fn a_packet_that_is_not_one_is_as_if_it_was_lost() {
        let mut arrivals = Arrivals::default();
        for ms in (0..1000).step_by(100) {
            arrivals.take(line(ms, 5));
        }
        let sound = play(&arrivals, 1200);
        assert_eq!(sound.len(), 57_600);
    }

    #[test]
    fn what_is_not_a_number_does_not_stay() {
        let sane = |sample: f32| sample.abs() <= PEAK;
        for strange in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            f32::MIN,
        ] {
            let mut limiter = Limiter::default();
            assert_eq!(limiter.limit(0.1), 0.1);
            assert!(sane(limiter.limit(strange)), "{strange}");
            // A second later it is as if it had never come.
            let after = (0..RATE).map(|_| limiter.limit(0.1)).last();
            assert_eq!(after, Some(0.1), "{strange}");

            // Nor does it get out through what joins two sounds.
            let mut voice = Voice::new().unwrap();
            voice.add(&[0.1, strange], false);
            voice.add(&[0.1; 480], true);
            for place in 0..482 {
                let [sample] = voice.sound.sum(place, &[1.0]);
                assert!(sane(sample), "{strange} at {place}: {sample}");
            }
            // And once they are joined the second one is heard.
            assert!(voice.sound.sum(481, &[1.0]) > [0.05], "{strange}");
        }
    }

    #[test]
    fn after_a_hole_it_goes_to_its_exact_place() {
        // From a line on, all of them come 7 ms later than they should.
        let mut lines = sung(tone, 12);
        for (ms, _) in &mut lines[6..] {
            *ms += 7;
        }
        // How much later the tone is, as near to those 7 ms as it can be: it is the same again
        // each 4.5 ms. The encoder puts 6.5 ms before it.
        let late = |skip: i64| {
            let sound = play(&arrive(&lines, |ms| ms == skip), 1100);
            let alike = |late: i64| -> f32 {
                let places = 750 * MS..1050 * MS;
                let pairs = places.map(|i| (sound[i as usize], tone((i - 312 - late) as usize)));
                pairs.map(|(a, b)| a * b).sum()
            };
            let near = 7 * MS - 109..7 * MS + 109;
            let best = near.max_by(|a, b| alike(*a).total_cmp(&alike(*b)));
            best.unwrap() as f32 / MS as f32
        };
        // While the voice goes on nothing moves, and after a hole it is right.
        assert!((late(-1) - 7.0).abs() > 1.0, "{}", late(-1));
        assert!((late(607) - 7.0).abs() < 0.2, "{}", late(607));
    }

    #[test]
    fn a_noise_never_hurts() {
        let square = |i: usize| if i % 100 < 50 { 1.0 } else { -1.0 };
        let noise = |i: usize| ((i * 7919) % 2001) as f32 / 1000.0 - 1.0;
        for (name, lines) in [("square", sung(square, 20)), ("noise", sung(noise, 20))] {
            // Each one can start before the end of the last one, and then they are joined.
            for each in [100, 99, 90, 85, 75, 71, 50] {
                let mut lines = lines.clone();
                for (i, (ms, _)) in (0..).zip(&mut lines) {
                    *ms = i * each;
                }
                let end = 20 * each;
                let sound = play(&arrive(&lines, |_| false), end);
                let peak = sound
                    .iter()
                    .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
                assert!(peak <= PEAK * 1.0001, "{name} {each}: {peak}");
                // The first moment is over before anybody hears that it is loud.
                let loud = loud(&sound, 100, end as usize);
                assert!(loud < LOUD * 1.1, "{name} {each}: {loud}");
            }
        }
    }
}
