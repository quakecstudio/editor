// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that may lead from one floor to another (NAV-2), proposed out over the edges of each
//! floor, as Quake III links its areas by the edges of their ground faces
//! (`AAS_Reachability_Step_Barrier_WaterJump_WalkOffLedge`, `AAS_Reachability_Jump`). A move
//! proposed is no more than a guess: the game says whether it can be made (NAV-3).
//!
//! Implements NAV-2.

pub(crate) mod cost;
pub(crate) mod leaps;
pub(crate) mod level_map;
pub(crate) mod links;
pub(crate) mod proposed;
mod rides;
mod steps;
mod swims;
mod ways_back;

use qs_sim::STEP_HEIGHT;
use qs_units::{Bounds, Vec3};

use crate::areas::{Location, PlaceId};

/// How high a ledge a player jumps onto: what `JUMP_SPEED` under id's gravity rises, 45.6, less
/// what the game's frames take off it.
pub(crate) const JUMP_RISE: f32 = 45.0;

/// How a player makes a move (NAV-2.1). These are Quake III's `TRAVEL_*` types (`aasfile.h`) by the
/// same names, but for `Leap`, which is its `TRAVEL_JUMP`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TravelType {
    /// It runs there, up or down a step at most.
    Walk,
    /// It jumps onto a ledge.
    BarrierJump,
    /// It runs off an edge.
    WalkOffLedge,
    /// It jumps across a gap at a run.
    Leap,
    /// It swims.
    Swim,
    /// It climbs out of a liquid over a rim.
    WaterJump,
    /// It stands on an entity that takes it there.
    Elevator,
}

impl TravelType {
    /// How a player gets over an edge to a floor that is up by `rise`, `None` past a jump's reach
    /// (NAV-2.1).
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
    /// At the move's end.
    Destination,
    /// Where something took it that it met on the way, a lift or a teleporter.
    Elsewhere,
}

/// A move that may lead from one floor to another. It is Quake III's `aas_reachability_t`
/// (`aasfile.h`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reachability {
    /// The floor it starts on.
    pub from: PlaceId,
    /// The floor it goes to.
    pub to: PlaceId,
    /// How it is made.
    pub travel_type: TravelType,
    /// Where the player's origin is as it starts.
    pub start: Vec3,
    /// Where it is once the move is made.
    pub end: Vec3,
    /// How far along the way from the start a leap leaves the ground.
    pub takeoff: f32,
    /// Where the player comes to rest.
    pub landing: Landing,
}

impl Reachability {
    /// A move by `travel_type` from one place to another, where the player comes to rest at the
    /// move's end. A leap needs its `takeoff` besides.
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

    /// How far it goes across.
    #[must_use]
    pub fn across(&self) -> f32 {
        (self.end - self.start).with_z(0.0).length()
    }

    /// Whether the player's middle goes through `bounds` on the way, when it walks or swims
    /// straight to the end (NAV-4.10). Its box may touch them at a place from which it goes away
    /// from them.
    pub(crate) fn passes_through(&self, bounds: Bounds) -> bool {
        if !matches!(self.travel_type, TravelType::Walk | TravelType::Swim) {
            return false;
        }
        let low = (bounds.mins() - self.start).get();
        let high = (bounds.maxs() - self.start).get();
        let way = (self.end - self.start).get();
        // The part of the way in which it is between the sides along each axis.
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
