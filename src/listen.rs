//! Only listens, for a person to see that the microphone hears them before they sing.

use std::io::Write;
use std::time::Duration;

use crate::args;
use crate::clock::{Anchor, Clock, Moment};
use crate::devices::told;
use crate::events::{Event, Failure, PROTOCOL, Speaker, Why};
use crate::microphone::Microphone;
use crate::noise::learned::Curve;
use crate::orders::{Heard, Order, Orders};

const TICK: Duration = Duration::from_millis(10);

pub fn listen(
    args: &args::Listen,
    mut orders: Orders,
    speaker: &mut Speaker<impl Write>,
) -> Result<(), Failure> {
    orders.listening(true);
    let mut microphone = Microphone::open(&args.microphone).map_err(told)?;
    if args.clean {
        microphone = microphone.clean(Curve::default());
    }
    speaker.say(&Event::Ready {
        protocol: PROTOCOL,
        ms: None,
        total: None,
    })?;
    let clock = from_now();
    while goes_on(orders.next(TICK)?)? {
        let mut said = Ok(());
        let heard = microphone.listen(&clock, |reading| {
            if said.is_ok() {
                said = speaker.say(&Event::Voice {
                    ms: None,
                    note: reading.note,
                    level: reading.level,
                });
            }
        });
        said?;
        heard.map_err(told)?;
    }
    drop(microphone);
    orders.listening(false);
    speaker.say(&Event::Done { ended: Some(false) })
}

/// A clock with no song: it starts to count now.
pub fn from_now() -> Clock {
    let mut clock = Clock::default();
    clock.anchor(Anchor {
        place: 0,
        at: Moment::now(),
    });
    clock
}

/// Whether to go on, where there is nothing to play nor to pause.
pub fn goes_on(heard: Heard) -> Result<bool, Failure> {
    match heard {
        Heard::Order(Order::Stop) => Ok(false),
        Heard::Silence | Heard::Absence => Err(told(Why::Silence).into()),
        Heard::Order(_) | Heard::Nothing => Ok(true),
    }
}
