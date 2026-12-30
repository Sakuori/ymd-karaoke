//! The sheet where a character is painted: the cell of each piece, and where it joins the body.
//! `PROTOCOL.md` has the same table.

use serde::Serialize;

pub const WIDTH: usize = 2048;
pub const HEIGHT: usize = 1280;

/// The part of the sheet that has no cell.
pub const NOWHERE: Area = Area::new(1600, 640, 448, 640);

/// `R` is the side of the microphone, at the right of who looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Piece {
    Head,
    Torso,
    ArmL,
    ForeL,
    ArmR,
    ForeR,
    LegL,
    LegR,
}

/// Some pixels of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Where a piece is painted, and the pixel of the sheet where it joins the body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub area: Area,
    pub joint: Point,
}

impl Area {
    pub const fn new(x: usize, y: usize, w: usize, h: usize) -> Self {
        Self { x, y, w, h }
    }

    /// Whether this one, that is inside the other, gets to its border.
    pub fn touches(self, around: Self) -> bool {
        self.x == around.x
            || self.y == around.y
            || self.x + self.w == around.x + around.w
            || self.y + self.h == around.y + around.h
    }

    pub fn has(self, point: Point) -> bool {
        let within = |at: f64, from: usize, long: usize| {
            let from = from as f64;
            (from..from + long as f64).contains(&at)
        };
        within(point.x, self.x, self.w) && within(point.y, self.y, self.h)
    }
}

impl Piece {
    /// As they are seen in the sheet.
    pub const ALL: [Self; 8] = [
        Self::Head,
        Self::Torso,
        Self::LegR,
        Self::LegL,
        Self::ArmR,
        Self::ArmL,
        Self::ForeR,
        Self::ForeL,
    ];

    pub const fn cell(self) -> Cell {
        let ([x, y, w, h], [across, down]) = match self {
            Self::Head => ([0, 0, 640, 640], [320, 540]),
            Self::Torso => ([640, 0, 512, 640], [256, 500]),
            Self::LegR => ([1152, 0, 448, 640], [200, 90]),
            Self::LegL => ([1600, 0, 448, 640], [248, 90]),
            Self::ArmR => ([0, 640, 400, 640], [200, 90]),
            Self::ArmL => ([400, 640, 400, 640], [200, 90]),
            Self::ForeR => ([800, 640, 400, 640], [200, 550]),
            Self::ForeL => ([1200, 640, 400, 640], [200, 90]),
        };
        Cell {
            area: Area::new(x, y, w, h),
            joint: Point {
                x: (x + across) as f64,
                y: (y + down) as f64,
            },
        }
    }

    /// The one that is seen in a mirror when this one is not painted.
    pub const fn twin(self) -> Option<Self> {
        match self {
            Self::ArmL => Some(Self::ArmR),
            Self::LegL => Some(Self::LegR),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cells_fill_the_sheet() {
        let mut seen = vec![0; WIDTH * HEIGHT];
        let cells = Piece::ALL.map(|piece| piece.cell().area);
        for area in cells.into_iter().chain([NOWHERE]) {
            for y in area.y..area.y + area.h {
                for x in area.x..area.x + area.w {
                    seen[y * WIDTH + x] += 1;
                }
            }
        }
        assert!(seen.iter().all(|times| *times == 1));
        for piece in Piece::ALL {
            let Cell { area, joint } = piece.cell();
            assert!(area.has(joint), "{piece:?}");
        }
    }

    #[test]
    fn a_twin_joins_as_in_a_mirror() {
        for piece in Piece::ALL {
            let Some(twin) = piece.twin() else { continue };
            let (one, other) = (piece.cell(), twin.cell());
            assert_eq!((one.area.w, one.area.h), (other.area.w, other.area.h));
            let from_left = one.joint.x - one.area.x as f64;
            let from_right = (other.area.x + other.area.w) as f64 - other.joint.x;
            assert_eq!(from_left, from_right, "{piece:?}");
            assert_eq!(one.joint.y - one.area.y as f64, 90.0);
        }
    }
}
