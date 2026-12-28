// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player that is at no place gets back to one (NAV-4.6).
//!
//! Implements NAV-4.6.

use qs_sim::STEP_HEIGHT;
use qs_units::Vec3;

use crate::areas::{Location, PlaceId};
use crate::moving::scene::Scene;
use crate::reachability::{Reachability, TravelType};

/// How far away a place is looked for, and then the most points that are tried in turn.
const RECOVERY_DISTANCE: f32 = 256.0;
const MAX_RECOVERY_POINTS: usize = 64;

impl Scene<'_> {
    /// A move from `at` to the nearest point of a place that a player may land on (NAV-4.6). It
    /// serves a player that is at no place, or at a place `here` that no move leads from. The
    /// nearest `failed` points are passed over, as the player has tried those.
    pub(crate) fn recovery_reachability(
        &self,
        at: Vec3,
        here: Option<PlaceId>,
        failed: usize,
    ) -> Option<Reachability> {
        let floors = self.areas.named_floors().chain(self.entities.places());
        let mut points: Vec<(PlaceId, Vec3)> = floors
            .filter(|&(place, _)| self.is_there(place))
            .flat_map(|(place, floor)| {
                let points = floor.landings();
                points.into_iter().map(move |point| (place, point.to_f32()))
            })
            .chain(self.areas.named_waters())
            .filter(|&(place, point)| {
                Some(place) != here && (point - at).length() < RECOVERY_DISTANCE
            })
            .collect();
        points.sort_by(|a, b| (a.1 - at).length().total_cmp(&(b.1 - at).length()));
        points.truncate(MAX_RECOVERY_POINTS);
        let (to, end) = *points.get(failed)?;
        let travel_type = if end.z() - at.z() > STEP_HEIGHT {
            TravelType::BarrierJump
        } else {
            TravelType::Walk
        };
        // A move needs a place to start from, and the player is at none. So the place it goes to is
        // given for both.
        let from = Location {
            place: to,
            point: at,
        };
        let to = Location {
            place: to,
            point: end,
        };
        Some(Reachability::new(travel_type, from, to))
    }
}
