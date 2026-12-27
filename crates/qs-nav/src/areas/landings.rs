// SPDX-License-Identifier: GPL-3.0-or-later

//! The points of floors that a running jump may land on, by where they are (NAV-2.4).
//!
//! Implements NAV-2.4, with the leaps that are proposed to them.

use std::collections::HashMap;

use qs_units::DVec3;

use crate::areas::floor::Floor;
use crate::areas::{Areas, PlaceId};

/// How wide a square of the index of the places a leap may land on is.
const SQUARE: f64 = 128.0;
/// How many squares off a leap may land.
const SQUARES: i32 = 3;

/// The places a leap may land on, by the square of the level they are in.
#[derive(Clone, Debug, Default)]
pub(crate) struct Landings {
    squares: HashMap<[i32; 2], Vec<(PlaceId, DVec3)>>,
}

impl Landings {
    /// The points of each floor that a leap may land on, but those under water, where a
    /// player swims and does not land.
    pub(crate) fn of<'f>(
        areas: &Areas,
        floors: impl Iterator<Item = (PlaceId, &'f Floor)>,
    ) -> Self {
        let mut squares: HashMap<[i32; 2], Vec<(PlaceId, DVec3)>> = HashMap::new();
        for (id, floor) in floors {
            for point in floor.landings() {
                if areas.swims(point.to_f32()) {
                    continue;
                }
                let square = squares.entry(square(point)).or_default();
                square.push((id, point));
            }
        }
        Self { squares }
    }

    /// The points in the squares round `at`, each with its place.
    pub(crate) fn near(&self, at: DVec3) -> impl Iterator<Item = (PlaceId, DVec3)> {
        let [x, y] = square(at);
        let round = (-SQUARES..=SQUARES)
            .flat_map(|east| (-SQUARES..=SQUARES).map(move |north| (east, north)))
            .map(move |(east, north)| [x.saturating_add(east), y.saturating_add(north)]);
        round
            .filter_map(|near| self.squares.get(&near))
            .flatten()
            .copied()
    }
}

fn square(point: DVec3) -> [i32; 2] {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a map's coordinates are far inside i32's range"
    )]
    let square = |part: f64| (part / SQUARE).floor() as i32;
    [square(point.x()), square(point.y())]
}
