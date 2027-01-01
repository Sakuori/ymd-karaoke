//! The characters that people draw. `template` leaves what is needed to paint one, and `character`
//! turns a painted folder into what ymd shows, or tells what is wrong with it.
//!
//! What they have as any other drawing is in `drawings`. Of theirs, `data` is the face and the
//! joints, `pieces` cuts what is in each one of the `cells`, and `body` says where it all joins.

pub mod body;
pub mod cells;
pub mod data;
pub mod pieces;

use std::io::Write;
use std::path::Path;

use crate::args::Folders;
use crate::characters::cells::{HEIGHT, WIDTH};
use crate::drawings::pixels::Picture;
use crate::drawings::{Canvas, Clean, GUIDE, SHEET, SMALL, few_colors, leave, picture, ready};
use crate::events::{Failure, Kind, Speaker, Told};

const DATA: &str = "character.json";

/// The colors of a face to begin with, and no name yet.
const EMPTY: &[u8] = include_bytes!("../../assets/character.json");
/// With the joints too.
const GUIDE_FILE: &[u8] = include_bytes!("../../assets/guide.png");

pub const CANVAS: Canvas = Canvas {
    kind: Kind::Character,
    w: WIDTH,
    h: HEIGHT,
    heaviest: 4 * 1024 * 1024,
};

/// ymd downloads no sheet that weighs more than 1 MB. One that would has only these colors: a byte
/// for each pixel, and there are fewer than a million of them.
const HEAVIEST: usize = 1_000_000;
const COLORS: usize = 256;
/// Those of the small one. A gallery downloads many, and more of them would double what it weighs
/// and look the same.
const SMALL_COLORS: usize = 64;

pub fn template(out: &Path, speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    ready(speaker)?;
    let sheet = picture::write(&Picture::blank(WIDTH, HEIGHT))?;
    let files = [(SHEET, &*sheet), (GUIDE, GUIDE_FILE), (DATA, EMPTY)];
    Ok(leave(out, &files)?)
}

pub fn character(args: &Folders, speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    ready(speaker)?;
    let (data, sheet) = CANVAS.read(&args.drawn, DATA)?;
    let Clean { sheet, small, data } = clean(&data, sheet)?;
    let files = [(SHEET, &*sheet), (SMALL, &*small), (DATA, &*data)];
    Ok(leave(&args.out, &files)?)
}

/// Everything that is done with a character, from the bytes of its two files.
pub fn clean(data: &[u8], sheet: Vec<u8>) -> Result<Clean, Told> {
    let data = data::read(data)?;
    body::check(&data.joints)?;
    let painted = picture::read(&CANVAS, sheet)?;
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
