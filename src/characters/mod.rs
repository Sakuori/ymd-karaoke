//! The characters that people draw. `template` leaves what is needed to paint one, and `character`
//! turns a painted folder into what ymd shows, or tells what is wrong with it.
//!
//! A character can come from anybody, so of its folder only two files are read: `data` checks what
//! they say of it, and `picture` looks at the sheet before it opens it. With the pixels, `pieces`
//! cuts what is in each one of the `cells`, `pack` puts it together, and `body` says where it all
//! joins. Nothing else of the files goes on.

pub mod body;
pub mod cells;
pub mod data;
pub mod pack;
pub mod palette;
pub mod picture;
pub mod pieces;
pub mod pixels;

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use crate::args::Character;
use crate::characters::cells::{HEIGHT, WIDTH};
use crate::characters::pixels::Picture;
use crate::events::{Event, Failure, Fault, Kind, PROTOCOL, Speaker, Told};

const SHEET: &str = "sheet.png";
const DATA: &str = "character.json";
/// The new sheet at half its size.
const SMALL: &str = "small.png";
/// The sheet with its cells, its joints and somebody gray, to paint over it.
const GUIDE: &str = "guide.png";

/// The colors of a face to begin with, and no name yet.
const EMPTY: &[u8] = include_bytes!("../../assets/character.json");
const GUIDE_FILE: &[u8] = include_bytes!("../../assets/guide.png");

/// ymd downloads no sheet that weighs more than 1 MB. One that would has only these colors: a byte
/// for each pixel, and there are fewer than a million of them.
const HEAVIEST: usize = 1_000_000;
const COLORS: usize = 256;
/// Those of the small one. A gallery downloads many, and more of them would double what it weighs
/// and look the same.
const SMALL_COLORS: usize = 64;

/// What ymd shows of a character: the files of the folder that `character` leaves.
#[derive(Debug)]
pub struct Clean {
    pub sheet: Vec<u8>,
    pub small: Vec<u8>,
    pub data: Vec<u8>,
}

pub fn template(out: &Path, speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    ready(speaker)?;
    let sheet = picture::write(&Picture::blank(WIDTH, HEIGHT))?;
    let files = [(SHEET, &*sheet), (GUIDE, GUIDE_FILE), (DATA, EMPTY)];
    Ok(leave(out, &files)?)
}

pub fn character(args: &Character, speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    ready(speaker)?;
    let data = read(&args.drawn, DATA, data::HEAVIEST)?;
    let sheet = read(&args.drawn, SHEET, picture::HEAVIEST)?;
    let Clean { sheet, small, data } = clean(&data, sheet)?;
    let files = [(SHEET, &*sheet), (SMALL, &*small), (DATA, &*data)];
    Ok(leave(&args.out, &files)?)
}

fn ready(speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    speaker.say(&Event::Ready {
        protocol: PROTOCOL,
        ms: None,
        total: None,
    })
}

/// Everything that is done with a character, from the bytes of its two files.
pub fn clean(data: &[u8], sheet: Vec<u8>) -> Result<Clean, Told> {
    let data = data::read(data)?;
    body::check(&data.joints)?;
    let painted = picture::read(sheet)?;
    let (new, places) = pieces::cut(&painted)?;
    drop(painted);
    let mut sheet = picture::write(&new)?;
    if sheet.len() > HEAVIEST {
        sheet = few_colors(&new, COLORS)?;
    }
    let small = few_colors(&new.half(new.whole()), SMALL_COLORS)?;
    let body = body::Character::new(&data, &places);
    let data = serde_json::to_vec(&body).map_err(|error| {
        // It has nothing that is not a number or a text.
        Told::new(Kind::Internal, error.to_string())
    })?;
    Ok(Clean { sheet, small, data })
}

fn few_colors(picture: &Picture, colors: usize) -> Result<Vec<u8>, Told> {
    let reduced = palette::reduce(&picture.pixels, colors);
    picture::write_reduced(picture.w, picture.h, &reduced)
}

/// Reads a file up to a size.
fn read(folder: &Path, name: &str, most: u64) -> Result<Vec<u8>, Told> {
    let missing = |why: &str| Told::character(Fault::Missing, None, format!("{name}: {why}"));
    let lost = |error: io::Error| missing(&error.kind().to_string());
    let path = folder.join(name);
    // A pipe or a device could never end, and a link of a stranger can go anywhere, even to another
    // computer.
    if !fs::symlink_metadata(&path).map_err(lost)?.is_file() {
        return Err(missing("not a file"));
    }
    let mut body = Vec::new();
    let file = File::open(&path).map_err(lost)?;
    let read = file.take(most + 1).read_to_end(&mut body).map_err(lost)?;
    if u64::try_from(read).is_ok_and(|read| read > most) {
        let why = format!("{name} weighs too much");
        return Err(Told::character(Fault::Size, None, why));
    }
    Ok(body)
}

/// Writes the files of a folder. What somebody already has there is never written over.
fn leave(folder: &Path, files: &[(&str, &[u8])]) -> Result<(), Told> {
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
