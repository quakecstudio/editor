// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/world.c, World_ClearWorld_AreaGrid, World_LinkEdict, World_UnlinkEdict, World_AreaEdicts, World_ClipToAllLinks

//! Where the entities of an FTE world are: a grid over the map, seen from above, in place of
//! id's area nodes (FTEBI-21.5).

use std::collections::{BTreeMap, BTreeSet};

use qc_vm::convert::float_to_int;
use qs_units::{Bounds, Vec3};

/// `gridsize`: the squares along each side.
const SQUARES: i32 = 128;
/// The least a square is wide.
const LEAST_WIDTH: f32 = 128.0;
/// `AREAGRIDPERENT`: the squares an entity is listed in. One that is in more is with the large.
const SQUARES_EACH: usize = 16;

/// The list of the grid an entity is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GridList {
    /// By its place.
    Placed,
    /// `portallist`.
    Portals,
}

/// The entities by their place.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Grid {
    /// `gridbias` and `gridscale`, along x and along y.
    sides: [Side; 2],
    /// `gridareas`: each square that has had an entity.
    squares: BTreeMap<[i32; 2], Vec<usize>>,
    /// The squares that each entity by its place is listed in.
    listed_in: BTreeMap<usize, Vec<[i32; 2]>>,
    /// `jumboarea`: the ones too large for the grid, or past its edge.
    large: Vec<usize>,
    portals: Vec<usize>,
}

/// One side of the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Side {
    start: f32,
    width: f32,
}

impl Side {
    /// The side of a map that goes from `least` to `most`.
    fn over(least: f32, most: f32) -> Self {
        let squares = LEAST_WIDTH;
        let width = (most - least) / squares;
        if width < LEAST_WIDTH {
            return Self {
                start: least - (LEAST_WIDTH - width) / 2.0 * squares,
                width: LEAST_WIDTH,
            };
        }
        Self {
            start: least,
            width,
        }
    }

    /// The squares from `least` to `most`, the last one not among them.
    fn squares(self, least: f32, most: f32) -> core::ops::Range<i32> {
        let square = |place: f32| float_to_int(((place - self.start) / self.width).floor());
        let last = SQUARES.saturating_sub(1);
        let first = square(least).clamp(0, last);
        first..square(most).clamp(first, last).saturating_add(1)
    }
}

impl Grid {
    /// `World_ClearWorld_AreaGrid`: the grid of a map of this size, with nothing in it.
    pub(crate) fn new(map: Bounds) -> Self {
        let (mins, maxs) = (map.mins(), map.maxs());
        Self {
            sides: [
                Side::over(mins.x(), maxs.x()),
                Side::over(mins.y(), maxs.y()),
            ],
            squares: BTreeMap::new(),
            listed_in: BTreeMap::new(),
            large: Vec::new(),
            portals: Vec::new(),
        }
    }

    /// `CALCAREAGRIDBOUNDS`: the squares under a box, along x and along y.
    fn under(&self, space: Bounds) -> [core::ops::Range<i32>; 2] {
        let (mins, maxs): (Vec3, Vec3) = (space.mins(), space.maxs());
        let [x, y] = self.sides;
        [x.squares(mins.x(), maxs.x()), y.squares(mins.y(), maxs.y())]
    }

    /// Lists entity `n`, whose box in the world is `space`, last.
    pub(crate) fn insert(&mut self, n: usize, space: Bounds, list: GridList) {
        if list == GridList::Portals {
            self.portals.push(n);
            return;
        }
        let [x, y] = self.under(space);
        if x.len().saturating_mul(y.len()) > SQUARES_EACH || x.end >= SQUARES || y.end >= SQUARES {
            self.large.push(n);
            return;
        }
        let squares = x.flat_map(|x| y.clone().map(move |y| [x, y]));
        let listed_in = self.listed_in.entry(n).or_default();
        for square in squares {
            self.squares.entry(square).or_default().push(n);
            listed_in.push(square);
        }
    }

