//! The two compressed tracks of a song: Ogg Opus, stereo, at 48 kHz, in packets of 20 ms. Any
//! player opens them.

use std::fs::File;
use std::io::{BufWriter, Cursor, Write};
use std::path::Path;

use ogg::{PacketReader, PacketWriteEndInfo, PacketWriter};
use ropus::{Application, Bitrate, Channels, DecodeMode, Decoder, Encoder};

use crate::events::{Kind, Told};
use crate::pcm::Frame;

/// Frames in a second.
pub const RATE: u32 = 48_000;
/// Frames of a packet.
const PACKET: usize = 960;
/// The largest packet that Opus has.
const LARGEST: usize = 1275;
/// The packets that the decoder needs to be right after a jump.
const WARM: usize = 4;
/// No track takes more, nor has more packets. Twenty minutes are a third of the one and most of
/// the other.
const HEAVIEST: u64 = 64 << 20;
const MOST: usize = 61_000;

/// Writes a track.
pub struct Writer {
    file: PacketWriter<'static, BufWriter<File>>,
    encoder: Encoder,
    /// The frames that don't fill a packet yet.
    waiting: Vec<Frame>,
    /// The packet that waits to know whether it is the last one, and where it ends.
    held: Option<(Vec<u8>, u64)>,
    /// Frames that were given, and those that are in packets.
    given: u64,
    packed: u64,
    /// What the encoder puts before the sound.
    skip: u16,
}

impl Writer {
    /// The file must not be there.
    pub fn create(path: &Path, bits_per_second: u32) -> Result<Self, Told> {
        let file = File::create_new(path).map_err(|e| Told::file(Kind::Disk, &e))?;
        let encoder = Encoder::builder(RATE, Channels::Stereo, Application::Audio)
            .bitrate(Bitrate::Bits(bits_per_second))
            .vbr(true)
            .build()
            .map_err(|e| Told::new(Kind::Internal, format!("no encoder: {e}")))?;
        let skip = u16::try_from(encoder.lookahead())
            .map_err(|_| Told::new(Kind::Internal, "the encoder is too late"))?;
        let mut writer = Self {
            file: PacketWriter::new(BufWriter::new(file)),
            encoder,
            waiting: Vec::new(),
            held: None,
            given: 0,
            packed: 0,
            skip,
        };
        let mut head = b"OpusHead\x01\x02".to_vec();
        head.extend(skip.to_le_bytes());
        head.extend(crate::pcm::RATE.to_le_bytes());
        // No gain, and the usual order of the channels.
        head.extend([0, 0, 0]);
        writer.packet(head, PacketWriteEndInfo::EndPage, 0)?;
        let name = b"ymd-karaoke";
        let mut tags = b"OpusTags".to_vec();
        tags.extend((name.len() as u32).to_le_bytes());
        tags.extend(name);
        tags.extend([0; 4]);
        writer.packet(tags, PacketWriteEndInfo::EndPage, 0)?;
        Ok(writer)
    }

    pub fn write(&mut self, frames: &[Frame]) -> Result<(), Told> {
        self.given += frames.len() as u64;
        self.waiting.extend_from_slice(frames);
        let waiting = std::mem::take(&mut self.waiting);
        let (whole, left) = waiting.as_chunks::<PACKET>();
        for frames in whole {
            self.encode(frames)?;
        }
        self.waiting = left.to_vec();
        Ok(())
    }

    /// Gives how many frames the track has.
    pub fn finish(mut self) -> Result<u64, Told> {
        // The encoder is late, so the last frames come out after some silence.
        let end = self.given + u64::from(self.skip);
        while self.packed < end {
            let mut last = std::mem::take(&mut self.waiting);
            last.resize(PACKET, [0.0; 2]);
            self.encode(&last)?;
        }
        if let Some((packet, _)) = self.held.take() {
            self.packet(packet, PacketWriteEndInfo::EndStream, end)?;
        }
        let mut file = self.file.into_inner();
        file.flush().map_err(|e| Told::file(Kind::Disk, &e))?;
        Ok(self.given)
    }

