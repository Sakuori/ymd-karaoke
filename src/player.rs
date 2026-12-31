//! Gets the sound of a song ready before it is needed, in a thread of its own, and mixes it in the
//! thread of the device, which can't wait for anything.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rtrb::{Consumer, Producer, PushError, RingBuffer};

use crate::clock::{Anchor, Moment};
use crate::events::{Kind, Told};
use crate::leak::{self, Playing, Tones};
use crate::output::Sound;
use crate::pitch;
use crate::resample::Resampler;
use crate::song::Song;
use crate::tracks;

/// Frames that go together from one thread to the other.
const PIECE: usize = 256;
/// Pieces ready for half a second.
const AHEAD: u32 = 2;
/// How long the sound takes to come and to go, so it doesn't click.
const FADE: f32 = 0.01;
/// Both sides of the voice, and both of the music.
pub type Both = [f32; 4];

struct Piece {
    /// The first frame, counted from the start of the song.
    start: u64,
    frames: [Both; PIECE],
    /// How many are used.
    len: usize,
}

/// What can change while it sounds.
#[derive(Default)]
pub struct Desk {
    /// How loud each one is, as the bits of a number from 0 to 1.
    music: AtomicU32,
    voice: AtomicU32,
    /// The sound has to go.
    leaving: AtomicBool,
}

impl Desk {
    pub fn volume(&self, music: f32, voice: f32) {
        self.music.store(music.to_bits(), Ordering::Relaxed);
        self.voice.store(voice.to_bits(), Ordering::Relaxed);
    }

    /// How much of the voice and of the music goes out. What the ear takes for half as loud is
    /// about a quarter.
    pub fn gains(&self) -> [f32; 2] {
        [&self.voice, &self.music].map(|volume| {
            let volume = f32::from_bits(volume.load(Ordering::Relaxed));
            volume * volume
        })
    }

    /// Lowers the sound to nothing, and waits for it.
    pub fn leave(&self) {
        self.leaving.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_secs_f32(3.0 * FADE));
    }

    pub fn enter(&self) {
        self.leaving.store(false, Ordering::Relaxed);
    }
}

/// Where a thread leaves the sound that it got ready.
pub struct Pieces {
    sender: Producer<Piece>,
    stop: Arc<AtomicBool>,
}

impl Pieces {
    /// Leaves some frames and the place of the first one, once there is room for them. It is false
    /// when nobody wants them any more.
    pub fn leave(&mut self, mut place: u64, frames: &[Both]) -> bool {
        for frames in frames.chunks(PIECE) {
            let mut piece = Piece {
                start: place,
                frames: [[0.0; 4]; PIECE],
                len: frames.len(),
            };
            for (slot, frame) in piece.frames.iter_mut().zip(frames) {
                *slot = *frame;
            }
            place += frames.len() as u64;
            while let Err(PushError::Full(back)) = self.sender.push(piece) {
                if self.closed() {
                    return false;
                }
                piece = back;
                thread::park_timeout(Duration::from_millis(50));
            }
        }
        true
    }

    /// Whether so many frames fit now.
    pub fn have_room(&self, frames: usize) -> bool {
        self.sender.slots() >= frames.div_ceil(PIECE)
    }

