//! Plays the song that is here with the voice of somebody who sings it in another computer. ymd
//! brings the voice: the program never uses the network.
//!
//! It starts by itself when there is enough voice, and waits for it when it stops coming. As in
//! `sing`, in pause nothing is open.

use std::io::Write;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::Duration;

use serde::Deserialize;

use crate::args::Hear;
use crate::arrivals::{Line, MS};
use crate::clock::Moment;
use crate::devices::told;
use crate::events::{Event, Failure, PROTOCOL, Speaker, Told, Why};
use crate::follow::{self, Band, Come, Follower, News, Start};
use crate::orders::{Asked, Heard, Orders, are_volumes};
use crate::output::Target;
use crate::pace::{MOST, START};
use crate::player::{Desk, Player};
use crate::song::{self, Song};
use crate::sounding::Sounding;
use crate::tracks::Track;

/// How long it waits for an order before it looks at the device, when it plays and when not.
const TICK: Duration = Duration::from_millis(10);
const REST: Duration = Duration::from_millis(200);
/// Lines that wait for the thread that plays them. If there are more, it is not playing.
const LINES: usize = 64;
/// Each time that the voice stops coming it waits for some more of it to start, up to a most.
const MORE: i64 = 200 * MS;
/// How long it waits to try again an output that does not open.
const AGAIN: Duration = Duration::from_secs(2);
/// Between two positions, in milliseconds, the song goes on by a tenth of a second. What is out of
/// this is a jump, and not a clock that trembles.
const GOES_ON: RangeInclusive<i64> = -50..=250;

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Order {
    /// Some of the voice, and its place of the song.
    Sound {
        ms: i64,
        opus: Vec<String>,
    },
    Volume {
        music: f32,
        voice: f32,
    },
    /// Forgets the voice that it has. It goes on with the next one.
    Pause,
    Alive,
    /// No more voice will come.
    End,
    Stop,
}

impl Asked for Order {
    const LONGEST: u64 = 4096;
    const WAITING: usize = 256;
    const STOP: Self = Self::Stop;
    /// It can only be a voice, that somebody else made. It says at least that ymd is there.
    const TOO_LONG: Option<Self> = Some(Self::Alive);

    /// A voice that has something else inside is thrown away too.
    fn forgives(line: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Asks {
            r#do: String,
        }
        let asks: Asks = serde_json::from_slice(line).ok()?;
        (asks.r#do == "sound").then_some(Self::Alive)
    }

    fn stops(&self) -> bool {
        *self == Self::Stop
    }

    fn pauses(&self) -> bool {
        *self == Self::Pause
    }

    fn is_right(&self) -> bool {
        match self {
            Self::Volume { music, voice } => are_volumes([*music, *voice]),
            _ => true,
        }
    }
}

pub fn hear(
    args: &Hear,
    mut orders: Orders<Order>,
    speaker: &mut Speaker<impl Write>,
) -> Result<(), Failure> {
    let track = Arc::new(Song::music(&args.song)?);
    // All the places are those of the song of the host.
    let length = (song::ms(track.frames()) - args.shift).max(0);
    speaker.say(&Event::Ready {
        protocol: PROTOCOL,
        ms: Some(length),
        total: None,
    })?;
    let desk = Arc::new(Desk::default());
    desk.volume(args.music, args.voice);
    let mut hall = Hall {
        args,
        track,
        length,
        desk,
        start: START,
        place: 0,
        waits: false,
        tries: Tries::default(),
        on: None,
        speaker,
    };
    loop {
        let wait = if hall.on.is_some() { TICK } else { REST };
        match orders.next(wait)? {
            Heard::Order(Order::Sound { ms, opus }) => {
                // What is not a voice of this song is thrown away: it comes from somebody else.
                let line = Line::read(ms, &opus);
                if let Some(line) = line.filter(|_| ms < hall.length) {
                    hall.sound(line)?;
                }
            }
            Heard::Order(Order::Volume { music, voice }) => hall.desk.volume(music, voice),
            Heard::Order(Order::Pause) => hall.pause(Why::Asked)?,
            Heard::Order(Order::End) => {
                if !hall.end() {
                    return hall.done(true);
                }
            }
            Heard::Order(Order::Stop) => return hall.done(false),
            Heard::Silence => hall.pause(Why::Silence)?,
            Heard::Absence => {
                hall.close();
                return Err(told(Why::Silence).into());
            }
            Heard::Order(Order::Alive) | Heard::Nothing => {}
        }
        if hall.tick()? {
            return hall.done(true);
        }
    }
}

/// Those of an output that does not open.
#[derive(Default)]
struct Tries {
    /// When the last one failed, since it sounded.
    failed: Option<Moment>,
}

impl Tries {
    fn is_soon(&self, now: Moment) -> bool {
        self.failed.is_some_and(|failed| now < failed.after(AGAIN))
    }

