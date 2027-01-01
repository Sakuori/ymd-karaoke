//! Cuts a painted sheet: finds the piece of each cell, halves it, and puts all of them together.

use crate::characters::cells::{NOWHERE, Piece, Point};
use crate::drawings::pack::pack;
use crate::drawings::pixels::{Area, Picture};
use crate::events::{Fault, Kind, Told};

/// A piece in the new sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub piece: Piece,
    pub area: Area,
    /// Where it joins the body, from its corner.
    pub pivot: Point,
    /// It is the one of the other side, in a mirror.
    pub flip: bool,
}

/// How much a piece can move in the sheet so that it is cut at a whole pixel of both the new sheet
/// and the small one, that is a half of it.
const STEP: usize = 4;

/// The longest side of the new sheet. Eight pieces of the size of their cells always fit: a row has
/// three of them at least, so there are three rows at most, and each one is 320 high at most.
const MOST: usize = 1024;

/// The new sheet and where each one of the eight pieces is in it.
pub fn cut(sheet: &Picture) -> Result<(Picture, Vec<Place>), Told> {
    let mut found = Vec::new();
    for piece in Piece::ALL {
        let cell = piece.cell();
        match sheet.painted(cell.area) {
            Some(area) if area.touches(cell.area) => {
                let why = "a piece is cut by the border of its cell";
                return Err(Told::character(Fault::Edge, Some(piece), why));
            }
            Some(area) => found.push((piece, wider(area))),
            None if piece.twin().is_some() => {}
            None => {
                let why = "a cell has nothing painted";
                return Err(Told::character(Fault::Empty, Some(piece), why));
            }
        }
    }
    if sheet.painted(NOWHERE).is_some() {
        let why = "something is painted out of the cells";
        return Err(Told::character(Fault::Outside, None, why));
    }

    let sizes: Vec<_> = found
        .iter()
        .map(|(_, area)| (area.w / 2, area.h / 2))
        .collect();
    let packed =
        pack(&sizes, MOST).ok_or_else(|| Told::new(Kind::Internal, "the pieces do not fit"))?;
    let mut new = Picture::blank(packed.w, packed.h);
    let mut places = Vec::new();
    for ((piece, area), (x, y)) in found.into_iter().zip(packed.corners) {
        let half = sheet.half(area);
        new.put(&half, x, y);
        let joint = piece.cell().joint;
        places.push(Place {
            piece,
            area: Area::new(x, y, half.w, half.h),
            pivot: Point {
                x: (joint.x - area.x as f64) / 2.0,
                y: (joint.y - area.y as f64) / 2.0,
            },
            flip: false,
        });
    }
    for piece in Piece::ALL {
        if places.iter().any(|place| place.piece == piece) {
            continue;
        }
        let twin = places
            .iter()
            .find(|place| Some(place.piece) == piece.twin());
        let twin = twin.ok_or_else(|| Told::new(Kind::Internal, "a piece has no twin"))?;
        places.push(Place {
            piece,
            flip: true,
            ..*twin
        });
    }
    Ok((new, places))
}

