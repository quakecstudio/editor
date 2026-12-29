// SPDX-License-Identifier: GPL-3.0-or-later

//! What each move costs in the search for a route (NAV-4.21).
//!
//! Implements the times of NAV-4.21 and NAV-5.5.

use crate::reachability::{Landing, Reachability, TravelType};

/// The speed that turns the length of a move into a time.
pub(crate) const RUN_SPEED: f32 = 320.0;
/// What a walk or a stroke costs besides the time to run its length, in milliseconds.
const STEP_COST: u32 = 20;
/// The same for a walk off a ledge, Quake III's `rs_startwalkoffledge`.
const LEDGE_COST: u32 = 700;
/// The same for a jump up a step, Quake III's `rs_barrierjump`.
const BARRIER_JUMP_COST: u32 = 1000;
/// The same for a jump out of water.
const WATER_JUMP_COST: u32 = 300;
/// The same for a leap, Quake III's `rs_startjump`. A leap may fail, and a player walks round for as
/// long.
const LEAP_COST: u32 = 3000;
/// What a ride costs besides, and a move on to an entity that has to come first.
pub(crate) const RIDE_COST: u32 = 3000;
/// Milliseconds in a second.
const MILLIS: f32 = 1000.0;

impl Reachability {
    /// The time the move takes, in milliseconds, with more added by its kind (NAV-4.21).
    pub(crate) fn travel_cost(&self) -> u32 {
        let runs = running(self.across());
        let taken = match self.landing {
            Landing::Destination => 0,
            Landing::Elsewhere => RIDE_COST,
        };
        runs.saturating_add(taken)
            .saturating_add(match self.travel_type {
                TravelType::Walk | TravelType::Swim => STEP_COST,
                TravelType::WalkOffLedge => LEDGE_COST,
                TravelType::BarrierJump => BARRIER_JUMP_COST,
                TravelType::WaterJump => WATER_JUMP_COST,
                TravelType::Leap => LEAP_COST,
                TravelType::Elevator => RIDE_COST,
            })
    }
}

/// How long a player takes to run `length` units, in milliseconds.
pub(crate) fn running(length: f32) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a length is not below 0, and a map's is far inside u32's range"
    )]
    let taken = (length / RUN_SPEED * MILLIS) as u32;
    taken
}