    fn encode(&mut self, frames: &[Frame]) -> Result<(), Told> {
        let mut packet = vec![0; LARGEST];
        let size = self
            .encoder
            .encode_float(frames.as_flattened(), &mut packet)
            .map_err(|e| Told::new(Kind::Internal, format!("a packet was not made: {e}")))?;
        packet.truncate(size);
        self.packed += PACKET as u64;
        if let Some((held, end)) = self.held.replace((packet, self.packed)) {
            self.packet(held, PacketWriteEndInfo::NormalPacket, end)?;
        }
        Ok(())
    }

    fn packet(&mut self, data: Vec<u8>, end: PacketWriteEndInfo, place: u64) -> Result<(), Told> {
        // The number of the stream, which is the only one of its file.
        let written = self.file.write_packet(data, 1, end, place);
        written.map_err(|e| Told::file(Kind::Disk, &e))
    }
}

/// A track that is ready to play: its packets, still compressed.
pub struct Track {
    packets: Vec<Box<[u8]>>,
    frames: u64,
    skip: usize,
}

impl Track {
    pub fn open(path: &Path) -> Result<Self, Told> {
        let unreadable = |e: std::io::Error| Told::file(Kind::Song, &e);
        let size = std::fs::metadata(path).map_err(unreadable)?.len();
        if size > HEAVIEST {
            return Err(broken("it is too big"));
        }
        Self::read(std::fs::read(path).map_err(unreadable)?)
    }

    fn read(file: Vec<u8>) -> Result<Self, Told> {
        let mut reader = PacketReader::new(Cursor::new(file));
        let mut next = || {
            let packet = reader.read_packet();
            packet.map_err(|_| broken("a page is damaged"))
        };
        let head = next()?.ok_or(broken("it is empty"))?.data;
        let skip = match head.as_slice() {
            [
                b'O',
                b'p',
                b'u',
                b's',
                b'H',
                b'e',
                b'a',
                b'd',
                1,
                2,
                low,
                high,
                rest @ ..,
            ] if rest.last() == Some(&0) => u16::from_le_bytes([*low, *high]),
            _ => return Err(broken("it is not a stereo track")),
        };
        next()?.ok_or(broken("it has no tags"))?;
        let (mut packets, mut end) = (Vec::new(), 0);
        while let Some(packet) = next()? {
            if packet.data.is_empty() || packet.data.len() > LARGEST {
                return Err(broken("a packet has a wrong size"));
            }
            if packets.len() == MOST {
                return Err(broken("it is too long"));
            }
            end = packet.absgp_page();
            packets.push(packet.data.into_boxed_slice());
        }
        let frames = end.saturating_sub(u64::from(skip));
        if frames == 0 || end > (packets.len() * PACKET) as u64 {
            return Err(broken("it is cut"));
        }
        let skip = usize::from(skip);
        Ok(Self {
            packets,
            frames,
            skip,
        })
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Plays from a frame on.
    pub fn from(&self, start: u64) -> Result<Playing<'_>, Told> {
        let start = usize::try_from(start).map_err(|_| broken("it is not that long"))? + self.skip;
        let first = (start / PACKET).saturating_sub(WARM);
        let decoder = Decoder::new(RATE, Channels::Stereo)
            .map_err(|e| Told::new(Kind::Internal, format!("no decoder: {e}")))?;
        Ok(Playing {
            packets: self.packets.get(first..).unwrap_or_default().iter(),
            decoder,
            discard: start - first * PACKET,
        })
    }
}

fn broken(why: &str) -> Told {
    Told::new(Kind::Song, format!("a track does not open: {why}"))
}

pub struct Playing<'a> {
    packets: std::slice::Iter<'a, Box<[u8]>>,
    decoder: Decoder,
    /// Frames to leave out before the first one.
    discard: usize,
}

