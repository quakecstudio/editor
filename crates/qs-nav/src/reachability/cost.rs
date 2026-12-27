// SPDX-License-Identifier: GPL-3.0-or-later

//! What a move is taken to cost a player that plans a route (NAV-4.2).
//!
//! Implements the times of NAV-4.2 and NAV-5.5.

use crate::reachability::{Landing, Reachability, TravelType};

/// The speed a move's length is turned into a time by.
pub(crate) const RUN_SPEED: f32 = 320.0;
/// What a move is taken to cost, in milliseconds besides its length, by how likely it is to fail.
const STEP_COST: u32 = 20;
const JUMP_COST: u32 = 300;
const LEAP_COST: u32 = 900;
/// The same for a ride, and for an entity that is to come first.
pub(crate) const RIDE_COST: u32 = 3000;
/// Milliseconds in a second.
const MILLIS: f32 = 1000.0;

impl Reachability {
    /// How long it is taken to take, in milliseconds, with what it may cost to fail (NAV-4.2).
    pub(crate) fn travel_cost(&self) -> u32 {
        let runs = running(self.across());
        let taken = match self.landing {
            Landing::Destination => 0,
            Landing::Elsewhere => RIDE_COST,
        };
        runs.saturating_add(taken)
            .saturating_add(match self.travel_type {
                TravelType::Walk | TravelType::WalkOffLedge | TravelType::Swim => STEP_COST,
                TravelType::BarrierJump | TravelType::WaterJump => JUMP_COST,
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