    pub fn closed(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// The thread that decodes. It ends when this is gone.
pub struct Player {
    thread: Option<JoinHandle<Result<(), Told>>>,
    stop: Arc<AtomicBool>,
    /// When each place of the song is heard.
    pub anchors: Consumer<Anchor>,
}

impl Player {
    /// Plays from a place, in milliseconds, for a device of so many frames in a second. It also
    /// says what tones it plays, some time before they are heard.
    pub fn start(
        song: &Arc<Song>,
        from: i64,
        rate: u32,
        desk: &Arc<Desk>,
    ) -> Result<(Self, Mixer, Receiver<Playing>), Told> {
        let (tell, playing) = mpsc::channel();
        let song = Arc::clone(song);
        let from = u64::try_from(from).unwrap_or(0);
        let work = move |pieces| play(&song, from, rate, pieces, &tell);
        let (player, mixer) = Self::run((rate / AHEAD) as usize, rate, desk, work)?;
        Ok((player, mixer, playing))
    }

    /// Runs what leaves the pieces in a thread of its own, with room for so many frames.
    pub fn run(
        ahead: usize,
        rate: u32,
        desk: &Arc<Desk>,
        work: impl FnOnce(Pieces) -> Result<(), Told> + Send + 'static,
    ) -> Result<(Self, Mixer), Told> {
        let (sender, pieces) = RingBuffer::new(ahead / PIECE + 1);
        let (anchors, heard) = RingBuffer::new(64);
        let stop = Arc::new(AtomicBool::new(false));
        let ready = Pieces {
            sender,
            stop: Arc::clone(&stop),
        };
        let thread = thread::Builder::new()
            .name("player".into())
            .spawn(move || work(ready))
            .map_err(|e| Told::file(Kind::Memory, &e))?;
        let mixer = Mixer {
            pieces,
            now: None,
            anchors,
            desk: Arc::clone(desk),
            rate,
            gains: None,
            fade: 0.0,
        };
        let player = Self {
            thread: Some(thread),
            stop,
            anchors: heard,
        };
        Ok((player, mixer))
    }

    /// Says whether the thread broke. That it is done is right.
    pub fn check(&mut self) -> Result<(), Told> {
        match self.thread.take_if(|thread| thread.is_finished()) {
            Some(thread) => thread
                .join()
                .unwrap_or_else(|_| Err(Told::new(Kind::Internal, "the song was too much"))),
            None => Ok(()),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            // What it says no longer matters: the sound is gone.
            thread.join().ok();
        }
    }
}

fn play(
    song: &Song,
    from: u64,
    rate: u32,
    mut pieces: Pieces,
    tell: &Sender<Playing>,
) -> Result<(), Told> {
    let start = from * u64::from(tracks::RATE) / 1000;
    let mut left = usize::try_from(song.instrumental.frames().saturating_sub(start)).unwrap_or(0);
    let (mut voice, mut music) = (song.voice.from(start)?, song.instrumental.from(start)?);
    let mut resampler = Resampler::new(tracks::RATE, rate);
    let mut looker = Looker::new(i64::try_from(from).unwrap_or(0));
    let (mut sung, mut played, mut ready) = (Vec::new(), Vec::new(), Vec::<Both>::new());
    let mut place = from * u64::from(rate) / 1000;
    loop {
        let more = voice.next(&mut sung)? & music.next(&mut played)?;
        let count = sung.len().min(played.len()).min(left);
        let pairs = sung.drain(..count).zip(played.drain(..count));
        let both: Vec<Both> = pairs.map(|([a, b], [c, d])| [a, b, c, d]).collect();
        left -= count;
        resampler.push(&both, &mut ready);
        for playing in looker.look(&both) {
            // Nobody listens to it when there is no microphone, or the song is being closed.
            tell.send(playing).ok();
        }
        let ended = !more || left == 0;
        if ended {
            resampler.finish(&mut ready);
        }
        let whole = if ended {
            ready.len()
        } else {
            ready.len() - ready.len() % PIECE
        };
        if !pieces.leave(place, ready.drain(..whole).as_slice()) || ended {
            return Ok(());
        }
        place += whole as u64;
    }
}

/// Looks at the tones of the song.
struct Looker {
    resampler: Resampler<2>,
    /// The voice and the music with both sides as one, from the next piece on.
    waiting: Vec<[f32; 2]>,
    tones: Tones,
    /// How many samples were looked at, from this place of the song in milliseconds.
    place: i64,
    from: i64,
}

impl Looker {
    fn new(from: i64) -> Self {
        Self {
            resampler: Resampler::new(tracks::RATE, pitch::RATE),
            waiting: Vec::new(),
            tones: Tones::default(),
            place: 0,
            from,
        }
    }

    fn look(&mut self, both: &[Both]) -> Vec<Playing> {
        let one = |[a, b, c, d]: &Both| [(a + b) / 2.0, (c + d) / 2.0];
        let both: Vec<[f32; 2]> = both.iter().map(one).collect();
        self.resampler.push(&both, &mut self.waiting);
        let mut playing = Vec::new();
        while let Some(piece) = self.waiting.get(..leak::PIECE) {
            let voice: Vec<f32> = piece.iter().map(|[voice, _]| *voice).collect();
            let music: Vec<f32> = piece.iter().map(|[_, music]| *music).collect();
            let middle = self.place + leak::PIECE as i64 / 2;
            playing.push(Playing {
                ms: self.from + middle * 1000 / i64::from(pitch::RATE),
                voice: self.tones.bands(&voice),
                music: self.tones.bands(&music),
            });
            self.waiting.drain(..leak::STEP);
            self.place += leak::STEP as i64;
        }
        playing
    }
}

/// Mixes the two tracks.
pub struct Mixer {
    pieces: Consumer<Piece>,
    /// The piece that sounds, and its next frame.
    now: Option<(Piece, usize)>,
    anchors: Producer<Anchor>,
    desk: Arc<Desk>,
    rate: u32,
    /// How loud the voice and the music are now, on their way to what the desk says.
    gains: Option<[f32; 2]>,
    /// The same for all of it.
    fade: f32,
}

impl Mixer {
    /// The piece of the next frame.
    fn piece(&mut self) -> Option<(&Piece, &mut usize)> {
        if self
            .now
            .as_ref()
            .is_none_or(|(piece, next)| *next >= piece.len)
        {
            self.now = self.pieces.pop().ok().map(|piece| (piece, 0));
        }
        self.now.as_mut().map(|(piece, next)| (&*piece, next))
    }
}

impl Sound for Mixer {
    fn at(&mut self, at: Moment) {
        let rate = i64::from(self.rate);
        if let Some((piece, next)) = self.piece() {
            let frame = piece.start.saturating_add(*next as u64);
            let frame = i64::try_from(frame).unwrap_or(i64::MAX);
            let place = frame.saturating_mul(1_000_000) / rate * 1000;
            // If nobody takes them, the ones before still tell where it is.
            self.anchors.push(Anchor { place, at }).ok();
        }
    }

    fn frame(&mut self) -> [f32; 2] {
        let leaving = self.desk.leaving.load(Ordering::Relaxed);
        let step = 1.0 / (FADE * self.rate as f32);
        self.fade = (self.fade + if leaving { -step } else { step }).clamp(0.0, 1.0);
        if self.fade == 0.0 {
            return [0.0; 2];
        }
        let Some((piece, next)) = self.piece() else {
            return [0.0; 2];
        };
        let [voice_left, voice_right, music_left, music_right] =
            piece.frames.get(*next).copied().unwrap_or_default();
        *next += 1;
        let wanted = self.desk.gains();
        let gains = self.gains.get_or_insert(wanted);
        for (gain, wanted) in gains.iter_mut().zip(wanted) {
            *gain += (wanted - *gain).clamp(-step, step);
        }
        let [voice, music] = gains.map(|gain| gain * self.fade);
        [
            voice_left * voice + music_left * music,
            voice_right * voice + music_right * music,
        ]
    }
}
