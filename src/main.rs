//! `ymd-karaoke`. What it does is in `lib.rs`, and how to talk to it in `PROTOCOL.md`.

use std::process::ExitCode;

fn main() -> ExitCode {
    ymd_karaoke::run(std::env::args_os().skip(1))
}
