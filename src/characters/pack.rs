//! Where each piece goes in the new sheet, so that it is as small as it can be.

/// The longest side of the new sheet.
pub const MOST: usize = 1024;
/// Between two pieces, so that none shows a line of the one next to it when it is turned.
const GAP: usize = 2;

/// How large the sheet is, and the corner of each piece in it.
#[derive(Debug, PartialEq, Eq)]
pub struct Packed {
    pub w: usize,
    pub h: usize,
    pub corners: Vec<(usize, usize)>,
}

/// Puts pieces, each with its width and its height, in rows. It tries every width, and the smallest
/// sheet wins. If all of them are even, so are their corners.
///
/// Eight pieces of the size of their cells always fit: a row has three of them at least, so there
/// are three rows at most, and each one is 320 high at most.
pub fn pack(sizes: &[(usize, usize)]) -> Option<Packed> {
    let widest = sizes.iter().map(|(w, _)| *w).max()?;
    let all = (widest..=MOST).step_by(GAP).map(|w| rows(sizes, w));
    all.filter(|packed| packed.w <= MOST && packed.h <= MOST)
        .min_by_key(|packed| packed.w * packed.h)
}

fn rows(sizes: &[(usize, usize)], most: usize) -> Packed {
    let mut order: Vec<_> = sizes.iter().enumerate().collect();
    // The tallest first: each row is as high as the one that begins it.
    order.sort_by_key(|(_, (w, h))| std::cmp::Reverse((*h, *w)));
    let mut corners = Vec::with_capacity(sizes.len());
    // Where each row begins, and how long it already is.
    let mut rows: Vec<(usize, usize)> = Vec::new();
    let (mut wide, mut high) = (0, 0);
    for (i, (w, h)) in order {
        let (x, y) = match rows.iter_mut().find(|(_, long)| long + GAP + w <= most) {
            Some((y, long)) => {
                let x = *long + GAP;
                *long = x + w;
                (x, *y)
            }
            None => {
                let y = if rows.is_empty() { 0 } else { high + GAP };
                rows.push((y, *w));
                (0, y)
            }
        };
        corners.push((i, (x, y)));
        (wide, high) = (wide.max(x + w), high.max(y + h));
    }
    corners.sort_by_key(|(i, _)| *i);
    Packed {
        w: wide,
        h: high,
        corners: corners.into_iter().map(|(_, corner)| corner).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::cells::Piece;

    fn check(sizes: &[(usize, usize)]) -> Packed {
        let packed = pack(sizes).unwrap_or_else(|| panic!("{sizes:?}"));
        assert!(packed.w <= MOST && packed.h <= MOST, "{sizes:?}");
        let areas: Vec<_> = packed.corners.iter().zip(sizes).collect();
        for (i, ((x, y), (w, h))) in areas.iter().enumerate() {
            assert!(x + w <= packed.w && y + h <= packed.h, "{sizes:?}");
            assert!(x % 2 == 0 && y % 2 == 0, "{sizes:?}");
            for ((to_x, to_y), (to_w, to_h)) in areas.iter().skip(i + 1) {
                let apart = |a: usize, long: usize, b: usize, other: usize| {
                    a + long + GAP <= b || b + other + GAP <= a
                };
                let apart = apart(*x, *w, *to_x, *to_w) || apart(*y, *h, *to_y, *to_h);
                assert!(apart, "{sizes:?}");
            }
        }
        packed
    }

    #[test]
    fn everything_fits_and_nothing_touches() {
        let cells = Piece::ALL.map(|piece| piece.cell().area);
        let largest = cells.map(|area| (area.w / 2, area.h / 2));
        let full = check(&largest);
        // In two rows it would be 1006×642.
        assert!(full.w * full.h <= 1006 * 642, "{full:?}");
        // All kinds of sizes, without chance: each test sees the same ones.
        let mut state = 1_u64;
        let mut next = |most: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            2 * (1 + usize::try_from(state >> 40).unwrap() % (most / 2))
        };
        for _ in 0..300 {
            check(&largest.map(|(w, h)| (next(w), next(h))));
            check(&largest.map(|(w, h)| (w, next(h))));
            check(&largest.map(|(w, h)| (next(w), h)));
        }
    }

    #[test]
    fn the_sheet_is_no_larger_than_it_needs() {
        let packed = check(&[(100, 200), (100, 98), (100, 100)]);
        assert_eq!((packed.w, packed.h), (100, 402));
        let packed = check(&[(100, 200), (50, 200)]);
        assert_eq!((packed.w, packed.h), (152, 200));
        assert_eq!(check(&[(6, 4)]).corners, [(0, 0)]);
        assert_eq!(pack(&[]), None);
        assert_eq!(pack(&[(MOST + 2, 2)]), None);
    }
}
