//! What `ymd-separate` leaves: stereo samples of 16 bits at 44.1 kHz, little-endian and without a
//! header. They are read piece by piece.

use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

use crate::events::{Kind, Told};

/// Frames in a second.
pub const RATE: u32 = 44_100;
/// The longest song that is prepared.
pub const LONGEST: u64 = 20 * 60 * RATE as u64;
/// Bytes of a frame.
const FRAME: usize = 4;

/// What the left and the right play at a moment, from -1 to 1.
pub type Frame = [f32; 2];

pub struct Pcm {
    file: BufReader<File>,
    frames: u64,
}

impl Pcm {
    pub fn open(path: &Path) -> Result<Self, Told> {
        let unreadable = |e: io::Error| Told::file(Kind::Audio, &e);
        let file = File::open(path).map_err(unreadable)?;
        let bytes = file.metadata().map_err(unreadable)?.len();
        if bytes == 0 || bytes % FRAME as u64 != 0 {
            let why = format!("{bytes} bytes are not 16-bit stereo");
            return Err(Told::new(Kind::Audio, why));
        }
        let frames = bytes / FRAME as u64;
        if frames > LONGEST {
            return Err(Told::new(Kind::Audio, "it lasts more than 20 minutes"));
        }
        let file = BufReader::with_capacity(1 << 16, file);
        Ok(Self { file, frames })
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// The next frames, `count` at most. None are left when it gives nothing.
    pub fn read(&mut self, count: usize) -> Result<Vec<Frame>, Told> {
        let mut bytes = Vec::with_capacity(count * FRAME);
        let most = (count * FRAME) as u64;
        let read = self.file.by_ref().take(most).read_to_end(&mut bytes);
        read.map_err(|e| Told::file(Kind::Audio, &e))?;
        Ok(frames(&bytes))
    }
}

fn frames(bytes: &[u8]) -> Vec<Frame> {
    let (frames, _) = bytes.as_chunks::<FRAME>();
    let sample = |s| f32::from(i16::from_le_bytes(s)) / 32_768.0;
    frames
        .iter()
        .map(|[a, b, c, d]| [sample([*a, *b]), sample([*c, *d])])
        .collect()
}

/// Both sides as one.
pub fn mono(frames: &[Frame]) -> impl Iterator<Item = [f32; 1]> {
    frames.iter().map(|[left, right]| [(left + right) / 2.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_samples_in_order() {
        let samples: [i16; 6] = [0, -32_768, 16_384, 1, 2, 3];
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let path = std::env::temp_dir().join(format!("ymd-karaoke-pcm-{}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let mut pcm = Pcm::open(&path).unwrap();
        assert_eq!(pcm.frames(), 3);
        assert_eq!(pcm.read(2).unwrap(), [[0.0, -1.0], [0.5, 1.0 / 32_768.0]]);
        assert_eq!(pcm.read(2).unwrap().len(), 1);
        assert!(pcm.read(2).unwrap().is_empty());

        std::fs::write(&path, [0; 5]).unwrap();
        assert_eq!(Pcm::open(&path).err().unwrap().kind, Kind::Audio);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(Pcm::open(&path).err().unwrap().kind, Kind::Audio);
    }
}
