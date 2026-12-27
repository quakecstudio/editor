// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves through a level's liquids and out of them (NAV-2.6).
//!
//! Implements NAV-2.6.

use qs_units::Vec3;

use crate::areas::water::LOOK;
use crate::areas::{Areas, OVER, PlaceId};
use crate::moves::proposed::Proposed;
use crate::moves::{Lands, Move, Travel};

/// How far a player swims up to the surface from a place that it climbs out from.
const TO_SURFACE: f32 = 64.0;
/// How far across a rim that a player climbs out over is from the place.
const RIMS: [f32; 4] = [24.0, 40.0, 56.0, 72.0];
/// The directions in which a rim is sought.
const WAYS: u16 = 16;
/// How far over a player at the surface a rim is looked for from, the lowest at which the player
/// fits: more than a jump out of the water rises, 31, and a step.
const RIM_RISES: [f32; 3] = [20.0, 40.0, 64.0];
/// How far under a player at the surface the floor past a rim is at most.
const RIM_DROP: f32 = 24.0;

impl Areas {
    /// Proposes the moves from each place of the water: to those round it, and out over a rim
    /// (NAV-2.6).
    pub(crate) fn swim_out(&self, found: &mut Proposed) {
        for (n, &start) in self.waters().iter().enumerate() {
            let Some(from) = self.water_id(n) else {
                continue;
            };
            for (other, end) in self.water().near(start).filter(|&(other, _)| other != n) {
                let Some(to) = self.water_id(other) else {
                    continue;
                };
                if self.swims_between(start, end) {
                    found.add(Move {
                        from,
                        to,
                        travel: Travel::Swim,
                        start,
                        end,
                        edge: 0.0,
                        lands: Lands::AtEnd,
                    });
                }
            }
            if let Some(surface) = self.surface_over(start) {
                self.climb_out(from, start, surface, found);
            }
        }
    }

    /// The highest at which a player that swims straight up from `start` still swims, when the
    /// surface is near.
    fn surface_over(&self, start: Vec3) -> Option<f32> {
        let mut up = 0.0;
        while up <= TO_SURFACE {
            let next = start.with_z(start.z() + up + LOOK);
            if !self.swims(next) {
                return self.at(next).is_some().then(|| start.z() + up);
            }
            up += LOOK;
        }
        None
    }

    /// Proposes the moves out of the water from `start`, over the rims about it.
    fn climb_out(&self, from: PlaceId, start: Vec3, surface: f32, found: &mut Proposed) {
        for way in 0..WAYS {
            let turn = f32::from(way) / f32::from(WAYS) * core::f32::consts::TAU;
            let toward = Vec3::new(turn.cos(), turn.sin(), 0.0);
            for across in RIMS {
                let past = start + toward * across;
                let over = RIM_RISES
                    .map(|rise| past.with_z(surface + rise))
                    .into_iter()
                    .find(|&over| self.at(over).is_some());
                let landing = over.and_then(|over| {
                    let height = self.floor_under(over, over.z() - surface + RIM_DROP)?;
                    Some((over, height))
                });
                let Some((over, height)) = landing else {
                    continue;
                };
                let end = over.with_z(height + OVER);
                if !self.swims(end)
                    && let Some(to) = self.place_at(end)
                {
                    found.add(Move {
                        from,
                        to,
                        travel: Travel::ClimbOut,
                        start,
                        end,
                        edge: 0.0,
                        lands: Lands::AtEnd,
                    });
                    break;
                }
            }
        }
    }
}
