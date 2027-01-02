//! Plays the song and listens to who sings it, as ymd asks.
//!
//! In pause nothing is open: neither the microphone nor the output. So there is a single way for
//! the microphone to be closed, and a computer that wants to sleep can.

use std::io::Write;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::args::Sing;
use crate::clock::Moment;
use crate::devices::told;
use crate::events::{Event, Failure, Kind, PROTOCOL, Speaker, Told, Why};
use crate::key::Key;
use crate::leak::{Leak, Playing};
use crate::microphone::{self, Microphone};
use crate::noise::learned::Curve;
use crate::orders::{Heard, Order, Orders};
use crate::output::Target;
use crate::pitch::Reading;
use crate::player::{Desk, Player};
use crate::share::Share;
use crate::song::Song;
use crate::sounding::Sounding;

/// How long it waits for an order before it looks at the devices, when it plays and when not.
const TICK: Duration = Duration::from_millis(10);
const REST: Duration = Duration::from_millis(200);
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
        key: args.key,
        leak: Leak::new(args.clean),
        noise: args.clean.then(Curve::default),
        share: Share::new(args),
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
            Heard::Order(Order::Key { semitones }) => stage.key = semitones,
            Heard::Order(Order::Share { on }) => stage.share(on)?,
            Heard::Order(Order::Stop) => return stage.done(false, &orders),
            Heard::Silence => stage.pause(Why::Silence, &orders)?,
            Heard::Absence => {
                stage.close(&orders);
                return Err(told(Why::Silence).into());
            }
            Heard::Order(Order::Alive) => {}
            // Of some orders for the key in a row only the last one counts, so it is changed once
            // no more come.
            Heard::Nothing => stage.turn(&orders)?,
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
    /// The key that was asked. What sounds is in it once no more orders wait.
    key: Key,
    /// How much of the song gets to the microphone. It is the same after a pause.
    leak: Leak,
    /// The noise of the room while the microphone is closed, if it is taken out.
    noise: Option<Curve>,
    /// The voice for others, if it was asked.
    share: Option<Share>,
    /// Where it goes on from, in milliseconds.
    place: i64,
    on: Option<On>,
    speaker: &'a mut Speaker<W>,
}

/// What is open while it plays.
struct On {
    microphone: Option<Microphone>,
    sounding: Sounding,
    /// What tones the song plays.
    playing: Receiver<Playing>,
    /// The key that sounds.
    key: Key,
    /// Since which place, in milliseconds, if there was another one before. A voice that comes
    /// late may still be for that one.
    since: Option<i64>,
}

