//! The points are fair: what each thing in front of the microphone has to be worth, with sound
//! instead of a person. It goes all the way: the melody that `prepare` finds, those that the
//! microphone hears, and the points.

use std::sync::LazyLock;

use ymd_karaoke::bands::{PIECE, Tones};
use ymd_karaoke::key::Key;
use ymd_karaoke::leak::{self, Leak, Playing};
use ymd_karaoke::melody::{Sung, melody};
use ymd_karaoke::pitch::{self, Live};
use ymd_karaoke::resample::Resampler;
use ymd_karaoke::score::{Difficulty, Heard, Moment, Score, USUAL, Verdict, Word};
use ymd_karaoke::shift::Shifter;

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

/// The original voice, the music, and the melody that is asked. They take a while to make.
static VOICE: LazyLock<Vec<f32>> = LazyLock::new(|| MARTINILLO.voice(0.0));
static MUSIC: LazyLock<Vec<f32>> = LazyLock::new(|| MARTINILLO.music());
static MELODY: LazyLock<Vec<Moment>> = LazyLock::new(|| {
    let moment = |sung: &Sung| Moment {
        pitch: sung.pitch,
        sure: sung.sure,
    };
    let original = slow(&VOICE).into_flattened();
    melody(&original).iter().map(moment).collect()
});

/// The points of a sound in front of the microphone while «Martinillo» plays.
fn points(sound: &[f32], difficulty: Difficulty) -> (u32, Vec<Verdict>) {
    points_in(Key::default(), sound, difficulty)
}

/// The same while the song plays in another key.
fn points_in(key: Key, sound: &[f32], difficulty: Difficulty) -> (u32, Vec<Verdict>) {
    points_without(key, &mut Leak::default(), [0.0; 2], sound, difficulty)
}

/// The same without what gets in from the speakers, which play the voice and the music that loud.
fn points_without(
    key: Key,
    leak: &mut Leak,
    gains: [f32; 2],
    sound: &[f32],
    difficulty: Difficulty,
) -> (u32, Vec<Verdict>) {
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
    let mut score = Score::new(&phrases, MELODY.clone(), difficulty, USUAL);
    let mut live = Live::default();
    let sound = slow(sound);
    const STEP: usize = 160;
    for (i, piece) in sound.chunks(STEP).enumerate() {
        live.push(piece, |heard, ago| {
            let place = (i * STEP + piece.len()) as i64 - ago as i64;
            let ms = place * 1000 / i64::from(pitch::RATE);
            let reading = leak.without(&heard, ms, gains);
            score.hear(Heard {
                ms,
                note: reading.note.map(|note| key.undo(note)),
                level: reading.level,
            });
        });
    }
    let verdicts = score.passed(i64::MAX - 1000);
    (score.points(), verdicts.into_iter().map(|v| v.1).collect())
}

/// The points of a singer while the speakers play the song, with the original voice at a volume
/// from 0 to 1. What they play arrives that loud, a little later and from the wall again.
fn points_with_speakers(singer: &[f32], music: &[f32], guide: f32, loud: f32) -> u32 {
    points_with([&VOICE, music], Key::default(), singer, guide, loud)
}

/// The same with both tracks as they sound in a key.
fn points_with(tracks: [&[f32]; 2], key: Key, singer: &[f32], guide: f32, loud: f32) -> u32 {
    let gains = [guide * guide, 0.64];
    let both = tracks[0].iter().zip(tracks[1]);
    let song: Vec<f32> = both.map(|(v, m)| v * gains[0] + m * gains[1]).collect();
    let at = |i: usize, late: usize| i.checked_sub(late).map_or(0.0, |i| song[i]);
    let room = |i| (at(i, 900) + 0.4 * at(i, 2700)) * loud;
    let sound: Vec<f32> = singer
        .iter()
        .enumerate()
        .map(|(i, s)| s + room(i))
        .collect();

    let (mut leak, mut tones) = (Leak::default(), Tones::default());
    let [voice, music] = tracks.map(|sound| slow(sound).into_flattened());
    for start in (0..music.len()).step_by(leak::STEP) {
        leak.plays(Playing {
            ms: (start + PIECE / 2) as i64 * 1000 / i64::from(pitch::RATE),
            voice: tones.bands(&voice[start..]),
            music: tones.bands(&music[start..]),
        });
    }
    points_without(key, &mut leak, gains, &sound, Difficulty::Normal).0
}

