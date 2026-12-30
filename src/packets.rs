//! A voice on its way to others: packets of Opus of 20 ms, mono and at 48 kHz, which go in base64
//! (RFC 4648) to fit in a line of text.

use std::panic::{AssertUnwindSafe, catch_unwind};

use ropus::{Channels, DecodeMode, Decoder};
use serde::{Serialize, Serializer};

use crate::events::{Kind, Told};
use crate::tracks::RATE;

/// Samples of a packet.
pub const STEP: usize = 960;
/// Packets that go together.
pub const TOGETHER: usize = 5;
/// The largest packet that Opus has.
const LARGEST: usize = 1275;

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet(Box<[u8]>);

impl Packet {
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let right = (1..=LARGEST).contains(&bytes.len());
        right.then(|| Self(bytes.into()))
    }

    /// Nothing if it is not base64, or has a size that no packet has. What is inside may still be
    /// anything.
    pub fn read(text: &str) -> Option<Self> {
        Self::new(&decode(text)?)
    }
}

impl Serialize for Packet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode(&self.0))
    }
}

/// Makes sound of the packets of somebody else, who can send anything.
pub struct Unpacker {
    decoder: Decoder,
}

impl Unpacker {
    pub fn new() -> Result<Self, Told> {
        let decoder = Decoder::new(RATE, Channels::Mono)
            .map_err(|e| Told::new(Kind::Internal, format!("no decoder: {e}")))?;
        Ok(Self { decoder })
    }

    /// Nothing if it is not a packet of 20 ms.
    pub fn sound(&mut self, packet: &Packet) -> Result<Option<[f32; STEP]>, Told> {
        self.decode(&packet.0)
    }

    /// What could have come in the place of a packet that did not.
    pub fn guess(&mut self) -> Result<Option<[f32; STEP]>, Told> {
        self.decode(&[])
    }

    fn decode(&mut self, packet: &[u8]) -> Result<Option<[f32; STEP]>, Told> {
        let mut sound = [0.0; STEP];
        let mut decode = || {
            let decoded = self
                .decoder
                .decode_float(packet, &mut sound, DecodeMode::Normal);
            decoded.ok() == Some(STEP)
        };
        match catch_unwind(AssertUnwindSafe(&mut decode)) {
            Ok(right) => Ok(right.then_some(sound)),
            // Nobody can end the program from afar: a packet that breaks the library is one more
            // that is damaged.
            Err(_) => {
                *self = Self::new()?;
                Ok(None)
            }
        }
    }
}

fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let bits = three
            .iter()
            .fold(0, |bits, byte| bits << 8 | usize::from(*byte));
        let bits = bits << (8 * (3 - three.len()));
        for i in 0..4 {
            let letter = LETTERS.get(bits >> (18 - 6 * i) & 63);
            let letter = letter.filter(|_| i <= three.len());
            text.push(letter.copied().map_or('=', char::from));
        }
    }
    text
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let letters = text.trim_end_matches('=').as_bytes();
    let mut bytes = Vec::with_capacity(letters.len() * 3 / 4);
    for four in letters.chunks(4) {
        let mut bits = 0;
        for letter in four {
            bits = bits << 6 | value(*letter)?;
        }
        bits <<= 6 * (4 - four.len());
        let [_, whole @ ..] = bits.to_be_bytes();
        // A letter alone is not even a byte.
        let count = four.len().checked_sub(1).filter(|count| *count > 0)?;
        bytes.extend_from_slice(whole.get(..count)?);
    }
    Some(bytes)
}

fn value(letter: u8) -> Option<u32> {
    let (first, before) = match letter {
        b'A'..=b'Z' => (b'A', 0),
        b'a'..=b'z' => (b'a', 26),
        b'0'..=b'9' => (b'0', 52),
        b'+' => (b'+', 62),
        b'/' => (b'/', 63),
        _ => return None,
    };
    Some(u32::from(letter - first) + before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_in_a_line_of_text() {
        // Those of the RFC.
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encode(bytes.as_bytes()), text);
            assert_eq!(decode(text).unwrap(), bytes.as_bytes());
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode(&encode(&all)).unwrap(), all);
        let packet = Packet::new(&[255, 254, 0]).unwrap();
        assert_eq!(serde_json::to_string(&packet).unwrap(), "\"//4A\"");
        assert_eq!(Packet::read("//4A"), Some(packet));
    }

    #[test]
    fn what_is_not_a_packet_is_not_read() {
        let heavy = encode(&[0; LARGEST + 1]);
        for text in [
            "", "====", "A", "AAAAA", "Zm9v\n", "Zm 9v", "Zm=9", "ñandú", &heavy,
        ] {
            assert_eq!(Packet::read(text), None, "{text}");
        }
    }

    #[test]
    fn a_packet_can_have_anything_inside() {
        let mut unpacker = Unpacker::new().unwrap();
        let mut seed = 7_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 16
        };
        let mut heard = 0;
        for _ in 0..20_000 {
            let size = next() as usize % 200 + 1;
            let mut bytes: Vec<u8> = (0..size).map(|_| next() as u8).collect();
            // Half of them say that they are 20 ms.
            if next() % 2 == 0 {
                bytes[0] = [0x08, 0x48, 0x78, 0xf8][next() as usize % 4];
            }
            let packet = Packet::new(&bytes).unwrap();
            if let Some(sound) = unpacker.sound(&packet).unwrap() {
                heard += 1;
                assert!(sound.iter().all(|sample| sample.abs() <= 1.0));
            }
            if next() % 5 == 0 {
                unpacker.guess().unwrap();
            }
        }
        assert!(heard > 5000, "{heard}");
    }
}
