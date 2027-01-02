//! Measures how well the noise of a room is taken out, with real voices.
//!
//! `cargo run --release --example noise -- VOICES [NOISES] [--scene automatic|starts|stops]`
//!
//! `VOICES` is a folder with somebody who sings alone in each file, and `NOISES` one with
//! recordings of noises, as `rain-1.f32`. They are samples at 48 kHz of a single channel, as 32-bit
//! numbers, and they are not in this repository because they are of other people. Next to a voice,
//! `name.mix` is its whole song: with it the song also comes out of the speakers. A fan and a
//! street are made here, so they are always the same.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::{env, fs, thread};

#[path = "../tests/measure/mod.rs"]
mod measure;

use measure::{Measures, RATE, Singer, at, decibels, fan, hear, mix, power, street, turned};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// How loud somebody sings, in decibels, and how long it takes them to start: a song has some
/// music first.
const VOICE: f32 = -20.0;
const BEFORE: usize = 12 * RATE;
/// A machine is always the same one, and what somebody does with their hands never is.
const HANDS: [&str; 2] = ["keyboard_typing", "mouse_click"];

struct Song {
    singer: Singer,
    /// What plays besides the voice, if it is known.
    music: Option<Vec<f32>>,
}

/// A noise next to who sings, and how many decibels under it. The song is in the speakers as loud
/// as that too, with the original voice or without it.
#[derive(Clone)]
struct Case {
    noise: String,
    under: f32,
    song: Option<(f32, bool)>,
}

fn main() -> Result<()> {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let scene = args.iter().position(|arg| arg == "--scene");
    let scene: Vec<String> = scene.map_or_else(Vec::new, |at| args.drain(at..).collect());
    let scene = scene.get(1).map_or("", String::as_str);
    let voices = args.first().ok_or("a folder with voices is missing")?;
    let noises = args.get(1).map_or_else(Vec::new, |noises| files(noises));
    let voices = files(voices);
    let songs: Vec<Song> = together(&voices, |_, voice| open(voice))?;

    let mut cases: Vec<Case> = [
        ("none", 99.0),
        ("fan", 20.0),
        ("fan", 10.0),
        ("fan", 4.0),
        ("street", 10.0),
    ]
    .map(|(noise, under)| Case {
        noise: noise.into(),
        under,
        song: None,
    })
    .into();
    let mut kinds: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
    for file in &noises {
        let name = file.file_stem().ok_or("a noise without a name")?;
        let name = name.to_string_lossy();
        let kind = name.split('-').next().unwrap_or(&name);
        kinds.entry(kind.into()).or_default().push(read(file)?);
    }
    cases.extend(kinds.keys().map(|kind| Case {
        noise: kind.clone(),
        under: 10.0,
        song: None,
    }));
    if songs.iter().all(|song| song.music.is_some()) {
        for noise in ["none", "fan"] {
            cases.extend(
                [(20.0, false), (10.0, false), (10.0, true)].map(|song| Case {
                    noise: noise.into(),
                    under: 10.0,
                    song: Some(song),
                }),
            );
        }
    }

    let only = env::var("ONLY").unwrap_or_default();
    cases.retain(|case| only.is_empty() || only.split(' ').any(|noise| case.noise == noise));
    println!(
        "{:40}{:>8}{:>8}{:>8}{:>8}{:>8}{:>9}{:>8}",
        "", "sings", "silent", "notes %", "lost %", "start %", "rest dB", "open %"
    );
    for case in &cases {
        let all = together(&songs, |i, song| {
            let long = song.singer.sound.len();
            let noise = match case.noise.as_str() {
                "none" => vec![0.0; long],
                "fan" => fan(long, 7 + i as u32),
                "street" => street(long, 7 + i as u32),
                kind => {
                    let clips = kinds.get(kind).ok_or("an unknown noise")?;
                    recorded(clips, long, i, HANDS.contains(&kind))
                }
            };
            Ok([false, true].map(|clean| measured(song, noise.clone(), case, scene, clean)))
        })?;
        for (clean, name) in ["as it is", "clean"].into_iter().enumerate() {
            let mut sum = Measures::default();
            all.iter().for_each(|both| sum.join(&both[clean]));
            let song = match case.song {
                Some((under, false)) => format!(", song {under}"),
                Some((under, true)) => format!(", song {under} with voice"),
                None => String::new(),
            };
            println!(
                "{:31}{name:>9}{:8.0}{:8.0}{:8.1}{:8.1}{:8.1}{:9.1}{:8.1}",
                format!("{} {}{song}", case.noise, case.under),
                sum.sings.get(),
                sum.silent.get(),
                sum.notes.get(),
                sum.lost.get(),
                sum.starts.get(),
                decibels(sum.rest.get()),
                sum.open.get()
            );
        }
    }
    Ok(())
}

