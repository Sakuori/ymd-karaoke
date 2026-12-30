//! Plays the music of the song that is here with the voice of somebody who sings it somewhere
//! else, each one in its place. `Follower` does it with no device nor clock, and `run` is the
//! thread that gives it to one.
//!
//! The places are those of the song of the host, in samples of 48 kHz. The copy that is here can
//! start sooner or later, and only `Band` knows it.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use crate::arrivals::{Arrivals, Line, MS};
use crate::events::Told;
use crate::pace::{GIVEN, Next, Pace};
use crate::pcm::Frame;
use crate::player::{Both, Pieces};
use crate::reel::Reel;
use crate::resample::{AROUND, Between, Resampler};
use crate::tracks::{Playing, RATE, Track};
use crate::voice::Voice;

/// The samples of a block, 10 ms. Each one is given whole, and fades last as long.
pub const BLOCK: usize = 480;
/// What it needs of the sound around a place.
const NEAR: i64 = AROUND as i64;
/// If the voice ends this close to the end of the song, the song is heard until its end.
const ENDING: i64 = 2000 * MS;
/// How long it waits for a line before it looks at the device.
const TICK: Duration = Duration::from_millis(5);
/// If the voice stops before there is enough to start, it waits for this long, and never for more
/// than the second one.
const PATIENCE: Duration = Duration::from_secs(2);
const ENOUGH: Duration = Duration::from_secs(4);

/// The music, from any place.
pub trait Music {
    fn jump(&mut self, place: i64) -> Result<(), Told>;
    /// Adds what comes next.
    fn next(&mut self, music: &mut Reel<2>) -> Result<(), Told>;
}

/// The track that is here.
pub struct Band<'a> {
    track: &'a Track,
    /// How much later it starts than that of the host.
    shift: i64,
    playing: Option<Playing<'a>>,
    /// The frames of silence before it.
    before: usize,
    frames: Vec<Frame>,
}

impl<'a> Band<'a> {
    pub fn new(track: &'a Track, shift: i64) -> Self {
        Self {
            track,
            shift,
            playing: None,
            before: 0,
            frames: Vec::new(),
        }
    }
}

impl Music for Band<'_> {
    fn jump(&mut self, place: i64) -> Result<(), Told> {
        let start = place + self.shift;
        self.before = usize::try_from(-start).unwrap_or(0);
        self.playing = Some(self.track.from(u64::try_from(start).unwrap_or(0))?);
        Ok(())
    }

    fn next(&mut self, music: &mut Reel<2>) -> Result<(), Told> {
        let silence = self.before.min(RATE as usize);
        if silence > 0 {
            self.before -= silence;
            music.add(std::iter::repeat_n([0.0; 2], silence));
            return Ok(());
        }
        self.frames.clear();
        let more = match &mut self.playing {
            Some(playing) => playing.next(&mut self.frames)?,
            None => false,
        };
        if !more {
            // After its end there is silence.
            self.frames.resize(BLOCK, [0.0; 2]);
        }
        music.add(self.frames.drain(..));
        Ok(())
    }
}

/// What there is to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Turn {
    /// There is a block. It starts at that place, and goes on at that speed.
    Sounds { place: f64, speed: f64 },
    /// There is not enough voice to start.
    Gathers,
    /// The voice stopped coming.
    Waits,
    /// The song is over at that place.
    Ends(i64),
}

pub struct Follower<M> {
    music: M,
    played: Reel<2>,
    voice: Voice,
    arrivals: Arrivals,
    between: Between,
    pace: Pace,
    /// The place of the next block, once it plays.
    place: Option<f64>,
    /// The sound of the next block comes from nothing.
    comes: bool,
    /// How much voice it needs to start, and the place where it stopped, if it did.
    start: i64,
    after: i64,
    /// Where the song ends.
    length: i64,
    /// No more voice will come.
    over: bool,
}