impl<W: Write> Stage<'_, W> {
    fn share(&mut self, on: bool) -> Result<(), Failure> {
        let share = self.share.as_mut().ok_or_else(|| {
            let why = "there is nothing to share without --share";
            Told::new(Kind::Internal, why)
        })?;
        // What a microphone that is late gives now was said before.
        let late = Duration::from_millis(u64::try_from(self.delay).unwrap_or(0));
        share.turn(on, Moment::now().after(late));
        Ok(())
    }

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
                // Only now: one that doesn't open would lose what is known of the noise.
                Ok(microphone) => Some(match self.noise.take() {
                    Some(noise) => microphone.clean(noise),
                    None => microphone,
                }),
                Err(why) => {
                    orders.listening(false);
                    return self.paused(why);
                }
            }
        } else {
            None
        };
        self.sound(microphone, orders)
    }

    /// Goes on from the same place in the key that was asked, if it is not the one that sounds.
    fn turn(&mut self, orders: &Orders) -> Result<(), Failure> {
        let Some(on) = self.on.take_if(|on| on.key != self.key) else {
            return Ok(());
        };
        self.silence(on.sounding);
        self.sound(on.microphone, orders)?;
        if let Some(on) = &mut self.on {
            on.since = Some(self.place);
        }
        Ok(())
    }

    /// Makes the song sound from its place, with the microphone that is already open.
    fn sound(&mut self, microphone: Option<Microphone>, orders: &Orders) -> Result<(), Failure> {
        match self.start()? {
            Ok((sounding, playing)) => {
                if let Some(share) = &mut self.share {
                    share.start(microphone.as_ref().map(Microphone::rate));
                }
                self.on = Some(On {
                    microphone,
                    sounding,
                    playing,
                    key: self.key,
                    since: None,
                });
                Ok(())
            }
            Err(why) => {
                self.deafen(microphone);
                orders.listening(false);
                self.paused(why)
            }
        }
    }

    fn start(&mut self) -> Result<Result<(Sounding, Receiver<Playing>), Why>, Failure> {
        self.desk.enter();
        self.leak.jump();
        let target = match Target::find(&self.args.output) {
            Ok(target) => target,
            Err(why) => return Ok(Err(why)),
        };
        let (player, mixer, playing) =
            Player::start(&self.song, self.place, self.key, target.rate(), &self.desk)?;
        Ok(Sounding::start(target, player, mixer).map(|sounding| (sounding, playing)))
    }

    /// Closes everything, the microphone first, and keeps the place.
    fn close(&mut self, orders: &Orders) -> bool {
        let Some(On {
            microphone,
            sounding,
            ..
        }) = self.on.take()
        else {
            return false;
        };
        self.deafen(microphone);
        orders.listening(false);
        self.silence(sounding);
        true
    }

    /// Closes the microphone and forgets what it heard, but not what the noise of the room is.
    fn deafen(&mut self, microphone: Option<Microphone>) {
        if let Some(microphone) = microphone {
            self.noise = microphone.close();
            self.leak.rest();
            if let Some(share) = &mut self.share {
                share.close();
            }
        }
    }

    fn silence(&mut self, sounding: Sounding) {
        if let Some(place) = sounding.now() {
            self.place = place.clamp(0, self.length);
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
            ..
        }) = self.on.take()
        else {
            self.place = ms;
            return self.paused(Why::Asked);
        };
        self.silence(sounding);
        self.place = ms;
        self.sound(microphone, orders)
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
            playing,
            key,
            since,
        }) = &mut self.on
        else {
            return Ok(false);
        };
        let place = sounding.place()?;
        if place.is_none() && self.place >= self.length {
            // It was asked to go to the end.
            return Ok(true);
        }
        if sounding.lost() {
            self.pause(Why::Output, orders)?;
            return Ok(false);
        }

        if let Some(place) = place {
            let ms = place.min(self.length);
            sounding.tell(ms, microphone.is_some(), self.speaker)?;
        }

        // They are taken even if there is no microphone to use them, so they don't pile up.
        let hears = microphone.is_some();
        for playing in playing.try_iter().filter(|_| hears) {
            self.leak.plays(playing);
        }
        if let Some(microphone) = microphone {
            let mut said = Ok(());
            let (clock, delay, gains) = (sounding.clock(), self.delay, self.desk.gains());
            let heard = microphone.hear(clock, |heard| match heard {
                microphone::Heard::Sound(sound, end) => {
                    if let Some(share) = &mut self.share {
                        share.hears(sound, end);
                    }
                }
                microphone::Heard::Answer(heard, at) => {
                    // What was heard before the song sounded is of nobody.
                    let ms = clock.place(at).map(|place| place / MS - delay);
                    if let Some(ms) = ms.filter(|ms| *ms >= 0)
                        && said.is_ok()
                    {
                        let left = self.leak.without(&heard, ms, gains);
                        if let Some(share) = &mut self.share {
                            share.reads(left, self.leak.knows(), heard.found, at);
                        }
                        if since.is_some_and(|since| ms < since) {
                            return;
                        }
                        let Reading { note, level } = left;
                        // Only here: all that is told is of the song as it was made.
                        let note = note.map(|note| key.undo(note));
                        let ms = Some(ms);
                        said = self.speaker.say(&Event::Voice { ms, note, level });
                    }
                }
            });
            said?;
            if let Err(why) = heard {
                self.pause(why, orders)?;
                return Ok(false);
            }
        }
        if let Some(share) = &mut self.share {
            if !hears {
                share.rests(Moment::now());
            }
            while let Some(shared) = share.next(sounding.clock(), self.delay)? {
                let (ms, opus) = (shared.ms, shared.opus);
                self.speaker.say(&Event::Sound { ms, opus })?;
            }
        }
        Ok(place.is_some_and(|place| place >= self.length))
    }
}
