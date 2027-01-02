//! The voice of who sings, for others to hear it: ten times in a second, five packets of 20 ms
//! and the place of the song where they go. The program doesn't send them: it says them, and ymd
//! carries them.
//!
//! Only `sing` can do this, and only if it was asked with `--share`: a `Share` is made of its
//! arguments. What is not shared is never kept: it is silence from the moment it comes in.

use ropus::{Application, Bitrate, Channels, Encoder};

use crate::args::Sing;
use crate::clock::{Anchor, Clock, Moment};
use crate::events::{Kind, Told};
use crate::gate::Gate;
use crate::noise::Found;
use crate::noise::room::Room;
use crate::packets::{Packet, STEP, TOGETHER};
use crate::pitch::Reading;
use crate::resample::Resampler;
use crate::tracks::RATE;

/// Samples of a line.
const LINE: usize = STEP * TOGETHER;
/// How long the sound waits for the gate to know whether it is a voice: 180 ms. A reading comes
/// some 75 ms after its sound, and two are needed.
const LATE: usize = 180 * RATE as usize / 1000;
/// Bits in a second, and the largest packet: a line has to fit in 1 KB.
const BITS: u32 = 24_000;
const LARGEST: usize = 130;

const MS: i64 = 1_000_000;

/// Some of the voice, and where it goes.
#[derive(Debug, PartialEq)]
pub struct Shared<'a> {
    /// The place of the song of the first sample that comes out of the packets.
    pub ms: i64,
    /// None when nobody sings, or it is not shared.
    pub opus: &'a [Packet],
}

pub struct Share {
    on: bool,
    /// Nothing that was caught before this goes out.
    since: Moment,
    /// Samples in a second of the microphone.
    rate: u32,
    resampler: Resampler<1>,
    /// What waits to go out, and the number of its first sample since the microphone opened.
    tape: Vec<[f32; 1]>,
    first: i64,
    /// When each sample was caught. Its places are times of the tape.
    caught: Clock,
    gate: Gate,
    /// Takes the noise out, if it was asked. Without a microphone it has nothing to do.
    noise: Option<Room>,
    open: bool,
    /// It remembers the last sound, so it is made again for each voice that starts from nothing.
    encoder: Option<Encoder>,
    packets: Vec<Packet>,
}

impl Share {
    pub fn new(args: &Sing) -> Option<Self> {
        args.share.map(|on| Self {
            on,
            since: Moment(i64::MIN),
            rate: RATE,
            resampler: Resampler::new(RATE, RATE),
            tape: Vec::new(),
            first: 0,
            caught: Clock::default(),
            gate: Gate::default(),
            noise: args.clean.then(Room::default),
            open: false,
            encoder: None,
            packets: Vec::new(),
        })
    }

    /// The song starts from another place, with a microphone of so many samples in a second or
    /// with none.
    pub fn start(&mut self, rate: Option<u32>) {
        self.open = rate.is_some();
        self.rate = rate.unwrap_or(RATE);
        self.tape.clear();
        self.first = 0;
        self.caught = Clock::default();
        self.forget();
        if let Some(noise) = &mut self.noise {
            noise.jump(0);
        }
    }

    /// The microphone closes, and what it heard is forgotten.
    pub fn close(&mut self) {
        self.forget();
        if let Some(noise) = &mut self.noise {
            noise.rest();
        }
    }

    /// Nothing of what was heard until now can go out.
    fn forget(&mut self) {
        self.tape.fill([0.0]);
        self.resampler = Resampler::new(self.rate, RATE);
        self.gate.shut(self.end());
        self.encoder = None;
        self.packets.clear();
    }

    /// From a moment on it is shared, or it is not. What the microphone still has of before that
    /// doesn't count.
    pub fn turn(&mut self, on: bool, since: Moment) {
        if on != self.on {
            self.on = on;
            self.since = since;
            self.forget();
            let end = self.end();
            if let Some(noise) = &mut self.noise {
                *noise = Room::default();
                noise.jump(self.first);
                noise.starts(end);
            }
        }
    }

    /// Takes the next samples of the microphone, the last of them caught at that moment.
    pub fn hears(&mut self, sound: &[[f32; 1]], end: Moment) {
        let start = end.0.saturating_sub(nanos(sound.len(), self.rate));
        if self.on && start >= self.since.0 {
            self.resampler.push(sound, &mut self.tape);
        } else {
            let silence = vec![[0.0]; sound.len()];
            self.resampler.push(&silence, &mut self.tape);
            let end = self.end();
            if let Some(noise) = &mut self.noise {
                noise.starts(end);
            }
        }
        let behind = nanos(self.resampler.behind(), self.rate);
        self.anchor(Moment(end.0.saturating_sub(behind)));
    }

