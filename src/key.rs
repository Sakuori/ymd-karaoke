//! How much higher or lower than it was made a song is played, and a track that is moved so.

use serde::Deserialize;

use crate::events::Told;
use crate::pcm::Frame;
use crate::shift::{SIZE, Shifter};
use crate::tracks::{Playing, Track};

/// The semitones that a song is moved, from six lower to six higher. As the octave of who sings
/// does not matter, those are all the keys that there are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "i64")]
pub struct Key(i8);

impl TryFrom<i64> for Key {
    type Error = &'static str;

    fn try_from(semitones: i64) -> Result<Self, Self::Error> {
        i8::try_from(semitones)
            .ok()
            .filter(|semitones| (-6..=6).contains(semitones))
            .map(Self)
            .ok_or("a key goes from -6 to 6")
    }
}

impl Key {
    /// It sounds as it was made.
    pub fn is_original(self) -> bool {
        self.0 == 0
    }

    /// How many times faster each tone turns.
    pub fn ratio(self) -> f64 {
        (f64::from(self.0) / 12.0).exp2()
    }

    /// The note of the song as it was made for one that is sung in this key.
    pub fn undo(self, note: f32) -> f32 {
        note - f32::from(self.0)
    }
}

/// A track that plays in a key.
pub struct Keyed<'a> {
    playing: Playing<'a>,
    /// Nothing in its own key: then the sound is the one of the track, with no work.
    moved: Option<Moved>,
}

struct Moved {
    shifter: Shifter,
    /// Frames of the track that it has not taken.
    left: u64,
    /// Those that are moved before the first one that is asked, so that it is as if the song came
    /// from its start.
    early: usize,
    frames: Vec<Frame>,
}

impl<'a> Keyed<'a> {
    /// Plays from a frame on.
    pub fn from(track: &'a Track, start: u64, key: Key) -> Result<Self, Told> {
        if key.is_original() {
            let playing = track.from(start)?;
            let moved = None;
            return Ok(Self { playing, moved });
        }
        let first = start.saturating_sub(SIZE as u64);
        Ok(Self {
            playing: track.from(first)?,
            moved: Some(Moved {
                shifter: Shifter::new(key),
                left: track.frames().saturating_sub(first),
                early: usize::try_from(start - first).unwrap_or(SIZE),
                frames: Vec::new(),
            }),
        })
    }

    /// Adds to `out` what is ready with the next packet. It says `false` when there is no more.
    pub fn next(&mut self, out: &mut Vec<Frame>) -> Result<bool, Told> {
        let Some(moved) = &mut self.moved else {
            return self.playing.next(out);
        };
        moved.frames.clear();
        let more = self.playing.next(&mut moved.frames)?;
        // What a packet has after the end is not of the song.
        moved
            .frames
            .truncate(usize::try_from(moved.left).unwrap_or(usize::MAX));
        moved.left -= moved.frames.len() as u64;
        let from = out.len();
        moved.shifter.push(&moved.frames, out);
        let more = more && moved.left > 0;
        if !more {
            moved.shifter.finish(out);
        }
        let early = moved.early.min(out.len() - from);
        out.drain(from..from + early);
        moved.early -= early;
        Ok(more)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_only_the_keys_that_there_are() {
        for semitones in -6..=6 {
            let key = Key::try_from(semitones).unwrap();
            assert_eq!(key.is_original(), semitones == 0);
            assert_eq!(key.undo(60.0), 60.0 - semitones as f32);
        }
        for semitones in [-7, 7, 256, i64::MIN, i64::MAX] {
            assert!(Key::try_from(semitones).is_err(), "{semitones}");
        }
        assert_eq!(Key::default().ratio(), 1.0);
        assert!((Key(6).ratio() * Key(-6).ratio() - 1.0).abs() < 1e-12);
        assert!((Key(3).ratio() - 1.189_207).abs() < 1e-6);
    }

    #[test]
    fn is_read_as_a_whole_number() {
        let read = |text| serde_json::from_str::<Key>(text).ok();
        assert_eq!(read("-2"), Some(Key(-2)));
        assert_eq!(read("6"), Some(Key(6)));
        for text in ["7", "-7", "1.5", "2.0", "\"2\"", "null", "true"] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
