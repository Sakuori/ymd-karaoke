//! Tells a voice from the song itself, that comes out of the speakers and into the microphone.
//! Without this, a person in silence would have points, and all of them with the original voice
//! turned on.
//!
//! What plays is known, so all there is to learn is how much of it arrives: a room and a
//! microphone let through some tones more than others, but always the same ones. In each group of
//! tones, the little that always arrives against what is playing is the leak. The voice is what
//! goes over it.
//!
//! Who sings well sings the same as the original voice and at the same time, so against it their
//! voice looks like a leak. That is why the room is learned while the original voice rests: the
//! music comes out of the same speakers, and with headphones it doesn't arrive either.

use std::collections::VecDeque;

use crate::fft::Fft;
use crate::pitch::{RATE, Reading, level};

/// Groups of tones that are looked at apart.
const BANDS: usize = 16;
/// The tones that count, in hertz: those of a voice.
const LOW: f32 = 90.0;
const HIGH: f32 = 6000.0;
/// The samples whose tones are looked at.
pub const PIECE: usize = 1024;
/// Samples between two looks at the song.
pub const STEP: usize = 256;

/// The answers of the microphone that are remembered, some 9 seconds, and those that are needed
/// to know something.
const MEMORY: usize = 256;
const FEWEST: usize = 15;
/// One of so many has only the leak: nobody sings all the time in all the tones.
const ALONE: usize = 5;
/// How much louder than that a leak can be at a moment.
const MARGIN: f32 = 4.0;

/// The original voice rests when the music is so many times louder.
const RESTS: f32 = 4.0;
/// How much of each new moment goes into the last ones as one. A drum is over before its echo, so
/// a moment alone says little.
const NEW: f32 = 0.25;
/// What is heard is compared with the least that played in so many moments: what plays now may not
/// have arrived yet, and the delay can be wrong by a tenth of a second.
const LATE: usize = 5;
/// The rests that are remembered. They are fewer, so that louder speakers are noticed soon.
const RESTS_MEMORY: usize = 128;
/// One of so many has nobody singing in it. If half of them are under so many times that one,
/// nobody sang in any: a room is always the same, and a person never is.
const RESTS_ALONE: usize = 10;
const HALF: usize = 2;
const STEADY: f32 = 3.0;
/// A long note is steady too: to be sure so many are needed, two seconds and a half.
const LONG: usize = 75;
/// How much louder than that a leak can be. The last moments as one are more exact than one.
const RESTS_MARGIN: f32 = 2.0;
/// How much of what is heard has to be a voice, from 0 to 1.
const VOICE: f32 = 0.3;
/// How long before and after a moment the song is looked at, in milliseconds: a room goes on
/// sounding, and the delay is never exact.
const BEFORE: i64 = 140;
const AFTER: i64 = 40;
/// Under this nothing is playing.
const NOTHING: f32 = 1e-7;

/// How loud each group of tones is, as power.
pub type Bands = [f32; BANDS];

pub struct Tones {
    fft: Fft,
}

impl Default for Tones {
    fn default() -> Self {
        Self {
            fft: Fft::new(PIECE),
        }
    }
}

impl Tones {
    /// Looks at the first samples of a sound.
    pub fn bands(&mut self, sound: &[f32]) -> Bands {
        let mut bands = [0.0; BANDS];
        let hertz = RATE as f32 / PIECE as f32;
        for (tone, loud) in self.fft.loudness(sound).enumerate() {
            let high = (tone as f32 * hertz / LOW).log2() / (HIGH / LOW).log2();
            if (0.0..1.0).contains(&high)
                && let Some(band) = bands.get_mut((high * BANDS as f32) as usize)
            {
                // A loud wave of a single tone is worth what its power is.
                *band += loud * loud * 16.0 / (3.0 * (PIECE * PIECE) as f32);
            }
        }
        bands
    }
}

/// What plays at a moment.
pub struct Playing {
    /// The place of the song.
    pub ms: i64,
    pub voice: Bands,
    pub music: Bands,
}

/// What played in a group of tones just before a moment.
#[derive(Clone, Copy, Default)]
struct Sounds {
    song: f32,
    /// The part of the music.
    music: f32,
    /// The original voice, as if it were at least as loud as the music: it rests or it doesn't
    /// even if nobody hears it.
    sung: f32,
}

/// How much of what played arrived, in a group of tones.
#[derive(Default)]
struct Arrived {
    always: VecDeque<f32>,
    /// While the original voice rested.
    rests: VecDeque<f32>,
    /// The last moments as one: what was heard, and what played.
    heard: f32,
    played: Sounds,
    /// What played, for each of the last ones.
    songs: VecDeque<f32>,
}