    /// There is no microphone: until now there was silence.
    pub fn rests(&mut self, now: Moment) {
        let Some(place) = self.caught.place(now) else {
            return self.anchor(now);
        };
        let end = usize::try_from(samples(place) - self.first).unwrap_or(0);
        // More than this is a computer that slept.
        if end < self.tape.len() + RATE as usize {
            self.tape.resize(end.max(self.tape.len()), [0.0]);
        }
        self.anchor(now);
    }

    fn anchor(&mut self, at: Moment) {
        let place = nanos(usize::try_from(self.end()).unwrap_or(0), RATE);
        self.caught.anchor(Anchor { place, at });
    }

    /// The number of the sample that comes next.
    fn end(&self) -> i64 {
        self.first + self.tape.len() as i64
    }

    /// Takes what `leak` left of what was heard at a moment, and whether it knew how much of the
    /// song arrives. `found` is what there was once the noise was out.
    pub fn reads(&mut self, reading: Reading, known: bool, found: Option<Found>, at: Moment) {
        let Some(place) = self.caught.place(at).filter(|_| self.on).map(samples) else {
            return;
        };
        let Some(found) = found else {
            return self.gate.hears(place, reading, known);
        };
        self.gate.finds(place, reading, known, found.voice);
        if let Some(noise) = &mut self.noise {
            noise.reads(place, found);
        }
    }

    /// Takes the first samples of those that wait, without the noise if it was asked.
    fn take(&mut self, count: usize) -> Vec<[f32; 1]> {
        let heard = self.on && self.open;
        let noise = self.noise.as_mut().filter(|_| heard);
        let clean = noise.map(|noise| noise.clean(&self.tape, count));
        let taken = self.tape.drain(..count);
        self.first += count as i64;
        clean.unwrap_or_else(|| taken.collect())
    }

    /// The next of the voice, once there is enough. `clock` is that of the song, and `delay` how
    /// late the voice comes, in milliseconds.
    pub fn next(&mut self, clock: &Clock, delay: i64) -> Result<Option<Shared<'_>>, Told> {
        while self.tape.len() >= LINE + LATE {
            let ms = self.place(clock).map(|ms| ms - delay);
            // What was heard before the song sounded is of nobody.
            let Some(ms) = ms.filter(|ms| *ms >= 0) else {
                self.take(STEP);
                continue;
            };
            let first = self.first;
            let mut sound = self.take(LINE);
            self.gate.pass(first, &mut sound);
            self.packets.clear();
            if sound.iter().any(|[sample]| *sample != 0.0) {
                self.pack(sound.as_flattened())?;
            }
            let opus = &self.packets;
            return Ok(Some(Shared { ms, opus }));
        }
        Ok(None)
    }

    /// Where the first sample that waits goes, in milliseconds. The encoder is a little late.
    fn place(&self, clock: &Clock) -> Option<i64> {
        let first = nanos(usize::try_from(self.first).ok()?, RATE);
        let place = clock.place(self.caught.moment(first)?)?;
        Some((place - LOOKAHEAD + MS / 2).div_euclid(MS))
    }

    fn pack(&mut self, sound: &[f32]) -> Result<(), Told> {
        let failed = |why: String| Told::new(Kind::Internal, why);
        let encoder = match &mut self.encoder {
            Some(encoder) => encoder,
            none => none.insert(encoder().map_err(|e| failed(format!("no encoder: {e}")))?),
        };
        for step in sound.as_chunks::<STEP>().0 {
            let mut packet = [0; LARGEST];
            let size = encoder
                .encode_float(step, &mut packet)
                .map_err(|e| failed(format!("a packet was not made: {e}")))?;
            let packet = packet.get(..size).and_then(Packet::new);
            self.packets
                .push(packet.ok_or_else(|| failed("a packet has a wrong size".into()))?);
        }
        Ok(())
    }
}

/// What the encoder puts before the sound at 48 kHz, 312 samples, in nanoseconds.
const LOOKAHEAD: i64 = 6_500_000;

pub fn encoder() -> Result<Encoder, ropus::EncoderBuildError> {
    Encoder::builder(RATE, Channels::Mono, Application::Voip)
        // Only the highest one looks at the sound to tell a long note from a word: each is packed
        // in its own way, and a note that is lost is made up much better. It is not slower.
        .complexity(10)
        .bitrate(Bitrate::Bits(BITS))
        .vbr(true)
        .vbr_constraint(true)
        .build()
}

/// How long so many samples are, in nanoseconds.
fn nanos(samples: usize, rate: u32) -> i64 {
    let nanos = samples as u128 * 1_000_000_000 / u128::from(rate.max(1));
    i64::try_from(nanos).unwrap_or(i64::MAX)
}

