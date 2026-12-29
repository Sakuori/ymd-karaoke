//! Plays the song and listens to who sings it, as ymd asks.
//!
//! In pause nothing is open: neither the microphone nor the output. So there is a single way for
//! the microphone to be closed, and a computer that wants to sleep can.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use crate::args::Sing;
use crate::clock::{Clock, Moment};
use crate::devices::told;
use crate::events::{Event, Failure, PROTOCOL, Speaker, Why};
use crate::leak::Leak;
use crate::microphone::Microphone;
use crate::orders::{Heard, Order, Orders};
use crate::output::{Output, Target};
use crate::pitch::Reading;
use crate::player::{Desk, Player};
use crate::song::Song;

/// How long it waits for an order before it looks at the devices, when it plays and when not.
const TICK: Duration = Duration::from_millis(10);
const REST: Duration = Duration::from_millis(200);
/// Milliseconds between two positions.
const POSITION: i64 = 100;

const MS: i64 = 1_000_000;

pub fn sing(
    args: &Sing,
    mut orders: Orders,
    speaker: &mut Speaker<impl Write>,
) -> Result<(), Failure> {
    let song = Arc::new(Song::open(&args.song)?);
    let length = song.ms();
    speaker.say(&Event::Ready {
        protocol: PROTOCOL,
        ms: Some(length),
        total: None,
    })?;
    let desk = Arc::new(Desk::default());
    desk.volume(args.music, args.voice);
    let mut stage = Stage {
        args,
        song,
        length,
        desk,
        delay: args.delay,
        leak: Leak::default(),
        place: 0,
        on: None,
        speaker,
    };
    loop {
        let wait = if stage.on.is_some() { TICK } else { REST };
        match orders.next(wait)? {
            Heard::Order(Order::Play { microphone }) => stage.play(microphone, &orders)?,
            Heard::Order(Order::Pause) => stage.pause(Why::Asked, &orders)?,
            Heard::Order(Order::Seek { ms }) => stage.seek(i64::from(ms), &orders)?,
            Heard::Order(Order::Volume { music, voice }) => stage.desk.volume(music, voice),
            Heard::Order(Order::Delay { ms }) => stage.delay = ms,
            Heard::Order(Order::Stop) => return stage.done(false, &orders),
            Heard::Silence => stage.pause(Why::Silence, &orders)?,
            Heard::Absence => {
                stage.close(&orders);
                return Err(told(Why::Silence).into());
            }
            Heard::Order(Order::Alive) | Heard::Nothing => {}
        }
        if stage.tick(&orders)? {
            return stage.done(true, &orders);
        }
    }
}

struct Stage<'a, W> {
    args: &'a Sing,
    song: Arc<Song>,
    /// Milliseconds of the song.
    length: i64,
    desk: Arc<Desk>,
    /// How late the voice comes, in milliseconds.
    delay: i64,
    /// How much of the song gets to the microphone. It is the same after a pause.
    leak: Leak,
    /// Where it goes on from, in milliseconds.
    place: i64,
    on: Option<On>,
    speaker: &'a mut Speaker<W>,
}

/// What is open while it plays.
struct On {
    microphone: Option<Microphone>,
    sounding: Sounding,
}

struct Sounding {
    /// First the device, which uses what the thread prepares.
    output: Output,
    player: Player,
    clock: Clock,
    since: Moment,
    /// The last position that was told, once it sounds.
    told: Option<i64>,
}

