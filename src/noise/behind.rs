//! How loud a room is behind the song that comes out of the speakers, in each group of tones.
//!
//! What plays is known, and what is heard goes up with it in a line: where the song would be
//! silence, what is left is the room. What `learned` knows is not good for this. The music that
//! never stops is there as noise, and without it a leak would look like a voice.

use crate::bands::{BANDS, Bands};

/// The moments that are remembered, some 12 seconds, and those that are needed to know something.
const MEMORY: usize = 384;
const FEWEST: usize = 45;
/// Somebody who sings is over the line, so it goes by what one of so many is under.
const ALONE: usize = 5;
/// The song has to be so many times louder in its loud third than in the quiet one.
const APART: f32 = 2.0;
/// Under this no song plays.
const SILENCE: f32 = 1e-7;
/// The room can be so many times louder than what is known to be noise. It is more than that and it
/// is a long note, which is always as loud too.
const MARGIN: f32 = 2.0;
/// The groups that are looked at each time.
const PART: usize = 2;

#[derive(Default)]
pub struct Behind {
    /// What played and what was heard in each group, for each moment.
    moments: Vec<[Bands; 2]>,
    next: usize,
    /// The next group that is looked at.
    band: usize,
    noise: Bands,
    pairs: Vec<(f32, f32)>,
}

impl Behind {
    /// Takes what played and what was heard, and gives what was heard without the room. `known`
    /// is what was learned as noise when nobody sang.
    pub fn without(&mut self, song: Bands, heard: &Bands, known: &Bands) -> Bands {
        match self.moments.get_mut(self.next) {
            Some(moment) => *moment = [song, *heard],
            None => self.moments.push([song, *heard]),
        }
        self.next = (self.next + 1) % MEMORY;
        for _ in 0..PART {
            let found = self.line(self.band);
            if let Some((noise, found)) = self.noise.get_mut(self.band).zip(found) {
                *noise = found;
            }
            self.band = (self.band + 1) % BANDS;
        }
        let mut left = *heard;
        for ((left, noise), known) in left.iter_mut().zip(self.noise).zip(known) {
            *left = (*left - noise.min(known * MARGIN)).max(0.0);
        }
        left
    }

    /// Forgets what was heard, and keeps what it found out.
    pub fn rest(&mut self) {
        self.moments.clear();
        self.pairs.clear();
        self.next = 0;
    }

    /// Where the line of a group starts. Nothing if there is not enough to tell.
    fn line(&mut self, band: usize) -> Option<f32> {
        if self.moments.len() < FEWEST {
            return None;
        }
        self.pairs.clear();
        let moments = self.moments.iter();
        self.pairs.extend(moments.filter_map(|[song, heard]| {
            let (song, heard) = (song.get(band)?, heard.get(band)?);
            Some((*song, *heard))
        }));
        self.pairs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let third = self.pairs.len() / 3;
        let loud = self.pairs.len() - third;
        let quiet = end(self.pairs.get_mut(..third)?)?;
        let loud = end(self.pairs.get_mut(loud..)?)?;
        // Without a song there is only the room.
        if loud.0 < SILENCE {
            return Some(quiet.1);
        }
        // With one that is always as loud nobody can tell.
        if loud.0 < quiet.0 * APART {
            return Some(0.0);
        }
        let rises = ((loud.1 - quiet.1) / (loud.0 - quiet.0)).max(0.0);
        Some((quiet.1 - rises * quiet.0).max(0.0))
    }
}

/// How loud the song is in some moments, and what is heard then when nobody sings.
fn end(pairs: &mut [(f32, f32)]) -> Option<(f32, f32)> {
    let song = pairs.iter().map(|(song, _)| song).sum::<f32>() / pairs.len() as f32;
    let place = pairs.len() / ALONE;
    if place >= pairs.len() {
        return None;
    }
    let (_, (_, heard), _) = pairs.select_nth_unstable_by(place, |a, b| a.1.total_cmp(&b.1));
    Some((song, *heard))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left of some moments, with the song as loud as it says for each one.
    fn left(behind: &mut Behind, room: f32, song: impl Fn(usize) -> f32, sung: f32) -> Vec<f32> {
        let moment = |i: usize| {
            // Somebody sings half of the time.
            let sings = if (i / 20).is_multiple_of(2) {
                sung
            } else {
                0.0
            };
            let song = song(i);
            let heard = song * 0.1 + room + sings;
            behind.without([song; BANDS], &[heard; BANDS], &[1.0; BANDS])[3]
        };
        (0..400).map(moment).collect()
    }

    fn comes_and_goes(i: usize) -> f32 {
        1e-3 * (1.0 + (i * 7 % 10) as f32)
    }

    #[test]
    fn a_room_is_what_is_left_without_the_song() {
        for room in [0.0, 1e-4, 1e-2] {
            let left = left(&mut Behind::default(), room, comes_and_goes, 0.03);
            // At first nothing is known, and then there are the song and who sings.
            assert_eq!(left[0], comes_and_goes(0) * 0.1 + room + 0.03);
            for (i, left) in left.iter().enumerate().skip(100) {
                let sings = if (i / 20).is_multiple_of(2) {
                    0.03
                } else {
                    0.0
                };
                let wanted = comes_and_goes(i) * 0.1 + sings;
                assert!((left - wanted).abs() < 3e-4, "{room}, {i}: {left} {wanted}");
            }
        }
    }

    #[test]
    fn without_a_song_all_is_the_room() {
        let left = left(&mut Behind::default(), 0.01, |_| 0.0, 0.03);
        assert!((left[390] - 0.0).abs() < 1e-6 && (left[370] - 0.03).abs() < 1e-6);
    }

    #[test]
    fn with_a_song_that_is_always_as_loud_nobody_can_tell() {
        let left = left(&mut Behind::default(), 0.01, |_| 0.01, 0.0);
        assert!(left.iter().all(|left| (left - 0.011).abs() < 1e-6));
    }

    #[test]
    fn what_is_louder_than_the_noise_is_somebody() {
        let mut behind = Behind::default();
        let known = [0.01; BANDS];
        for i in 0..200 {
            // A long note, and the song in the headphones.
            let left = behind.without([comes_and_goes(i); BANDS], &[0.05; BANDS], &known);
            assert!(left[3] > 0.029, "{}", left[3]);
        }
    }

    #[test]
    fn a_pause_does_not_change_the_room() {
        let mut behind = Behind::default();
        left(&mut behind, 0.01, comes_and_goes, 0.0);
        behind.rest();
        assert!(behind.moments.is_empty());
        let left = left(&mut behind, 0.01, comes_and_goes, 0.0);
        assert!(left[0] < comes_and_goes(0) * 0.1 + 3e-4, "{}", left[0]);
    }
}
