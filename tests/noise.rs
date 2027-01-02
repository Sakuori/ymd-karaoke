//! The noise of a room is taken out, and the voice is not. `measure` says how it is measured.
//!
//! These voices and noises are made of arithmetic, so the limits are theirs: `examples/noise.rs`
//! is for real ones.

mod measure;

use std::f32::consts::TAU;
use std::sync::LazyLock;

use measure::{Chance, Measures, RATE, Singer, Song, at, decibels, fan, hear, mix, power, sine};
use measure::{street, turned};
use ymd_karaoke::pitch::Reading;

/// Twelve seconds of music, and then somebody who sings.
const BEFORE: usize = 12 * RATE;
const LONG: usize = 30 * RATE;
/// How loud they sing, in decibels.
const VOICE: f32 = -20.0;

type Noise = fn(usize, u32) -> Vec<f32>;

/// A wave with its harmonics, louder where a mouth makes them louder.
fn sung(turn: f32, hertz: f32) -> f32 {
    let harmonics = (1_u8..16).map(|h| {
        let (h, hz) = (f32::from(h), f32::from(h) * hertz);
        let mouth = |middle: f32, wide: f32| 1.0 / (1.0 + ((hz - middle) / wide).powi(2));
        let loud = (mouth(600.0, 200.0) + 0.6 * mouth(1300.0, 250.0) + 0.1) / h.sqrt();
        loud * (TAU * h * turn).sin()
    });
    harmonics.sum()
}

/// Words of a note that trembles, some of them with an S first, and a rest after each six.
fn voice(low: f32, seed: u32) -> Vec<f32> {
    const WORD: usize = RATE * 6 / 10;
    const STEPS: [f32; 10] = [0.0, 2.0, 4.0, 5.0, 7.0, 4.0, 2.0, 9.0, 7.0, 5.0];
    let mut chance = Chance(seed);
    let (mut turn, mut air) = (0.0_f32, 0.0);
    let sing = |i| {
        let (word, place) = (i / WORD, (i % WORD) as f32 / RATE as f32);
        if word % 10 >= 6 {
            return 0.0;
        }
        let trembles = 0.25 * sine(5.5, i) * (place * 4.0).min(1.0);
        let note = low + STEPS[word % STEPS.len()] + trembles;
        let hertz = 440.0 * ((note - 69.0) / 12.0).exp2();
        turn = (turn + hertz / RATE as f32).fract();
        let noise = chance.next();
        air += 0.5 * (noise - air);
        if word.is_multiple_of(3) && place < 0.07 {
            return 0.3 * (noise - air);
        }
        let ends = (0.58 - place) / 0.05;
        sung(turn, hertz) * (place / 0.03).min(ends).clamp(0.0, 1.0)
    };
    let mut sound: Vec<f32> = (0..LONG - BEFORE).map(sing).collect();
    // A part of it is rests.
    at(&mut sound, VOICE - 2.0);
    sound.splice(0..0, vec![0.0; BEFORE]);
    sound
}

/// A low voice and a high one.
static SINGERS: LazyLock<Vec<Singer>> = LazyLock::new(|| {
    let low = [(45.0, 1), (58.0, 2)];
    let singers = low.map(|(low, seed)| Singer::new(voice(low, seed)));
    singers.into()
});

/// Air, and a whistle that moves a little.
fn vacuum(long: usize, seed: u32) -> Vec<f32> {
    let (mut air, mut turn) = (Chance(seed), 0.0_f32);
    let sample = |i| {
        turn = (turn + (420.0 + 3.0 * sine(0.3, i)) / RATE as f32).fract();
        let whistle = (1_u8..5).map(|h| (TAU * f32::from(h) * turn).sin() / f32::from(h));
        0.3 * air.next() + 0.25 * whistle.sum::<f32>()
    };
    (0..long).map(sample).collect()
}

fn loud(mut noise: Vec<f32>, under: f32) -> Vec<f32> {
    at(&mut noise, VOICE - under);
    noise
}

/// Measures all of them next to a noise that is so many decibels under.
fn next_to(noise: Noise, under: f32, clean: bool) -> Measures {
    measured(clean, |singer, seed| {
        (singer.sound.clone(), loud(noise(LONG, seed), under))
    })
}

/// Measures what gets to the microphone of each one, and the noise that gets with it.
fn measured(clean: bool, sound: impl Fn(&Singer, u32) -> (Vec<f32>, Vec<f32>)) -> Measures {
    let mut all = Measures::default();
    for (singer, seed) in SINGERS.iter().zip(20..) {
        let (voice, noise) = sound(singer, seed);
        let both = hear(&mix(&voice, &noise), None, clean);
        let silent = hear(&noise, None, clean);
        all.join(&singer.measure(&both, &silent, &voice, &noise));
    }
    all
}

