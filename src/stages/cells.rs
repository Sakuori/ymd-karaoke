//! The sheet where a stage is painted: the cell of each piece, and how far the paint goes in it.
//! `PROTOCOL.md` has the same table.

use serde::Serialize;

use crate::drawings::pixels::Area;

pub const WIDTH: usize = 2560;
pub const HEIGHT: usize = 1600;

/// The part of the sheet that has no cell.
pub const NOWHERE: Area = Area::new(2000, 1250, 560, 350);

/// The ones of a side are those of the left: at the right they are seen in a mirror.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Piece {
    Sky,
    /// A half of it: its right border is the middle of the stage.
    Curtain,
    Side,
    Valance,
    Floor,
    /// What grows when the stage blooms.
    Bloom,
    Branch,
    LampA,
    LampB,
    PetalA,
    PetalB,
}

/// How far the paint of a piece goes in its cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// It covers all of it, and nothing is seen behind.
    Whole,
    /// It gets to these borders at least, where something goes on or begins.
    To(&'static [Side]),
    /// It gets to none, so that nothing is cut.
    Inside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Top,
    Right,
    Bottom,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Left, Self::Top, Self::Right, Self::Bottom];
}

impl Piece {
    /// In the order of `stage.json`.
    pub const ALL: [Self; 11] = [
        Self::Sky,
        Self::Curtain,
        Self::Side,
        Self::Valance,
        Self::Floor,
        Self::Bloom,
        Self::Branch,
        Self::LampA,
        Self::LampB,
        Self::PetalA,
        Self::PetalB,
    ];

    pub const fn cell(self) -> Area {
        let [x, y, w, h] = match self {
            Self::Sky => [0, 0, 1600, 900],
            Self::Curtain => [1600, 0, 720, 900],
            Self::Side => [0, 900, 160, 700],
            Self::Valance => [1200, 1300, 400, 300],
            Self::Floor => [1600, 1300, 400, 300],
            Self::Bloom => [160, 900, 1040, 700],
            Self::Branch => [1200, 900, 800, 400],
            Self::LampA => [2320, 0, 240, 450],
            Self::LampB => [2320, 450, 240, 450],
            Self::PetalA => [2000, 900, 280, 350],
            Self::PetalB => [2280, 900, 280, 350],
        };
        Area::new(x, y, w, h)
    }

    pub const fn reach(self) -> Reach {
        use Side::{Bottom, Left, Right, Top};
        match self {
            Self::Sky | Self::Curtain => Reach::Whole,
            Self::Side | Self::Bloom => Reach::To(&[Left, Bottom]),
            // These two are repeated from side to side.
            Self::Valance => Reach::To(&[Left, Top, Right]),
            Self::Floor => Reach::To(&[Left, Bottom, Right]),
            Self::Branch | Self::LampA | Self::LampB | Self::PetalA | Self::PetalB => Reach::Inside,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cells_fill_the_sheet() {
        let mut seen = vec![0; WIDTH * HEIGHT];
        let cells = Piece::ALL.map(Piece::cell);
        for area in cells.into_iter().chain([NOWHERE]) {
            for y in area.y..area.y + area.h {
                for x in area.x..area.x + area.w {
                    seen[y * WIDTH + x] += 1;
                }
            }
        }
        assert!(seen.iter().all(|times| *times == 1));
    }
}
