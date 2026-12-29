// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that may lead from one place to another (NAV-2).
//!
//! A move is proposed out over each edge of a floor, as Quake III links its areas by the edges of
//! their ground faces (`AAS_Reachability_Step_Barrier_WaterJump_WalkOffLedge`,
//! `AAS_Reachability_Jump`). A proposed move is only a guess. A prediction in the game says whether
//! a player can make it (NAV-3).
//!
//! Implements NAV-2.

pub(crate) mod cost;
pub(crate) mod leaps;
pub(crate) mod level_map;
pub(crate) mod links;
pub(crate) mod proposed;
mod rides;
pub(crate) mod steps;
mod swims;
mod ways_back;

use qs_sim::STEP_HEIGHT;
use qs_units::{Bounds, Vec3};

use crate::areas::{Location, PlaceId};

/// How high a ledge a player can jump onto. `JUMP_SPEED` under id's gravity rises 45.6, and the
/// game's frames take a little off that.
pub(crate) const JUMP_RISE: f32 = 45.0;

/// How a player makes a move (NAV-2.1). These are Quake III's `TRAVEL_*` types (`aasfile.h`) by the
/// same names, except that `Leap` is its `TRAVEL_JUMP`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TravelType {
    /// The player runs, up or down a step at most.
    Walk,
    /// The player jumps onto a ledge.
    BarrierJump,
    /// The player runs off an edge and falls.
    WalkOffLedge,
    /// The player jumps across a gap at a run.
    Leap,
    /// The player swims.
    Swim,
    /// The player climbs out of a liquid over a rim.
    WaterJump,
    /// The player stands on an entity that carries it there.
    Elevator,
}

impl TravelType {
    /// How a player gets over an edge to a floor that is `rise` higher. `None` when that is too
    /// high to jump (NAV-2.1).
    pub(crate) fn over_edge(rise: f32) -> Option<Self> {
        if rise > JUMP_RISE {
            None
        } else if rise > STEP_HEIGHT {
            Some(Self::BarrierJump)
        } else if rise < -STEP_HEIGHT {
            Some(Self::WalkOffLedge)
        } else {
            Some(Self::Walk)
        }
    }
}

/// Where a player comes to rest at the end of a move (NAV-4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    /// At the move's `end`.
    Destination,
    /// Somewhere else, because a lift or a teleporter took the player on the way.
    Elsewhere,
}

/// A move that may lead from one place to another. This is Quake III's `aas_reachability_t`
/// (`aasfile.h`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reachability {
    /// The place the move starts at.
    pub from: PlaceId,
    /// The place the move leads to.
    pub to: PlaceId,
    /// How the player makes the move.
    pub travel_type: TravelType,
    /// The player's origin at the start.
    pub start: Vec3,
    /// The player's origin at the end.
    pub end: Vec3,
    /// How far from `start` a leap leaves the ground.
    pub takeoff: f32,
    /// Where the player comes to rest.
    pub landing: Landing,
}

impl Reachability {
    /// A move by `travel_type` from one place to another, which ends at `to`. A leap needs its
    /// `takeoff` set too.
    pub(crate) const fn new(travel_type: TravelType, from: Location, to: Location) -> Self {
        Self {
            from: from.place,
            to: to.place,
            travel_type,
            start: from.point,
            end: to.point,
            takeoff: 0.0,
            landing: Landing::Destination,
        }
    }

    /// The distance from start to end, seen from above.
    #[must_use]
    pub fn across(&self) -> f32 {
        (self.end - self.start).with_z(0.0).length()
    }

    /// Whether the player's middle passes through `bounds` when it goes straight to the end
    /// (NAV-4.10). A player's box may touch `bounds` where the player starts, on a move that leads
    /// away, so the box does not count.
    pub(crate) fn passes_through(&self, bounds: Bounds) -> bool {
        if !matches!(self.travel_type, TravelType::Walk | TravelType::Swim) {
            return false;
        }
        let low = (bounds.mins() - self.start).get();
        let high = (bounds.maxs() - self.start).get();
        let way = (self.end - self.start).get();
        // The part of the way, from 0 to 1, that is between the sides of `bounds`.
        let mut part = [0.0_f32, 1.0];
        for ((low, high), way) in low.into_iter().zip(high).zip(way) {
            if way.abs() < f32::EPSILON {
                if low >= 0.0 || high <= 0.0 {
                    return false;
                }
                continue;
            }
            let [one, other] = [low / way, high / way];
            part = [part[0].max(one.min(other)), part[1].min(one.max(other))];
        }
        part[0] < part[1]
    }
}
