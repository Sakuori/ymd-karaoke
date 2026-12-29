//! Where the song sounds: a device, or one that pretends.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};

use crate::args;
use crate::clock::Moment;
use crate::devices::{Side, find};
use crate::events::Why;

/// What an output plays. It runs in the thread of the device, which can't be late: here nothing
/// waits, asks for memory, nor takes a lock.
pub trait Sound: Send + 'static {
    /// The next frame will be heard at this moment.
    fn at(&mut self, at: Moment);
    fn frame(&mut self) -> [f32; 2];
}

/// Frames in a second of the output that pretends, and how many it asks for each time.
const SILENT_RATE: u32 = 48_000;
const SILENT_PIECE: u32 = 480;
/// What it takes to be heard: some, as in a real one.
const SILENT_LATE: Duration = Duration::from_millis(20);

/// An output that is there, but doesn't sound yet.
pub enum Target {
    Device {
        device: cpal::Device,
        config: StreamConfig,
        format: SampleFormat,
    },
    Silent,
}

impl Target {
    pub fn find(output: &args::Output) -> Result<Self, Why> {
        let id = match output {
            args::Output::Silent => return Ok(Self::Silent),
            args::Output::Default => None,
            args::Output::Id(id) => Some(id.as_str()),
        };
        let device = find(Side::Output, id)?;
        let config = device.default_output_config();
        let config = config.map_err(|e| Side::Output.why(&e))?;
        Ok(Self::Device {
            device,
            format: config.sample_format(),
            config: config.config(),
        })
    }

    /// Frames in a second.
    pub fn rate(&self) -> u32 {
        match self {
            Self::Device { config, .. } => config.sample_rate,
            Self::Silent => SILENT_RATE,
        }
    }

    pub fn play(self, sound: impl Sound) -> Result<Output, Why> {
        let lost = Arc::new(AtomicBool::new(false));
        let (device, config, format) = match self {
            Self::Device {
                device,
                config,
                format,
            } => (device, config, format),
            Self::Silent => {
                let stream = Stream::Silent(Silent::start(sound).ok_or(Why::Output)?);
                return Ok(Output {
                    lost,
                    _stream: stream,
                });
            }
        };
        let told = Arc::clone(&lost);
        let stream = match format {
            SampleFormat::F32 => open::<f32>(&device, config, sound, told),
            SampleFormat::I16 => open::<i16>(&device, config, sound, told),
            SampleFormat::I24 => open::<cpal::I24>(&device, config, sound, told),
            SampleFormat::I32 => open::<i32>(&device, config, sound, told),
            SampleFormat::U8 => open::<u8>(&device, config, sound, told),
            _ => Err(ErrorKind::UnsupportedConfig.into()),
        };
        let stream = stream.map_err(|e| Side::Output.why(&e))?;
        let _stream = Stream::Device(stream);
        Ok(Output { lost, _stream })
    }
}

/// It sounds while this is kept.
pub struct Output {
    lost: Arc<AtomicBool>,
    _stream: Stream,
}

impl Output {
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
}

/// They are only kept, so they are never read.
#[expect(dead_code)]
enum Stream {
    Device(cpal::Stream),
    Silent(Silent),
}

/// Says that a device is gone. Other errors are of a moment, and it goes on.
pub fn gone(error: &cpal::Error) -> bool {
    !matches!(
        error.kind(),
        ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied
    )
}

fn open<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut sound: impl Sound,
    lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels).max(1);
    let fill = move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
        let times = info.timestamp();
        let late = times.playback.saturating_duration_since(times.callback);
        sound.at(Moment::now().after(late));
        for frame in data.chunks_exact_mut(channels) {
            let [left, right] = sound.frame();
            match frame {
                [only] => *only = T::from_sample(((left + right) / 2.0).clamp(-1.0, 1.0)),
                [a, b, rest @ ..] => {
                    *a = T::from_sample(left.clamp(-1.0, 1.0));
                    *b = T::from_sample(right.clamp(-1.0, 1.0));
                    rest.fill(T::EQUILIBRIUM);
                }
                [] => {}
            }
        }
    };
    let failed = move |error| {
        if gone(&error) {
            lost.store(true, Ordering::Relaxed);
        }
    };
    let stream = device.build_output_stream(config, fill, failed, None)?;
    stream.play()?;
    Ok(stream)
}

/// It asks for sound as a device does, and throws it away.
struct Silent {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Silent {
    fn start(mut sound: impl Sound) -> Option<Self> {
        let (stop, stopped) = mpsc::channel::<()>();
        let work = move || {
            let piece = Duration::from_secs(1) * SILENT_PIECE / SILENT_RATE;
            let mut next = Moment::now();
            loop {
                sound.at(next.after(SILENT_LATE));
                for _ in 0..SILENT_PIECE {
                    std::hint::black_box(sound.frame());
                }
                next = next.after(piece);
                let wait = next.0.saturating_sub(Moment::now().0);
                let wait = Duration::from_nanos(u64::try_from(wait).unwrap_or(0));
                if stopped.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
                    break;
                }
            }
        };
        let thread = thread::Builder::new().name("silent".into()).spawn(work);
        Some(Self {
            stop: Some(stop),
            thread: Some(thread.ok()?),
        })
    }
}

impl Drop for Silent {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}
