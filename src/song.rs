//! What `prepare` leaves in the folder of a song, and what `sing` takes from it.

use std::fs::File;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::events::{Kind, Told};
use crate::melody::Sung;
use crate::notes::Note;
use crate::tracks::{RATE, Track};

pub const VOICE: &str = "voice.opus";
pub const INSTRUMENTAL: &str = "instrumental.opus";
pub const SONG: &str = "song.json";
/// The shape of `song.json`.
pub const VERSION: u32 = 1;
/// No `song.json` is longer.
const LONGEST: u64 = 4 << 20;

/// `song.json`.
#[derive(Debug, Serialize, Deserialize)]
pub struct Sheet {
    pub version: u32,
    /// How long it is.
    pub ms: i64,
    pub melody: Melody,
    /// The melody as it is drawn.
    pub notes: Vec<Note>,
    /// Nothing when the beat is not clear.
    pub bpm: Option<f32>,
    pub beats: Option<Vec<u32>>,
    /// How loud the music is, ten times in a second, from 0 to 1.
    pub loudness: Vec<f32>,
}

/// What the voice sings, one moment for each 10 ms. Both have as many.
#[derive(Debug, Serialize, Deserialize)]
pub struct Melody {
    /// In semitones.
    pub pitch: Vec<Option<f32>>,
    /// How sure it is, from 0 to 100.
    pub sure: Vec<u8>,
}

impl Melody {
    pub fn new(sung: &[Sung]) -> Self {
        let tenth = |pitch: f32| (pitch * 10.0).round() / 10.0;
        Self {
            pitch: sung.iter().map(|sung| sung.pitch.map(tenth)).collect(),
            sure: sung
                .iter()
                .map(|sung| (sung.sure * 100.0).round() as u8)
                .collect(),
        }
    }
}

impl Sheet {
    pub fn write(&self, folder: &Path) -> Result<(), Told> {
        let file = File::create_new(folder.join(SONG)).map_err(|e| Told::file(Kind::Disk, &e))?;
        let mut file = std::io::BufWriter::new(file);
        serde_json::to_writer(&mut file, self)
            .map_err(std::io::Error::from)
            .and_then(|()| std::io::Write::flush(&mut file))
            .map_err(|e| Told::file(Kind::Disk, &e))
    }

    pub fn read(folder: &Path) -> Result<Self, Told> {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }
        let path = folder.join(SONG);
        let unreadable = |e: std::io::Error| Told::file(Kind::Song, &e);
        if std::fs::metadata(&path).map_err(unreadable)?.len() > LONGEST {
            return Err(Told::new(Kind::Song, "song.json is too long"));
        }
        let text = std::fs::read(&path).map_err(unreadable)?;
        let broken = |_| Told::new(Kind::Song, "song.json is damaged");
        let Version { version } = serde_json::from_slice(&text).map_err(broken)?;
        if version != VERSION {
            return Err(Told::new(Kind::Song, "the song has another version"));
        }
        serde_json::from_slice(&text).map_err(broken)
    }
}

/// The two tracks of a song.
pub struct Song {
    pub voice: Track,
    pub instrumental: Track,
}

impl Song {
    pub fn open(folder: &Path) -> Result<Self, Told> {
        // Only to know that it is whole and of this version.
        Sheet::read(folder)?;
        let voice = Track::open(&folder.join(VOICE))?;
        let instrumental = Track::open(&folder.join(INSTRUMENTAL))?;
        if voice.frames() != instrumental.frames() {
            return Err(Told::new(Kind::Song, "the tracks are not of the same song"));
        }
        Ok(Self {
            voice,
            instrumental,
        })
    }

    /// Only the music, for who sings somewhere else.
    pub fn music(folder: &Path) -> Result<Track, Told> {
        Sheet::read(folder)?;
        Track::open(&folder.join(INSTRUMENTAL))
    }

    pub fn ms(&self) -> i64 {
        ms(self.instrumental.frames())
    }
}

/// How long so many frames are.
pub fn ms(frames: u64) -> i64 {
    i64::try_from(frames * 1000 / u64::from(RATE)).unwrap_or(i64::MAX)
}