/// A sound as the program plays it in another key.
fn moved(key: Key, sound: &[f32]) -> Vec<f32> {
    let sound: Vec<[f32; 2]> = sound.iter().map(|sample| [*sample; 2]).collect();
    let (mut shifter, mut out) = (Shifter::new(key), Vec::new());
    shifter.push(&sound, &mut out);
    shifter.finish(&mut out);
    out.into_iter().map(|[left, _]| left).collect()
}

const KEYS: [i64; 4] = [3, -3, 6, -6];

fn key(semitones: i64) -> Key {
    Key::try_from(semitones).unwrap()
}

/// The volumes of the original voice.
const GUIDES: [f32; 4] = [0.0, 0.2, 0.5, 1.0];

fn quieter(sound: &[f32], decibels: f32) -> Vec<f32> {
    let gain = 10_f32.powf(-decibels / 20.0);
    sound.iter().map(|s| s * gain).collect()
}

#[test]
fn the_original_voice_has_almost_all() {
    for difficulty in ALL {
        let (points, verdicts) = points(&VOICE, difficulty);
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
fn in_another_key_the_points_are_the_same() {
    for difficulty in ALL {
        let (original, verdicts) = points(&VOICE, difficulty);
        for semitones in KEYS {
            // Both a person who sings it so and the original voice as it is moved.
            let singer = MARTINILLO.voice(semitones as f32);
            for sound in [singer, moved(key(semitones), &VOICE)] {
                let (points, moved) = points_in(key(semitones), &sound, difficulty);
                let apart = points.abs_diff(original);
                assert!(
                    apart <= 100,
                    "{semitones} {difficulty:?}: {points} {original}"
                );
                assert_eq!(moved, verdicts);
            }
        }
    }
}

#[test]
fn who_stays_in_the_old_key_has_no_points() {
    for semitones in KEYS {
        for difficulty in ALL {
            let (points, _) = points_in(key(semitones), &VOICE, difficulty);
            assert_eq!(points, 0, "{semitones} {difficulty:?}");
        }
    }
}

#[test]
fn the_speakers_are_known_in_another_key() {
    let nobody = vec![0.0; MUSIC.len()];
    for semitones in KEYS {
        let key = key(semitones);
        let (voice, music) = (moved(key, &VOICE), moved(key, &MUSIC));
        let singer = MARTINILLO.voice(semitones as f32);
        for guide in [0.0, 1.0] {
            let points = points_with([&voice, &music], key, &singer, guide, 0.3);
            assert!(points >= 9500, "{semitones}, {guide}: {points}");
            let points = points_with([&voice, &music], key, &nobody, guide, 0.3);
            assert!(points <= 500, "{semitones}, {guide}: {points}");
        }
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
        let (points, _) = points(&quieter(&MUSIC, 20.0), difficulty);
        assert!(points <= 500, "{difficulty:?}: {points}");
    }
}

#[test]
fn the_original_voice_takes_no_points_from_who_sings() {
    for higher in [0.0, -12.0] {
        let singer = MARTINILLO.voice(higher);
        // With headphones, and with speakers.
        for (guide, loud) in GUIDES.into_iter().flat_map(|g| [(g, 0.0), (g, 0.3)]) {
            let points = points_with_speakers(&singer, &MUSIC, guide, loud);
            assert!(points >= 9500, "{higher}, {guide}, {loud}: {points}");
        }
    }
}

#[test]
fn it_can_start_with_the_voices_alone() {
    // The music comes in while they sing, so what is heard then is not only the room.
    let singer = MARTINILLO.voice(-12.0);
    let mut music = MUSIC.clone();
    music[..12 * RATE].fill(0.0);
    for guide in GUIDES {
        let points = points_with_speakers(&singer, &music, guide, 0.0);
        assert!(points >= 9500, "{guide}: {points}");
    }
}

#[test]
fn the_original_voice_in_the_speakers_gives_no_points() {
    let nobody = vec![0.0; MUSIC.len()];
    for (guide, loud) in GUIDES.into_iter().flat_map(|g| [(g, 0.1), (g, 0.3)]) {
        let points = points_with_speakers(&nobody, &MUSIC, guide, loud);
        assert!(points <= 500, "{guide}, {loud}: {points}");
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
