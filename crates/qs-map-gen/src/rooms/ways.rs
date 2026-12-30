// SPDX-License-Identifier: GPL-3.0-or-later

//! Rooms a way runs through from one doorway to another and nowhere else, as corridors run
//! in id's levels: a corridor turning a corner, its corner cut at half a right angle; a round
//! stair tower climbing one or two storeys around a pillar; and a low corridor under a run of
//! round arches. Their round parts are `qs-map`'s grid curves ([`super::round`]), and the
//! arches are curves of segments on the grid too.

use qs_map::BrushError;
use qs_map::shapes::CurveSides;
use qs_units::{DBounds, DVec3};

use super::round::Round;
use super::{Built, LESSER_LIGHT, LIGHT_DROP, LIGHT_LIFT, MAIN_LIGHT, Room, TOWER_STAND};
use crate::RoomShape;
use crate::layout::{
    DOOR_OPEN, DOOR_SEGMENTS, SEGMENT_DEGREES, Side, Spiral, TOWER_SEGMENTS, TOWER_STEP, Turning,
};
use crate::mass::{Coat, Mass};
use crate::theme::Paints;

/// A corridor turning a corner: half the width of its arms, and how far its outer corner is
/// cut.
const ARM_HALF: f64 = 64.0;
const TURN_CUT: f64 = 64.0;
/// A stair tower: how thick its ring wall is, the radius of the pillar its stairs turn
/// round, and the grid its round parts' corners are on.
const RING_THICK: f64 = 32.0;
const PILLAR_RADIUS: f64 = 48.0;
const ROUND_GRID: f64 = 8.0;
/// How far round from a doorway's middle the ring's opening ends: [`DOOR_SEGMENTS`] of
/// [`SEGMENT_DEGREES`].
const OPENING_DEGREES: f64 = SEGMENT_DEGREES + SEGMENT_DEGREES;
const _: () = assert!(
    DOOR_SEGMENTS == 2,
    "the opening takes two segments each side"
);
/// How far out from a stair tower's middle its lights hang, over its stairs.
const TOWER_LIGHT_OUT: f64 = 104.0;
/// An arcade's arches: how far apart, how thick, how far the last is from each end, and the
/// segments of each half circle.
const ARCH_SPACING: f64 = 64.0;
pub(super) const ARCH_THICK: f64 = 16.0;
const ARCH_END: f64 = 64.0;
const ARCH_SEGMENTS: u32 = 6;
/// The degrees in half a turn, which an arch spans.
const HALF_TURN: f64 = 180.0;
/// How far an arch's corners are rounded to: whole units (MAP-3.3).
const ARCH_GRID: f64 = 1.0;

