//! The stages that people draw. `stage_template` leaves what is needed to paint one, and `stage`
//! turns a painted folder into what ymd shows, or tells what is wrong with it.
//!
//! What they have as any other drawing is in `drawings`. Of theirs, `data` is what the two
//! `stage.json` say, and `pieces` cuts what is in each one of the `cells`.

pub mod cells;
pub mod data;
pub mod pieces;

use std::io::Write;
use std::path::Path;

use crate::args::Folders;
use crate::drawings::pixels::Picture;
use crate::drawings::{Canvas, Clean, GUIDE, SHEET, SMALL, few_colors, leave, picture, ready};
use crate::events::{Failure, Fault, Kind, Speaker, Told};
use crate::stages::cells::{HEIGHT, WIDTH};

const DATA: &str = "stage.json";

/// It has no name yet.
const EMPTY: &[u8] = include_bytes!("../../assets/stage.json");
const GUIDE_FILE: &[u8] = include_bytes!("../../assets/stage-guide.png");

pub const CANVAS: Canvas = Canvas {
    kind: Kind::Stage,
    w: WIDTH,
    h: HEIGHT,
    heaviest: 8 * 1024 * 1024,
};

/// A picture that is left: how many colors it has, and what it weighs, at most. ymd downloads none
/// that weighs more.
#[derive(Debug, Clone, Copy)]
struct Light {
    colors: usize,
    heaviest: usize,
}

/// With all of its colors the sky alone would weigh almost that, and it would look the same.
const NEW: Light = Light {
    colors: 256,
    heaviest: 1_000_000,
};
/// A gallery downloads many of the small ones.
const NEW_SMALL: Light = Light {
    colors: 128,
    heaviest: 100_000,
};

pub fn stage_template(out: &Path, speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    ready(speaker)?;
    let sheet = picture::write(&Picture::blank(WIDTH, HEIGHT))?;
    let files = [(SHEET, &*sheet), (GUIDE, GUIDE_FILE), (DATA, EMPTY)];
    Ok(leave(out, &files)?)
}

pub fn stage(args: &Folders, speaker: &mut Speaker<impl Write>) -> Result<(), Failure> {
    ready(speaker)?;
    let (data, sheet) = CANVAS.read(&args.drawn, DATA)?;
    let Clean { sheet, small, data } = clean(&data, sheet)?;
    let files = [(SHEET, &*sheet), (SMALL, &*small), (DATA, &*data)];
    Ok(leave(&args.out, &files)?)
}

/// Everything that is done with a stage, from the bytes of its two files.
pub fn clean(data: &[u8], sheet: Vec<u8>) -> Result<Clean, Told> {
    let data = data::read(data)?;
    let painted = picture::read(&CANVAS, sheet)?;
    let (new, places) = pieces::cut(&painted)?;
    drop(painted);
    Ok(Clean {
        sheet: light(&new, NEW)?,
        small: light(&new.half(new.whole()), NEW_SMALL)?,
        data: data::write(&data, &places)?,
    })
}

/// With as many colors as its weight lets it have. Those that were tried keep all of them: a half of
/// the heaviest a sheet can be, and three quarters of a small one. Even noise fits with fewer.
fn light(picture: &Picture, most: Light) -> Result<Vec<u8>, Told> {
    let fewer = std::iter::successors(Some(most.colors), |colors| Some(colors / 2));
    for colors in fewer.take_while(|colors| *colors > 1) {
        let file = few_colors(picture, colors)?;
        if file.len() <= most.heaviest {
            return Ok(file);
        }
    }
    Err(Told::stage(Fault::Size, None, "it has too much in it"))
}
