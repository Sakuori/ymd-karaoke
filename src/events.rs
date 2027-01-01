//! What the program says: one JSON object per line. `PROTOCOL.md` describes them.

use std::io::{self, Write};

use serde::{Serialize, Serializer};

use crate::devices::Device;
use crate::packets::Packet;
use crate::{characters, stages};

pub const PROTOCOL: u32 = 1;

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event<'a> {
    Ready {
        protocol: u32,
        /// How long the song is.
        #[serde(skip_serializing_if = "Option::is_none")]
        ms: Option<i64>,
        /// Parts of the work, or tones of the test.
        #[serde(skip_serializing_if = "Option::is_none")]
        total: Option<u64>,
    },
    Progress {
        done: u64,
        total: u64,
    },
    Playing {
        ms: i64,
        microphone: bool,
    },
    Position {
        ms: i64,
    },
    Voice {
        #[serde(skip_serializing_if = "Option::is_none")]
        ms: Option<i64>,
        #[serde(serialize_with = "cents")]
        note: Option<f32>,
        #[serde(serialize_with = "cent")]
        level: f32,
    },
    /// The voice, for others to hear it.
    Sound {
        ms: i64,
        opus: &'a [Packet],
    },
    Paused {
        ms: i64,
        why: Why,
    },
    Delay {
        ms: i64,
    },
    Devices {
        protocol: u32,
        microphones: &'a [Device],
        outputs: &'a [Device],
    },
    Done {
        #[serde(skip_serializing_if = "Option::is_none")]
        ended: Option<bool>,
    },
    Error(&'a Told),
}

/// Why it doesn't play any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Asked,
    Microphone,
    Permission,
    Output,
    Silence,
    /// The voice of who sings somewhere else does not come.
    Waiting,
}

/// Why it could not finish, for whoever runs the program.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Told {
    pub kind: Kind,
    /// Only for what somebody painted.
    #[serde(flatten)]
    pub flaw: Option<Flaw>,
    /// For a report, in English. Never a path nor the name of a device.
    pub detail: String,
}

impl Told {
    pub fn new(kind: Kind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            flaw: None,
            detail: detail.into(),
        }
    }

    /// Of something that somebody painted.
    pub fn drawing(kind: Kind, why: Fault, piece: Option<Part>, detail: impl Into<String>) -> Self {
        Self {
            flaw: Some(Flaw { why, piece }),
            ..Self::new(kind, detail)
        }
    }

    pub fn character(
        why: Fault,
        piece: Option<characters::cells::Piece>,
        detail: impl Into<String>,
    ) -> Self {
        Self::drawing(Kind::Character, why, piece.map(Part::Character), detail)
    }

    pub fn stage(
        why: Fault,
        piece: Option<stages::cells::Piece>,
        detail: impl Into<String>,
    ) -> Self {
        Self::drawing(Kind::Stage, why, piece.map(Part::Stage), detail)
    }

    /// What the system says of a file is in the language of the person, so only its kind goes.
    pub fn file(kind: Kind, error: &io::Error) -> Self {
        let kind = match error.kind() {
            io::ErrorKind::OutOfMemory => Kind::Memory,
            _ => kind,
        };
        Self::new(kind, error.kind().to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The tracks that `prepare` is given.
    Audio,
    /// What `prepare` left.
    Song,
    Microphone,
    /// The system does not let the microphone be used.
    Permission,
    Output,
    /// The test of the delay did not hear its tones.
    Unheard,
    /// ymd has not said anything for too long.
    Silence,
    Memory,
    Disk,
    Internal,
    /// The one that somebody painted.
    Character,
    Stage,
}

/// What is wrong with a drawing, and in which piece if it is in one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Flaw {
    pub why: Fault,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub piece: Option<Part>,
}

/// A piece of a drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Part {
    Character(characters::cells::Piece),
    Stage(stages::cells::Piece),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// One of its two files is not there or can't be read.
    Missing,
    /// It is not a PNG of those that can be read.
    Format,
    Size,
    /// There is nothing in a cell that needs something.
    Empty,
    /// What is painted gets to the border of its cell.
    Edge,
    /// What is painted does not get to a border where it has to, or something can be seen behind
    /// what has to cover it.
    Gap,
    /// Something is painted where there is no cell.
    Outside,
    Data,
    /// The name or the author.
    Text,
    /// A joint is out of its cell, or where no body has it.
    Point,
}

#[derive(Debug)]
pub enum Failure {
    Told(Told),
    /// Nobody is reading: there is no one to tell.
    Unheard,
}

impl From<Told> for Failure {
    fn from(told: Told) -> Self {
        Self::Told(told)
    }
}