impl Room<'_> {
    /// The point `along` toward the side the room is turned to and `over` a quarter turn
    /// anticlockwise from that, at height `z`.
    fn turned_point(&self, along: f64, over: f64, z: f64) -> DVec3 {
        self.point_toward(self.plan.turned, along, over, z)
    }

    /// The point `along` toward `side` and `over` a quarter turn anticlockwise from that, at
    /// height `z`.
    fn point_toward(&self, side: Side, along: f64, over: f64, z: f64) -> DVec3 {
        let [fx, fy] = side.facing();
        self.at([fx * along - fy * over, fy * along + fx * over], z)
    }

    /// A corridor turning a corner, from its doorway on the side it is turned to round to
    /// the one a quarter turn anticlockwise: two arms that meet in its middle, the corner
    /// outside the turn cut at half a right angle, a lamp over the turn.
    pub(super) fn turn(&self, mass: &mut Mass, paints: &Paints) -> Result<Built, BrushError> {
        let floor = self.plan.floor;
        let top = floor + self.plan.height;
        let (reach, _) = self.turned();
        let space = Coat::space(&paints.floor, &paints.ceiling, &paints.wall);
        let (a, c) = (ARM_HALF, TURN_CUT);
        let pieces: [&[[f64; 2]]; 3] = [
            // The turn, its outer corner cut.
            &[[a, -a], [a, a], [-a, a], [-a, -a + c], [-a + c, -a]],
            // The arm toward the side it is turned to.
            &[[a, -a], [reach, -a], [reach, a], [a, a]],
            // The arm a quarter turn round.
            &[[-a, a], [a, a], [a, reach], [-a, reach]],
        ];
        for piece in pieces {
            let mut corners = Vec::new();
            for &[along, over] in piece {
                for z in [floor, top] {
                    corners.push(self.turned_point(along, over, z));
                }
            }
            mass.carve(&space.hull(&corners)?)?;
        }
        let mut built = Built::default();
        built
            .lights
            .push((self.at([0.0, 0.0], top - LIGHT_DROP), LESSER_LIGHT));
        built.lamps.push(self.at([0.0, 0.0], top));
        Ok(built)
    }

    /// Where a box stands at the top of a stair tower's stairs, inside its upper doorway, as
    /// far in as its standing place is inside its lower one; `None` for any other room.
    pub(crate) fn landing(&self) -> Option<DVec3> {
        let tower = match self.plan.shape {
            RoomShape::Tower => self.plan.tower(),
            RoomShape::Hall
            | RoomShape::Chamber
            | RoomShape::Pit
            | RoomShape::Split
            | RoomShape::Court
            | RoomShape::Cross
            | RoomShape::Vault
            | RoomShape::Atrium
            | RoomShape::Junction
            | RoomShape::Lake
            | RoomShape::Turn
            | RoomShape::Arcade
            | RoomShape::Diamond
            | RoomShape::Gallery => return None,
        };
        let [fx, fy] = self.plan.turned.facing();
        Some(self.standing(
            [fx * TOWER_STAND, fy * TOWER_STAND],
            self.plan.floor + tower.rise,
        ))
    }

    /// A round stair tower: a ring wall in its box, the box's corners left behind it, a
    /// pillar in its middle and stairs round the pillar from its lower doorway, a step to a
    /// segment of the ring, then a landing round to its upper doorway. The ring opens a
    /// doorway's height at each doorway, and below the upper one it is the floor between the
    /// landing and the doorway. Jambs close the corners off beside each doorway.
    pub(super) fn tower(&self, mass: &mut Mass, paints: &Paints) -> Result<Built, BrushError> {
        let floor = self.plan.floor;
        let top = floor + self.plan.height;
        let tower = self.plan.tower();
        let high = floor + tower.rise;
        mass.carve(&self.space(paints)?)?;
        let mut built = Built::default();
        let (half, _) = self.turned();
        let middle = self.plan.middle;
        let ring = Round {
            middle,
            radius: half,
            grid: ROUND_GRID,
        };
        let foot = tower.foot.segment();
        let upper = self.plan.turned.segment();
        // Whether `segment` is in the opening of the doorway at `door`: the segments from
        // DOOR_SEGMENTS before its middle to as many after.
        let opening = |segment: usize, door: usize| {
            segment
                .saturating_add(TOWER_SEGMENTS + DOOR_SEGMENTS)
                .saturating_sub(door)
                .checked_rem(TOWER_SEGMENTS)
                .is_some_and(|from| from < DOOR_SEGMENTS + DOOR_SEGMENTS)
        };
        for (segment, brush) in ring.ring(RING_THICK, [floor, top], &paints.wall)? {
            if !opening(segment, foot) && !opening(segment, upper) {
                built.solids.push(brush);
            }
        }
        for (segment, brush) in ring.ring(RING_THICK, [floor + DOOR_OPEN, top], &paints.wall)? {
            if opening(segment, foot) {
                built.solids.push(brush);
            }
        }
        // The wall under the upper doorway is its sill, walked over into the tower: floor on top.
        let sill = Coat {
            top: &paints.floor,
            ..Coat::all(&paints.wall)
        };
        for z in [[floor, high], [high + DOOR_OPEN, top]] {
            for (segment, mut brush) in ring.ring(RING_THICK, z, &paints.wall)? {
                if opening(segment, upper) {
                    sill.paint(&mut brush)?;
                    built.solids.push(brush);
                }
            }
        }
        // Behind the ring at each doorway: rock over the doorway, and under the upper one its floor.
        let over_foot = [floor + DOOR_OPEN, top];
        self.jambs(tower.foot, [floor, top], &[over_foot], &sill, &mut built)?;
        let upper_rock = [[floor, high], [high + DOOR_OPEN, top]];
        self.jambs(
            self.plan.turned,
            [floor, top],
            &upper_rock,
            &sill,
            &mut built,
        )?;
        let pillar = Round {
            middle,
            radius: PILLAR_RADIUS,
            grid: ROUND_GRID,
        };
        built
            .solids
            .push(pillar.solid(CurveSides::TwentyFour, [floor, top], &paints.support)?);
        if let Some(spiral) = tower.spiral(self.plan.turned) {
            self.spiral(&spiral, foot, [floor, high], paints, &mut built)?;
        }
        let at = |side: Side, z: f64| {
            let [fx, fy] = side.facing();
            self.at([fx * TOWER_LIGHT_OUT, fy * TOWER_LIGHT_OUT], z)
        };
        built
            .lights
            .push((at(tower.foot, floor + LIGHT_LIFT), MAIN_LIGHT));
        built
            .lights
            .push((at(self.plan.turned, top - LIGHT_DROP), MAIN_LIGHT));
        built.lamps.push(at(self.plan.turned, top));
        Ok(built)
    }

    /// The solids around a stair tower's doorway in `side`, painted with `coat`: one on each side of
    /// it, between the heights `z`, and one across it between each two of `across`. Together they
    /// fill what is left between the ring's opening and the box's wall. Without them a player in the
    /// doorway falls behind the ring.
    fn jambs(
        &self,
        side: Side,
        [low, high]: [f64; 2],
        across: &[[f64; 2]],
        coat: &Coat<'_>,
        built: &mut Built,
    ) -> Result<(), BrushError> {
        let (half, _) = self.turned();
        // Where the ring's outer edge ends at its opening, on the grid of its corners; along, inward
        // of it, so that the solids reach into the ring.
        let (over, along) = OPENING_DEGREES.to_radians().sin_cos();
        let over = (half * over / ROUND_GRID).round() * ROUND_GRID;
        let along = (half * along / ROUND_GRID).floor() * ROUND_GRID;
        let sides = [[-half, -over], [over, half]].map(|reach| (reach, [low, high]));
        let across = across.iter().map(|&z| ([-over, over], z));
        for ([from, to], [low, high]) in sides.into_iter().chain(across) {
            let inner = self.point_toward(side, along, from, low);
            let outer = self.point_toward(side, half, to, high);
            if let Some(bounds) = DBounds::around(&[inner, outer]) {
                built.solids.push(coat.boxed(bounds)?);
            }
        }
        Ok(())
    }

    /// The stairs of `spiral` from the doorway at segment `foot`, from the floor `low` up to
    /// `high`: a step to a segment, each solid to the floor, then the landing, a step thick.
    fn spiral(
        &self,
        spiral: &Spiral,
        foot: usize,
        [low, high]: [f64; 2],
        paints: &Paints,
        built: &mut Built,
    ) -> Result<(), BrushError> {
        let treads = Round {
            middle: self.plan.middle,
            radius: self.turned().0 - RING_THICK,
            grid: ROUND_GRID,
        };
        let width = treads.radius - PILLAR_RADIUS;
        // The segment `k` from the doorway, the way the stairs turn.
        let segment = |k: usize| {
            match spiral.way {
                Turning::Anticlockwise => foot.saturating_add(k),
                Turning::Clockwise => (TOWER_SEGMENTS + TOWER_SEGMENTS)
                    .saturating_add(foot)
                    .saturating_sub(1)
                    .saturating_sub(k),
            }
            .checked_rem(TOWER_SEGMENTS)
            .unwrap_or(0)
        };
        let first = DOOR_SEGMENTS;
        let mut top = low;
        for k in first..first.saturating_add(spiral.steps) {
            top += TOWER_STEP;
            let wanted = segment(k);
            for (n, brush) in treads.ring(width, [low, top], &paints.floor)? {
                if n == wanted {
                    built.solids.push(brush);
                }
            }
        }
        let landing: Vec<usize> = (first.saturating_add(spiral.steps)..=spiral.landing_end)
            .map(segment)
            .collect();
        for (n, brush) in treads.ring(width, [high - TOWER_STEP, high], &paints.floor)? {
            if landing.contains(&n) {
                built.solids.push(brush);
            }
        }
        Ok(())
    }

    /// A low corridor under a run of round arches, through from the side it is turned to the
    /// side across from it: each arch a half circle as wide as the corridor, its spandrels
    /// filled to the ceiling.
    pub(super) fn arcade(&self, mass: &mut Mass, paints: &Paints) -> Result<Built, BrushError> {
        let floor = self.plan.floor;
        let top = floor + self.plan.height;
        let (reach, across) = self.turned();
        mass.carve(&self.space(paints)?)?;
        let mut built = Built::default();
        let mut along = -reach + ARCH_END;
        while along <= reach - ARCH_END {
            self.arch(along, [across, across], top, paints, &mut built)?;
            along += ARCH_SPACING;
        }
        built
            .lights
            .push((self.at([0.0, 0.0], top - LIGHT_DROP), LESSER_LIGHT));
        built.lamps.push(self.at([0.0, 0.0], top));
        Ok(built)
    }

    /// An arch across the room `along` toward the side it is turned to, [`ARCH_THICK`]
    /// thick: half an ellipse `radii[0]` each way across and `radii[1]` high, its crown at
    /// `top`, each segment of it a solid from the curve up to `top`.
    pub(super) fn arch(
        &self,
        along: f64,
        [wide, high]: [f64; 2],
        top: f64,
        paints: &Paints,
        built: &mut Built,
    ) -> Result<(), BrushError> {
        let spring = top - high;
        let trim = Coat::all(&paints.support);
        let round = |v: f64| (v / ARCH_GRID).round() * ARCH_GRID;
        let step = HALF_TURN / f64::from(ARCH_SEGMENTS);
        let point = |n: u32| {
            let angle = (step * f64::from(n)).to_radians();
            [
                round(wide * angle.cos()),
                round(spring + high * angle.sin()),
            ]
        };
        for n in 0..ARCH_SEGMENTS {
            let ([o0, z0], [o1, z1]) = (point(n), point(n.saturating_add(1)));
            let mut corners = Vec::new();
            for at in [along - ARCH_THICK / 2.0, along + ARCH_THICK / 2.0] {
                for (over, z) in [(o0, z0), (o1, z1), (o1, top), (o0, top)] {
                    corners.push(self.turned_point(at, over, z));
                }
            }
            built.solids.push(trim.hull(&corners)?);
        }
        Ok(())
    }
}
