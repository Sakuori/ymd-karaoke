//! Everything the program does. `main.rs` only gives it the arguments, the input and the output.
//!
//! - `prepare` leaves a song ready: `pcm` reads the tracks, `tracks` compresses them, `pitch` and
//!   `melody` find what the voice sings, `notes` what is drawn, and `beat` what the body follows.
//! - `sing` plays it and listens: `player` gets the sound ready, `output` and `microphone` are the
//!   devices or those that pretend, `clock` tells which moment of the song is heard, `leak` tells
//!   a voice from the speakers, and `orders` what ymd asks.
//! - `score` counts the points. The program does not use it: it belongs to `ymd-core`.
//! - `characters` checks and cuts what somebody paints to sing with it.

pub mod args;
pub mod beat;
pub mod characters;
pub mod clock;
pub mod delay;
pub mod devices;
pub mod events;
pub mod fft;
pub mod leak;
pub mod listen;
pub mod melody;
pub mod microphone;
pub mod notes;
pub mod orders;
pub mod output;
pub mod pcm;
pub mod pitch;
pub mod player;
pub mod prepare;
pub mod resample;
pub mod score;
pub mod sing;
pub mod song;
pub mod tracks;

mod run;

pub use run::run;