/// The one who tells how it goes.
pub struct Speaker<W> {
    out: W,
}

impl<W: Write> Speaker<W> {
    pub fn new(out: W) -> Self {
        Self { out }
    }

    /// Writes an event and sends it right away.
    pub fn say(&mut self, event: &Event) -> Result<(), Failure> {
        let mut line = serde_json::to_vec(event).map_err(|_| Failure::Unheard)?;
        line.push(b'\n');
        let sent = self.out.write_all(&line).and_then(|()| self.out.flush());
        sent.map_err(|_| Failure::Unheard)
    }
}

/// Two decimals are enough, and what is not a number is nothing.
fn cent<S: Serializer>(value: &f32, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_f64((f64::from(*value) * 100.0).round() / 100.0)
}

fn cents<S: Serializer>(value: &Option<f32>, serializer: S) -> Result<S::Ok, S::Error> {
    match value {
        Some(value) => cent(value, serializer),
        None => serializer.serialize_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_the_protocol() {
        let mut out = Vec::new();
        let mut speaker = Speaker::new(&mut out);
        let device = Device {
            id: "wasapi:1".into(),
            name: "Mic".into(),
            default: true,
        };
        let told = Told::new(Kind::Song, "lost");
        let arm = characters::cells::Piece::ForeR;
        let edge = Told::character(Fault::Edge, Some(arm), "cut");
        let lamp = stages::cells::Piece::LampA;
        let gap = Told::stage(Fault::Gap, Some(lamp), "short");
        let missing = Told::character(Fault::Missing, None, "lost");
        let ready = |ms, total| Event::Ready {
            protocol: PROTOCOL,
            ms,
            total,
        };
        for event in [
            ready(Some(241_300), None),
            ready(None, Some(480)),
            ready(None, None),
            Event::Progress { done: 1, total: 8 },
            Event::Playing {
                ms: 0,
                microphone: true,
            },
            Event::Position { ms: 100 },
            Event::Voice {
                ms: Some(133),
                note: Some(57.123_4),
                level: 0.61,
            },
            Event::Voice {
                ms: None,
                note: None,
                level: 0.0,
            },
            Event::Sound {
                ms: 12_300,
                opus: &[1, 2].map(|byte| Packet::new(&[byte; 3]).unwrap()),
            },
            Event::Sound { ms: 0, opus: &[] },
            Event::Paused {
                ms: 5210,
                why: Why::Asked,
            },
            Event::Delay { ms: 137 },
            Event::Devices {
                protocol: PROTOCOL,
                microphones: &[device],
                outputs: &[],
            },
            Event::Done { ended: Some(true) },
            Event::Done { ended: None },
            Event::Error(&told),
            Event::Error(&edge),
            Event::Error(&missing),
            Event::Error(&gap),
        ] {
            speaker.say(&event).unwrap();
        }
        let said = String::from_utf8(out).unwrap();
        let lines: Vec<_> = said.lines().collect();
        assert_eq!(
            lines,
            [
                r#"{"type":"ready","protocol":1,"ms":241300}"#,
                r#"{"type":"ready","protocol":1,"total":480}"#,
                r#"{"type":"ready","protocol":1}"#,
                r#"{"type":"progress","done":1,"total":8}"#,
                r#"{"type":"playing","ms":0,"microphone":true}"#,
                r#"{"type":"position","ms":100}"#,
                r#"{"type":"voice","ms":133,"note":57.12,"level":0.61}"#,
                r#"{"type":"voice","note":null,"level":0.0}"#,
                r#"{"type":"sound","ms":12300,"opus":["AQEB","AgIC"]}"#,
                r#"{"type":"sound","ms":0,"opus":[]}"#,
                r#"{"type":"paused","ms":5210,"why":"asked"}"#,
                r#"{"type":"delay","ms":137}"#,
                r#"{"type":"devices","protocol":1,"microphones":[{"id":"wasapi:1","name":"Mic","default":true}],"outputs":[]}"#,
                r#"{"type":"done","ended":true}"#,
                r#"{"type":"done"}"#,
                r#"{"type":"error","kind":"song","detail":"lost"}"#,
                r#"{"type":"error","kind":"character","why":"edge","piece":"foreR","detail":"cut"}"#,
                r#"{"type":"error","kind":"character","why":"missing","detail":"lost"}"#,
                r#"{"type":"error","kind":"stage","why":"gap","piece":"lampA","detail":"short"}"#,
            ]
        );
    }

    #[test]
    fn notices_that_nobody_reads() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let said = Speaker::new(Closed).say(&Event::Done { ended: None });
        assert!(matches!(said, Err(Failure::Unheard)));
    }
}