/// How many samples there are until a time of the tape.
fn samples(nanos: i64) -> i64 {
    let samples = i128::from(nanos) * i128::from(RATE) / 1_000_000_000;
    i64::try_from(samples).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{self, Args};
    use crate::packets::Unpacker;
    use std::f32::consts::TAU;
    use std::ffi::OsString;

    const VOICE: Reading = Reading {
        note: Some(57.0),
        level: 0.7,
    };

    fn sing(line: &str) -> Sing {
        let line = format!("sing --protocol 1 --song s {line}");
        match args::parse(line.split_whitespace().map(OsString::from)) {
            Ok(Args::Sing(sing)) => sing,
            other => unreachable!("{other:?}"),
        }
    }

    fn at(ms: i64) -> Moment {
        Moment(ms * MS)
    }

    /// Somebody who sings a tone in a microphone of 48 kHz, 10 ms each time.
    struct Singer {
        share: Share,
        clean: bool,
        clock: Clock,
        ms: i64,
    }

    impl Singer {
        /// The song sounds since the start.
        fn new(line: &str) -> Self {
            let args = sing(line);
            let mut share = Share::new(&args).unwrap();
            share.start(Some(RATE));
            let mut clock = Clock::default();
            clock.anchor(Anchor {
                place: 0,
                at: at(0),
            });
            Self {
                share,
                clean: args.clean,
                clock,
                ms: 0,
            }
        }

        /// Sings for some time, and gives what goes out.
        fn sings(&mut self, hertz: f32, ms: i64, reading: Reading) -> Vec<(i64, Vec<Packet>)> {
            let mut out = Vec::new();
            for _ in 0..ms / 10 {
                let sample = |i: i64| {
                    let time = (self.ms * 48 + i) as f32 / RATE as f32;
                    [(TAU * hertz * time).sin() * 0.3]
                };
                let sound: Vec<[f32; 1]> = (0..480).map(sample).collect();
                self.ms += 10;
                self.share.hears(&sound, at(self.ms));
                if self.ms % 30 == 0 {
                    let sings = reading.note.is_some();
                    let found = self.clean.then_some(Found {
                        note: sings,
                        voice: sings,
                    });
                    self.share.reads(reading, true, found, at(self.ms - 70));
                }
                while let Some(line) = self.share.next(&self.clock, 0).unwrap() {
                    out.push((line.ms, line.opus.to_vec()));
                }
            }
            out
        }
    }

    /// What others hear.
    fn heard(lines: &[(i64, Vec<Packet>)]) -> Vec<f32> {
        let mut unpacker = Unpacker::new().unwrap();
        let mut sound = Vec::new();
        for (_, packets) in lines {
            for packet in packets {
                sound.extend(unpacker.sound(packet).unwrap().unwrap());
            }
            sound.resize(sound.len() + (TOGETHER - packets.len()) * STEP, 0.0);
        }
        sound
    }

    /// How loud a tone is in a sound.
    fn tone(sound: &[f32], hertz: f32) -> f32 {
        let (mut a, mut b) = (0.0, 0.0);
        for (i, sample) in sound.iter().enumerate() {
            let (sin, cos) = (TAU * hertz * i as f32 / RATE as f32).sin_cos();
            (a, b) = (a + sample * sin, b + sample * cos);
        }
        2.0 * a.hypot(b) / sound.len() as f32
    }

    #[test]
    fn only_with_its_argument_there_is_something_to_share() {
        assert!(Share::new(&sing("")).is_none());
        assert!(!Share::new(&sing("--share 0")).unwrap().on);
        assert!(Share::new(&sing("--share 1")).unwrap().on);
    }

    #[test]
    fn a_line_every_100_ms_with_its_place() {
        let mut singer = Singer::new("--share 1");
        let lines = singer.sings(220.0, 3000, VOICE);
        // The first ones wait, and 6 ms of the first are before the song.
        assert_eq!(lines.len(), 28);
        let first = lines[0].0;
        assert!((0..20).contains(&first), "{first}");
        for (i, (ms, packets)) in lines.iter().enumerate() {
            assert_eq!(*ms, first + 100 * i as i64);
            assert_eq!(packets.len(), 5);
        }
        let sound = heard(&lines);
        assert!((tone(&sound[48_000..], 220.0) - 0.3).abs() < 0.05);
        // The delay moves it.
        singer.sings(220.0, 100, VOICE);
        singer.share.hears(&[[0.1]; LINE], at(3200));
        let place = singer.share.next(&singer.clock, 300).unwrap().unwrap().ms;
        assert_eq!(place, first + 2900 - 300);
    }

    #[test]
    fn who_is_silent_sends_nothing() {
        let mut singer = Singer::new("--share 1");
        let silence = Reading {
            note: None,
            level: 0.0,
        };
        let lines = singer.sings(220.0, 1000, silence);
        assert_eq!(lines.len(), 8);
        assert!(lines.iter().all(|(_, packets)| packets.is_empty()));
    }

    #[test]
    fn once_it_is_cut_nothing_of_before_goes_out() {
        cut(Singer::new("--share 1"));
    }

    #[test]
    fn without_the_noise_nothing_goes_out_either() {
        cut(Singer::new("--share 1 --clean 1"));
    }

    fn cut(mut singer: Singer) {
        let before = singer.sings(220.0, 1050, VOICE);
        assert_eq!(before.last().unwrap().1.len(), 5);
        // 230 ms of voice wait in the tape.
        singer.share.turn(false, at(singer.ms));
        assert!(singer.share.tape.iter().all(|sample| *sample == [0.0]));
        let muted = singer.sings(330.0, 1000, VOICE);
        assert_eq!(muted.len(), 10);
        assert!(muted.iter().all(|(_, packets)| packets.is_empty()));
        // The place goes on as if nothing had happened.
        assert_eq!(muted[0].0, before.last().unwrap().0 + 100);

        singer.share.turn(true, at(singer.ms));
        let after = singer.sings(440.0, 1000, VOICE);
        let sound = heard(&after);
        assert!(tone(&sound, 440.0) > 0.1);
        for hertz in [220.0, 330.0] {
            assert!(tone(&sound, hertz) < 0.003, "{}", tone(&sound, hertz));
        }
        // Not even in the first packet, where the encoder keeps what was before.
        let first = after.iter().position(|(_, packets)| !packets.is_empty());
        let start = first.unwrap() * LINE;
        let first = &sound[start..start + 2 * STEP];
        assert!(tone(first, 220.0) < 0.01, "{}", tone(first, 220.0));
    }

    #[test]
    fn what_the_microphone_still_has_of_the_cut_does_not_go_out() {
        let mut singer = Singer::new("--share 0");
        singer.sings(330.0, 1000, VOICE);
        singer.share.turn(true, at(singer.ms + 100));
        let mut after = singer.sings(330.0, 100, VOICE);
        after.extend(singer.sings(440.0, 1000, VOICE));
        let sound = heard(&after);
        assert!(tone(&sound, 440.0) > 0.1);
        assert!(tone(&sound, 330.0) < 0.003, "{}", tone(&sound, 330.0));
    }

    #[test]
    fn another_place_of_the_song_starts_from_nothing() {
        let mut singer = Singer::new("--share 1");
        singer.sings(220.0, 1050, VOICE);
        singer.share.start(Some(RATE));
        assert_eq!(singer.share.next(&singer.clock, 0).unwrap(), None);
        let after = singer.sings(440.0, 1000, VOICE);
        assert!(tone(&heard(&after), 220.0) < 0.003);
        assert!((1040..1070).contains(&after[0].0), "{}", after[0].0);
    }

    #[test]
    fn the_noise_is_out_and_the_voice_is_not() {
        const AIR: Reading = Reading {
            note: None,
            level: 0.6,
        };
        // A machine that hums, for the room. It has no note, so it is learned.
        let mut singer = Singer::new("--share 1 --clean 1");
        let alone = singer.sings(4000.0, 2000, AIR);
        assert!(alone.iter().all(|(_, packets)| packets.is_empty()));
        // With somebody, it is no longer there.
        let sung = heard(&singer.sings(4000.0, 1000, VOICE));
        let left = tone(&sung[24_000..], 4000.0);
        assert!(left < 0.06, "{left}");

        // It is known after a pause, and not after the voice was cut.
        singer.share.close();
        singer.share.start(Some(RATE));
        let left = tone(&heard(&singer.sings(4000.0, 1000, VOICE)), 4000.0);
        assert!(left < 0.06, "{left}");
        singer.share.turn(false, at(singer.ms));
        singer.share.turn(true, at(singer.ms));
        let left = tone(&heard(&singer.sings(4000.0, 1000, VOICE)), 4000.0);
        assert!(left > 0.1, "{left}");
        // And then as soon as the first time: the silence of the cut is not the room.
        singer.sings(4000.0, 800, AIR);
        let left = tone(&heard(&singer.sings(4000.0, 1000, VOICE))[24_000..], 4000.0);
        assert!(left < 0.06, "{left}");
    }

    #[test]
    fn without_a_microphone_the_place_is_still_told() {
        let mut singer = Singer::new("--share 1");
        let mut places = Vec::new();
        for ms in (0..2000).step_by(10) {
            singer.share.rests(at(ms));
            let line = singer.share.next(&singer.clock, 0).unwrap();
            places.extend(line.map(|line| {
                assert!(line.opus.is_empty());
                line.ms
            }));
        }
        assert_eq!(places.len(), 17);
        assert!(places.is_sorted_by(|a, b| b - a == 100), "{places:?}");
    }
}
