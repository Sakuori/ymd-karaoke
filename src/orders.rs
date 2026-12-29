//! What ymd asks while it sings: one JSON object per line. Each one also says that ymd is there,
//! and when they stop coming the microphone has to close.
//!
//! The lines are read by a thread of their own. Another one watches: if the program itself gets
//! stuck with the microphone open, say in a driver or because nobody reads what it says, it ends
//! it.

use std::io::{BufRead, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;

use crate::args::DELAYS;
use crate::events::{Kind, Told};

/// Without an order for this long, the microphone closes.
pub const SILENCE: Duration = Duration::from_secs(2);
/// And without one for this long, the program ends.
pub const ABSENCE: Duration = Duration::from_secs(30);
/// What the program has to close the microphone on its own before it is ended.
const GRACE: Duration = Duration::from_millis(600);
/// Nothing takes this long, not even a device that is slow to open.
const STUCK: Duration = Duration::from_secs(10);
/// No order is longer.
const LONGEST: u64 = 1024;

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Order {
    Play { microphone: bool },
    Pause,
    Seek { ms: u32 },
    Volume { music: f32, voice: f32 },
    Delay { ms: i64 },
    Alive,
    Stop,
}

/// What comes from ymd.
#[derive(Debug, PartialEq)]
pub enum Heard {
    Order(Order),
    /// Nothing yet.
    Nothing,
    /// It has been too long without an order.
    Silence,
    /// And even longer.
    Absence,
}

pub struct Orders {
    lines: Receiver<Result<Order, Told>>,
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

    /// The microphone is open and it should not, or nobody is in charge of it.
    fn is_wrong(&self) -> bool {
        let late = SILENCE + GRACE / 2;
        self.listening.load(Ordering::Relaxed)
            && (self.closed.load(Ordering::Relaxed)
                || self.since(&self.last) >= late
                || self.since(&self.pause) >= late
                || self.since(&self.turn) >= STUCK)
    }
}

impl Orders {
    pub fn new(input: impl BufRead + Send + 'static) -> Result<Self, Told> {
        let life = Arc::new(Life::new());
        let (sender, lines) = mpsc::channel();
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
    pub fn next(&mut self, wait: Duration) -> Result<Heard, Told> {
        self.life.turn.store(self.life.now(), Ordering::Relaxed);
        match self.lines.recv_timeout(wait) {
            Ok(order) => {
                self.quiet = false;
                self.looked = SystemTime::now();
                return Ok(Heard::Order(order?));
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(Heard::Order(Order::Stop)),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let slept = self.looked.elapsed().unwrap_or_default();
        self.looked = SystemTime::now();
        Ok(self.silence(self.life.since(&self.life.last).max(slept)))
    }

    /// Each silence is told once.
    fn silence(&mut self, without: Duration) -> Heard {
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

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), Told> {
    let thread = thread::Builder::new().name(name.into()).spawn(work);
    // They end with the program.
    thread.map(drop).map_err(|e| Told::file(Kind::Memory, &e))
}

fn read(mut input: impl BufRead, orders: &Sender<Result<Order, Told>>, life: &Life) {
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = input.by_ref().take(LONGEST).read_until(b'\n', &mut line);
        // The input is closed, or broken, which is the same: ymd is gone.
        if read.unwrap_or(0) == 0 {
            break;
        }
        life.last.store(life.now(), Ordering::Relaxed);
        let order = parse(&line);
        if order == Ok(Order::Pause) {
            // From the first one on, if there are many.
            let (first, relaxed) = (life.now(), Ordering::Relaxed);
            life.pause
                .compare_exchange(NEVER, first, relaxed, relaxed)
                .ok();
        }
        let last = order.is_err() || order == Ok(Order::Stop);
        if orders.send(order).is_err() || last {
            break;
        }
    }
    life.closed.store(true, Ordering::Relaxed);
}

fn parse(line: &[u8]) -> Result<Order, Told> {
    let wrong = |why| Told::new(Kind::Internal, why);
    if line.last() != Some(&b'\n') {
        return Err(wrong("an order is too long, or not whole"));
    }
    let order = serde_json::from_slice(line).map_err(|_| wrong("an order is not known"))?;
    let right = match &order {
        Order::Volume { music, voice } => [music, voice].iter().all(|v| (0.0..=1.0).contains(*v)),
        Order::Delay { ms } => DELAYS.contains(ms),
        _ => true,
    };
    right
        .then_some(order)
        .ok_or(wrong("an order is out of range"))
}

/// Ends the program if the microphone is open and it should not. It looks twice, so a computer
/// that wakes up has time to close it well.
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
            "{\"do\":\"alive\"}",
            "\n",
            long.leak(),
        ] {
            let error = orders(line).next(LONG).unwrap_err();
            assert_eq!(error.kind, Kind::Internal, "{line}");
        }
    }

    #[test]
    fn a_microphone_is_never_left_open() {
        // Ten minutes in, with all in order.
        let at = |seconds: u64| AtomicU64::new(600_000 - seconds * 1000);
        let life = |last, turn, pause: Option<u64>| Life {
            start: Instant::now()
                .checked_sub(Duration::from_secs(600))
                .unwrap(),
            last: at(last),
            turn: at(turn),
            pause: pause.map_or(AtomicU64::new(NEVER), at),
            listening: AtomicBool::new(true),
            closed: AtomicBool::new(false),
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
        // With the microphone closed there is nothing to watch.
        gone.listening = AtomicBool::new(false);
        assert!(!gone.is_wrong());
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