/// Where and how to start.
#[derive(Debug, Clone, Copy)]
pub struct Start {
    /// How much voice it waits for.
    pub voice: i64,
    /// It does not go back a little from here, if it was waiting for the voice.
    pub after: Option<i64>,
    /// How long the song is.
    pub length: i64,
}

impl<M: Music> Follower<M> {
    pub fn new(music: M, start: Start) -> Result<Self, Told> {
        Ok(Self {
            music,
            played: Reel::new(0),
            voice: Voice::new()?,
            arrivals: Arrivals::default(),
            between: Between::default(),
            pace: match start.after {
                Some(_) => Pace::again(start.voice),
                None => Pace::new(start.voice),
            },
            place: None,
            comes: true,
            start: start.voice,
            after: start.after.unwrap_or(0),
            length: start.length,
            over: false,
        })
    }

    pub fn take(&mut self, line: Line) {
        if !self.over {
            self.arrivals.take(line);
        }
    }

    pub fn end(&mut self) {
        self.over = true;
    }

    /// Leaves in `block` what sounds next, if something does.
    pub fn next(&mut self, block: &mut Vec<Both>) -> Result<Turn, Told> {
        block.clear();
        let Some(newest) = self.arrivals.newest() else {
            let turn = if self.over {
                Turn::Ends(0)
            } else {
                Turn::Gathers
            };
            return Ok(turn);
        };
        let place = match self.place {
            Some(place) => place,
            None => match self.first(newest) {
                Some(place) => self.go(place)?,
                None => return Ok(Turn::Gathers),
            },
        };
        let end = self.ends(newest);
        if place as i64 >= end {
            return Ok(Turn::Ends(end));
        }
        let (mut speed, mut jump) = (1.0, None);
        if !self.over {
            match self.pace.next(newest, place as i64, BLOCK as i64) {
                Next::Go(now) => speed = now,
                Next::Jump(to) => jump = Some(to.max(0)),
                Next::Wait => return Ok(Turn::Waits),
            }
        }
        let after = place + BLOCK as f64 * speed;
        self.fill(place, after)?;
        for i in 0..BLOCK {
            let at = place + i as f64 * speed;
            let weights = self.between.at(at);
            let from = at as i64 + 1 - NEAR;
            let [voice] = self.voice.sound().sum(from, weights);
            let [left, right] = self.played.sum(from, weights);
            block.push([voice, voice, left, right]);
        }
        let goes = jump.is_some() || after as i64 >= end;
        fade(block, self.comes, goes);
        self.comes = goes;
        match jump {
            Some(to) => {
                self.go(to)?;
            }
            None => self.place = Some(after),
        }
        Ok(Turn::Sounds { place, speed })
    }

    /// Where it starts, once there is enough.
    fn first(&self, newest: i64) -> Option<i64> {
        let oldest = self.arrivals.oldest()?;
        let place = if self.over {
            oldest
        } else {
            (newest - self.start).max(oldest)
        };
        // A little back is what was already heard. Far back, the singer is somewhere else.
        let goes_back = (place + 1..place + 3000 * MS).contains(&self.after);
        let place = if goes_back { self.after } else { place };
        (self.over || newest - place >= self.start).then_some(place)
    }

    /// If the singer left before the end, it is over with the voice.
    fn ends(&self, newest: i64) -> i64 {
        if self.over && newest + ENDING < self.length {
            newest
        } else {
            self.length
        }
    }

    fn go(&mut self, place: i64) -> Result<f64, Told> {
        self.voice.jump(place)?;
        self.played = Reel::new(place - NEAR);
        self.music.jump(place - NEAR)?;
        self.place = Some(place as f64);
        Ok(place as f64)
    }

    /// Gets ready all the sound that a block needs, and forgets the one before it.
    fn fill(&mut self, from: f64, to: f64) -> Result<(), Told> {
        let (from, to) = (from as i64 - NEAR, to as i64 + 1 + NEAR);
        self.voice.forget(from);
        self.voice.until(to, &self.arrivals)?;
        self.played.forget(from);
        while self.played.end() < to {
            self.music.next(&mut self.played)?;
        }
        Ok(())
    }
}

