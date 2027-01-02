//! Gets the sound of a song ready before it is needed, in a thread of its own, and mixes it in the
//! thread of the device, which can't wait for anything.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rtrb::{Consumer, Producer, PushError, RingBuffer};

use crate::bands::{self, Tones};
use crate::clock::{Anchor, Moment};
use crate::events::{Kind, Told};
use crate::key::{Key, Keyed};
use crate::leak::{self, Playing};
use crate::limit::Limiter;
use crate::output::Sound;
use crate::pcm::Frame;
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
    /// Plays from a place, in milliseconds, in a key, for a device of so many frames in a second.
    /// It also says what tones it plays, some time before they are heard.
    pub fn start(
        song: &Arc<Song>,
        from: i64,
        key: Key,
        rate: u32,
        desk: &Arc<Desk>,
    ) -> Result<(Self, Mixer, Receiver<Playing>), Told> {
        let (tell, playing) = mpsc::channel();
        let song = Arc::clone(song);
        let from = u64::try_from(from).unwrap_or(0);
        let volumes = Arc::clone(desk);
        let work = move |pieces| {
            let start = from * u64::from(tracks::RATE) / 1000;
            let tracks = Tracks::from(&song, start, key, &volumes)?;
            play(tracks, from, rate, pieces, &tell)
        };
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

/// The two tracks of a song, from a place on.
struct Tracks<'a> {
    voice: Keyed<'a>,
    music: Keyed<'a>,
    /// What one of them has and the other one not yet.
    sung: Vec<Frame>,
    played: Vec<Frame>,
    /// Frames until the end of the song.
    left: usize,
    /// For another key.
    limiter: Option<Limiter>,
    desk: &'a Desk,
}

impl<'a> Tracks<'a> {
    fn from(song: &'a Song, start: u64, key: Key, desk: &'a Desk) -> Result<Self, Told> {
        let left = song.instrumental.frames().saturating_sub(start);
        Ok(Self {
            voice: Keyed::from(&song.voice, start, key)?,
            music: Keyed::from(&song.instrumental, start, key)?,
            sung: Vec::new(),
            played: Vec::new(),
            left: usize::try_from(left).unwrap_or(0),
            limiter: (!key.is_original()).then(Limiter::default),
            desk,
        })
    }

    /// Adds what comes next, and says whether there is more.
    fn next(&mut self, out: &mut Vec<Both>) -> Result<bool, Told> {
        let more = self.voice.next(&mut self.sung)? & self.music.next(&mut self.played)?;
        let count = self.sung.len().min(self.played.len()).min(self.left);
        let pairs = self.sung.drain(..count).zip(self.played.drain(..count));
        let both = pairs.map(|([a, b], [c, d])| [a, b, c, d]);
        self.left -= count;
        let more = more && self.left > 0;
        let Some(limiter) = &mut self.limiter else {
            out.extend(both);
            return Ok(more);
        };
        // Those of now, though this is heard in half a second: what is not too loud is not touched.
        let (both, gains) = (both.collect::<Vec<Both>>(), self.desk.gains());
        limiter.push(&both, gains, out);
        if !more {
            limiter.finish(gains, out);
        }
        Ok(more)
    }
}

