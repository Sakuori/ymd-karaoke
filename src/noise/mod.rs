//! Takes the noise of a room out of the microphone: a fan, the air, a vacuum cleaner, a street.
//! What is always there is noise. A voice comes and goes, looks like itself a little later, and
//! never holds the same note for long.
//!
//! - `learned` is how loud the noise is in each tone, and how much of it is there now.
//! - `notes` takes it out of each window where a note is looked for, and says whether somebody
//!   sings.
//! - `room` takes it out of the voice that others hear.
//! - `behind` is how loud the room is behind the song that comes out of the speakers. `leak` needs
//!   it: with a noise over everything, it can't tell how much of the song arrives.
//!
//! What was heard is forgotten when the microphone closes. Only a curve stays, a number for each
//! tone, so that a pause doesn't start from nothing. It is not written anywhere.

pub mod behind;
pub mod learned;
pub mod notes;
pub mod room;

/// Under this a noise is not heard, and to take it out only hurts: -66 decibels, as power.
const NOTHING: f32 = 2.5e-7;
/// No sample of a microphone is louder than this, and one that is not a number is silence: a
/// single one would stay in what is learned.
const LOUDEST: f32 = 4.0;

/// What was found out of a moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Found {
    /// There is a note, of somebody or of a machine that is not known yet.
    pub note: bool,
    /// Somebody sings.
    pub voice: bool,
}

pub fn sane(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-LOUDEST, LOUDEST)
    } else {
        0.0
    }
}

/// How loud each tone of a piece is, up to half the rate.
fn power(tones: &[[f32; 2]]) -> impl Iterator<Item = f32> {
    let half = tones.iter().take(tones.len() / 2 + 1);
    half.map(|[re, im]| re * re + im * im)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_a_sample_is_silence() {
        for (sample, wanted) in [
            (0.5, 0.5),
            (-1.0, -1.0),
            (1e30, LOUDEST),
            (f32::NAN, 0.0),
            (f32::INFINITY, 0.0),
        ] {
            assert_eq!(sane(sample), wanted);
        }
    }
}