/// What a room lets through.
#[derive(Clone, Copy)]
struct Room {
    share: f32,
    /// Nobody sang while it was learned, for sure.
    sure: bool,
}

impl Arrived {
    fn learn(&mut self, heard: f32, plays: Sounds) {
        if plays.song > NOTHING {
            remember(&mut self.always, heard / plays.song, MEMORY);
        }
        let played = &mut self.played;
        for (last, now) in [
            (&mut self.heard, heard),
            (&mut played.song, plays.song),
            (&mut played.music, plays.music),
            (&mut played.sung, plays.sung),
        ] {
            *last += (now - *last) * NEW;
        }
        remember(&mut self.songs, played.song, LATE);
        let song = self.songs.iter().copied().fold(f32::MAX, f32::min);
        if song > NOTHING && played.music > played.sung * RESTS {
            remember(&mut self.rests, self.heard / song, RESTS_MEMORY);
        }
    }

    fn room(&self) -> Option<Room> {
        let quietest = least(&self.rests, RESTS_ALONE)?;
        let half = least(&self.rests, HALF)?;
        let steady = half < quietest * STEADY;
        Some(Room {
            share: if steady { half } else { quietest },
            sure: steady && self.rests.len() >= LONG,
        })
    }

    /// The most that can be a leak, against what plays.
    fn most(&self, room: Option<Room>) -> f32 {
        let always = least(&self.always, ALONE).unwrap_or(0.0) * MARGIN;
        match room.map(|room| (room.share * RESTS_MARGIN, room.sure)) {
            Some((share, true)) => share,
            Some((share, false)) => share.min(always),
            None => always,
        }
    }
}

/// What the room lets through in each group. Where the music never plays it is as in the nearest
/// ones that are known, the loudest of both sides.
fn rooms(arrived: &[Arrived; BANDS]) -> [Option<Room>; BANDS] {
    let known = arrived.each_ref().map(Arrived::room);
    let (mut below, mut above) = (known, known);
    let next = |last: Option<Room>, room: &mut Option<Room>| {
        *room = room.or(last);
        *room
    };
    below.iter_mut().fold(None, next);
    above.iter_mut().rev().fold(None, next);
    for (above, below) in above.iter_mut().zip(below) {
        let both = [*above, below].into_iter().flatten();
        *above = both.max_by(|a, b| a.share.total_cmp(&b.share));
    }
    above
}

#[derive(Default)]
pub struct Leak {
    playing: VecDeque<Playing>,
    arrived: [Arrived; BANDS],
    /// Something plays, and how much of it arrives is not known yet.
    learning: bool,
}

impl Leak {
    /// The song will play this. It comes before it is heard.
    pub fn plays(&mut self, playing: Playing) {
        self.playing.push_back(playing);
    }

    /// The song goes on from another place.
    pub fn jump(&mut self) {
        self.playing.clear();
    }

    /// Whether the last answer knew how much of what plays arrives. Until then all is a voice.
    pub fn knows(&self) -> bool {
        !self.learning
    }

    /// What is left of a reading without the song. `gains` are those of the voice and the music.
    pub fn without(
        &mut self,
        reading: Reading,
        heard: &Bands,
        ms: i64,
        gains: [f32; 2],
    ) -> Reading {
        let old = |playing: &mut Playing| playing.ms < ms - BEFORE;
        while self.playing.pop_front_if(old).is_some() {}
        let [voice_gain, music_gain] = gains.map(|gain| gain * gain);
        // What comes later has not arrived, but a delay that is wrong can say that it has.
        let before = self.playing.partition_point(|playing| playing.ms <= ms);
        let near = self.playing.iter().enumerate();
        let near = near.take_while(|(_, playing)| playing.ms <= ms + AFTER);
        let (mut played, mut loudest) = ([Sounds::default(); BANDS], [0.0_f32; BANDS]);
        for (i, playing) in near {
            let part = if i < before { 1.0 / before as f32 } else { 0.0 };
            let tones = playing.voice.iter().zip(&playing.music);
            for (((voice, music), played), loudest) in tones.zip(&mut played).zip(&mut loudest) {
                let (sung, music) = (voice * voice_gain.max(music_gain), music * music_gain);
                let song = voice * voice_gain + music;
                played.song += song * part;
                played.music += music * part;
                played.sung += sung * part;
                *loudest = loudest.max(song);
            }
        }

        self.learning = false;
        for ((heard, played), arrived) in heard.iter().zip(played).zip(&mut self.arrived) {
            arrived.learn(*heard, played);
            self.learning |= played.song > NOTHING && arrived.always.len() < FEWEST;
        }
        let (mut all, mut left) = (0.0, 0.0);
        let learned = self.arrived.iter().zip(rooms(&self.arrived));
        for ((heard, loudest), (arrived, room)) in heard.iter().zip(loudest).zip(learned) {
            all += heard;
            left += (heard - arrived.most(room) * loudest).max(0.0);
        }
        if left < all * VOICE {
            return Reading {
                note: None,
                level: 0.0,
            };
        }
        Reading {
            note: reading.note,
            level: reading.level.min(level(left.sqrt())),
        }
    }
}

