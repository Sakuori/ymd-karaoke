//! Cuts a painted sheet: looks at how far the paint goes in each cell, makes the piece smaller, and
//! puts all of them together.

use crate::drawings::pack::pack;
use crate::drawings::pixels::{Area, Picture};
use crate::events::{Fault, Kind, Told};
use crate::stages::cells::{NOWHERE, Piece, Reach, Side};

/// A piece gets to a border if there is paint in one of its last pixels, these ones. It is also how
/// much a piece can move in its cell so that it is cut at a whole pixel of both the new sheet and
/// the small one, that is a half of it: what gets to a border keeps it.
const STEP: usize = 4;

/// The longest side of the new sheet. With all the pieces of the size of their cells, it is half as
/// high when it is this wide.
const MOST: usize = 2048;

/// The two that are seen from side to side are as large as the scene of ymd shows them. The others
/// are seen at less than a half of their size.
const SKY: (usize, usize) = (1060, 596);
const CURTAIN: (usize, usize) = (432, 540);

/// The new sheet and where each one of the eleven pieces is in it.
pub fn cut(sheet: &Picture) -> Result<(Picture, Vec<(Piece, Area)>), Told> {
    let mut found = Vec::new();
    for piece in Piece::ALL {
        found.push((piece, kept(piece, checked(sheet, piece)?)));
    }
    if sheet.painted(NOWHERE).is_some() {
        let why = "something is painted out of the cells";
        return Err(Told::stage(Fault::Outside, None, why));
    }

    let smaller = found.into_iter().map(|(piece, area)| match piece {
        Piece::Sky => (piece, sheet.solid(area, SKY)),
        Piece::Curtain => (piece, sheet.solid(area, CURTAIN)),
        _ => (piece, sheet.half(area)),
    });
    let smaller: Vec<(Piece, Picture)> = smaller.collect();
    let sizes: Vec<_> = smaller.iter().map(|(_, one)| (one.w, one.h)).collect();
    let packed = pack(&sizes, MOST);
    let packed = packed.ok_or_else(|| Told::new(Kind::Internal, "the pieces do not fit"))?;
    let mut new = Picture::blank(packed.w, packed.h);
    let mut places = Vec::new();
    for ((piece, one), (x, y)) in smaller.into_iter().zip(packed.corners) {
        new.put(&one, x, y);
        places.push((piece, Area::new(x, y, one.w, one.h)));
    }
    Ok((new, places))
}

/// What is painted in the cell of a piece, if the paint goes as far as it has to.
fn checked(sheet: &Picture, piece: Piece) -> Result<Area, Told> {
    let wrong = |fault, why: &str| Err(Told::stage(fault, Some(piece), why));
    let cell = piece.cell();
    let Some(area) = sheet.painted(cell) else {
        return wrong(Fault::Empty, "a cell has nothing painted");
    };
    let gets_to = |side: &Side| match side {
        Side::Left => area.x < cell.x + STEP,
        Side::Top => area.y < cell.y + STEP,
        Side::Right => area.x + area.w + STEP > cell.x + cell.w,
        Side::Bottom => area.y + area.h + STEP > cell.y + cell.h,
    };
    match piece.reach() {
        Reach::Whole if !sheet.is_opaque(cell) => {
            wrong(Fault::Gap, "something of the cell is clear")
        }
        Reach::To(sides) if !sides.iter().all(gets_to) => {
            wrong(Fault::Gap, "the paint does not get to a border of the cell")
        }
        Reach::Inside if Side::ALL.iter().any(gets_to) => {
            wrong(Fault::Edge, "a piece is cut by the border of its cell")
        }
        _ => Ok(area),
    }
}

