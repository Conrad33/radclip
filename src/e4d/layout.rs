//! Where the parts of the game's windows go when its window is another size: each keeps to the edges the
//! game's own files say it does.

use super::bytes::{Bad, Bytes, Res, check};

/// How a part is placed along one side: its size and place as numbers, and what those are numbers of.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Side {
    at: i32,
    size: i32,
    at_mode: i32,
    size_mode: i32,
}

/// How a part is placed across and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule([Side; 2]);

/// Parts of whole: 16384 is all of it.
fn share(v: i32, of: i32) -> i32 {
    ((i64::from(v) * i64::from(of)) >> 14) as i32
}

impl Side {
    fn size(self, of: i32) -> Option<i32> {
        match self.size_mode {
            0 => Some(self.size),
            1 => Some(of - self.size),
            2 => Some(share(self.size, of)),
            _ => None,
        }
    }

    fn at(self, of: i32, size: i32) -> Option<i32> {
        let middle = (of - size) / 2;
        match self.at_mode {
            0 => Some(self.at),
            1 => Some(middle + self.at),
            2 => Some(of - size - self.at),
            3 => Some(share(self.at, of)),
            4 => Some(middle + share(self.at, of)),
            5 => Some(of - size - share(self.at, of)),
            _ => None,
        }
    }
}

/// Reads how a part is placed, from the game's file of it.
pub fn rule(data: &[u8]) -> Res<Rule> {
    let mut b = Bytes::new(data);
    check(b.u8()? == 255, "an old kind of part")?;
    let line = b.u8()? == 9;
    b.skip(2)?;
    let at = [b.i16()?, b.i16()?];
    let size = [b.u16()?, if line { b.i16()? } else { b.u16()? }];
    let size_mode = [b.i8()?, b.i8()?];
    let at_mode = [b.i8()?, b.i8()?];
    let side = |i: usize| Side { at: at[i], size: size[i], at_mode: at_mode[i], size_mode: size_mode[i] };
    if b.left() < 2 { Err(Bad("a short part")) } else { Ok(Rule([side(0), side(1)])) }
}

/// Where a part goes along a side of what it's in, once that's `is` long rather than `was`. Scripts of the
/// game can have moved it from where its rule says: then it's told from where it was.
fn along(rule: Option<Side>, (at, size): (i32, i32), was: i32, is: i32) -> (i32, i32) {
    let more = is - was;
    if more == 0 {
        return (at, size);
    }
    let sized = rule.filter(|r| r.size(was) == Some(size)).and_then(|r| r.size(is));
    let new = sized.unwrap_or(if size * 2 > was { size + more } else { size });
    let placed = rule.filter(|r| r.at(was, size) == Some(at)).and_then(|r| r.at(is, new));
    let (before, after) = (at, was - at - size);
    let place = placed.unwrap_or(match () {
        () if new != size => at,
        () if (before - after).abs() <= 1 => at + more / 2,
        () if after < before => at + more,
        () => at,
    });
    (place, new)
}

/// A part's left, top, width and height in something that was one size and is another.
pub fn moved(rule: Option<&Rule>, [x, y, w, h]: [i32; 4], was: [i32; 2], is: [i32; 2]) -> [i32; 4] {
    let side = |i: usize| rule.map(|r| r.0[i]);
    let (x, w) = along(side(0), (x, w), was[0], is[0]);
    let (y, h) = along(side(1), (y, h), was[1], is[1]);
    [x, y, w, h]
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The start of a part's file.
    pub fn file(kind: u8, at: [i16; 2], size: [u16; 2], size_mode: [u8; 2], at_mode: [u8; 2]) -> Vec<u8> {
        let mut d = vec![255, kind, 0, 0];
        d.extend(at.iter().flat_map(|v| v.to_be_bytes()));
        d.extend(size.iter().flat_map(|v| v.to_be_bytes()));
        d.extend(size_mode);
        d.extend(at_mode);
        d.extend([255, 255, 0]);
        d
    }

    #[test]
    fn parts_keep_to_their_edges() {
        let (was, is) = ([800, 500], [1000, 500]);
        let at = |size_mode, at_mode, x, w, now| {
            let r = rule(&file(0, [x, 0], [w, 100], [size_mode, 0], [at_mode, 0])).unwrap();
            moved(Some(&r), now, was, is)
        };
        assert_eq!(at(0, 0, 10, 100, [10, 0, 100, 100]), [10, 0, 100, 100]);
        assert_eq!(at(0, 1, 5, 100, [355, 0, 100, 100]), [455, 0, 100, 100]);
        assert_eq!(at(0, 2, 5, 100, [695, 0, 100, 100]), [895, 0, 100, 100]);
        assert_eq!(at(1, 0, 0, 250, [0, 0, 550, 100]), [0, 0, 750, 100]);
        assert_eq!(at(2, 3, 4096, 8192, [200, 0, 400, 100]), [250, 0, 500, 100]);
        assert_eq!(at(0, 5, 1638, 100, [621, 0, 100, 100]), [801, 0, 100, 100]);
        // moved by a script since: by the edge it's near, or both
        assert_eq!(at(0, 0, 10, 100, [690, 0, 100, 100]), [890, 0, 100, 100]);
        assert_eq!(at(0, 0, 10, 100, [350, 0, 100, 100]), [450, 0, 100, 100]);
        assert_eq!(at(0, 0, 10, 100, [2, 0, 548, 100]), [2, 0, 748, 100]);
        assert_eq!(moved(None, [600, 300, 200, 200], was, [1000, 700]), [800, 500, 200, 200]);
    }

    #[test]
    fn nonsense_has_no_rule() {
        let d = file(9, [-1, -2], [3, 0xffff], [0, 1], [0, 2]);
        assert_eq!(rule(&d).unwrap().0[1], Side { at: -2, size: -1, at_mode: 2, size_mode: 1 });
        assert!((0..18).all(|n| rule(&d[..n]).is_err()));
        assert!(rule(&[1; 30]).is_err());
        let odd = rule(&file(0, [0, 0], [5, 5], [7, 9], [8, 6])).unwrap();
        assert_eq!(moved(Some(&odd), [0, 0, 5, 5], [10, 10], [20, 20]), [0, 0, 5, 5]);
    }
}