    /// `World_UnlinkEdict`.
    pub(crate) fn unlink(&mut self, n: usize) {
        self.large.retain(|listed| *listed != n);
        self.portals.retain(|listed| *listed != n);
        for square in self.listed_in.remove(&n).unwrap_or_default() {
            if let Some(listed) = self.squares.get_mut(&square) {
                listed.retain(|listed| *listed != n);
            }
        }
    }

    /// The entities that may be in `space`, each once: the large, then those of each square.
    pub(crate) fn near(&self, space: Bounds) -> Vec<usize> {
        let mut met = BTreeSet::new();
        let mut near = self.large.clone();
        let [x, y] = self.under(space);
        for x in x {
            for y in y.clone() {
                let listed = self.squares.get(&[x, y]).into_iter().flatten();
                near.extend(listed.filter(|n| met.insert(**n)));
            }
        }
        near
    }

    pub(crate) fn portals(&self) -> &[usize] {
        &self.portals
    }
}

#[cfg(test)]
mod tests {
    use qs_units::{Bounds, Vec3};

    use super::{Grid, GridList};

    /// A box as wide and high as `size` with its least corner at `x`, `x`.
    fn at(x: f32, size: f32) -> Bounds {
        Bounds::new(Vec3::new(x, x, 0.0), Vec3::new(x + size, x + size, size))
    }

    // spec FTEBI-21.5: an entity is listed by where its box is; the large ones and those past the
    // edge come first in every search, and a portal is in a list of its own
    #[test]
    fn entities_are_listed_by_their_place() {
        let mut grid = Grid::new(at(0.0, 1024.0));
        grid.insert(1, at(100.0, 32.0), GridList::Placed);
        grid.insert(2, at(900.0, 32.0), GridList::Placed);
        grid.insert(3, at(900.0, 32.0), GridList::Portals);
        grid.insert(4, at(0.0, 1000.0), GridList::Placed);
        grid.insert(5, at(90_000.0, 32.0), GridList::Placed);
        assert_eq!(grid.near(at(100.0, 1.0)), [4, 5, 1]);
        assert_eq!(grid.near(at(910.0, 1.0)), [4, 5, 2]);
        assert_eq!(grid.near(at(500.0, 1.0)), [4, 5]);
        assert_eq!(grid.portals(), [3]);
        // One that is in many of the squares of a search is found once.
        grid.insert(6, at(90.0, 300.0), GridList::Placed);
        let found = grid.near(at(0.0, 1000.0));
        assert_eq!(found.iter().filter(|n| **n == 6).count(), 1);
        grid.unlink(2);
        assert_eq!(grid.portals(), [3]);
        assert_eq!(grid.near(at(100.0, 1.0)), [4, 5, 1, 6]);
        grid.unlink(4);
        grid.unlink(3);
        assert_eq!(grid.near(at(100.0, 1.0)), [5, 1, 6]);
        for n in [1, 5, 6] {
            grid.unlink(n);
        }
        assert_eq!(grid.near(at(0.0, 1000.0)), [0; 0]);
        assert_eq!(grid.portals(), [0; 0]);
    }

    // spec FTEBI-21.5: the grid of a small map goes past the map to each side as far
    #[test]
    fn a_small_maps_grid_goes_past_the_map() {
        let mut grid = Grid::new(at(0.0, 1024.0));
        // 128 squares of 128, whose middle is the map's.
        for (n, x) in [(1, -7600.0), (2, 8300.0), (3, -7700.0), (4, 8600.0)] {
            grid.insert(n, at(x, 32.0), GridList::Placed);
        }
        let far = at(500.0, 1.0);
        assert_eq!(
            grid.near(far),
            [4],
            "one past the edge is looked at from everywhere"
        );
        assert_eq!(grid.near(at(-7600.0, 1.0)), [4, 1, 3]);
        // Past one of the two edges alone.
        let beside = Bounds::new(Vec3::new(0.0, 8600.0, 0.0), Vec3::new(8.0, 8608.0, 8.0));
        grid.insert(5, beside, GridList::Placed);
        assert_eq!(grid.near(far), [4, 5]);
    }
}
