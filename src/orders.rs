//! What ymd asks while the program runs: one JSON object per line. Each one also says that ymd is
//! there, and when they stop coming the microphone has to close.
//!
//! The lines are read by a thread of their own. Another one watches: if the program itself gets
//! stuck, say in a driver or because nobody reads what it says, it ends it. With the microphone
//! open it does so at once, and without it when ymd is gone, which could not end it any more.

use std::io::{BufRead, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::args::DELAYS;
use crate::events::{Kind, Told};
use crate::key::Key;

/// Without an order for this long, the microphone closes.
pub const SILENCE: Duration = Duration::from_secs(2);
/// And without one for this long, the program ends.
pub const ABSENCE: Duration = Duration::from_secs(30);
/// What the program has to close the microphone on its own before it is ended.
const GRACE: Duration = Duration::from_millis(600);
/// Nothing takes this long, not even a device that is slow to open.
const STUCK: Duration = Duration::from_secs(10);

/// What can be asked to a word of the program.
pub trait Asked: DeserializeOwned + Send + 'static {
    /// No order is longer.
    const LONGEST: u64;
    /// Orders that wait to be looked at. The next ones are not read until there is room.
    const WAITING: usize;
    /// The one that ends it, which is also what it means that ymd is gone.
    const STOP: Self;
    /// What a longer one is taken for. Without this it is an error.
    const TOO_LONG: Option<Self> = None;

    /// The same for one that is not right.
    fn forgives(_line: &[u8]) -> Option<Self> {
        None
    }

    fn stops(&self) -> bool;
    fn pauses(&self) -> bool;
    /// Its numbers are those that it can have.
    fn is_right(&self) -> bool;
}

/// Those of who uses the microphone.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Order {
    Play { microphone: bool },
    Pause,
    Seek { ms: u32 },
    Volume { music: f32, voice: f32 },
    Delay { ms: i64 },
    Key { semitones: Key },
    Share { on: bool },
    Alive,
    Stop,
}

impl Asked for Order {
    const LONGEST: u64 = 1024;
    const WAITING: usize = 4096;
    const STOP: Self = Self::Stop;

    fn stops(&self) -> bool {
        *self == Self::Stop
    }

    fn pauses(&self) -> bool {
        *self == Self::Pause
    }

    fn is_right(&self) -> bool {
        match self {
            Self::Volume { music, voice } => are_volumes([*music, *voice]),
            Self::Delay { ms } => DELAYS.contains(ms),
            _ => true,
        }
    }
}

pub fn are_volumes(volumes: [f32; 2]) -> bool {
    volumes.iter().all(|volume| (0.0..=1.0).contains(volume))
}

/// What comes from ymd.
#[derive(Debug, PartialEq)]
pub enum Heard<O = Order> {
    Order(O),
    /// Nothing yet.
    Nothing,
    /// It has been too long without an order.
    Silence,
    /// And even longer.
    Absence,
}

pub struct Orders<O = Order> {
    lines: Receiver<Result<O, Told>>,
    life: Arc<Life>,
    /// When it was last looked at, by the clock on the wall: the other one can stop with the
    /// computer.
    looked: SystemTime,
    quiet: bool,
}

/// What the thread that watches needs to know.
struct Life {
    start: Instant,
    /// When the last order came, in milliseconds since the start.
    last: AtomicU64,
    /// There are no more orders to come.
    closed: AtomicBool,
    /// The microphone is open.
    listening: AtomicBool,
    /// When the program last asked for an order: it does it all the time.
    turn: AtomicU64,
    /// When it was asked to pause, if it was since the microphone opened.
    pause: AtomicU64,
}

/// Nobody asked for a pause.
const NEVER: u64 = u64::MAX;

impl Life {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            last: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            listening: AtomicBool::new(false),
            turn: AtomicU64::new(0),
            pause: AtomicU64::new(NEVER),
        }
    }

    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(NEVER)
    }

    fn since(&self, moment: &AtomicU64) -> Duration {
        Duration::from_millis(self.now().saturating_sub(moment.load(Ordering::Relaxed)))
    }

    /// The microphone is open and it should not, or nobody is in charge of it. Without it, the
    /// program is stuck and nobody is left to end it.
    fn is_wrong(&self) -> bool {
        let late = SILENCE + GRACE / 2;
        let is_closed = self.closed.load(Ordering::Relaxed);
        let is_stuck = self.since(&self.turn) >= STUCK;
        if self.listening.load(Ordering::Relaxed) {
            is_closed
                || is_stuck
                || self.since(&self.last) >= late
                || self.since(&self.pause) >= late
        } else {
            // With too many orders waiting, the end of the input is not seen.
            is_stuck && (is_closed || self.since(&self.last) >= ABSENCE)
        }
    }
}

impl<O: Asked> Orders<O> {
    pub fn new(input: impl BufRead + Send + 'static) -> Result<Self, Told> {
        let life = Arc::new(Life::new());
        let (sender, lines) = mpsc::sync_channel(O::WAITING);
        let (reader, watcher) = (Arc::clone(&life), Arc::clone(&life));
        spawn("orders", move || read(input, &sender, &reader))?;
        spawn("watch", move || watch(&watcher))?;
        Ok(Self {
            lines,
            life,
            looked: SystemTime::now(),
            quiet: false,
        })
    }