/// What goes on of a cell: what is painted, up to the nearest steps from its corner. Where the
/// place of a piece matters, its borders stay.
fn kept(piece: Piece, painted: Area) -> Area {
    let cell = piece.cell();
    let along = |from: usize, long: usize, start: usize| {
        let first = (from - start) / STEP * STEP;
        let end = (from + long - start).next_multiple_of(STEP);
        (start + first, end - first)
    };
    let (x, w) = along(painted.x, painted.w, cell.x);
    let (y, h) = along(painted.y, painted.h, cell.y);
    match piece {
        Piece::Side => cell,
        Piece::Bloom | Piece::Valance | Piece::Floor => Area::new(cell.x, y, cell.w, h),
        _ => Area::new(x, y, w, h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawings::pixels::Pixel;
    use crate::events::Part;
    use crate::stages::cells::{HEIGHT, WIDTH};

    fn color(piece: Piece) -> Pixel {
        let i = Piece::ALL.iter().position(|one| *one == piece).unwrap();
        [20 * u8::try_from(i).unwrap(), 50, 200, 255]
    }

    fn paint(sheet: &mut Picture, area: Area, color: Pixel) {
        let box_of = Picture {
            w: area.w,
            h: area.h,
            pixels: vec![color; area.w * area.h],
        };
        sheet.put(&box_of, area.x, area.y);
    }

    /// A box that gets to the borders where the piece has to, and is this far from the others.
    fn inside(piece: Piece, far: usize) -> Area {
        let Area { x, y, w, h } = piece.cell();
        let gets_to = |side| match piece.reach() {
            Reach::Whole => true,
            Reach::To(sides) => sides.contains(&side),
            Reach::Inside => false,
        };
        let [left, top, right, bottom] = Side::ALL.map(|side| if gets_to(side) { 0 } else { far });
        Area::new(x + left, y + top, w - left - right, h - top - bottom)
    }

    fn painted(but: &[Piece]) -> Picture {
        let mut sheet = Picture::blank(WIDTH, HEIGHT);
        for piece in Piece::ALL.iter().filter(|piece| !but.contains(piece)) {
            paint(&mut sheet, inside(*piece, 31), color(*piece));
        }
        sheet
    }

    /// A sheet with only this in the cell of a piece, and the others as they have to be.
    fn with(piece: Piece, area: Area) -> Picture {
        let mut sheet = painted(&[piece]);
        paint(&mut sheet, area, color(piece));
        sheet
    }

    fn fault(sheet: &Picture) -> (Fault, Option<Part>) {
        let told = cut(sheet).unwrap_err();
        assert_eq!(told.kind, Kind::Stage);
        let flaw = told.flaw.unwrap();
        (flaw.why, flaw.piece)
    }

    fn place(places: &[(Piece, Area)], piece: Piece) -> Area {
        places.iter().find(|(one, _)| *one == piece).unwrap().1
    }

    #[test]
    fn the_eleven_are_in_the_new_sheet() {
        // With sides of any size, and with all the paint that can be.
        for far in [31, 30, 29, 28, STEP] {
            let mut sheet = Picture::blank(WIDTH, HEIGHT);
            for piece in Piece::ALL {
                paint(&mut sheet, inside(piece, far), color(piece));
            }
            let (new, places) = cut(&sheet).unwrap();
            assert_eq!(places.len(), 11);
            assert!(new.w <= MOST && new.h <= MOST, "{far}");
            assert!(new.w % 2 == 0 && new.h % 2 == 0, "{far}");
            for (i, (piece, area)) in places.iter().enumerate() {
                assert_eq!(*piece, Piece::ALL[i]);
                let sides = [area.x, area.y, area.w, area.h];
                assert!(sides.iter().all(|side| side % 2 == 0), "{piece:?} {area:?}");
                let middle = (area.y + area.h / 2) * new.w + area.x + area.w / 2;
                assert_eq!(new.pixels[middle], color(*piece), "{piece:?}");
            }
            let of = |piece| place(&places, piece);
            assert_eq!((of(Piece::Sky).w, of(Piece::Sky).h), SKY);
            assert_eq!((of(Piece::Curtain).w, of(Piece::Curtain).h), CURTAIN);
        }
    }

    #[test]
    fn a_piece_keeps_the_borders_where_its_place_matters() {
        // Each one is painted as little as it can be: how wide and how high it is then.
        let spot = |x, y, w, h| Area::new(x, y, w, h);
        for (piece, paint_in, (w, h)) in [
            (Piece::Side, spot(0, 1590, 9, 10), (80, 350)),
            (Piece::Bloom, spot(160, 1389, 50, 211), (520, 106)),
            (Piece::Valance, spot(1200, 1300, 400, 41), (200, 22)),
            (Piece::Floor, spot(1600, 1541, 400, 59), (200, 30)),
            (Piece::Branch, spot(1301, 1001, 6, 9), (4, 6)),
            // The cell of this one does not begin at a multiple of four.
            (Piece::LampB, spot(2330, 458, 4, 4), (4, 2)),
            (Piece::PetalA, spot(2100, 1000, 1, 1), (2, 2)),
        ] {
            let (new, places) = cut(&with(piece, paint_in)).unwrap();
            let area = place(&places, piece);
            assert_eq!((area.w, area.h), (w, h), "{piece:?}");
            let painted = new.painted(area).unwrap();
            let from = |at: usize, cell: usize| (at - cell) / 2;
            let cell = piece.cell();
            match piece {
                // From the corner of its cell.
                Piece::Side => {
                    assert_eq!(painted.x - area.x, from(paint_in.x, cell.x));
                    assert_eq!(painted.y - area.y, from(paint_in.y, cell.y));
                }
                // From the left and the bottom.
                Piece::Bloom | Piece::Floor => {
                    assert_eq!(painted.x, area.x);
                    assert_eq!(painted.y + painted.h, area.y + area.h);
                }
                Piece::Valance => assert_eq!((painted.x, painted.y), (area.x, area.y)),
                _ => assert!(painted.x - area.x < 2 && painted.y - area.y < 2),
            }
        }
    }

    #[test]
    fn the_paint_gets_as_far_as_it_has_to() {
        for piece in Piece::ALL {
            assert_eq!(
                fault(&painted(&[piece])),
                (Fault::Empty, Some(Part::Stage(piece)))
            );
            let cell = piece.cell();
            // How far it is from one of the borders, when the others are as they have to be.
            let away = |side: Side, far: usize| {
                let Area { x, y, w, h } = inside(piece, 31);
                let (right, bottom) = (x + w, y + h);
                let (x, w) = match side {
                    Side::Left => (cell.x + far, right - cell.x - far),
                    Side::Right => (x, cell.x + cell.w - far - x),
                    Side::Top | Side::Bottom => (x, w),
                };
                let (y, h) = match side {
                    Side::Top => (cell.y + far, bottom - cell.y - far),
                    Side::Bottom => (y, cell.y + cell.h - far - y),
                    Side::Left | Side::Right => (y, h),
                };
                with(piece, Area::new(x, y, w, h))
            };
            for side in Side::ALL {
                let (near, apart) = (away(side, STEP - 1), away(side, STEP));
                let says = |why| (why, Some(Part::Stage(piece)));
                match piece.reach() {
                    Reach::Whole => assert_eq!(fault(&away(side, 1)), says(Fault::Gap)),
                    Reach::To(sides) if sides.contains(&side) => {
                        assert!(cut(&near).is_ok(), "{piece:?} {side:?}");
                        assert_eq!(fault(&apart), says(Fault::Gap), "{side:?}");
                    }
                    // It can, but it does not have to.
                    Reach::To(_) => {
                        for sheet in [near, apart, away(side, 0)] {
                            assert!(cut(&sheet).is_ok(), "{piece:?} {side:?}");
                        }
                    }
                    Reach::Inside => {
                        assert!(cut(&apart).is_ok(), "{piece:?} {side:?}");
                        assert_eq!(fault(&near), says(Fault::Edge), "{side:?}");
                        assert_eq!(fault(&away(side, 0)), says(Fault::Edge), "{side:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_is_seen_behind_the_sky_nor_the_curtain() {
        for piece in [Piece::Sky, Piece::Curtain] {
            let cell = piece.cell();
            let spot = Area::new(cell.x + 300, cell.y + 400, 1, 1);
            let mut sheet = painted(&[]);
            paint(&mut sheet, spot, [20, 50, 200, 249]);
            assert_eq!(fault(&sheet), (Fault::Gap, Some(Part::Stage(piece))));
            // So little is not seen, and it does not go on.
            paint(&mut sheet, cell, [20, 50, 200, 250]);
            let (new, places) = cut(&sheet).unwrap();
            let solid = new.half(place(&places, piece));
            assert!(
                solid
                    .pixels
                    .iter()
                    .all(|pixel| *pixel == [20, 50, 200, 255])
            );
        }
    }

    #[test]
    fn there_is_nothing_out_of_the_cells() {
        for (x, y) in [(2000, 1250), (2559, 1599), (2300, 1400)] {
            let mut sheet = painted(&[]);
            paint(&mut sheet, Area::new(x, y, 1, 1), [9, 9, 9, 255]);
            assert_eq!(fault(&sheet), (Fault::Outside, None));
        }
    }
}