fn fade(block: &mut [Both], comes: bool, goes: bool) {
    let long = block.len() as f32;
    for (i, frame) in block.iter_mut().enumerate() {
        let share = i as f32 / long;
        let comes = if comes { share } else { 1.0 };
        let goes = if goes { 1.0 - share } else { 1.0 };
        *frame = frame.map(|sample| sample * comes * goes);
    }
}

/// What the thread is told.
pub enum Come {
    Line(Line),
    /// No more voice will come.
    End,
}

/// What it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// The voice stopped coming, and there is no more sound.
    Waits,
    /// The song is over at this place, in milliseconds.
    Ends(i64),
}

/// Follows the voice that comes until it stops, for a device of so many frames in a second.
pub fn run(
    mut follower: Follower<impl Music>,
    rate: u32,
    come: &Receiver<Come>,
    news: &Sender<News>,
    mut pieces: Pieces,
) -> Result<(), Told> {
    let mut resampler = Resampler::new(RATE, rate);
    let (mut block, mut ready) = (Vec::with_capacity(BLOCK), Vec::new());
    let most = BLOCK * rate as usize / RATE as usize + 2;
    // Nobody listens when it is being closed.
    let tell = |what| news.send(what).unwrap_or(());
    let since = Instant::now();
    let mut last = since;
    while !pieces.closed() {
        let mut next = match come.recv_timeout(TICK) {
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            come => come.ok(),
        };
        while let Some(what) = next {
            match what {
                Come::Line(line) => {
                    last = Instant::now();
                    follower.take(line);
                }
                Come::End => follower.end(),
            }
            next = match come.try_recv() {
                Err(TryRecvError::Disconnected) => return Ok(()),
                come => come.ok(),
            };
        }
        while pieces.have_room(most) {
            let turn = follower.next(&mut block)?;
            let Turn::Sounds { place, speed } = turn else {
                match turn {
                    Turn::Gathers if last.elapsed() < PATIENCE && since.elapsed() < ENOUGH => {
                        break;
                    }
                    Turn::Ends(place) => {
                        tell(News::Ends(place / MS));
                        return Ok(());
                    }
                    _ => {
                        tell(News::Waits);
                        return Ok(());
                    }
                }
            };
            // The first frame that comes out is of some before those that go in.
            let first = place - resampler.behind() as f64 * speed;
            resampler.push(&block, &mut ready);
            let first = (first.max(0.0) * f64::from(rate) / f64::from(RATE)) as u64;
            if !pieces.leave(first, &ready) {
                return Ok(());
            }
            ready.clear();
        }
    }
    Ok(())
}