/// Gets the tracks ready from a place of the song in milliseconds.
fn play(
    mut tracks: Tracks,
    from: u64,
    rate: u32,
    mut pieces: Pieces,
    tell: &Sender<Playing>,
) -> Result<(), Told> {
    let mut resampler = Resampler::new(tracks::RATE, rate);
    let mut looker = Looker::new(i64::try_from(from).unwrap_or(0));
    let (mut both, mut ready) = (Vec::new(), Vec::new());
    let mut place = from * u64::from(rate) / 1000;
    loop {
        both.clear();
        let more = tracks.next(&mut both)?;
        resampler.push(&both, &mut ready);
        for playing in looker.look(&both) {
            // Nobody listens to it when there is no microphone, or the song is being closed.
            tell.send(playing).ok();
        }
        if !more {
            resampler.finish(&mut ready);
        }
        let whole = if more {
            ready.len() - ready.len() % PIECE
        } else {
            ready.len()
        };
        if !pieces.leave(place, ready.drain(..whole).as_slice()) || !more {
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
        while let Some(piece) = self.waiting.get(..bands::PIECE) {
            let voice: Vec<f32> = piece.iter().map(|[voice, _]| *voice).collect();
            let music: Vec<f32> = piece.iter().map(|[_, music]| *music).collect();
            let middle = self.place + bands::PIECE as i64 / 2;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracks::RATE;
    use crate::tracks::tests::{play as decode, track};
    use std::f32::consts::TAU;

    const SECOND: usize = RATE as usize;

    fn key(semitones: i64) -> Key {
        Key::try_from(semitones).unwrap()
    }

    fn desk(music: f32, voice: f32) -> Desk {
        let desk = Desk::default();
        desk.volume(music, voice);
        desk
    }

    fn song(name: &str, voice: &[Frame], music: &[Frame]) -> Song {
        Song {
            voice: track(&format!("{name}-voice"), voice),
            instrumental: track(&format!("{name}-music"), music),
        }
    }

    /// A voice that slides up on the left and a drum with a bass, each one with something else on
    /// the other side.
    fn short(name: &str, seconds: usize) -> Song {
        let mut seed = 5_u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 32_768.0 - 1.0
        };
        let (mut voice, mut music) = (Vec::new(), Vec::new());
        for i in 0..seconds * SECOND {
            let time = i as f32 / RATE as f32;
            let slide = (TAU * (300.0 + 60.0 * time) * time).sin() * 0.3;
            voice.push([slide, slide * 0.5]);
            let drum = noise() * (-(time % 0.5) * 40.0).exp() * 0.4;
            let bass = (TAU * 82.0 * time).sin() * 0.2;
            music.push([drum + bass, bass - drum * 0.5]);
        }
        song(name, &voice, &music)
    }

    /// All that is played from a place on, with no device: the place of each piece and its frames.
    fn render(song: &Song, from: u64, key: Key, rate: u32, desk: &Desk) -> Rendered {
        let (sender, mut ready) = RingBuffer::new(20 * SECOND / PIECE);
        let pieces = Pieces {
            sender,
            stop: Arc::default(),
        };
        let (tell, told) = mpsc::channel();
        let start = from * u64::from(RATE) / 1000;
        let tracks = Tracks::from(song, start, key, desk).unwrap();
        super::play(tracks, from, rate, pieces, &tell).unwrap();
        drop(tell);
        let mut frames = Vec::new();
        let first = ready.peek().map_or(0, |piece| piece.start);
        while let Ok(piece) = ready.pop() {
            assert_eq!(piece.start, first + frames.len() as u64);
            frames.extend_from_slice(&piece.frames[..piece.len]);
        }
        Rendered {
            first,
            frames,
            told: told.into_iter().collect(),
        }
    }

    struct Rendered {
        first: u64,
        frames: Vec<Both>,
        told: Vec<Playing>,
    }

    #[test]
    fn in_its_own_key_it_is_the_sound_of_the_tracks() {
        let song = short("own", 3);
        for from in [0, 730, 2990] {
            let start = from * u64::from(RATE) / 1000;
            let [voice, music] = [&song.voice, &song.instrumental].map(|t| decode(t, start));
            let pairs = voice.iter().zip(&music);
            let wanted = pairs.map(|([a, b], [c, d])| [*a, *b, *c, *d]);
            let wanted: Vec<Both> = wanted.take(3 * SECOND - start as usize).collect();
            // Every sample, to the last bit, however loud it is.
            let rendered = render(&song, from, Key::default(), RATE, &desk(1.0, 1.0));
            assert_eq!((rendered.first, rendered.frames), (start, wanted.clone()));
            // And through a device that has another rate.
            let (mut resampler, mut other) = (Resampler::new(RATE, 44_100), Vec::new());
            resampler.push(&wanted, &mut other);
            resampler.finish(&mut other);
            let rendered = render(&song, from, Key::default(), 44_100, &desk(1.0, 1.0));
            assert_eq!(rendered.frames, other);
        }
    }

    #[test]
    fn in_another_key_it_starts_and_ends_in_the_same_places() {
        let song = short("places", 3);
        for (from, semitones) in [(0, 6), (0, -6), (50, 3), (730, 1), (2990, -6), (3000, 6)] {
            let wanted = render(&song, from, Key::default(), 44_100, &desk(0.8, 1.0));
            let moved = render(&song, from, key(semitones), 44_100, &desk(0.8, 1.0));
            assert_eq!(moved.first, wanted.first, "{from}");
            assert_eq!(moved.frames.len(), wanted.frames.len(), "{from}");
            let places = |rendered: &Rendered| rendered.told.iter().map(|p| p.ms).collect();
            let (moved, wanted): (Vec<i64>, Vec<i64>) = (places(&moved), places(&wanted));
            assert_eq!(moved, wanted);
        }
    }

    #[test]
    fn a_song_shorter_than_a_moment_is_heard() {
        let tone = |i| [(i as f32 * 0.05).sin() * 0.5; 2];
        let sound: Vec<Frame> = (0..1000).map(tone).collect();
        let song = song("tiny", &sound, &sound);
        for semitones in [-6, 6] {
            let frames = render(&song, 0, key(semitones), RATE, &desk(1.0, 1.0)).frames;
            assert_eq!(frames.len(), 1000);
            let loudest = frames.iter().map(|frame| frame[0].abs());
            assert!(loudest.fold(0.0, f32::max) > 0.2);
        }
    }

    #[test]
    fn it_does_not_matter_where_it_starts() {
        // What is before a place is known, so it sounds there as if it came from the start.
        let song = short("middle", 3);
        for semitones in [-3, 6] {
            let all = render(&song, 0, key(semitones), RATE, &desk(0.8, 1.0)).frames;
            let some = render(&song, 1500, key(semitones), RATE, &desk(0.8, 1.0)).frames;
            // From the first sample, and not only once it has gone on for a while.
            for (from, to) in [(0, 2400), (2400, 24_000)] {
                let loud = |frames: &[Both], track: usize| -> f32 {
                    frames[from..to]
                        .iter()
                        .map(|frame| frame[track].powi(2))
                        .sum()
                };
                for track in 0..4 {
                    let share = loud(&some, track) / loud(&all[72_000..], track);
                    assert!(
                        (0.7..1.4).contains(&share),
                        "{semitones} {track} {from}: {share}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_voice_and_the_music_stay_together() {
        // The same blows in both tracks, over something else in each one.
        let with = |hertz: f32| -> Vec<Frame> {
            let sample = |i: usize| {
                let since = (i % 20_000) as f32;
                let blow = (i as f32 * 1.7).sin() * (-since / 700.0).exp() * 0.5;
                let bed = (TAU * hertz * i as f32 / RATE as f32).sin() * 0.05;
                [blow + bed, blow - bed]
            };
            (0..5 * SECOND).map(sample).collect()
        };
        let song = song("both", &with(150.0), &with(410.0));
        for semitones in [-6, -1, 3, 6] {
            let frames = render(&song, 0, key(semitones), RATE, &desk(1.0, 1.0)).frames;
            for place in (20_000..220_000).step_by(20_000) {
                // When it gets to half of its strength on each side of each track.
                let when = |side: usize| {
                    let near = &frames[place - 1000..place + 2000];
                    let loud = near.windows(96).map(|piece| {
                        let sum: f32 = piece.iter().map(|frame| frame[side].powi(2)).sum();
                        sum.sqrt()
                    });
                    let loud: Vec<f32> = loud.collect();
                    let most = loud.iter().copied().fold(0.0, f32::max);
                    loud.iter().position(|loud| *loud > most / 2.0).unwrap() as i64
                };
                let all = [0, 1, 2, 3].map(when);
                let apart = all.iter().max().unwrap() - all.iter().min().unwrap();
                // A fifth of a millisecond is what a head notices from one ear to the other.
                assert!(apart < 48, "{semitones} at {place}: {all:?}");
            }
        }
    }

    #[test]
    fn what_the_speakers_play_is_known_in_the_new_key() {
        let tone = |i: usize| [(TAU * 500.0 * i as f32 / RATE as f32).sin() * 0.3; 2];
        let sound: Vec<Frame> = (0..2 * SECOND).map(tone).collect();
        let song = song("known", &sound, &sound);
        let loudest = |semitones| {
            let told = render(&song, 0, key(semitones), RATE, &desk(1.0, 1.0)).told;
            let bands = told[told.len() / 2].music;
            let places = bands.iter().enumerate();
            places.max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0
        };
        // An octave has about two and a half groups of tones.
        assert_eq!(loudest(0), 6);
        assert_eq!(loudest(6), 7);
        assert_eq!(loudest(-6), 5);
    }

    #[test]
    fn a_loud_song_is_not_cut_in_another_key() {
        // As loud as it can be: a band that was pressed against the top, and the voice with it.
        let band = |i: usize| {
            let time = i as f32 / RATE as f32;
            let chord = [110.0, 165.2, 220.4, 277.9, 441.3, 663.1];
            let chord: f32 = chord.iter().map(|hz| (TAU * hz * time).sin()).sum();
            (chord * 1.5 * (1.2 - (time % 0.5))).tanh()
        };
        let music: Vec<Frame> = (0..4 * SECOND).map(|i| [band(i) * 0.7; 2]).collect();
        let voice: Vec<Frame> = (0..4 * SECOND).map(|i| [band(i) * 0.29; 2]).collect();
        let song = song("loud", &voice, &music);
        let over = |semitones, music: f32, voice: f32| {
            let desk = desk(music, voice);
            let [voice, music] = desk.gains();
            let frames = render(&song, 0, key(semitones), RATE, &desk).frames;
            let sides = frames
                .iter()
                .flat_map(|[a, b, c, d]| [a * voice + c * music, b * voice + d * music]);
            sides.filter(|sample| sample.abs() > 1.001).count()
        };
        for volumes in [(1.0, 1.0), (1.0, 0.0), (0.9, 0.9)] {
            let before = over(0, volumes.0, volumes.1);
            for semitones in [-6, -1, 1, 6] {
                let after = over(semitones, volumes.0, volumes.1);
                assert!(after <= before, "{semitones} {volumes:?}: {after} {before}");
            }
        }
        // There was something to do: without it many samples would be over.
        let bare = {
            let mut keyed = Keyed::from(&song.instrumental, 0, key(1)).unwrap();
            let mut frames = Vec::new();
            while keyed.next(&mut frames).unwrap() {}
            frames
        };
        let over = bare.iter().filter(|[left, _]| left.abs() > 1.0).count();
        assert!(over > 100, "{over}");
    }
}