/// Who sings is heard as well as if they were alone, and who doesn't has no points.
fn is_heard(all: &Measures) {
    assert!(all.sings.get() > 9_900.0, "{all:?}");
    assert!(all.silent.get() < 50.0, "{all:?}");
    assert!(all.notes.get() > 98.0, "{all:?}");
    assert!(all.lost.get() < 2.0, "{all:?}");
    assert!(all.starts.get() > 85.0, "{all:?}");
}

#[test]
fn without_a_noise_nothing_is_lost() {
    let all = measured(true, |singer, _| (singer.sound.clone(), vec![0.0; LONG]));
    is_heard(&all);
    assert!(all.notes.get() > 99.0 && all.lost.get() < 1.0, "{all:?}");
}

#[test]
fn a_fan_is_taken_out() {
    let all = next_to(fan, 10.0, true);
    is_heard(&all);
    // Most of the time the others hear nothing when nobody sings.
    assert!(all.open.get() < 50.0, "{all:?}");
    assert!(decibels(all.rest.get()) < -40.0, "{all:?}");
}

#[test]
fn a_loud_fan_takes_no_points() {
    let as_it_is = next_to(fan, 4.0, false);
    let clean = next_to(fan, 4.0, true);
    is_heard(&clean);
    assert!(clean.notes.get() > as_it_is.notes.get() + 5.0);
}

#[test]
fn a_street_is_taken_out() {
    is_heard(&next_to(street, 10.0, true));
}

#[test]
fn a_machine_that_whistles_gives_no_points() {
    assert!(next_to(vacuum, 10.0, false).silent.get() > 500.0);
    is_heard(&next_to(vacuum, 10.0, true));
}

#[test]
fn a_noise_can_start_and_end_in_the_middle() {
    for starts in [true, false] {
        is_heard(&measured(true, |singer, seed| {
            let mut noise = loud(fan(LONG, seed), 10.0);
            let (first, last) = noise.split_at_mut(LONG * 2 / 3);
            if starts { first } else { last }.fill(0.0);
            (singer.sound.clone(), noise)
        }));
    }
}

#[test]
fn a_microphone_can_turn_itself_up_and_down() {
    is_heard(&measured(true, |singer, seed| {
        let noise = loud(fan(LONG, seed), 10.0);
        let turn = |of: &[f32], gains: &[f32]| of.iter().zip(gains).map(|(s, g)| s * g).collect();
        let gains = turned(&mix(&singer.sound, &noise));
        (turn(&singer.sound, &gains), turn(&noise, &gains))
    }));
}

#[test]
fn a_long_note_is_not_a_machine() {
    // After some noise, and as the first thing that is heard.
    for (before, seconds) in [(12, 15), (0, 11)] {
        for hertz in [110.0, 440.0] {
            let mut turn = 0.0_f32;
            let note = (0..seconds * RATE).map(|_| {
                turn = (turn + hertz / RATE as f32).fract();
                sung(turn, hertz)
            });
            let mut note: Vec<f32> = note.collect();
            at(&mut note, VOICE);
            note.splice(0..0, vec![0.0; before * RATE]);
            let noise = loud(fan(note.len(), 5), 10.0);
            let told = hear(&mix(&note, &noise), None, true);
            for second in before + 1..before + seconds - 1 {
                let second = second * RATE..(second + 1) * RATE;
                let left = decibels(power(&told.sound[second.clone()]));
                let sung = decibels(power(&note[second.clone()]));
                assert!((left - sung).abs() < 1.5, "{hertz}: {left} at {second:?}");
            }
        }
    }
}

/// The notes of a low voice that hardly rests. In wide tones one of them is always there.
#[test]
fn a_low_voice_that_hardly_rests_is_not_a_machine() {
    let notes = [110.0_f32, 116.5, 98.0, 130.8, 123.5];
    for (long, rest) in [(0.9, 0.07), (2.5, 0.07), (5.0, 0.04)] {
        let mut turn = 0.0_f32;
        let sample = |i| {
            let time = i as f32 / RATE as f32;
            let (word, place) = ((time / long) as usize, (time / long).fract());
            let hertz = notes[word % notes.len()] * (0.01 * sine(5.5, i)).exp2();
            turn = (turn + hertz / RATE as f32).fract();
            let ends = ((1.0 - rest - place) * long / 0.05).clamp(0.0, 1.0);
            sung(turn, hertz) * (place * long / 0.03).min(ends)
        };
        let mut voice: Vec<f32> = (0..LONG).map(sample).collect();
        at(&mut voice, VOICE);
        let noise = loud(fan(LONG, 5), 10.0);
        let told = hear(&mix(&voice, &noise), None, true);
        // It would be taken for one after 12 seconds.
        let last = 20 * RATE..29 * RATE;
        let lost = decibels(power(&voice[last.clone()])) - decibels(power(&told.sound[last]));
        assert!(lost < 3.0, "{long}: {lost}");
    }
}

