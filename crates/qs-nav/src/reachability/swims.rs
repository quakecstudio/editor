// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves through a level's liquids and out of them (NAV-2.6).
//!
//! Implements NAV-2.6.

use qs_units::Vec3;

use crate::areas::water::LIQUID_SAMPLE_STEP;
use crate::areas::{ABOVE_FLOOR, Areas, PlaceId};
use crate::reachability::proposed::Proposed;
use crate::reachability::{Landing, Reachability, TravelType};

/// How far a player swims up to the surface from a place that it climbs out from.
const SURFACE_DISTANCE: f32 = 64.0;
/// How far across a rim that a player climbs out over is from the place.
const RIM_DISTANCES: [f32; 4] = [24.0, 40.0, 56.0, 72.0];
/// The directions in which a rim is sought.
const RIM_DIRECTIONS: u16 = 16;
/// How far over a player at the surface a rim is looked for from, the lowest at which the player
/// fits: more than a jump out of the water rises, 31, and a step.
const RIM_HEIGHTS: [f32; 3] = [20.0, 40.0, 64.0];
/// How far under a player at the surface the floor past a rim is at most.
const MAX_RIM_DROP: f32 = 24.0;

impl Areas {
    /// Proposes the moves from each place of the water: to those round it, and out over a rim
    /// (NAV-2.6).
    pub(crate) fn propose_swims(&self, found: &mut Proposed) {
        for (n, &start) in self.waters().iter().enumerate() {
            let Some(from) = self.water_id(n) else {
                continue;
            };
            for (other, end) in self.water().near(start).filter(|&(other, _)| other != n) {
                let Some(to) = self.water_id(other) else {
                    continue;
                };
                if self.swims_between(start, end) {
                    found.add(Reachability {
                        from,
                        to,
                        travel_type: TravelType::Swim,
                        start,
                        end,
                        takeoff: 0.0,
                        landing: Landing::Destination,
                    });
                }
            }
            if let Some(surface) = self.surface_over(start) {
                self.propose_water_jumps(from, start, surface, found);
            }
        }
    }

    /// The highest at which a player that swims straight up from `start` still swims, when the
    /// surface is near.
    fn surface_over(&self, start: Vec3) -> Option<f32> {
        let mut up = 0.0;
        while up <= SURFACE_DISTANCE {
            let next = start.with_z(start.z() + up + LIQUID_SAMPLE_STEP);
            if !self.swims(next) {
                return self.at(next).is_some().then(|| start.z() + up);
            }
            up += LIQUID_SAMPLE_STEP;
        }
        None
    }

    /// Proposes the moves out of the water from `start`, over the rims about it.
    fn propose_water_jumps(&self, from: PlaceId, start: Vec3, surface: f32, found: &mut Proposed) {
        for way in 0..RIM_DIRECTIONS {
            let turn = f32::from(way) / f32::from(RIM_DIRECTIONS) * core::f32::consts::TAU;
            let toward = Vec3::new(turn.cos(), turn.sin(), 0.0);
            for across in RIM_DISTANCES {
                let past = start + toward * across;
                let over = RIM_HEIGHTS
                    .map(|rise| past.with_z(surface + rise))
                    .into_iter()
                    .find(|&over| self.at(over).is_some());
                let landing = over.and_then(|over| {
                    let height = self.floor_under(over, over.z() - surface + MAX_RIM_DROP)?;
                    Some((over, height))
                });
                let Some((over, height)) = landing else {
                    continue;
                };
                let end = over.with_z(height + ABOVE_FLOOR);
                if !self.swims(end)
                    && let Some(to) = self.place_at(end)
                {
                    found.add(Reachability {
                        from,
                        to,
                        travel_type: TravelType::WaterJump,
                        start,
                        end,
                        takeoff: 0.0,
                        landing: Landing::Destination,
                    });
                    break;
                }
            }
        }
    }
}
