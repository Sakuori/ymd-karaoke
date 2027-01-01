//! What comes with Karaoke: the three stages and the two characters that nobody has to download.
//!
//! They were drawn with ymd and are only for it, but they travel in this program so that whoever does
//! not sing does not carry them. ymd knows where each piece is in them: the version of this program
//! that it asks for is the one that goes with what it knows.

use std::io::Write;
use std::path::Path;

use crate::drawings::{leave, ready};
use crate::events::{Failure, Speaker};

macro_rules! art {
    ($($name:literal),+ $(,)?) => {
        &[$((concat!($name, ".webp"), include_bytes!(concat!("../assets/art/", $name, ".webp")))),+]
    };
}

/// Each one is a WebP. A stage has three: what is behind, the curtain, and all the other pieces in the
/// same picture.
pub const ART: &[(&str, &[u8])] = art![
    "theater-sky",
    "theater-drape",
    "theater-props",
    "patio-sky",
    "patio-drape",
    "patio-props",
    "terrace-sky",
    "terrace-drape",
    "terrace-props",
    "kiri",
    "amate",
];

pub fn art(out: &Path, speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    ready(speaker)?;
    Ok(leave(out, ART)?)
}
