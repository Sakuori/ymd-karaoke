//! Leaves a song ready to sing: two compressed tracks, the melody of the voice, and the beat and
//! the volume of the music. Each track has a thread of its own.

use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::thread;

use crate::args::Prepare;
use crate::beat::{Beat, beat, loudness};
use crate::events::{Event, Failure, Kind, PROTOCOL, Speaker, Told};
use crate::melody::{Sung, melody};
use crate::notes::notes;
use crate::pcm::{self, Pcm};
use crate::pitch;
use crate::resample::Resampler;
use crate::song::{INSTRUMENTAL, Melody, SONG, Sheet, VERSION, VOICE, ms};
use crate::tracks::{self, Writer};

/// Bits in a second. The voice is only a guide, and not everybody turns it on.
const VOICE_BITS: u32 = 64_000;
const MUSIC_BITS: u32 = 128_000;

/// Seconds of a song that count as one part of the work: compressing one is much slower than
/// finding its notes, so each track is as many parts as seconds, plus these.
const ANALYSIS: u64 = 20;

pub fn prepare(args: &Prepare, speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    let voice = Pcm::open(&args.voice)?;
    let music = Pcm::open(&args.instrumental)?;
    if voice.frames() != music.frames() {
        let why = "the two tracks do not last the same";
        return Err(Told::new(Kind::Audio, why).into());
    }
    if args.out.join(SONG).exists() {
        return Err(Told::new(Kind::Disk, "the song is already there").into());
    }
    let seconds = voice.frames().div_ceil(u64::from(pcm::RATE));
    let total = 2 * (seconds + ANALYSIS);
    speaker.say(&Event::Ready {
        protocol: PROTOCOL,
        ms: None,
        total: Some(total),
    })?;

    let (parts, done) = mpsc::channel();
    let (voice_out, music_out) = (args.out.join(VOICE), args.out.join(INSTRUMENTAL));
    let (sung, played) = thread::scope(|scope| {
        let told = parts.clone();
        let sung = scope.spawn(move || sung(voice, &voice_out, &told));
        let played = scope.spawn(move || played(music, &music_out, &parts));
        // It ends when both threads are done, with nobody to send more.
        let mut sum = 0;
        for part in done {
            sum += part;
            let done = sum.min(total);
            speaker.say(&Event::Progress { done, total })?;
        }
        Ok::<_, Failure>((whole(sung.join())?, whole(played.join())?))
    })?;
    let ((frames, sung), (_, beat, loudness)) = (sung, played);
    let (bpm, beats) = match beat {
        Some(Beat { bpm, beats }) => (Some(bpm), Some(beats)),
        None => (None, None),
    };
    let sheet = Sheet {
        version: VERSION,
        ms: ms(frames),
        melody: Melody::new(&sung),
        notes: notes(&sung),
        bpm,
        beats,
        loudness,
    };
    Ok(sheet.write(&args.out)?)
}

fn whole<T>(result: thread::Result<Result<T, Told>>) -> Result<T, Told> {
    result.unwrap_or_else(|_| Err(Told::new(Kind::Internal, "a track was too much")))
}

fn sung(voice: Pcm, out: &Path, told: &Sender<u64>) -> Result<(u64, Vec<Sung>), Told> {
    let (frames, sound) = compress(voice, out, VOICE_BITS, told)?;
    let melody = melody(&sound);
    finished(told);
    Ok((frames, melody))
}

type Played = (u64, Option<Beat>, Vec<f32>);

fn played(music: Pcm, out: &Path, told: &Sender<u64>) -> Result<Played, Told> {
    let (frames, sound) = compress(music, out, MUSIC_BITS, told)?;
    let played = (frames, beat(&sound), loudness(&sound));
    finished(told);
    Ok(played)
}

fn finished(told: &Sender<u64>) {
    // Nobody listens when nobody reads, and then the program is ending.
    told.send(ANALYSIS).ok();
}

/// Writes the compressed track, and gives how many frames it has and the sound to look at, with
/// both sides as one.
fn compress(
    mut pcm: Pcm,
    out: &Path,
    bits: u32,
    told: &Sender<u64>,
) -> Result<(u64, Vec<f32>), Told> {
    let mut writer = Writer::create(out, bits)?;
    let mut player = Resampler::new(pcm::RATE, tracks::RATE);
    let mut looker = Resampler::new(pcm::RATE, pitch::RATE);
    let mut sound = Vec::new();
    // Frames that the track has to have: the filter can leave one more.
    let wanted = pcm.frames() * u64::from(tracks::RATE) / u64::from(pcm::RATE);
    let mut left = usize::try_from(wanted).unwrap_or(usize::MAX);
    loop {
        let second = pcm.read(pcm::RATE as usize)?;
        let mut frames = Vec::with_capacity(tracks::RATE as usize + 100);
        if second.is_empty() {
            player.finish(&mut frames);
            looker.finish(&mut sound);
        } else {
            player.push(&second, &mut frames);
            looker.push(&pcm::mono(&second).collect::<Vec<_>>(), &mut sound);
        }
        frames.truncate(left);
        left -= frames.len();
        writer.write(&frames)?;
        if second.is_empty() {
            break;
        }
        told.send(1)
            .map_err(|_| Told::new(Kind::Internal, "nobody waits for the song"))?;
    }
    Ok((writer.finish()?, sound.into_flattened()))
}
