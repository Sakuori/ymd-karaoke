//! From the melody of each moment to the notes that are drawn: when each one starts, when it ends,
//! and how high it is. They are only to look at. The points come from the melody.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::melody::{STEP, Sung};
use crate::pitch::apart;

/// In milliseconds, and in semitones. It is written as `[start, end, pitch]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "(u32, u32, f32)", into = "(u32, u32, f32)")]
pub struct Note {
    pub start: u32,
    pub end: u32,
    pub pitch: f32,
}

impl From<(u32, u32, f32)> for Note {
    fn from((start, end, pitch): (u32, u32, f32)) -> Self {
        Self { start, end, pitch }
    }
}

impl From<Note> for (u32, u32, f32) {
    fn from(note: Note) -> Self {
        let pitch = (note.pitch * 100.0).round() / 100.0;
        (note.start, note.end, pitch)
    }
}

/// A consonant does not cut a note if it takes this many moments or less.
const HOLE: usize = 8;
/// A voice trembles. It is another note when it is this far from the last ones, in semitones,
/// for this many moments.
const ANOTHER: f32 = 0.8;
const SETTLED: usize = 5;
/// The moments that say how high the note is so far.
const RECENT: usize = 30;
/// A note with less moments is only the way from one to the other.
const SHORTEST: usize = 8;
/// Two octaves are never sung so close: one of them was misread.
const LEAP: f32 = 9.0;

pub fn notes(melody: &[Sung]) -> Vec<Note> {
    let mut notes: Vec<Note> = Vec::new();
    let mut run = Run::default();
    for (i, sung) in melody.iter().enumerate() {
        match sung.pitch.filter(|_| sung.sure > 0.0) {
            Some(pitch) => run.sing(i, pitch, &mut notes),
            None => run.rest(i, &mut notes),
        }
    }
    run.close(&mut notes);
    fold(&mut notes);
    notes
}

/// The note that is being sung.
#[derive(Default)]
struct Run {
    /// Each moment of it, and its place.
    sung: Vec<(usize, f32)>,
    /// The last ones, that may be the start of another.
    astray: Vec<(usize, f32)>,
    recent: VecDeque<f32>,
}

impl Run {
    fn sing(&mut self, place: usize, pitch: f32, notes: &mut Vec<Note>) {
        let now = median(self.recent.iter().copied()).unwrap_or(pitch);
        // The octave of a single moment can be misread, and then it is still the same note.
        let near = apart(pitch, now) < ANOTHER;
        let pitch = if near {
            pitch - 12.0 * ((pitch - now) / 12.0).round()
        } else {
            pitch
        };
        if !near {
            self.astray.push((place, pitch));
            if self.astray.len() >= SETTLED {
                let next = std::mem::take(&mut self.astray);
                self.close(notes);
                self.recent.extend(next.iter().map(|(_, pitch)| pitch));
                self.sung = next;
            }
            return;
        }
        self.sung.append(&mut self.astray);
        self.sung.push((place, pitch));
        self.recent.push_back(pitch);
        if self.recent.len() > RECENT {
            self.recent.pop_front();
        }
    }

    fn rest(&mut self, place: usize, notes: &mut Vec<Note>) {
        let last = self.astray.last().or(self.sung.last());
        if last.is_some_and(|(last, _)| place - last > HOLE) {
            self.close(notes);
        }
    }

    fn close(&mut self, notes: &mut Vec<Note>) {
        self.recent.clear();
        self.astray.clear();
        let sung = std::mem::take(&mut self.sung);
        let (Some((start, _)), Some((end, _))) = (sung.first(), sung.last()) else {
            return;
        };
        let Some(pitch) = median(sung.iter().map(|(_, pitch)| *pitch)) else {
            return;
        };
        if sung.len() < SHORTEST {
            return;
        }
        let ms = |place: usize| u32::try_from(place * STEP).unwrap_or(u32::MAX);
        notes.push(Note {
            start: ms(*start),
            end: ms(end + 1),
            pitch,
        });
    }
}

/// Puts back in its octave a note that is far from both of its neighbours.
fn fold(notes: &mut [Note]) {
    for i in 0..notes.len() {
        let near = notes.get(i.saturating_sub(3)..(i + 4).min(notes.len()));
        let around = median(near.unwrap_or_default().iter().map(|note| note.pitch));
        if let (Some(around), Some(note)) = (around, notes.get_mut(i)) {
            while note.pitch - around > LEAP {
                note.pitch -= 12.0;
            }
            while around - note.pitch > LEAP {
                note.pitch += 12.0;
            }
        }
    }
}

fn median(values: impl Iterator<Item = f32>) -> Option<f32> {
    let mut values: Vec<f32> = values.collect();
    let middle = values.len() / 2;
    (!values.is_empty()).then(|| *values.select_nth_unstable_by(middle, f32::total_cmp).1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sung(parts: &[(usize, Option<f32>)]) -> Vec<Note> {
        let moments = parts.iter().flat_map(|(count, note)| vec![*note; *count]);
        all(moments)
    }

    fn all(moments: impl IntoIterator<Item = Option<f32>>) -> Vec<Note> {
        let sung = |pitch: Option<f32>| Sung {
            pitch,
            sure: pitch.map_or(0.0, |_| 0.9),
        };
        notes(&moments.into_iter().map(sung).collect::<Vec<_>>())
    }

    fn note(start: u32, end: u32, pitch: f32) -> Note {
        Note { start, end, pitch }
    }

    #[test]
    fn a_change_of_pitch_or_a_silence_starts_another_note() {
        let notes = sung(&[
            (10, None),
            (30, Some(57.0)),
            (20, Some(59.0)),
            (40, None),
            (25, Some(59.0)),
        ]);
        assert_eq!(
            notes,
            [
                note(100, 400, 57.0),
                note(400, 600, 59.0),
                note(1000, 1250, 59.0),
            ]
        );
    }

    #[test]
    fn a_consonant_a_slip_and_a_tremble_do_not() {
        let mut moments = vec![Some(60.0); 20];
        moments.extend([None; 6]);
        moments.extend([Some(60.1); 10]);
        moments.extend([Some(66.0); 3]);
        moments.extend((0..60).map(|i| Some(60.0 + 0.5 * (i as f32 / 2.5).sin())));
        // The octave of these was misread.
        moments[8] = Some(48.0);
        moments[30] = Some(72.0);
        let notes = all(moments);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!((notes[0].start, notes[0].end), (0, 990));
        assert!((notes[0].pitch - 60.0).abs() < 0.2);
    }

    #[test]
    fn what_is_too_short_is_not_a_note() {
        assert!(sung(&[(7, Some(50.0)), (20, None)]).is_empty());
        assert!(sung(&[(100, None)]).is_empty());
        assert!(sung(&[]).is_empty());
    }

    #[test]
    fn a_lost_octave_comes_back() {
        let notes = sung(&[
            (20, Some(57.0)),
            (20, Some(59.0)),
            (20, Some(72.5)),
            (20, Some(62.0)),
        ]);
        let pitches: Vec<f32> = notes.iter().map(|note| note.pitch).collect();
        assert_eq!(pitches, [57.0, 59.0, 60.5, 62.0]);
    }

    #[test]
    fn is_written_as_three_numbers() {
        let text = serde_json::to_string(&note(10, 200, 57.123_4)).unwrap();
        assert_eq!(text, "[10,200,57.12]");
        assert_eq!(
            serde_json::from_str::<Note>(&text).unwrap(),
            note(10, 200, 57.12)
        );
    }
}
