//! Who sings: a microphone, or a file that pretends to be one.
//!
//! The thread of the device only copies the samples, and what they are is found out in the
//! thread that asks. They are never written anywhere. What leaves is a note and a level, and only
//! in `sing`, if it was asked, also the voice: `share` has that.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::args::{self, Which};
use crate::clock::{Clock, Moment, PATIENCE};
use crate::devices::{Side, find};
use crate::events::Why;
use crate::noise::learned::Curve;
use crate::output::gone;
use crate::pcm::{self, Pcm};
use crate::pitch::{self, Answer, Live, Reading};
use crate::resample::Resampler;

/// Samples that go together from one thread to the other.
const PIECE: usize = 256;
/// Pieces that fit while nobody takes them: about a second.
const ROOM: usize = 256;

struct Piece {
    /// When the first sample was caught.
    at: Moment,
    samples: [[f32; 1]; PIECE],
    len: usize,
}

/// It is open while this is kept.
pub struct Microphone {
    ear: Ear,
    rate: u32,
    resampler: Resampler<1>,
    live: Live,
    /// The sound at the rate that the notes need. It is kept only to use its memory again.
    sound: Vec<[f32; 1]>,
}

/// What is heard.
pub enum Heard<'a> {
    /// The samples, as the microphone gives them, and when the last one was caught.
    Sound(&'a [[f32; 1]], Moment),
    /// What they are at a moment.
    Answer(Answer<'a>, Moment),
}

enum Ear {
    Device {
        pieces: Consumer<Piece>,
        lost: Arc<AtomicBool>,
        /// The last time that it gave something.
        last: Moment,
        _stream: cpal::Stream,
    },
    File {
        samples: Vec<[f32; 1]>,
        /// The next one, once the song is playing.
        next: Option<usize>,
    },
}

impl Microphone {
    pub fn open(microphone: &args::Microphone) -> Result<Self, Why> {
        let (ear, rate) = match microphone.which() {
            Which::Default => device(None)?,
            Which::Id(id) => device(Some(id))?,
            Which::File(path) => {
                let read = Pcm::open(path).and_then(|mut pcm| {
                    let count = usize::try_from(pcm.frames()).unwrap_or(usize::MAX);
                    pcm.read(count)
                });
                let frames = read.map_err(|_| Why::Microphone)?;
                let samples = pcm::mono(&frames).collect();
                let next = None;
                (Ear::File { samples, next }, pcm::RATE)
            }
        };
        Ok(Self {
            ear,
            rate,
            resampler: Resampler::new(rate, pitch::RATE),
            live: Live::default(),
            sound: Vec::new(),
        })
    }

    /// The same one, and it takes the noise of the room out from what the curve says on.
    pub fn clean(self, noise: Curve) -> Self {
        Self {
            live: Live::clean(noise),
            ..self
        }
    }

    /// Closes it. What is left is the curve of the noise, if it was taken out.
    pub fn close(self) -> Option<Curve> {
        let Self { ear, live, .. } = self;
        drop(ear);
        live.curve()
    }

    /// Samples in a second.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// What was sung since the last time. A file is heard at the place of the song that
    /// sounds.
    pub fn listen(&mut self, clock: &Clock, mut heard: impl FnMut(Reading)) -> Result<(), Why> {
        self.hear(clock, |what| {
            if let Heard::Answer(answer, _) = what {
                heard(answer.reading);
            }
        })
    }

    /// The same, with the sound itself before what it is.
    pub fn hear(&mut self, clock: &Clock, mut heard: impl FnMut(Heard<'_>)) -> Result<(), Why> {
        self.samples(clock, |live, samples, caught, sound, end| {
            heard(Heard::Sound(samples, caught));
            live.push(sound, |answer, ago| {
                let at = end.before(length(ago, pitch::RATE));
                heard(Heard::Answer(answer, at));
            });
        })
    }

    /// The samples themselves, for the test of the delay, and when the last one was.
    pub fn record(
        &mut self,
        clock: &Clock,
        mut heard: impl FnMut(&[[f32; 1]], Moment),
    ) -> Result<(), Why> {
        self.samples(clock, |_, _, _, sound, end| heard(sound, end))
    }

    /// Gives the next samples and when the last one was, as they came and at the rate of the notes.
    fn samples(
        &mut self,
        clock: &Clock,
        mut take: impl FnMut(&mut Live, &[[f32; 1]], Moment, &[[f32; 1]], Moment),
    ) -> Result<(), Why> {
        let Self {
            ear,
            rate,
            resampler,
            live,
            sound,
        } = self;
        let mut hear = |samples: &[[f32; 1]], end: Moment| {
            sound.clear();
            resampler.push(samples, sound);
            // Some of them wait for the next ones.
            let last = end.before(length(resampler.behind(), *rate));
            take(live, samples, end, sound, last);
        };
        match ear {
            Ear::Device {
                pieces, lost, last, ..
            } => {
                while let Ok(piece) = pieces.pop() {
                    *last = piece.at;
                    let samples = piece.samples.get(..piece.len).unwrap_or_default();
                    hear(samples, piece.at.after(length(piece.len, *rate)));
                }
                if lost.load(Ordering::Relaxed) || Moment::now() > last.after(PATIENCE) {
                    return Err(Why::Microphone);
                }
            }
            Ear::File { samples, next } => {
                let now = Moment::now();
                let Some(place) = clock.place(now) else {
                    *next = None;
                    return Ok(());
                };
                let place = i128::from(place) * i128::from(*rate) / 1_000_000_000;
                let place = usize::try_from(place).unwrap_or(0);
                // A second after its end it is as if it had been unplugged.
                if place > samples.len() + *rate as usize {
                    return Err(Why::Microphone);
                }
                let from = next.replace(place).unwrap_or(place).min(place);
                let there = samples.iter().copied().chain(std::iter::repeat([0.0]));
                let new: Vec<[f32; 1]> = there.skip(from).take(place - from).collect();
                hear(&new, now);
            }
        }
        Ok(())
    }
}

/// How long so many samples are.
fn length(samples: usize, rate: u32) -> Duration {
    Duration::from_secs_f64(samples as f64 / f64::from(rate))
}

fn device(id: Option<&str>) -> Result<(Ear, u32), Why> {
    let device = find(Side::Microphone, id)?;
    let why = |e: cpal::Error| Side::Microphone.why(&e);
    let config = device.default_input_config().map_err(why)?;
    let format = config.sample_format();
    let config = config.config();
    let (sender, pieces) = RingBuffer::new(ROOM);
    let lost = Arc::new(AtomicBool::new(false));
    let told = Arc::clone(&lost);
    let stream = match format {
        SampleFormat::F32 => open::<f32>(&device, config, sender, told),
        SampleFormat::I16 => open::<i16>(&device, config, sender, told),
        SampleFormat::I24 => open::<cpal::I24>(&device, config, sender, told),
        SampleFormat::I32 => open::<i32>(&device, config, sender, told),
        SampleFormat::U8 => open::<u8>(&device, config, sender, told),
        _ => Err(ErrorKind::UnsupportedConfig.into()),
    };
    let ear = Ear::Device {
        pieces,
        lost,
        _stream: stream.map_err(why)?,
        last: Moment::now(),
    };
    Ok((ear, config.sample_rate))
}

fn open<T: SizedSample>(
    device: &cpal::Device,
    config: StreamConfig,
    mut pieces: Producer<Piece>,
    lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let rate = config.sample_rate;
    // It runs in the thread of the device: it copies, and nothing else.
    let copy = move |data: &[T], info: &cpal::InputCallbackInfo| {
        let times = info.timestamp();
        let ago = times.callback.saturating_duration_since(times.capture);
        let mut at = Moment::now().before(ago);
        for frames in data.chunks(PIECE * channels) {
            let mut piece = Piece {
                at,
                samples: [[0.0]; PIECE],
                len: frames.len() / channels,
            };
            for ([slot], frame) in piece.samples.iter_mut().zip(frames.chunks_exact(channels)) {
                let sum: f32 = frame.iter().map(|sample| sample.to_sample::<f32>()).sum();
                *slot = sum / channels as f32;
            }
            at = at.after(length(piece.len, rate));
            // If nobody takes them for a second, they are too old to be worth it.
            pieces.push(piece).ok();
        }
    };
    let failed = move |error| {
        if gone(&error) {
            lost.store(true, Ordering::Relaxed);
        }
    };
    let stream = device.build_input_stream(config, copy, failed, None)?;
    stream.play()?;
    Ok(stream)
}