impl<W: Write> Stage<'_, W> {
    fn play(&mut self, microphone: bool, orders: &Orders) -> Result<(), Failure> {
        if self.on.is_some() {
            return Ok(());
        }
        if self.place >= self.length {
            self.place = 0;
        }
        let microphone = if microphone {
            orders.listening(true);
            match Microphone::open(&self.args.microphone) {
                Ok(microphone) => Some(microphone),
                Err(why) => {
                    orders.listening(false);
                    return self.paused(why);
                }
            }
        } else {
            None
        };
        match self.sound()? {
            Ok(sounding) => {
                self.on = Some(On {
                    microphone,
                    sounding,
                });
                Ok(())
            }
            Err(why) => {
                drop(microphone);
                orders.listening(false);
                self.paused(why)
            }
        }
    }

    /// Makes the song sound from its place.
    fn sound(&mut self) -> Result<Result<Sounding, Why>, Failure> {
        self.desk.enter();
        self.leak.jump();
        let target = match Target::find(&self.args.output) {
            Ok(target) => target,
            Err(why) => return Ok(Err(why)),
        };
        let (player, mixer) = Player::start(&self.song, self.place, target.rate(), &self.desk)?;
        Ok(target.play(mixer).map(|output| Sounding {
            output,
            player,
            clock: Clock::default(),
            since: Moment::now(),
            told: None,
        }))
    }

    /// Closes everything, the microphone first, and keeps the place.
    fn close(&mut self, orders: &Orders) -> bool {
        let Some(On {
            microphone,
            sounding,
        }) = self.on.take()
        else {
            return false;
        };
        drop(microphone);
        orders.listening(false);
        self.silence(sounding);
        true
    }

    fn silence(&mut self, sounding: Sounding) {
        if let Some(place) = sounding.clock.place(Moment::now()) {
            self.place = (place / MS).clamp(0, self.length);
        }
        self.desk.leave();
    }

    fn pause(&mut self, why: Why, orders: &Orders) -> Result<(), Failure> {
        // A second pause has nothing to say.
        if self.close(orders) {
            self.paused(why)?;
        }
        Ok(())
    }

    fn paused(&mut self, why: Why) -> Result<(), Failure> {
        let ms = self.place;
        self.speaker.say(&Event::Paused { ms, why })
    }

    fn seek(&mut self, ms: i64, orders: &Orders) -> Result<(), Failure> {
        let ms = ms.min(self.length);
        let Some(On {
            microphone,
            sounding,
        }) = self.on.take()
        else {
            self.place = ms;
            return self.paused(Why::Asked);
        };
        self.silence(sounding);
        self.place = ms;
        match self.sound()? {
            Ok(sounding) => {
                self.on = Some(On {
                    microphone,
                    sounding,
                });
                Ok(())
            }
            Err(why) => {
                drop(microphone);
                orders.listening(false);
                self.paused(why)
            }
        }
    }

    fn done(&mut self, ended: bool, orders: &Orders) -> Result<(), Failure> {
        self.close(orders);
        self.speaker.say(&Event::Done { ended: Some(ended) })
    }

    /// Tells what is new. It is true when the song ended.
    fn tick(&mut self, orders: &Orders) -> Result<bool, Failure> {
        let Some(On {
            microphone,
            sounding,
        }) = &mut self.on
        else {
            return Ok(false);
        };
        sounding.player.check()?;
        while let Ok(anchor) = sounding.player.anchors.pop() {
            sounding.clock.anchor(anchor);
        }
        let place = sounding.clock.place(Moment::now()).map(|place| place / MS);
        if place.is_none() && self.place >= self.length {
            // It was asked to go to the end.
            return Ok(true);
        }
        if sounding.output.lost() || sounding.clock.stopped(sounding.since) {
            self.pause(Why::Output, orders)?;
            return Ok(false);
        }

        if let Some(place) = place {
            let ms = place.min(self.length);
            if sounding.told.is_none() {
                let microphone = microphone.is_some();
                self.speaker.say(&Event::Playing { ms, microphone })?;
            }
            if sounding.told.is_none_or(|told| ms >= told + POSITION) {
                self.speaker.say(&Event::Position { ms })?;
                sounding.told = Some(ms);
            }
        }

        // They are taken even if there is no microphone to use them, so they don't pile up.
        let hears = microphone.is_some();
        for playing in sounding.player.playing.try_iter().filter(|_| hears) {
            self.leak.plays(playing);
        }
        if let Some(microphone) = microphone {
            let mut said = Ok(());
            let (clock, delay, gains) = (&sounding.clock, self.delay, self.desk.gains());
            let heard = microphone.listen(clock, |reading, bands, at| {
                // What was heard before the song sounded is of nobody.
                let ms = clock.place(at).map(|place| place / MS - delay);
                if let Some(ms) = ms.filter(|ms| *ms >= 0)
                    && said.is_ok()
                {
                    let Reading { note, level } = self.leak.without(reading, bands, ms, gains);
                    let ms = Some(ms);
                    said = self.speaker.say(&Event::Voice { ms, note, level });
                }
            });
            said?;
            if let Err(why) = heard {
                self.pause(why, orders)?;
                return Ok(false);
            }
        }
        Ok(place.is_some_and(|place| place >= self.length))
    }
}