/// Does the same with each one, all of them at once.
fn together<T: Sync, R: Send>(
    all: &[T],
    each: impl Fn(usize, &T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    thread::scope(|scope| {
        let each = &each;
        let threads = all.iter().enumerate();
        let threads = threads.map(|(i, one)| scope.spawn(move || each(i, one)));
        let threads: Vec<_> = threads.collect();
        let ended = threads.into_iter().map(|thread| thread.join());
        ended
            .map(|ended| ended.map_err(|_| "a measure broke")?)
            .collect()
    })
}

fn files(folder: &str) -> Vec<PathBuf> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|file| file.path());
    let mut files: Vec<PathBuf> = files
        .filter(|file| file.extension().is_some_and(|ending| ending == "f32"))
        .collect();
    files.sort();
    files
}

fn read(file: &Path) -> Result<Vec<f32>> {
    let bytes = fs::read(file)?;
    let samples = bytes.as_chunks().0.iter();
    Ok(samples.map(|sample| f32::from_le_bytes(*sample)).collect())
}

fn open(file: &Path) -> Result<Song> {
    let alone = read(file)?;
    let mix = file.with_extension("mix");
    let music = mix.exists().then(|| read(&mix)).transpose()?;
    let music = music.map(|mix| {
        let mut music: Vec<f32> = mix.iter().zip(&alone).map(|(m, v)| m - v).collect();
        // Before the voice the music plays what it plays at the end.
        let before = music.len().saturating_sub(BEFORE);
        let before = music[before..].to_vec();
        music.splice(0..0, before);
        at(&mut music, VOICE);
        music
    });
    // As loud as its loud moments: songs have a different part of silence.
    let mut loud: Vec<f32> = alone.chunks(4800).map(|c| decibels(power(c))).collect();
    loud.sort_by(f32::total_cmp);
    let gain = 10_f32.powf((VOICE - loud[loud.len() * 8 / 10]) / 20.0);
    let voice = alone.iter().map(|sample| (sample * gain).clamp(-1.0, 1.0));
    let sound = vec![0.0; BEFORE].into_iter().chain(voice).collect();
    Ok(Song {
        singer: Singer::new(sound),
        music,
    })
}

/// A recording again and again until it is long enough, each time into the next one. `other` is to
/// go on with another one.
fn recorded(clips: &[Vec<f32>], long: usize, first: usize, other: bool) -> Vec<f32> {
    const JOIN: usize = RATE / 4;
    let mut all: Vec<f32> = Vec::new();
    let step = if other { 1 } else { clips.len() };
    let clips = clips.iter().cycle().skip(first % clips.len());
    for clip in clips.step_by(step) {
        if all.len() >= long {
            break;
        }
        let mut clip = clip.clone();
        at(&mut clip, -30.0);
        let from = all.len().saturating_sub(JOIN);
        let join = all.len() - from;
        for (i, sample) in clip.iter().enumerate() {
            match all.get_mut(from + i) {
                Some(last) if i < join => {
                    let part = i as f32 / join as f32;
                    *last = *last * (1.0 - part).sqrt() + sample * part.sqrt();
                }
                _ => all.push(*sample),
            }
        }
    }
    all.truncate(long);
    all
}

fn measured(song: &Song, mut noise: Vec<f32>, case: &Case, scene: &str, clean: bool) -> Measures {
    let Song { singer, music } = song;
    let mut voice = singer.sound.clone();
    let half = noise.len() / 2;
    if case.noise != "none" {
        at(&mut noise, VOICE - case.under);
    }
    match scene {
        "starts" => noise[..half].fill(0.0),
        "stops" => noise[half..].fill(0.0),
        _ => {}
    }
    let mut plays = None;
    if let (Some((under, original)), Some(music)) = (case.song, music) {
        let gains = [f32::from(u8::from(original)), 1.0];
        let played = music.iter().zip(&voice).map(|(m, v)| m + v * gains[0]);
        let played: Vec<f32> = played.collect();
        // Through the air, and from three walls.
        let back = |i: usize, late: usize| i.checked_sub(late).map_or(0.0, |i| played[i]);
        let arrives = 10_f32.powf(-under / 20.0);
        for (i, noise) in noise.iter_mut().enumerate() {
            let walls = 0.5 * back(i, 1130) + 0.35 * back(i, 2310) + 0.25 * back(i, 4020);
            *noise += arrives * (back(i, 480) + walls);
        }
        plays = Some((singer.sound.as_slice(), music.as_slice(), gains));
    }
    let mut both = mix(&voice, &noise);
    if scene == "automatic" {
        let turn = |sound: &mut [f32], gains: &[f32]| {
            sound.iter_mut().zip(gains).for_each(|(s, gain)| *s *= gain);
        };
        let gains = turned(&both);
        turn(&mut both, &gains);
        turn(&mut voice, &gains);
        let gains = turned(&noise);
        turn(&mut noise, &gains);
    }
    let silent = hear(&noise, plays, clean);
    singer.measure(&hear(&both, plays, clean), &silent, &voice, &noise)
}
