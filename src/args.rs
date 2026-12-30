//! The command line. Paths are kept as the system gives them, so any name works.

use std::ffi::OsString;
use std::ops::RangeInclusive;
use std::path::PathBuf;

use crate::events::PROTOCOL;

#[derive(Debug, PartialEq)]
pub enum Args {
    Prepare(Prepare),
    Sing(Sing),
    Listen(Microphone),
    Delay(Delay),
    Devices,
    /// The folder for what is needed to paint a character.
    Template(PathBuf),
    Character(Character),
}

#[derive(Debug, PartialEq)]
pub struct Prepare {
    pub voice: PathBuf,
    pub instrumental: PathBuf,
    /// The folder for what it leaves.
    pub out: PathBuf,
}

#[derive(Debug, PartialEq)]
pub struct Sing {
    /// The folder that `prepare` left.
    pub song: PathBuf,
    pub microphone: Microphone,
    pub output: Output,
    /// How loud the music and the original voice are, from 0 to 1.
    pub music: f32,
    pub voice: f32,
    /// How late the voice comes with these devices, in milliseconds.
    pub delay: i64,
}

#[derive(Debug, PartialEq)]
pub struct Delay {
    pub microphone: Microphone,
    pub output: Output,
    pub volume: f32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Character {
    /// The folder where somebody painted it.
    pub drawn: PathBuf,
    /// The folder for what it leaves.
    pub out: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Microphone {
    /// The one that the system uses.
    Default,
    Id(String),
    /// A file that pretends to be one, to test without devices.
    File(PathBuf),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Output {
    Default,
    Id(String),
    /// It does not sound, and has a clock of its own.
    Silent,
}

/// How late a voice can come.
pub const DELAYS: RangeInclusive<i64> = -500..=1000;

/// The values that were given.
#[derive(Default)]
struct Given {
    values: Vec<(String, OsString)>,
}

impl Given {
    fn take(&mut self, name: &str) -> Option<OsString> {
        let place = self.values.iter().position(|(given, _)| given == name)?;
        Some(self.values.swap_remove(place).1)
    }

    fn path(&mut self, name: &str) -> Result<PathBuf, String> {
        let value = self.take(name).ok_or(format!("{name} is missing"))?;
        Ok(PathBuf::from(value))
    }

    fn text(&mut self, name: &str) -> Result<Option<String>, String> {
        let text = self.take(name).map(OsString::into_string).transpose();
        text.map_err(|_| format!("{name} is not text"))
    }

    fn number<T: std::str::FromStr>(&mut self, name: &str, or: T) -> Result<T, String> {
        match self.text(name)? {
            Some(text) => text.parse().map_err(|_| format!("{name} is not a number")),
            None => Ok(or),
        }
    }

    fn volume(&mut self, name: &str, or: f32) -> Result<f32, String> {
        let volume = self.number(name, or)?;
        if !(0.0..=1.0).contains(&volume) {
            return Err(format!("{name} goes from 0 to 1"));
        }
        Ok(volume)
    }

    fn microphone(&mut self) -> Result<Microphone, String> {
        if let Some(file) = self.take("--microphone-file") {
            return Ok(Microphone::File(file.into()));
        }
        let id = self.text("--microphone")?;
        Ok(id.map_or(Microphone::Default, Microphone::Id))
    }

    fn output(&mut self) -> Result<Output, String> {
        Ok(match self.text("--output")? {
            None => Output::Default,
            Some(id) if id == "silent" => Output::Silent,
            Some(id) => Output::Id(id),
        })
    }
}

/// Reads the arguments that follow the name of the program. What it says of a wrong one never
/// repeats it, since it could be a path.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
    let mut args = args.into_iter();
    let word = args.next().ok_or("there is nothing to do")?;
    let mut given = Given::default();
    while let Some(name) = args.next() {
        let name = name.into_string().map_err(|_| "an argument is not text")?;
        let value = args.next().ok_or("an argument has no value")?;
        given.values.push((name, value));
    }
    let protocol = given.take("--protocol");
    if protocol.is_none_or(|p| p != PROTOCOL.to_string().as_str()) {
        return Err(format!("this version speaks --protocol {PROTOCOL}"));
    }
    let args = match word.to_str() {
        Some("prepare") => Args::Prepare(Prepare {
            voice: given.path("--voice")?,
            instrumental: given.path("--instrumental")?,
            out: given.path("--out")?,
        }),
        Some("sing") => {
            let sing = Sing {
                song: given.path("--song")?,
                microphone: given.microphone()?,
                output: given.output()?,
                music: given.volume("--music", 0.8)?,
                voice: given.volume("--voice", 0.0)?,
                delay: given.number("--delay", 0)?,
            };
            if !DELAYS.contains(&sing.delay) {
                return Err("--delay is out of range".into());
            }
            Args::Sing(sing)
        }
        Some("listen") => Args::Listen(given.microphone()?),
        Some("delay") => Args::Delay(Delay {
            microphone: given.microphone()?,
            output: given.output()?,
            volume: given.volume("--volume", 0.5)?,
        }),
        Some("devices") => Args::Devices,
        Some("template") => Args::Template(given.path("--out")?),
        Some("character") => Args::Character(Character {
            drawn: given.path("--in")?,
            out: given.path("--out")?,
        }),
        _ => return Err("the first word is not known".into()),
    };
    if !given.values.is_empty() {
        return Err("there is an unknown argument".into());
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Args, String> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn reads_what_ymd_sends() {
        assert_eq!(
            read("prepare --protocol 1 --voice v --instrumental i --out o").unwrap(),
            Args::Prepare(Prepare {
                voice: "v".into(),
                instrumental: "i".into(),
                out: "o".into(),
            })
        );
        assert_eq!(
            read("sing --protocol 1 --song s").unwrap(),
            Args::Sing(Sing {
                song: "s".into(),
                microphone: Microphone::Default,
                output: Output::Default,
                music: 0.8,
                voice: 0.0,
                delay: 0,
            })
        );
        assert_eq!(
            read(
                "sing --song s --microphone wasapi:{1} --output alsa:pipewire --music 1 \
                 --voice 0.25 --delay -20 --protocol 1"
            )
            .unwrap(),
            Args::Sing(Sing {
                song: "s".into(),
                microphone: Microphone::Id("wasapi:{1}".into()),
                output: Output::Id("alsa:pipewire".into()),
                music: 1.0,
                voice: 0.25,
                delay: -20,
            })
        );
        assert_eq!(
            read("listen --protocol 1 --microphone-file f").unwrap(),
            Args::Listen(Microphone::File("f".into()))
        );
        assert_eq!(
            read("delay --protocol 1 --output silent").unwrap(),
            Args::Delay(Delay {
                microphone: Microphone::Default,
                output: Output::Silent,
                volume: 0.5,
            })
        );
        assert_eq!(read("devices --protocol 1").unwrap(), Args::Devices);
        assert_eq!(
            read("template --protocol 1 --out o").unwrap(),
            Args::Template("o".into())
        );
        assert_eq!(
            read("character --protocol 1 --in i --out o").unwrap(),
            Args::Character(Character {
                drawn: "i".into(),
                out: "o".into(),
            })
        );
    }

    #[test]
    fn says_what_is_wrong() {
        for (line, why) in [
            ("", "nothing to do"),
            ("devices", "--protocol 1"),
            ("devices --protocol 2", "--protocol 1"),
            ("/private/a --protocol 1", "first word"),
            ("sing --protocol 1", "--song is missing"),
            ("sing --protocol 1 --song", "has no value"),
            (
                "sing --protocol 1 --song s --music /private/a",
                "not a number",
            ),
            ("sing --protocol 1 --song s --music 1.1", "from 0 to 1"),
            ("sing --protocol 1 --song s --voice NaN", "from 0 to 1"),
            ("sing --protocol 1 --song s --delay 1001", "out of range"),
            ("sing --protocol 1 --song s --private x", "unknown argument"),
            ("sing --protocol 1 --song s --song t", "unknown argument"),
            (
                "prepare --protocol 1 --voice v --out o",
                "--instrumental is",
            ),
            ("listen --protocol 1 --output silent", "unknown argument"),
            ("template --protocol 1", "--out is missing"),
            ("template --protocol 1 --in i --out o", "unknown argument"),
            ("character --protocol 1 --out o", "--in is missing"),
        ] {
            let error = read(line).unwrap_err();
            assert!(error.contains(why), "{line}: {error}");
            assert!(!error.contains("private"), "{line}: {error}");
        }
    }
}
