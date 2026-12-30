//! A song that sounds: the device, the thread that feeds it, and the place that is heard.

use std::io::Write;

use crate::clock::{Clock, Moment};
use crate::events::{Event, Failure, Speaker, Told, Why};
use crate::output::{Output, Target};
use crate::player::{Mixer, Player};

/// Milliseconds between two positions.
const POSITION: i64 = 100;

const MS: i64 = 1_000_000;

pub struct Sounding {
    /// First the device, which uses what the thread prepares.
    output: Output,
    player: Player,
    clock: Clock,
    since: Moment,
    /// The last position that was told, once it sounds.
    told: Option<i64>,
}

impl Sounding {
    pub fn start(target: Target, player: Player, mixer: Mixer) -> Result<Self, Why> {
        Ok(Self {
            output: target.play(mixer)?,
            player,
            clock: Clock::default(),
            since: Moment::now(),
            told: None,
        })
    }

    /// The place of the song that is heard now, in milliseconds, once it sounds.
    pub fn place(&mut self) -> Result<Option<i64>, Told> {
        self.player.check()?;
        while let Ok(anchor) = self.player.anchors.pop() {
            self.clock.anchor(anchor);
        }
        Ok(self.now())
    }

    pub fn now(&self) -> Option<i64> {
        self.clock.place(Moment::now()).map(|place| place / MS)
    }

    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// The device is gone, or does nothing.
    pub fn lost(&self) -> bool {
        self.output.lost() || self.clock.stopped(self.since)
    }

    pub fn told(&self) -> Option<i64> {
        self.told
    }

    /// Tells the place, if it is time. The first one is also that it sounds.
    pub fn tell(
        &mut self,
        ms: i64,
        microphone: bool,
        speaker: &mut Speaker<impl Write>,
    ) -> Result<(), Failure> {
        if self.told.is_none() {
            speaker.say(&Event::Playing { ms, microphone })?;
        }
        if self.told.is_none_or(|told| ms >= told + POSITION) {
            speaker.say(&Event::Position { ms })?;
            self.told = Some(ms);
        }
        Ok(())
    }

    /// It sounds somewhere else, which has to be told as if it had just started.
    pub fn moved(&mut self) {
        self.told = None;
    }
}
