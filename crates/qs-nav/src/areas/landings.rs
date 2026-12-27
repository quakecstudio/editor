// SPDX-License-Identifier: GPL-3.0-or-later

//! The points of floors that a running jump may land on, by where they are (NAV-2.4).
//!
//! Implements NAV-2.4, with the leaps that are proposed to them.

use std::collections::HashMap;

use qs_units::DVec3;

use crate::areas::floor::Floor;
use crate::areas::{Areas, PlaceId};

/// The side of a [`GridCell`], in units.
const CELL_SIZE: f64 = 128.0;
/// How many cells off a leap may land.
const CELL_RADIUS: i32 = 3;

/// A square of the level seen from above.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GridCell {
    x: i32,
    y: i32,
}

impl GridCell {
    /// The one that `point` is in.
    fn at(point: DVec3) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a map's coordinates are far inside i32's range"
        )]
        let cell = |part: f64| (part / CELL_SIZE).floor() as i32;
        Self {
            x: cell(point.x()),
            y: cell(point.y()),
        }
    }

    /// Those that a leap from this one may land in, this one too.
    fn around(self) -> impl Iterator<Item = Self> {
        let offsets = -CELL_RADIUS..=CELL_RADIUS;
        offsets.flat_map(move |x| {
            (-CELL_RADIUS..=CELL_RADIUS).map(move |y| Self {
                x: self.x.saturating_add(x),
                y: self.y.saturating_add(y),
            })
        })
    }
}

/// A point of a floor that a leap may land on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LandingPoint {
    pub(crate) place: PlaceId,
    pub(crate) position: DVec3,
}

/// The points that a leap may land on, by the cell of the level that each is in, so that a leap
/// looks only at those near it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Landings {
    cells: HashMap<GridCell, Vec<LandingPoint>>,
}

impl Landings {
    /// The points of each floor that a leap may land on, but those under water, where a
    /// player swims and does not land.
    pub(crate) fn of<'f>(
        areas: &Areas,
        floors: impl Iterator<Item = (PlaceId, &'f Floor)>,
    ) -> Self {
        let mut cells: HashMap<GridCell, Vec<LandingPoint>> = HashMap::new();
        for (place, floor) in floors {
            for position in floor.landings() {
                if areas.swims(position.to_f32()) {
                    continue;
                }
                let cell = cells.entry(GridCell::at(position)).or_default();
                cell.push(LandingPoint { place, position });
            }
        }
        Self { cells }
    }

    /// The points that a leap from `start` may land on, those of the cells around it.
    pub(crate) fn near(&self, start: DVec3) -> impl Iterator<Item = LandingPoint> {
        GridCell::at(start)
            .around()
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .copied()
    }
}
