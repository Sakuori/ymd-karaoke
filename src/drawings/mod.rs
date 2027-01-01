//! What is the same for everything that people draw, a character or a stage: a folder with a sheet
//! to paint on and a file that says who did it.
//!
//! It can come from anybody, so of the folder only two files are read: `data` checks what they say
//! of it, and `picture` looks at the sheet before it opens it. From there on there are only
//! `pixels`: `pack` puts the pieces together, and `palette` paints them with few colors. Nothing
//! else of the files goes on.

pub mod data;
pub mod pack;
pub mod palette;
pub mod picture;
pub mod pixels;

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use crate::drawings::pixels::Picture;
use crate::events::{Event, Failure, Fault, Kind, PROTOCOL, Speaker, Told};

pub const SHEET: &str = "sheet.png";
/// The new sheet at half its size.
pub const SMALL: &str = "small.png";
/// The sheet with its cells and something gray in them, to paint over it.
pub const GUIDE: &str = "guide.png";

/// The sheet of a kind of drawing.
#[derive(Debug)]
pub struct Canvas {
    /// What an error says that is wrong.
    pub kind: Kind,
    pub w: usize,
    pub h: usize,
    /// Bytes of the largest file that is read.
    pub heaviest: u64,
}

/// What ymd shows of a drawing: the files of the folder that is left.
#[derive(Debug)]
pub struct Clean {
    pub sheet: Vec<u8>,
    pub small: Vec<u8>,
    pub data: Vec<u8>,
}

pub fn ready(speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    speaker.say(&Event::Ready {
        protocol: PROTOCOL,
        ms: None,
        total: None,
    })
}

pub fn few_colors(picture: &Picture, colors: usize) -> Result<Vec<u8>, Told> {
    let reduced = palette::reduce(&picture.pixels, colors);
    picture::write_reduced(picture.w, picture.h, &reduced)
}

impl Canvas {
    fn wrong(&self, why: Fault, detail: impl Into<String>) -> Told {
        Told::drawing(self.kind, why, None, detail)
    }

    /// The two files of who painted it: what they say, and the sheet.
    pub fn read(&self, folder: &Path, data: &str) -> Result<(Vec<u8>, Vec<u8>), Told> {
        let data = self.file(folder, data, data::HEAVIEST)?;
        Ok((data, self.file(folder, SHEET, self.heaviest)?))
    }

    /// Reads a file up to a size.
    fn file(&self, folder: &Path, name: &str, most: u64) -> Result<Vec<u8>, Told> {
        let missing = |why: &str| self.wrong(Fault::Missing, format!("{name}: {why}"));
        let lost = |error: io::Error| missing(&error.kind().to_string());
        let path = folder.join(name);
        // A pipe or a device could never end, and a link of a stranger can go anywhere, even to
        // another computer.
        if !fs::symlink_metadata(&path).map_err(lost)?.is_file() {
            return Err(missing("not a file"));
        }
        let mut body = Vec::new();
        let file = File::open(&path).map_err(lost)?;
        let read = file.take(most + 1).read_to_end(&mut body).map_err(lost)?;
        if u64::try_from(read).is_ok_and(|read| read > most) {
            return Err(self.wrong(Fault::Size, format!("{name} weighs too much")));
        }
        Ok(body)
    }
}

/// Writes the files of a folder. What somebody already has there is never written over.
pub fn leave(folder: &Path, files: &[(&str, &[u8])]) -> Result<(), Told> {
    if files.iter().any(|(name, _)| folder.join(name).exists()) {
        return Err(Told::new(Kind::Disk, "one of the files is already there"));
    }
    for (name, body) in files {
        let file = File::create_new(folder.join(name));
        file.and_then(|mut file| file.write_all(body))
            .map_err(|error| Told::file(Kind::Disk, &error))?;
    }
    Ok(())
}
