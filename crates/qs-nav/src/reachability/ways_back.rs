// SPDX-License-Identifier: GPL-3.0-or-later

//! The way back to a place for a player that is at none (NAV-4.6).
//!
//! Implements NAV-4.6.

use qs_sim::STEP_HEIGHT;
use qs_units::Vec3;

use crate::areas::{Location, PlaceId};
use crate::moving::scene::Scene;
use crate::reachability::{Reachability, TravelType};

/// How far a player at no place looks for one, and the most points that it tries in turn.
const RECOVERY_DISTANCE: f32 = 256.0;
const MAX_RECOVERY_POINTS: usize = 64;

impl Scene<'_> {
    /// The move from `at`, which is at no place or at `here` that no move leads from, to the
    /// nearest point of another that a player may land on, leaving out the first `failed` of those
    /// and beginning again after the last (NAV-4.6).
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
        // The player is at no place, so the move is said to start at the place that it goes to.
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
