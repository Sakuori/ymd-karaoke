//! From the arguments to the exit code.

use std::ffi::OsString;
use std::io::{self, BufReader, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;

use crate::args::{self, Args};
use crate::characters::{character, template};
use crate::delay::delay;
use crate::devices::{Side, list};
use crate::events::{Event, Failure, Kind, PROTOCOL, Speaker, Told};
use crate::hear::hear;
use crate::included::art;
use crate::listen::listen;
use crate::orders::{Asked, Orders};
use crate::prepare::prepare;
use crate::sing::sing;
use crate::stages::{stage, stage_template};

/// Runs the program with the arguments that follow its name.
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode {
    let args: Vec<OsString> = args.into_iter().collect();
    if args.first().is_some_and(|arg| arg == "--version") {
        let version = concat!("ymd-karaoke ", env!("CARGO_PKG_VERSION"), "\n");
        let said = io::stdout().write_all(version.as_bytes());
        return said.map_or(ExitCode::FAILURE, |()| ExitCode::SUCCESS);
    }
    // What breaks in a library is told as any other error, without the paths of its message.
    std::panic::set_hook(Box::new(|_| {}));
    let mut speaker = Speaker::new(io::stdout());
    let result = catch_unwind(AssertUnwindSafe(|| work(args, &mut speaker)));
    let result = result.unwrap_or_else(|_| {
        let why = "it stopped where it should not";
        Err(Told::new(Kind::Internal, why).into())
    });
    match result {
        Ok(()) => return ExitCode::SUCCESS,
        // If nobody reads, there is nothing else to do: the code still says it.
        Err(Failure::Told(told)) => speaker.say(&Event::Error(&told)).unwrap_or(()),
        Err(Failure::Unheard) => {}
    }
    ExitCode::FAILURE
}

fn work(args: Vec<OsString>, speaker: &mut Speaker<io::Stdout>) -> Result<(), Failure> {
    let args = args::parse(args).map_err(|why| Told::new(Kind::Internal, why))?;
    match args {
        Args::Prepare(args) => {
            prepare(&args, speaker)?;
            speaker.say(&Event::Done { ended: None })
        }
        Args::Sing(args) => sing(&args, orders()?, speaker),
        Args::Hear(args) => hear(&args, orders()?, speaker),
        Args::Listen(microphone) => listen(&microphone, orders()?, speaker),
        Args::Delay(args) => delay(&args, orders()?, speaker),
        Args::Devices => {
            speaker.say(&Event::Devices {
                protocol: PROTOCOL,
                microphones: &list(Side::Microphone)?,
                outputs: &list(Side::Output)?,
            })?;
            speaker.say(&Event::Done { ended: None })
        }
        Args::Template(out) => {
            template(&out, speaker)?;
            speaker.say(&Event::Done { ended: None })
        }
        Args::Character(args) => {
            character(&args, speaker)?;
            speaker.say(&Event::Done { ended: None })
        }
        Args::StageTemplate(out) => {
            stage_template(&out, speaker)?;
            speaker.say(&Event::Done { ended: None })
        }
        Args::Stage(args) => {
            stage(&args, speaker)?;
            speaker.say(&Event::Done { ended: None })
        }
        Args::Art(out) => {
            art(&out, speaker)?;
            speaker.say(&Event::Done { ended: None })
        }
    }
}

fn orders<O: Asked>() -> Result<Orders<O>, Told> {
    Orders::new(BufReader::new(io::stdin()))
}