    /// The microphone is open, or not any more.
    pub fn listening(&self, open: bool) {
        self.life.pause.store(NEVER, Ordering::Relaxed);
        self.life.listening.store(open, Ordering::Relaxed);
    }

    /// Waits for an order for as long as `wait`. When ymd closes the input, it asks to stop.
    pub fn next(&mut self, wait: Duration) -> Result<Heard<O>, Told> {
        self.life.turn.store(self.life.now(), Ordering::Relaxed);
        match self.lines.recv_timeout(wait) {
            Ok(order) => {
                self.quiet = false;
                self.looked = SystemTime::now();
                return Ok(Heard::Order(order?));
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(Heard::Order(O::STOP)),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let slept = self.looked.elapsed().unwrap_or_default();
        self.looked = SystemTime::now();
        Ok(self.silence(self.life.since(&self.life.last).max(slept)))
    }

    /// Each silence is told once.
    fn silence(&mut self, without: Duration) -> Heard<O> {
        if without >= ABSENCE {
            Heard::Absence
        } else if without >= SILENCE && !self.quiet {
            self.quiet = true;
            Heard::Silence
        } else {
            Heard::Nothing
        }
    }
}

/// The program ends with its orders, but the tests go on. Without this, ten seconds after one of
/// them whoever watches would take the rest for a program that is stuck, and end it.
#[cfg(test)]
impl<O> Drop for Orders<O> {
    fn drop(&mut self) {
        self.life.turn.store(NEVER, Ordering::Relaxed);
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), Told> {
    let thread = thread::Builder::new().name(name.into()).spawn(work);
    // They end with the program.
    thread.map(drop).map_err(|e| Told::file(Kind::Memory, &e))
}

fn read<O: Asked>(mut input: impl BufRead, orders: &SyncSender<Result<O, Told>>, life: &Life) {
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = input.by_ref().take(O::LONGEST).read_until(b'\n', &mut line);
        // The input is closed, or broken, which is the same: ymd is gone.
        if read.unwrap_or(0) == 0 {
            break;
        }
        life.last.store(life.now(), Ordering::Relaxed);
        let is_long = line.len() as u64 == O::LONGEST && !line.ends_with(b"\n");
        let order = match O::TOO_LONG.filter(|_| is_long) {
            Some(order) => {
                skip(&mut input, &mut line);
                Ok(order)
            }
            None => parse(&line).or_else(|error| O::forgives(&line).ok_or(error)),
        };
        if order.as_ref().is_ok_and(O::pauses) {
            // From the first one on, if there are many.
            let (first, relaxed) = (life.now(), Ordering::Relaxed);
            life.pause
                .compare_exchange(NEVER, first, relaxed, relaxed)
                .ok();
        }
        let last = order.as_ref().map_or(true, O::stops);
        if orders.send(order).is_err() || last {
            break;
        }
    }
    life.closed.store(true, Ordering::Relaxed);
}

/// Goes to the end of a line without keeping it.
fn skip(input: &mut impl BufRead, line: &mut Vec<u8>) {
    while !line.is_empty() && !line.ends_with(b"\n") {
        line.clear();
        // If the input breaks nothing else is read, and the next one sees it.
        input.take(1024).read_until(b'\n', line).ok();
    }
}

fn parse<O: Asked>(line: &[u8]) -> Result<O, Told> {
    let wrong = |why| Told::new(Kind::Internal, why);
    if line.last() != Some(&b'\n') {
        return Err(wrong("an order is too long, or not whole"));
    }
    let order: O = serde_json::from_slice(line).map_err(|_| wrong("an order is not known"))?;
    order
        .is_right()
        .then_some(order)
        .ok_or(wrong("an order is out of range"))
}

/// Ends the program if it is as it should not be. It looks twice, so a computer that wakes up has
/// time to close the microphone well.
fn watch(life: &Life) {
    let mut wrong = false;
    loop {
        thread::sleep(GRACE / 2);
        let was_wrong = std::mem::replace(&mut wrong, life.is_wrong());
        if wrong && was_wrong {
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const LONG: Duration = Duration::from_secs(10);

    fn orders(lines: &'static str) -> Orders {
        Orders::new(Cursor::new(lines)).unwrap()
    }

    #[test]
    fn understands_what_ymd_asks() {
        let mut orders = orders(concat!(
            "{\"do\":\"play\",\"microphone\":true}\n",
            "{\"do\":\"pause\"}\r\n",
            "{\"do\":\"seek\",\"ms\":1200}\n",
            "{\"do\":\"volume\",\"music\":0.5,\"voice\":1}\n",
            "{\"do\":\"delay\",\"ms\":-20}\n",
            "{\"do\":\"key\",\"semitones\":-2}\n",
            "{\"do\":\"share\",\"on\":false}\n",
            "{\"do\":\"alive\"}\n",
        ));
        for order in [
            Order::Play { microphone: true },
            Order::Pause,
            Order::Seek { ms: 1200 },
            Order::Volume {
                music: 0.5,
                voice: 1.0,
            },
            Order::Delay { ms: -20 },
            Order::Key {
                semitones: Key::try_from(-2).unwrap(),
            },
            Order::Share { on: false },
            Order::Alive,
            // The input was closed.
            Order::Stop,
        ] {
            assert_eq!(orders.next(LONG).unwrap(), Heard::Order(order));
        }
    }

    #[test]
    fn an_order_that_is_not_known_is_an_error() {
        let long = format!("{{\"do\":\"alive\"{}}}\n", " ".repeat(2000));
        for line in [
            "{\"do\":\"dance\"}\n",
            "{\"do\":\"play\"}\n",
            "{\"do\":\"seek\",\"ms\":-1}\n",
            "{\"do\":\"volume\",\"music\":2,\"voice\":0}\n",
            "{\"do\":\"delay\",\"ms\":5000}\n",
            "{\"do\":\"key\",\"semitones\":7}\n",
            "{\"do\":\"key\",\"semitones\":-7}\n",
            "{\"do\":\"key\",\"semitones\":1.5}\n",
            "{\"do\":\"key\",\"semitones\":null}\n",
            "{\"do\":\"key\"}\n",
            "{\"do\":\"key\",\"semitones\":1,\"other\":1}\n",
            "{\"do\":\"alive\"}",
            "\n",
            long.leak(),
        ] {
            let error = orders(line).next(LONG).unwrap_err();
            assert_eq!(error.kind, Kind::Internal, "{line}");
        }
    }

    /// Ten minutes in.
    fn later() -> Life {
        let start = Instant::now().checked_sub(Duration::from_secs(600));
        Life {
            start: start.unwrap(),
            ..Life::new()
        }
    }

    /// So many seconds before that.
    fn ago(seconds: u64) -> u64 {
        600_000 - seconds * 1000
    }

    #[test]
    fn a_microphone_is_never_left_open() {
        let at = |seconds| AtomicU64::new(ago(seconds));
        let life = |last, turn, pause: Option<u64>| Life {
            last: at(last),
            turn: at(turn),
            pause: pause.map_or(AtomicU64::new(NEVER), at),
            listening: AtomicBool::new(true),
            ..later()
        };
        assert!(!life(0, 0, None).is_wrong());
        // It was just asked to pause, or it waits for a device to open.
        assert!(!life(0, 1, Some(1)).is_wrong());
        assert!(!life(0, 5, None).is_wrong());
        // ymd says nothing; it asked to pause; and it is stuck.
        assert!(life(3, 0, None).is_wrong());
        assert!(life(0, 0, Some(3)).is_wrong());
        assert!(life(0, 11, None).is_wrong());
        let mut gone = life(0, 0, None);
        gone.closed = AtomicBool::new(true);
        assert!(gone.is_wrong());
        // With the microphone closed it can end by itself.
        gone.listening = AtomicBool::new(false);
        assert!(!gone.is_wrong());
    }

    #[test]
    fn what_is_stuck_ends_when_ymd_is_gone() {
        let life = |last, turn, closed| {
            let life = later();
            life.last.store(ago(last), Ordering::Relaxed);
            life.turn.store(ago(turn), Ordering::Relaxed);
            life.closed.store(closed, Ordering::Relaxed);
            life
        };
        assert!(life(11, 11, true).is_wrong());
        // The end of the input is behind orders that nobody looks at.
        assert!(life(31, 31, false).is_wrong());
        // It is closing, ymd is there and can end it, or it is only that nobody asks for a song.
        assert!(!life(3, 3, true).is_wrong());
        assert!(!life(1, 60, false).is_wrong());
        assert!(!life(31, 0, false).is_wrong());
    }

    #[test]
    fn the_first_pause_is_the_one_that_counts() {
        let pauses = "{\"do\":\"pause\"}\n".repeat(3);
        let read = |life: &Life| {
            let (sender, lines) = mpsc::sync_channel::<Result<Order, Told>>(8);
            super::read(Cursor::new(pauses.clone()), &sender, life);
            assert_eq!(lines.try_iter().count(), 3);
            life.pause.load(Ordering::Relaxed)
        };
        let life = later();
        assert!(read(&life) >= ago(0));
        // It already waits for the one of three seconds ago.
        let life = later();
        life.pause.store(ago(3), Ordering::Relaxed);
        assert_eq!(read(&life), ago(3));
        life.closed.store(false, Ordering::Relaxed);
        life.last.store(ago(0), Ordering::Relaxed);
        life.turn.store(ago(0), Ordering::Relaxed);
        life.listening.store(true, Ordering::Relaxed);
        assert!(life.is_wrong());
    }

    #[test]
    fn each_silence_is_told_once() {
        let mut orders = orders("");
        let seconds = Duration::from_secs;
        assert_eq!(orders.silence(seconds(1)), Heard::Nothing);
        assert_eq!(orders.silence(seconds(2)), Heard::Silence);
        assert_eq!(orders.silence(seconds(3)), Heard::Nothing);
        assert_eq!(orders.silence(seconds(30)), Heard::Absence);
    }
}