    /// It is true if it is new: ymd is told only once.
    fn fails(&mut self, now: Moment) -> bool {
        self.failed.replace(now).is_none()
    }

    fn sounds(&mut self) {
        self.failed = None;
    }
}

struct Hall<'a, W> {
    args: &'a Hear,
    track: Arc<Track>,
    /// Milliseconds of the song.
    length: i64,
    desk: Arc<Desk>,
    /// How much voice it waits for to start, in samples of 48 kHz.
    start: i64,
    /// Where it was the last time that it sounded, in milliseconds, and whether it is there
    /// because the voice stopped coming.
    place: i64,
    waits: bool,
    tries: Tries,
    on: Option<On>,
    speaker: &'a mut Speaker<W>,
}

/// What is open while it plays, or gathers enough voice to play.
struct On {
    sounding: Sounding,
    voice: SyncSender<Come>,
    news: Receiver<News>,
    /// Where the song is over, if it is known before it is heard.
    ends: Option<i64>,
}

impl<W: Write> Hall<'_, W> {
    fn sound(&mut self, line: Line) -> Result<(), Failure> {
        if self.on.is_none() {
            if self.tries.is_soon(Moment::now()) {
                return Ok(());
            }
            match self.open()? {
                Ok(on) => self.on = Some(on),
                Err(why) => {
                    if self.tries.fails(Moment::now()) {
                        self.paused(why)?;
                    }
                    return Ok(());
                }
            }
        }
        if let Some(on) = &self.on {
            // One that does not fit is lost, as any other can be.
            on.voice.try_send(Come::Line(line)).ok();
        }
        Ok(())
    }

    /// Opens the output. It sounds when there is enough voice.
    fn open(&mut self) -> Result<Result<On, Why>, Told> {
        self.desk.enter();
        let target = match Target::find(&self.args.output) {
            Ok(target) => target,
            Err(why) => return Ok(Err(why)),
        };
        let rate = target.rate();
        let (voice, come) = mpsc::sync_channel(LINES);
        let (tell, news) = mpsc::channel();
        let (track, shift) = (Arc::clone(&self.track), self.args.shift * MS);
        let start = Start {
            voice: self.start,
            after: self.waits.then_some(self.place * MS),
            length: self.length * MS,
        };
        let work = move |pieces| {
            let follower = Follower::new(Band::new(&track, shift), start)?;
            follow::run(follower, rate, &come, &tell, pieces)
        };
        let (player, mixer) = Player::run(follow::ahead(rate), rate, &self.desk, work)?;
        Ok(Sounding::start(target, player, mixer).map(|sounding| On {
            sounding,
            voice,
            news,
            ends: None,
        }))
    }

    /// Closes everything, and keeps the place.
    fn close(&mut self) -> bool {
        let Some(on) = self.on.take() else {
            return false;
        };
        if let Some(place) = on.sounding.now() {
            self.place = place.clamp(0, self.length);
        }
        self.desk.leave();
        true
    }

    fn pause(&mut self, why: Why) -> Result<(), Failure> {
        // A second pause has nothing to say, but the voice that was awaited is forgotten.
        self.waits = why == Why::Waiting;
        if self.close() {
            self.paused(why)?;
        }
        Ok(())
    }

    fn paused(&mut self, why: Why) -> Result<(), Failure> {
        let ms = self.place;
        self.speaker.say(&Event::Paused { ms, why })
    }

    /// No more voice will come. It is false if there is nothing left to play.
    fn end(&self) -> bool {
        // If it does not fit, the thread is gone and `tick` sees it.
        let told = |on: &On| on.voice.try_send(Come::End).is_ok();
        self.on.as_ref().is_some_and(told)
    }

    fn done(&mut self, ended: bool) -> Result<(), Failure> {
        self.close();
        self.speaker.say(&Event::Done { ended: Some(ended) })
    }

    /// Tells what is new. It is true when the song ended.
    fn tick(&mut self) -> Result<bool, Failure> {
        let Some(on) = &mut self.on else {
            return Ok(false);
        };
        let place = on.sounding.place()?;
        let mut waits = false;
        for news in on.news.try_iter() {
            match news {
                News::Waits => waits = true,
                News::Ends(ms) => on.ends = Some(ms),
            }
        }
        if on.sounding.lost() {
            self.tries.fails(Moment::now());
            self.pause(Why::Output)?;
            return Ok(false);
        }
        if let Some(place) = place {
            self.tries.sounds();
            let ms = place.clamp(0, self.length);
            // It tells a jump as if it started again.
            let told = on.sounding.told();
            if told.is_some_and(|told| !GOES_ON.contains(&(ms - told))) {
                on.sounding.moved();
            }
            on.sounding.tell(ms, false, self.speaker)?;
        }
        if waits {
            self.start = (self.start + MORE).min(MOST);
            self.pause(Why::Waiting)?;
            return Ok(false);
        }
        let end = on.ends.unwrap_or(self.length);
        // If it never sounded there is nothing to wait for.
        Ok(place.map_or(on.ends.is_some(), |place| place >= end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Kind;
    use std::io::Cursor;

    fn asked(line: &str) -> Result<Heard<Order>, Told> {
        let mut orders = Orders::new(Cursor::new(format!("{line}\n"))).unwrap();
        orders.next(Duration::from_secs(10))
    }

    #[test]
    fn a_voice_that_is_not_right_is_thrown_away() {
        let right = Order::Sound {
            ms: 100,
            opus: vec!["AAAA".into()],
        };
        let line = r#"{"do":"sound","ms":100,"opus":["AAAA"]}"#;
        assert_eq!(asked(line).unwrap(), Heard::Order(right));
        for line in [
            r#"{"do":"sound","ms":1e30,"opus":[]}"#,
            r#"{"do":"sound","ms":1e999,"opus":[]}"#,
            r#"{"do":"sound","ms":99999999999999999999,"opus":[]}"#,
            r#"{"do":"sound","ms":12300.5,"opus":[]}"#,
            r#"{"do":"sound","ms":"100","opus":[]}"#,
            r#"{"do":"sound","ms":100,"opus":[1]}"#,
            r#"{"do":"sound","ms":100,"opus":null}"#,
            r#"{"do":"sound","ms":100,"opus":[],"more":{"a":[1]}}"#,
            r#"{"opus":[],"do":"sound"}"#,
        ] {
            let heard = asked(line).unwrap();
            assert_eq!(heard, Heard::Order(Order::Alive), "{line}");
        }
        // Only a voice is of somebody else.
        for line in [
            "",
            "sound",
            r#"{"do":"sound","ms":100,"opus":[]"#,
            r#"{"ms":100,"opus":[]}"#,
            r#"{"do":["sound"],"ms":100,"opus":[]}"#,
            r#"{"do":"sounds","ms":100,"opus":[]}"#,
            r#"{"do":"play","microphone":true}"#,
            r#"{"do":"volume","music":2,"voice":1}"#,
            r#"{"do":"volume","music":"sound","voice":1}"#,
        ] {
            assert_eq!(asked(line).unwrap_err().kind, Kind::Internal, "{line}");
        }
    }

    #[test]
    fn an_output_is_tried_every_two_seconds() {
        let at = |ms: i64| Moment(ms * 1_000_000);
        let mut tries = Tries::default();
        assert!(!tries.is_soon(at(0)));
        assert!(tries.fails(at(0)));
        assert!(tries.is_soon(at(1999)));
        assert!(!tries.is_soon(at(2000)));
        assert!(!tries.fails(at(2000)));
        assert!(tries.is_soon(at(3999)));
        assert!(!tries.is_soon(at(4000)));
        // Once it sounds it is told again.
        tries.sounds();
        assert!(!tries.is_soon(at(4000)));
        assert!(tries.fails(at(4000)));
    }
}