fn remember(arrived: &mut VecDeque<f32>, share: f32, memory: usize) {
    if arrived.len() == memory {
        arrived.pop_front();
    }
    arrived.push_back(share);
}

/// What one of so many is under, once enough is known.
fn least(arrived: &VecDeque<f32>, one_of: usize) -> Option<f32> {
    if arrived.len() < FEWEST {
        return None;
    }
    let mut sorted: Vec<f32> = arrived.iter().copied().collect();
    let place = sorted.len() / one_of;
    Some(*sorted.select_nth_unstable_by(place, f32::total_cmp).1)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::pitch::{Live, apart};
    use std::f32::consts::TAU;

    fn wave(midi: f32, i: usize) -> f32 {
        let turn = TAU * 440.0 * ((midi - 69.0) / 12.0).exp2() * i as f32 / RATE as f32;
        (1..5).map(|h| (turn * h as f32).sin() / h as f32).sum()
    }

    /// Ten seconds of a band: a note each half a second, and each one goes away.
    pub fn band() -> Vec<f32> {
        let note = |i: usize| [48.0, 55.0, 52.0, 57.0][i / 8000 % 4];
        let loud = |i: usize| (-((i % 8000) as f32) / 3000.0).exp() * 0.2;
        (0..160_000).map(|i| wave(note(i), i) * loud(i)).collect()
    }

    /// Somebody who sings an A and breathes, each second.
    pub fn singer(loud: f32) -> Vec<f32> {
        let open = |i: usize| if i % 16_000 < 10_000 { loud } else { 0.0 };
        (0..160_000).map(|i| wave(57.5, i) * open(i)).collect()
    }

    /// An original voice: phrases of two seconds and a half, and hardly a rest between them.
    pub fn original() -> Vec<f32> {
        let open = |i: usize| if i % 48_000 < 8_000 { 0.0 } else { 0.15 };
        (0..160_000).map(|i| wave(57.5, i) * open(i)).collect()
    }

    /// Ten seconds of a drum, two times in a second, and nothing else.
    pub fn drums() -> Vec<f32> {
        let mut seed = 1_u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 32_768.0 - 1.0
        };
        let loud = |i: usize| (-((i % 8000) as f32) / 500.0).exp() * 0.4;
        (0..160_000).map(|i| noise() * loud(i)).collect()
    }

    /// It arrives so many samples later, and from the wall again.
    pub fn room(sound: &[f32], late: usize) -> Vec<f32> {
        let at = |i: usize, late: usize| i.checked_sub(late).map_or(0.0, |i| sound[i]);
        let arrives = |i| at(i, late) + 0.4 * at(i, late + 600);
        (0..sound.len()).map(arrives).collect()
    }

    pub fn mix(a: &[f32], b: &[f32], loud: f32) -> Vec<f32> {
        a.iter().zip(b).map(|(a, b)| a + b * loud).collect()
    }

    /// What is told when `sound` gets to the microphone while the band plays.
    fn told(sound: &[f32], gains: [f32; 2]) -> Vec<Reading> {
        told_with(sound, &[], &band(), gains)
    }

    /// The same with an original voice and any music.
    fn told_with(sound: &[f32], voice: &[f32], music: &[f32], gains: [f32; 2]) -> Vec<Reading> {
        let told = told_at(sound, voice, music, gains);
        told.into_iter().map(|(_, reading, _)| reading).collect()
    }

    /// And also when each one was, and whether the leak was known.
    pub fn told_at(
        sound: &[f32],
        voice: &[f32],
        music: &[f32],
        gains: [f32; 2],
    ) -> Vec<(i64, Reading, bool)> {
        let (mut live, mut leak, mut tones) = (Live::default(), Leak::default(), Tones::default());
        for start in (0..music.len()).step_by(STEP) {
            leak.plays(Playing {
                ms: (start + PIECE / 2) as i64 / 16,
                voice: tones.bands(voice.get(start..).unwrap_or_default()),
                music: tones.bands(&music[start..]),
            });
        }
        let mut told = Vec::new();
        for (i, piece) in sound.chunks(160).enumerate() {
            let piece: Vec<[f32; 1]> = piece.iter().map(|s| [*s]).collect();
            live.push(&piece, |reading, bands, ago| {
                let ms = ((i + 1) * 160 - ago) as i64 / 16;
                let reading = leak.without(reading, bands, ms, gains);
                told.push((ms, reading, leak.knows()));
            });
        }
        told
    }

    fn notes(told: &[Reading]) -> usize {
        told.iter().filter(|reading| reading.note.is_some()).count()
    }

    /// The share of all the moments in which that note is heard.
    fn share(told: &[Reading], wanted: f32) -> f32 {
        let right = told.iter().filter(|reading| {
            let note = reading.note.filter(|note| apart(*note, wanted) < 0.5);
            note.is_some() && reading.level > 0.6
        });
        right.count() as f32 / told.len() as f32
    }

    #[test]
    fn the_music_of_the_speakers_is_not_a_voice() {
        for loud in [0.33, 0.1, 0.03] {
            let room = mix(&[0.0; 160_000], &room(&band(), 500), loud);
            let told = told(&room, [0.0, 1.0]);
            // At the start there is nothing to compare with.
            let after = &told[FEWEST + 5..];
            assert!(notes(after) * 15 < after.len(), "{}", notes(after));
        }
    }

    #[test]
    fn a_voice_is_heard_with_the_speakers_and_without() {
        for leak in [0.0, 0.2] {
            let told = told(&mix(&singer(0.15), &band(), leak), [0.0, 1.0]);
            // Five of each eight moments it sings.
            let share = share(&told, 57.5);
            assert!(share > 0.55, "with {leak}: {share}");
        }
    }

    #[test]
    fn who_sings_the_same_as_the_original_voice_is_heard() {
        let voice = original();
        for guide in [0.0, 0.04, 0.25, 1.0] {
            let song = room(&mix(&band(), &voice, guide), 500);
            for leak in [0.0, 0.1] {
                let told = told_with(&mix(&voice, &song, leak), &voice, &band(), [guide, 1.0]);
                // Five of each six moments it sings.
                let share = share(&told, 57.5);
                assert!(share > 0.7, "with {guide} and {leak}: {share}");
            }
        }
    }

    #[test]
    fn the_original_voice_of_the_speakers_is_not_a_voice() {
        // A drum is over before its echo, and the delay can be wrong by a tenth of a second.
        let voice = original();
        for (name, music, late) in [
            ("band", band(), 500),
            ("drums", drums(), 500),
            ("late drums", drums(), 2100),
        ] {
            for guide in [0.04, 0.25, 1.0] {
                let song = room(&mix(&music, &voice, guide), late);
                let room = mix(&[0.0; 160_000], &song, 0.3);
                let told = told_with(&room, &voice, &music, [guide, 1.0]);
                // Until then it is not sure of the room.
                let after = &told[LONG + 10..];
                let notes = notes(after);
                assert!(notes * 15 < after.len(), "{name} with {guide}: {notes}");
            }
        }
    }

    #[test]
    fn who_never_stops_is_heard() {
        // They get louder and quieter as they like, also while the original voice rests.
        let loud = |i: usize| 0.12 + 0.1 * (TAU * i as f32 / 11_000.0).sin();
        let singer: Vec<f32> = (0..160_000).map(|i| wave(57.5, i) * loud(i)).collect();
        for guide in [0.0, 0.25, 1.0] {
            let told = told_with(&singer, &original(), &band(), [guide, 1.0]);
            // With nothing playing it is 0.7: the rest is too quiet.
            let share = share(&told, 57.5);
            assert!(share > 0.6, "with {guide}: {share}");
        }
    }

    #[test]
    fn tones_that_never_play_are_as_the_nearest_ones() {
        let mut arrived: [Arrived; BANDS] = Default::default();
        assert!(rooms(&arrived).iter().all(Option::is_none));
        for (band, share) in [(3, 0.1), (6, 0.4)] {
            arrived[band].rests.extend([share; FEWEST]);
        }
        let shares = rooms(&arrived).map(|room| room.map(|room| room.share));
        assert_eq!(shares[..4], [Some(0.1); 4]);
        assert_eq!(shares[4..], [Some(0.4); 12]);
    }

    #[test]
    fn with_the_song_in_silence_all_is_a_voice() {
        let told = told(&singer(0.1), [0.0, 0.0]);
        assert!(notes(&told) as f32 > 0.6 * told.len() as f32);
    }
}
