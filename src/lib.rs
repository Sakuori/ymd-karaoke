//! Everything the program does. `main.rs` only gives it the arguments, the input and the output.
//!
//! - `prepare` leaves a song ready: `pcm` reads the tracks, `tracks` compresses them, `pitch` and
//!   `melody` find what the voice sings, `notes` what is drawn, and `beat` what the body follows.
//! - `sing` plays it and listens: `player` gets the sound ready, `output` and `microphone` are the
//!   devices or those that pretend, `clock` tells which moment of the song is heard, `leak` tells
//!   a voice from the speakers with the `bands` of both, and `orders` what ymd asks. In another key, `key` is how far it
//!   is, `shift` moves the sound with the `blows` in their place, and `limit` keeps it from being
//!   too loud. `noise` takes the noise of the room out of what is heard, if it is asked.
//! - `share` leaves what `sing` hears for others, if it is asked: `gate` lets through only the
//!   voice, and `packets` is how it travels. The program doesn't send it: it says it.
//! - `hear` plays the song with the voice of somebody else: `arrivals` puts in order what comes,
//!   `voice` makes sound of it, `pace` tells how fast to go, and `follow` joins it with the music.
//!   It has no microphone.
//! - `score` counts the points. The program does not use it: it belongs to `ymd-core`.
//! - `characters` checks and cuts what somebody paints to sing with it, and `stages` the place
//!   where they sing. `drawings` is what both share. `included` has the ones that nobody has to
//!   paint nor download.

pub mod args;
pub mod arrivals;
pub mod bands;
pub mod beat;
pub mod blows;
pub mod characters;
pub mod clock;
pub mod delay;
pub mod devices;
pub mod drawings;
pub mod events;
pub mod fft;
pub mod follow;
pub mod gate;
pub mod hear;
pub mod included;
pub mod key;
pub mod leak;
pub mod limit;
pub mod listen;
pub mod melody;
pub mod microphone;
pub mod noise;
pub mod notes;
pub mod orders;
pub mod output;
pub mod pace;
pub mod packets;
pub mod pcm;
pub mod pitch;
pub mod player;
pub mod prepare;
pub mod reel;
pub mod resample;
pub mod score;
pub mod share;
pub mod shift;
pub mod sing;
pub mod song;
pub mod sounding;
pub mod stages;
pub mod tracks;
pub mod voice;

mod run;

pub use run::run;
