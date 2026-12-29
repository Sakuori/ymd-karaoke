//! The points are fair: what each thing in front of the microphone has to be worth, with sound
//! instead of a person. It goes all the way: the melody that `prepare` finds, those that the
//! microphone hears, and the points.

use ymd_karaoke::melody::{Sung, melody};
use ymd_karaoke::pitch::{self, Live};
use ymd_karaoke::resample::Resampler;
use ymd_karaoke::score::{Difficulty, Heard, Moment, Score, USUAL, Verdict, Word};

#[path = "../examples/try/song.rs"]
mod song;

use song::{ESTRELLITA, MARTINILLO, RATE};

const ALL: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard];

fn slow(sound: &[f32]) -> Vec<[f32; 1]> {
    let sound: Vec<[f32; 1]> = sound.iter().map(|s| [*s]).collect();
    let (mut resampler, mut out) = (Resampler::new(RATE as u32, pitch::RATE), Vec::new());
    resampler.push(&sound, &mut out);
    resampler.finish(&mut out);
    out
}

/// The points of a sound in front of the microphone while «Martinillo» plays.
fn points(sound: &[f32], difficulty: Difficulty) -> (u32, Vec<Verdict>) {
    let phrases: Vec<Vec<Word>> = MARTINILLO
        .words()
        .iter()
        .map(|phrase| {
            let word = |w: &song::Timed| Word {
                start: w.start,
                end: w.end,
            };
            phrase.iter().map(word).collect()
        })
        .collect();
    let original = slow(&MARTINILLO.voice(0.0)).into_flattened();
    let moment = |sung: &Sung| Moment {
        pitch: sung.pitch,
        sure: sung.sure,
    };
    let melody = melody(&original).iter().map(moment).collect();
    let mut score = Score::new(&phrases, melody, difficulty, USUAL);
    let mut live = Live::default();
    let sound = slow(sound);
    const STEP: usize = 160;
    for (i, piece) in sound.chunks(STEP).enumerate() {
        live.push(piece, |reading, _, ago| {
            let place = (i * STEP + piece.len()) as i64 - ago as i64;
            score.hear(Heard {
                ms: place * 1000 / i64::from(pitch::RATE),
                note: reading.note,
                level: reading.level,
            });
        });
    }
    let verdicts = score.passed(i64::MAX - 1000);
    (score.points(), verdicts.into_iter().map(|v| v.1).collect())
}

fn quieter(sound: &[f32], decibels: f32) -> Vec<f32> {
    let gain = 10_f32.powf(-decibels / 20.0);
    sound.iter().map(|s| s * gain).collect()
}

#[test]
fn the_original_voice_has_almost_all() {
    for difficulty in ALL {
        let (points, verdicts) = points(&MARTINILLO.voice(0.0), difficulty);
        assert!(points >= 9500, "{difficulty:?}: {points}");
        assert_eq!(verdicts, [Verdict::Perfect; 8]);
    }
}

#[test]
fn so_does_an_octave_lower() {
    for difficulty in ALL {
        let (points, _) = points(&MARTINILLO.voice(-12.0), difficulty);
        assert!(points >= 9500, "{difficulty:?}: {points}");
    }
}

#[test]
fn three_semitones_higher_is_another_song() {
    for difficulty in ALL {
        let (points, _) = points(&MARTINILLO.voice(3.0), difficulty);
        assert!(points <= 2500, "{difficulty:?}: {points}");
    }
}

#[test]
fn the_voice_of_another_song_is_not_worth_much() {
    for difficulty in ALL {
        let (points, _) = points(&ESTRELLITA.voice(0.0), difficulty);
        assert!(points <= 3000, "{difficulty:?}: {points}");
    }
}

#[test]
fn what_the_speakers_leave_is_almost_nothing() {
    for difficulty in ALL {
        let (points, _) = points(&quieter(&MARTINILLO.music(), 20.0), difficulty);
        assert!(points <= 500, "{difficulty:?}: {points}");
    }
}

#[test]
fn silence_is_nothing() {
    for difficulty in ALL {
        let silence = vec![0.0; RATE * 10];
        let (points, verdicts) = points(&silence, difficulty);
        assert_eq!(points, 0);
        assert_eq!(verdicts, [Verdict::Missed; 8]);
    }
}