impl Playing<'_> {
    /// Adds the next packet to `out`. When there are no more it adds nothing and says `false`.
    pub fn next(&mut self, out: &mut Vec<Frame>) -> Result<bool, Told> {
        for packet in self.packets.by_ref() {
            let mut frames = [[0.0; 2]; PACKET];
            let decoded =
                self.decoder
                    .decode_float(packet, frames.as_flattened_mut(), DecodeMode::Normal);
            if decoded.ok() != Some(PACKET) {
                return Err(broken("a packet is damaged"));
            }
            let from = self.discard.min(PACKET);
            self.discard -= from;
            if let Some(left @ [_, ..]) = frames.get(from..) {
                out.extend_from_slice(left);
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::f32::consts::TAU;
    use std::path::PathBuf;

    fn sound(count: usize) -> Vec<Frame> {
        (0..count)
            .map(|i| {
                let time = i as f32 / RATE as f32;
                // It never repeats, so a wrong place is noticed.
                let left = (TAU * (300.0 + 100.0 * time) * time).sin() * 0.4;
                [left, (TAU * 220.0 * time).sin() * 0.2]
            })
            .collect()
    }

    fn write(name: &str, frames: &[Frame]) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("ymd-karaoke-{name}-{}.opus", std::process::id()));
        let mut writer = Writer::create(&path, 128_000).unwrap();
        for piece in frames.chunks(700) {
            writer.write(piece).unwrap();
        }
        assert_eq!(writer.finish().unwrap(), frames.len() as u64);
        path
    }

    /// A track with that sound, once it was compressed.
    pub fn track(name: &str, frames: &[Frame]) -> Track {
        let path = write(name, frames);
        let track = Track::open(&path);
        std::fs::remove_file(path).unwrap();
        track.unwrap()
    }

    pub fn play(track: &Track, start: u64) -> Vec<Frame> {
        let (mut playing, mut out) = (track.from(start).unwrap(), Vec::new());
        while playing.next(&mut out).unwrap() {}
        out
    }

    /// How much louder the sound is than what was lost, in decibels.
    fn likeness(a: &[Frame], b: &[Frame]) -> f32 {
        let (mut sound, mut lost) = (0.0, 1e-9);
        for (a, b) in a.as_flattened().iter().zip(b.as_flattened()) {
            sound += a * a;
            lost += (a - b) * (a - b);
        }
        10.0 * (sound / lost).log10()
    }

    #[test]
    fn a_track_keeps_the_sound_and_its_time() {
        for count in [PACKET * 50, 100_000, 700] {
            let sound = sound(count);
            let path = write(&format!("whole{count}"), &sound);
            let track = Track::open(&path).unwrap();
            assert_eq!(track.frames(), count as u64);
            let played = play(&track, 0);
            assert!(played.len() >= count);
            let likeness = likeness(&sound, &played);
            assert!(likeness > 20.0, "{count}: {likeness} dB");
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn plays_from_any_place() {
        let sound = sound(100_000);
        let path = write("jump", &sound);
        let track = Track::open(&path).unwrap();
        for start in [0, 1, 648, 5000, 70_001] {
            let played = play(&track, start);
            let likeness = likeness(&sound[start as usize..], &played);
            assert!(likeness > 20.0, "from {start}: {likeness} dB");
        }
        assert!(play(&track, 10_000_000).is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_damaged_track_is_an_error() {
        let path = write("broken", &sound(48_000));
        let good = std::fs::read(&path).unwrap();
        let mut turned = good.clone();
        turned[good.len() / 2] ^= 1;
        for bad in [Vec::new(), good[..200].to_vec(), vec![7; 5000], turned] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(Track::open(&path).err().unwrap().kind, Kind::Song);
        }
        std::fs::remove_file(&path).unwrap();
        assert_eq!(Track::open(&path).err().unwrap().kind, Kind::Song);
        // It never writes over a file.
        std::fs::write(&path, "mine").unwrap();
        let error = Writer::create(&path, 64_000).err().unwrap();
        assert_eq!(error.kind, Kind::Disk);
        assert_eq!(std::fs::read(&path).unwrap(), b"mine");
        std::fs::remove_file(path).unwrap();
    }
}