/// Chords and a drum, louder and quieter as a song is.
fn band() -> Vec<f32> {
    let mut chance = Chance(9);
    let sample = |i| {
        let (bar, beat) = (i / (2 * RATE), (i % (RATE / 2)) as f32 / RATE as f32);
        let root = [110.0_f32, 87.3, 130.8, 98.0][bar % 4];
        let chord: f32 = [1.0_f32, 1.5, 2.0, 2.52, 3.0, 4.0]
            .iter()
            .map(|h| sine(root * h, i))
            .sum();
        let plays = if bar % 4 == 3 { 0.3 } else { 1.0 };
        plays * (chord * (-3.0 * beat).exp() + 2.0 * chance.next() * (-40.0 * beat).exp())
    };
    let mut band: Vec<f32> = (0..LONG).map(sample).collect();
    at(&mut band, VOICE);
    band
}

/// With nothing before it, it looks like a noise that never stops.
#[test]
fn a_note_held_from_the_start_is_not_the_room() {
    let (music, silence) = (band(), vec![0.0; LONG]);
    for (hertz, trembles) in [(110.0, 0.05), (220.0, 0.0), (440.0, 0.1)] {
        let mut turn = 0.0_f32;
        let note = (0..8 * RATE).map(|i| {
            turn = (turn + hertz / RATE as f32).fract();
            sung(turn, hertz) * (1.0 + trembles * sine(4.7, i))
        });
        let mut note: Vec<f32> = note.collect();
        at(&mut note, VOICE);
        let song: Option<Song> = Some((&silence, &music, [0.0, 1.0]));
        // `leak` takes some of it, with the noise and without it.
        let [as_it_is, clean] = [false, true].map(|clean| {
            let told = hear(&note, song, clean);
            let heard = |reading: &Reading| reading.note.is_some() && reading.level > 0.5;
            let readings = told.readings.iter();
            readings.filter(|(_, reading)| heard(reading)).count()
        });
        assert!(clean * 50 > as_it_is * 49, "{hertz}: {clean}, {as_it_is}");
    }
}

#[test]
fn the_song_in_the_speakers_is_not_a_voice_either() {
    let music = band();
    let arrives = 10_f32.powf(-10.0 / 20.0);
    let back = |i: usize, late: usize| i.checked_sub(late).map_or(0.0, |i| music[i]);
    let room = |i| arrives * (back(i, 480) + 0.5 * back(i, 1130) + 0.25 * back(i, 4020));
    let room: Vec<f32> = (0..LONG).map(room).collect();
    for (singer, seed) in SINGERS.iter().zip(20..) {
        let noise = mix(&room, &loud(fan(LONG, seed), 10.0));
        let song: Option<Song> = Some((&singer.sound, &music, [0.0, 1.0]));
        let silent = hear(&noise, song, true);
        assert!(singer.points(&silent.readings) < 150.0);
        // Nor do the others hear it.
        let rest = decibels(power(&silent.sound[5 * RATE..]));
        assert!(rest < decibels(power(&noise)) - 15.0, "{rest}");
        let both = mix(&singer.sound, &noise);
        let [as_it_is, clean] = [false, true].map(|clean| {
            let told = hear(&both, song, clean);
            singer.points(&told.readings)
        });
        assert!(clean > 9_000.0 && clean >= as_it_is, "{clean}, {as_it_is}");
    }
}

#[test]
fn what_is_not_a_sound_breaks_nothing() {
    let singer = &SINGERS[0];
    let mut sound = mix(&singer.sound, &loud(fan(LONG, 3), 10.0));
    for (i, wrong) in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, 1e-40]
        .into_iter()
        .enumerate()
    {
        sound[(4 + i) * RATE] = wrong;
        sound[BEFORE + i * RATE + 99] = wrong;
    }
    // As loud as it can be, and nothing at all.
    sound[2 * RATE..3 * RATE].fill(1.0);
    sound[3 * RATE..4 * RATE].fill(0.0);
    let told = hear(&sound, None, true);
    assert!(told.sound.iter().all(|sample| sample.is_finite()));
    let readings = || told.readings.iter().map(|(_, reading)| reading);
    assert!(readings().all(|reading| (0.0..=1.0).contains(&reading.level)));
    assert!(readings().filter_map(|r| r.note).all(f32::is_finite));
    // And the voice is still there.
    assert!(singer.points(&told.readings) > 9_500.0);
}