/// How many frames the device has ready.
pub fn ahead(rate: u32) -> usize {
    usize::try_from(GIVEN * i64::from(rate) / i64::from(RATE)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrivals::tests::line;
    use crate::pace::START;
    use crate::tracks::Writer;
    use std::f32::consts::TAU;

    /// A tone that goes up, so each place sounds different.
    fn tone(place: i64) -> f32 {
        let time = place as f32 / RATE as f32;
        (TAU * (300.0 + 100.0 * time) * time).sin() * 0.4
    }

    /// Music that is always the same.
    struct Steady;

    impl Music for Steady {
        fn jump(&mut self, _: i64) -> Result<(), Told> {
            Ok(())
        }

        fn next(&mut self, music: &mut Reel<2>) -> Result<(), Told> {
            music.add([[1.0; 2]; BLOCK]);
            Ok(())
        }
    }

    fn steady(length: i64) -> Follower<Steady> {
        let start = Start {
            voice: START,
            after: None,
            length: length * MS,
        };
        Follower::new(Steady, start).unwrap()
    }

    #[test]
    fn the_copy_that_is_here_can_start_sooner_or_later() {
        let name = format!("ymd-karaoke-band-{}.opus", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut writer = Writer::create(&path, 128_000).unwrap();
        let sound: Vec<Frame> = (0..96_000).map(|i| [tone(i), 0.0]).collect();
        writer.write(&sound).unwrap();
        writer.finish().unwrap();
        let track = Track::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();

        for (shift, place) in [
            (0, 0),
            (500, 0),
            (500, 700),
            (-500, 0),
            (-500, 480),
            (0, 1900),
        ] {
            let mut band = Band::new(&track, shift * MS);
            band.jump(place * MS).unwrap();
            let mut music = Reel::new(place * MS);
            while music.end() < (place + 300) * MS {
                band.next(&mut music).unwrap();
            }
            for place in (place * MS..(place + 300) * MS).step_by(100) {
                // The moment `place` of the host is that much later here.
                let here = place + shift * MS;
                let there = (0..96_000).contains(&here);
                let wanted = if there { tone(here) } else { 0.0 };
                let [left, _] = music.sum(place, &[1.0]);
                // Next to its end the track is not exact.
                if !(95_000..97_000).contains(&here) {
                    assert!(
                        (left - wanted).abs() < 0.08,
                        "{shift} {place}: {left} {wanted}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_sound_comes_and_goes_without_a_click() {
        let (mut follower, mut block) = (steady(100_000), Vec::new());
        for ms in (0..600).step_by(100) {
            assert_eq!(follower.next(&mut block).unwrap(), Turn::Gathers);
            assert!(block.is_empty());
            follower.take(line(ms, 0));
        }
        let mut jumps = 0;
        let (mut last, mut before) = (0.0, 0.0);
        for i in 0..200 {
            if i == 100 {
                // All at once, two seconds ahead.
                for ms in (600..3400).step_by(100) {
                    follower.take(line(ms, 0));
                }
            }
            let Turn::Sounds { place, .. } = follower.next(&mut block).unwrap() else {
                break;
            };
            jumps += usize::from(place > before + 1.5 * BLOCK as f64);
            before = place;
            for [_, _, left, _] in &block {
                assert!((left - last).abs() < 0.01, "{place}: {last} to {left}");
                last = *left;
            }
        }
        assert_eq!(jumps, 1);
    }

    #[test]
    fn when_the_singer_leaves_it_ends_with_the_voice() {
        // Far from the end of the song, and close to it.
        for (length, ends) in [(10_000, 1000), (2500, 2500)] {
            let (mut follower, mut block) = (steady(length), Vec::new());
            for ms in (0..1000).step_by(100) {
                follower.take(line(ms, 5));
            }
            follower.end();
            // What comes after is of nobody.
            follower.take(line(1000, 5));
            let end = loop {
                match follower.next(&mut block).unwrap() {
                    Turn::Sounds { .. } => {}
                    turn => break turn,
                }
            };
            assert_eq!(end, Turn::Ends(ends * MS));
            assert!(block.is_empty());
        }
        let (mut follower, mut block) = (steady(1000), Vec::new());
        follower.end();
        assert_eq!(follower.next(&mut block).unwrap(), Turn::Ends(0));
    }

    #[test]
    fn after_a_silence_it_does_not_repeat_what_was_heard() {
        // It stopped at 5 seconds. The voice comes back from a little before, from later, and
        // from the start of the song.
        for (from, place) in [(4200, 5000), (8000, 8000), (0, 0)] {
            let start = Start {
                voice: START,
                after: Some(5000 * MS),
                length: 60_000 * MS,
            };
            let mut follower = Follower::new(Steady, start).unwrap();
            let (mut ms, mut block) = (from, Vec::new());
            let first = loop {
                match follower.next(&mut block).unwrap() {
                    Turn::Sounds { place, .. } => break place,
                    turn => assert_eq!(turn, Turn::Gathers),
                }
                follower.take(line(ms, 0));
                ms += 100;
            };
            assert_eq!(first as i64, place * MS, "from {from}");
            assert_eq!(ms - 600, place, "from {from}");
        }
    }
}
