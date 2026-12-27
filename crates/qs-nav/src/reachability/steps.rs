// SPDX-License-Identifier: GPL-3.0-or-later

//! The steps, jumps and falls out over the edge of a floor (NAV-2.3).
//!
//! Implements NAV-2.3.

use qs_sim::{JUMP_SPEED, Motion, STEP_HEIGHT};
use qs_units::{DVec3, Vec3};

use crate::areas::floor::{EDGE_SETBACKS, Edge};
use crate::areas::{ABOVE_FLOOR, PlaceId};
use crate::moving::ground::Ground;
use crate::reachability::proposed::Proposed;
use crate::reachability::{JUMP_RISE, Landing, Reachability, TravelType};

/// How far out over an edge a move goes, in the order tried.
pub(crate) const EDGE_OFFSETS: [f64; 4] = [2.0, 8.0, 16.0, 24.0];
/// How much further in a jump ends when the floor that it goes to goes on there.
const LANDING_MARGIN: f64 = 8.0;
/// How far below the height it was sought at a floor is taken for the one by an edge.
const FLOOR_SEARCH_DEPTH: f32 = 60.0;
/// How far down a player may fall: the height of a map.
const MAX_FALL: f32 = 8192.0;
/// How far over a player that swims beside an entity it may still climb out on to that: what a rim
/// of the world may be over one at the surface (NAV-2.6).
const MAX_CLIMB_OUT: f32 = 64.0;
/// How far apart, in units, the heights are that the room over a jump is looked for at.
const HEADROOM_STEP: f32 = 8.0;

impl Ground<'_> {
    /// Where a player falling from `over` to a floor at `height` first swims.
    fn water_above(&self, over: Vec3, height: f32) -> Option<Vec3> {
        let mut at = over;
        while at.z() > height {
            if self.areas.swims(at) {
                return Some(at);
            }
            at = at.with_z(at.z() - STEP_HEIGHT);
        }
        None
    }

    /// Where a player on `floor` stands, `back` from the point of its edge (NAV-2.2).
    pub(crate) fn stand_point_near_edge(
        &self,
        floor: PlaceId,
        edge: &Edge,
        back: f64,
        way: DVec3,
    ) -> Option<Vec3> {
        let point = (edge.point - way * back).to_f32();
        // The floor may rise from its edge, and the opening over it may be hardly higher than a
        // player.
        let height = [STEP_HEIGHT / 2.0, 1.0]
            .iter()
            .find_map(|up| self.floor_under(point.with_z(point.z() + up), FLOOR_SEARCH_DEPTH))?;
        let start = point.with_z(height + ABOVE_FLOOR);
        (self.place_at(start) == Some(floor)).then_some(start)
    }

    /// How high a player that jumps from `at` goes at most, under the ceiling there (NAV-2.4).
    pub(crate) fn headroom(&self, at: DVec3, motion: &Motion) -> f64 {
        let peak = JUMP_SPEED * JUMP_SPEED / (2.0 * motion.gravity.max(1.0));
        let stands = at.to_f32().with_z(at.to_f32().z() + ABOVE_FLOOR);
        let heights = std::iter::successors(Some(0.0_f32), |up| Some(up + HEADROOM_STEP));
        let mut free = heights
            .take_while(|&up| up < peak)
            .take_while(|&up| self.fits(stands.with_z(stands.z() + up)));
        let last = free.by_ref().last().unwrap_or(0.0);
        let is_clear = self.fits(stands.with_z(stands.z() + peak)) && last + HEADROOM_STEP >= peak;
        f64::from(if is_clear { peak } else { last })
    }

    /// Proposes the step, the jump or the fall out over `edge` (NAV-2.3).
    pub(crate) fn propose_over_edge(&self, floor: PlaceId, edge: &Edge, found: &mut Proposed) {
        let Some(start) = EDGE_SETBACKS
            .iter()
            .find_map(|&back| self.stand_point_near_edge(floor, edge, back, edge.outward))
        else {
            return;
        };
        for out in EDGE_OFFSETS {
            let point = (edge.point + edge.outward * out).to_f32();
            // As high as it stands, up a step or up a jump: the lowest at which the player fits.
            let Some(over) = [1.0, STEP_HEIGHT, JUMP_RISE]
                .map(|up| point.with_z(point.z() + up))
                .into_iter()
                .find(|&over| self.fits(over))
            else {
                continue;
            };
            let Some(height) = self.floor_under(over, MAX_FALL) else {
                continue;
            };
            // One that falls into a liquid swims where it comes to it.
            let wet = self.water_above(over, height);
            let end = wet.unwrap_or_else(|| over.with_z(height + ABOVE_FLOOR));
            let Some(to) = self.place_at(end).filter(|&to| to != floor) else {
                continue;
            };
            // On the very edge of a ledge a player that has struck its side slips off again.
            let further = end + (edge.outward * LANDING_MARGIN).to_f32();
            let jumps = TravelType::over_edge(end.z() - start.z()) == Some(TravelType::BarrierJump);
            let goes_on = wet.is_none() && jumps && self.place_at(further) == Some(to);
            let end = if goes_on { further } else { end };
            let over = [(floor, to, start, end), (to, floor, end, start)];
            for (from, to, start, end) in over {
                if let Some(travel) = TravelType::over_edge(end.z() - start.z()) {
                    found.add(Reachability {
                        from,
                        to,
                        travel_type: travel,
                        start,
                        end,
                        takeoff: 0.0,
                        landing: Landing::Destination,
                    });
                }
                // Nobody steps back out of a liquid as onto a floor (NAV-2.6).
                if self.areas.swims(end) {
                    if self.areas.floor(floor).is_none() && start.z() - end.z() <= MAX_CLIMB_OUT {
                        found.add(Reachability {
                            from: to,
                            to: floor,
                            travel_type: TravelType::WaterJump,
                            start: end,
                            end: start,
                            takeoff: 0.0,
                            landing: Landing::Destination,
                        });
                    }
                    break;
                }
            }
        }
    }
}