/// The same area up to the nearest steps. It is still in its cell, whose sides are steps too.
fn wider(area: Area) -> Area {
    let (x, y) = (area.x / STEP * STEP, area.y / STEP * STEP);
    let w = (area.x + area.w).next_multiple_of(STEP) - x;
    let h = (area.y + area.h).next_multiple_of(STEP) - y;
    Area::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::cells::{HEIGHT, WIDTH};
    use crate::events::Part;

    /// Each piece is a box around its joint, of a color of its own and with sides that are not even.
    fn painted(but: &[Piece]) -> Picture {
        let mut sheet = Picture::blank(WIDTH, HEIGHT);
        for (i, piece) in Piece::ALL.into_iter().enumerate() {
            if !but.contains(&piece) {
                let joint = piece.cell().joint;
                let (x, y) = (joint.x as usize - 31 - i, joint.y as usize - 22);
                paint(
                    &mut sheet,
                    Area::new(x, y, 65 + 3 * i, 47 + 5 * i),
                    color(i),
                );
            }
        }
        sheet
    }

    fn color(i: usize) -> [u8; 4] {
        [30 * u8::try_from(i).unwrap(), 50, 200, 255]
    }

    fn paint(sheet: &mut Picture, area: Area, color: [u8; 4]) {
        let box_of = Picture {
            w: area.w,
            h: area.h,
            pixels: vec![color; area.w * area.h],
        };
        sheet.put(&box_of, area.x, area.y);
    }

    fn fault(sheet: &Picture) -> (Fault, Option<Part>) {
        let flaw = cut(sheet).unwrap_err().flaw.unwrap();
        (flaw.why, flaw.piece)
    }

    #[test]
    fn each_piece_stays_around_its_joint() {
        let sheet = painted(&[]);
        let (new, places) = cut(&sheet).unwrap();
        assert!(new.w <= 1024 && new.h <= 1024 && new.w % 2 == 0 && new.h % 2 == 0);
        assert_eq!(places.len(), 8);
        for (i, place) in places.iter().enumerate() {
            let Place {
                piece,
                area,
                pivot,
                flip,
            } = *place;
            assert!(!flip && area.x % 2 == 0 && area.y % 2 == 0, "{piece:?}");
            let cell = piece.cell();
            let before = sheet.painted(cell.area).unwrap();
            let after = new.painted(area).unwrap();
            // From the joint, what was at a place is now at a half of it.
            for (from, to, long, half) in [
                (
                    before.x as f64 - cell.joint.x,
                    (after.x - area.x) as f64 - pivot.x,
                    before.w,
                    after.w,
                ),
                (
                    before.y as f64 - cell.joint.y,
                    (after.y - area.y) as f64 - pivot.y,
                    before.h,
                    after.h,
                ),
            ] {
                assert!((from / 2.0 - to).abs() <= 0.5, "{piece:?}: {from} {to}");
                assert!((long / 2..=long / 2 + 1).contains(&half), "{piece:?}");
            }
            let middle = (after.y + after.h / 2) * new.w + after.x + after.w / 2;
            assert_eq!(new.pixels[middle], color(i), "{piece:?}");
        }
    }

    #[test]
    fn a_missing_side_is_seen_in_a_mirror() {
        let (new, places) = cut(&painted(&[Piece::ArmL, Piece::LegL])).unwrap();
        let place = |piece| *places.iter().find(|place| place.piece == piece).unwrap();
        assert_eq!(places.len(), 8);
        for (missing, twin) in [(Piece::ArmL, Piece::ArmR), (Piece::LegL, Piece::LegR)] {
            let (missing, twin) = (place(missing), place(twin));
            assert!(missing.flip && !twin.flip);
            assert_eq!((missing.area, missing.pivot), (twin.area, twin.pivot));
        }
        // It takes no place in the sheet.
        let (both, places) = cut(&painted(&[])).unwrap();
        assert!(places.iter().all(|place| !place.flip));
        assert!(new.w * new.h < both.w * both.h);
        // Nothing else has another side.
        for piece in Piece::ALL
            .into_iter()
            .filter(|piece| piece.twin().is_none())
        {
            assert_eq!(
                fault(&painted(&[piece])),
                (Fault::Empty, Some(Part::Character(piece)))
            );
        }
        let empty = Picture::blank(WIDTH, HEIGHT);
        assert_eq!(
            fault(&empty),
            (Fault::Empty, Some(Part::Character(Piece::Head)))
        );
    }

    #[test]
    fn what_gets_to_the_border_of_its_cell_is_cut() {
        for piece in Piece::ALL {
            let Area { x, y, w, h } = piece.cell().area;
            let one = |x, y| Area::new(x, y, 1, 1);
            for spot in [
                one(x, y + 9),
                one(x + 9, y),
                one(x + w - 1, y + 9),
                one(x + 9, y + h - 1),
            ] {
                let mut sheet = painted(&[]);
                paint(&mut sheet, spot, color(1));
                assert_eq!(fault(&sheet), (Fault::Edge, Some(Part::Character(piece))));
            }
            // A pixel less, and it is whole.
            let mut sheet = painted(&[]);
            paint(&mut sheet, Area::new(x + 1, y + 1, w - 2, h - 2), color(1));
            assert!(cut(&sheet).is_ok(), "{piece:?}");
        }
    }

    #[test]
    fn there_is_nothing_out_of_the_cells() {
        for (x, y) in [(1600, 640), (2047, 1279), (1800, 900)] {
            let mut sheet = painted(&[]);
            paint(&mut sheet, Area::new(x, y, 1, 1), color(1));
            assert_eq!(fault(&sheet), (Fault::Outside, None));
        }
    }

    #[test]
    fn the_largest_pieces_fit() {
        let mut sheet = Picture::blank(WIDTH, HEIGHT);
        for piece in Piece::ALL {
            let Area { x, y, w, h } = piece.cell().area;
            paint(&mut sheet, Area::new(x + 1, y + 1, w - 2, h - 2), color(3));
        }
        let (new, places) = cut(&sheet).unwrap();
        assert!(new.w <= 1024 && new.h <= 1024);
        assert!(places.iter().all(|place| place.area.h == 320));
    }
}
