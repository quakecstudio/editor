// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts a room is dressed with on top of its shape, as OBLIGE's shape grammars build
//! rooms from parts the size of furniture rather than of a house (the ObAddon wiki,
//! "Prefabs" and "Shape Grammars"): a grow rule widens a room's footprint with a bay out of a
//! wall that has no doorway; a sprout rule stands a brazier in each bay; decorate rules run a
//! cornice under the ceiling, a skirting along the floor and columns out from the corners.
//! Which parts a room may take is its shape's; which it takes is the theme's and the seed's;
//! and no room takes more brushes than [`ROOM_BUDGET`].

use qs_map::BrushError;
use qs_units::{DBounds, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use qs_map::shapes::CurveSides;

use super::round::Round;
use super::ways::ARCH_THICK;
use super::{Block, Built, Room, SPOT_INSET};
use crate::RoomShape;
use crate::layout::{HALF_CELL, Heading, Side, WallDoor};
use crate::mass::{Coat, Mass};
use crate::passage::{HALF_WIDTH as PASSAGE_HALF_WIDTH, HEIGHT as PASSAGE_HEIGHT};
use crate::theme::{LAMP_SIZE, Paints};

/// The most brushes a room's parts add.
const ROOM_BUDGET: usize = 48;
/// A bay: how far it reaches out of its wall, half its width at most, and its height.
const BAY_DEPTH: f64 = 80.0;
const BAY_HALF: f64 = 96.0;
/// How far a bay keeps from its wall's pilasters, which stand at the middle of each half of
/// the wall: half a pilaster.
const BAY_MARGIN: f64 = 16.0;
const BAY_HEIGHT: f64 = 128.0;
/// The rock a bay leaves in its room's block beyond it.
const BAY_ROCK: f64 = 32.0;
/// The most bays a room grows.
const MOST_BAYS: usize = 2;
/// A brazier: half its foot, its height, and how bright its flame.
const BRAZIER_HALF: f64 = 12.0;
const BRAZIER_HEIGHT: f64 = 40.0;
const BRAZIER_LIGHT: f64 = 150.0;
/// A cornice's depth out of its wall and height; a skirting's.
const CORNICE_DEPTH: f64 = 8.0;
const CORNICE_HEIGHT: f64 = 16.0;
const SKIRTING_DEPTH: f64 = 8.0;
const SKIRTING_HEIGHT: f64 = 8.0;
/// A column's half-width and how far in from the walls it stands.
const COLUMN_HALF: f64 = 16.0;
const COLUMN_INSET: f64 = 96.0;
/// How thick a lamp's panel on a ceiling is.
const PANEL_THICK: f64 = 4.0;
/// A doorway's frame: how far it stands out of its wall and how wide its jambs and lintel are.
const FRAME_DEPTH: f64 = 8.0;
const FRAME_WIDTH: f64 = 16.0;
/// How near to a column a place to stand is given up.
const COLUMN_CLEAR: f64 = 64.0;
/// The grid a round column's corners are on: whole units (MAP-3.3).
const COLUMN_GRID: f64 = 1.0;
/// How far toward the room's middle from halfway to each end its arches stand, clear of the
/// beams there.
const ARCH_IN: f64 = 32.0;

/// A part a room is dressed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoomPart {
    /// A bay 80 deep out of each of up to two walls with no doorway; needs a wall of at least
    /// 112. A hall, pit, court, vault, atrium or gallery.
    Bays,
    /// A brazier with its flame in each bay. Where bays are.
    Braziers,
    /// A cornice under the ceiling along every wall. A hall, pit, split or atrium.
    Cornice,
    /// A skirting along the floor of every wall with no doorway. A hall, pit, split, court,
    /// vault, atrium or lake.
    Skirting,
    /// A round column out from each corner. A court, vault, split or gallery.
    Columns,
    /// Two round arches across the room, toward each end of the side it is turned to. A hall
    /// or gallery.
    Arches,
    /// Lamps: a panel of the light texture, the trim when not given, on the ceiling over each
    /// main light and on each pilaster where its light is. Any shape.
    Fixtures,
    /// Beams across the ceiling, or across a court's sky. A hall, court or atrium.
    Beams,
    /// A frame of trim around each doorway. Any shape.
    Frames,
}

impl RoomPart {
    /// How far a bay reaches out of its wall, which a room's rock must hold.
    pub const BAY_DEPTH: f64 = BAY_DEPTH;
    /// The rock a bay leaves behind it, so a wall a bay goes in is at least
    /// [`Self::BAY_DEPTH`] and this thick.
    pub(crate) const BAY_ROCK: f64 = BAY_ROCK;

    /// The parts every room of a level is dressed with: lamps where its lights are and frames
    /// around its doorways, as each of id's rooms has them.
    pub(crate) const EVERY_ROOM: [Self; 2] = [Self::Fixtures, Self::Frames];

    /// Every part.
    pub const ALL: [Self; 9] = [
        Self::Bays,
        Self::Braziers,
        Self::Cornice,
        Self::Skirting,
        Self::Columns,
        Self::Arches,
        Self::Fixtures,
        Self::Beams,
        Self::Frames,
    ];

    /// Its name, as a summary gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bays => "bays",
            Self::Braziers => "braziers",
            Self::Cornice => "cornice",
            Self::Skirting => "skirting",
            Self::Columns => "columns",
            Self::Arches => "arches",
            Self::Fixtures => "fixtures",
            Self::Beams => "beams",
            Self::Frames => "frames",
        }
    }

    /// Whether a room of `shape` takes the part: its walls are upright and whole where the
    /// part goes.
    #[must_use]
    pub const fn fits(self, shape: RoomShape) -> bool {
        match self {
            Self::Bays | Self::Braziers => matches!(
                shape,
                RoomShape::Hall
                    | RoomShape::Pit
                    | RoomShape::Court
                    | RoomShape::Vault
                    | RoomShape::Atrium
                    | RoomShape::Gallery
            ),
            Self::Cornice => matches!(
                shape,
                RoomShape::Hall | RoomShape::Pit | RoomShape::Split | RoomShape::Atrium
            ),
            Self::Skirting => !matches!(
                shape,
                RoomShape::Chamber
                    | RoomShape::Cross
                    | RoomShape::Junction
                    | RoomShape::Turn
                    | RoomShape::Tower
                    | RoomShape::Arcade
                    | RoomShape::Diamond
                    | RoomShape::Gallery
            ),
            Self::Columns => matches!(
                shape,
                RoomShape::Court | RoomShape::Vault | RoomShape::Split | RoomShape::Gallery
            ),
            Self::Arches => matches!(shape, RoomShape::Hall | RoomShape::Gallery),
            Self::Fixtures | Self::Frames => true,
            // Pits and rooms on two levels have beams of their own.
            Self::Beams => matches!(
                shape,
                RoomShape::Hall | RoomShape::Court | RoomShape::Atrium | RoomShape::Lake
            ),
        }
    }
}

impl Room<'_> {
    /// The walls with no doorway, and not an atrium's balcony side.
    fn bare_walls(&self) -> Vec<Side> {
        Side::ALL
            .into_iter()
            .filter(|&side| self.doors.iter().all(|door| door.side != side))
            .filter(|&side| !(self.plan.shape == RoomShape::Atrium && side == self.plan.turned))
            .collect()
    }

    /// The bare walls a bay fits behind: one whose bay leaves [`BAY_ROCK`] of the room's block
    /// past it, so it opens into no room beside it and out of no level.
    fn bay_walls(&self) -> Vec<Side> {
        self.bare_walls()
            .into_iter()
            .filter(|&side| BAY_DEPTH + BAY_ROCK <= self.rock_behind(side))
            .collect()
    }

    /// Whether `across`, along the wall on `side` from its middle, is clear of the doorways
    /// on that wall and their frames.
    pub(super) fn clear_of_doors(&self, side: Side, [low, high]: [f64; 2]) -> bool {
        let reach = PASSAGE_HALF_WIDTH + FRAME_WIDTH;
        self.doors
            .iter()
            .filter(|door| door.side == side)
            .all(|door| high <= door.offset - reach || low >= door.offset + reach)
    }

    /// Whether an arch across the room `along` toward the side it is turned to keeps clear of
    /// the doorways on the side walls it springs from. Along a wall is a quarter turn
    /// anticlockwise from the way it faces (`RoomPlan::wall_door_at`), so `along` is `along`
    /// or `-along` along a side wall.
    fn arch_clear(&self, along: f64) -> bool {
        let half = ARCH_THICK / 2.0;
        let [tx, ty] = self.plan.turned.facing();
        let left = self.plan.turned.left();
        [left, left.opposite()].into_iter().all(|side| {
            let [fx, fy] = side.facing();
            let at = along * (fx * ty - fy * tx);
            self.clear_of_doors(side, [at - half, at + half])
        })
    }

    /// How thick the rock is behind the wall on `side`, to the edge of the room's block.
    fn rock_behind(&self, side: Side) -> f64 {
        match self.block {
            Block::Cell => HALF_CELL - self.plan.reach(side),
            Block::Walls(wall) => wall,
        }
    }

    /// The box `out` beyond the room's middle toward `side` and `across` along its wall,
    /// between the heights `z`, as from the room's middle.
    fn wall_box(&self, side: Side, out: [f64; 2], across: [f64; 2], z: [f64; 2]) -> DBounds {
        let [fx, fy] = side.facing();
        let [o0, o1] = out;
        let [a0, a1] = across;
        // Along the wall is a quarter turn from the way it faces.
        let corner = |o: f64, a: f64| [fx * o - fy * a, fy * o + fx * a];
        let [x0, y0] = corner(o0, a0);
        let [x1, y1] = corner(o1, a1);
        self.bounds([x0.min(x1), x0.max(x1)], [y0.min(y1), y0.max(y1)], z)
    }

    /// How far the wall on `side` runs each way from its middle.
    fn wall_half(&self, side: Side) -> f64 {
        let [hx, hy] = self.plan.half;
        let [fx, _] = side.facing();
        if fx.abs() > 0.0 { hy } else { hx }
    }

    /// Dresses the room with its parts, up to [`ROOM_BUDGET`] brushes: bays first, then what
    /// stands in them, then what decorates the walls.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a brush that could not be made.
    pub(super) fn dress(
        &self,
        mass: &mut Mass,
        paints: &Paints,
        built: &mut Built,
    ) -> Result<(), BrushError> {
        let start = built.solids.len();
        let room_left = |built: &Built| built.solids.len().saturating_sub(start) < ROOM_BUDGET;
        let floor = self.plan.floor;
        let top = floor + self.plan.height;
        let trim = Coat::all(&paints.trim);
        let support = Coat::all(&paints.support);
        let mut bays = Vec::new();
        if self.takes(RoomPart::Bays) {
            for side in self.bay_walls().into_iter().take(MOST_BAYS) {
                let reach = self.plan.reach(side);
                let half = (self.wall_half(side) / 2.0 - BAY_MARGIN).min(BAY_HALF);
                let space = Coat::space(&paints.floor, &paints.ceiling, &paints.wall);
                mass.carve(&space.boxed(self.wall_box(
                    side,
                    [reach, reach + BAY_DEPTH],
                    [-half, half],
                    [floor, floor + BAY_HEIGHT],
                ))?)?;
                bays.push(side);
            }
        }
        if self.takes(RoomPart::Braziers) {
            for &side in &bays {
                if !room_left(built) {
                    break;
                }
                let out = self.plan.reach(side) + BAY_DEPTH / 2.0;
                built.solids.push(support.boxed(self.wall_box(
                    side,
                    [out - BRAZIER_HALF, out + BRAZIER_HALF],
                    [-BRAZIER_HALF, BRAZIER_HALF],
                    [floor, floor + BRAZIER_HEIGHT],
                ))?);
                let [fx, fy] = side.facing();
                built.lights.push((
                    self.at(
                        [fx * out, fy * out],
                        floor + BRAZIER_HEIGHT + CORNICE_HEIGHT,
                    ),
                    BRAZIER_LIGHT,
                ));
            }
        }
        if self.takes(RoomPart::Cornice) {
            for side in Side::ALL {
                if !room_left(built) {
                    break;
                }
                let reach = self.plan.reach(side);
                let half = self.wall_half(side);
                built.solids.push(trim.boxed(self.wall_box(
                    side,
                    [reach - CORNICE_DEPTH, reach],
                    [-half, half],
                    [top - CORNICE_HEIGHT, top],
                ))?);
            }
        }
        if self.takes(RoomPart::Skirting) {
            for side in self.bare_walls() {
                if !room_left(built) || bays.contains(&side) {
                    continue;
                }
                let reach = self.plan.reach(side);
                let half = self.wall_half(side) - SKIRTING_DEPTH;
                built.solids.push(trim.boxed(self.wall_box(
                    side,
                    [reach - SKIRTING_DEPTH, reach],
                    [-half, half],
                    [floor, floor + SKIRTING_HEIGHT],
                ))?);
            }
        }
        if self.takes(RoomPart::Columns) {
            let (corners, _) = self.around(COLUMN_INSET);
            let [px, py, _] = self.stand().get();
            for [x, y] in corners {
                if !room_left(built) {
                    break;
                }
                // Not where the player, the key or the exit stands.
                let [cx, cy, _] = self.at([x, y], floor).get();
                if (px - cx).abs() <= COLUMN_CLEAR && (py - cy).abs() <= COLUMN_CLEAR {
                    continue;
                }
                let column = Round {
                    middle: [cx, cy],
                    radius: COLUMN_HALF,
                    grid: COLUMN_GRID,
                };
                built.solids.push(column.solid(
                    CurveSides::Twelve,
                    [floor, top],
                    &paints.support,
                )?);
                built.spots.retain(|point| {
                    let [sx, sy, _] = point.get();
                    (sx - cx).abs() > COLUMN_CLEAR || (sy - cy).abs() > COLUMN_CLEAR
                });
            }
        }
        if self.takes(RoomPart::Arches) {
            let (reach, across) = self.turned();
            let rise = across.min(self.plan.height / 2.0);
            for along in [-reach / 2.0 + ARCH_IN, reach / 2.0 - ARCH_IN] {
                if !room_left(built) {
                    break;
                }
                if self.arch_clear(along) {
                    self.arch(along, [across, rise], top, paints, built)?;
                }
            }
        }
        if self.takes(RoomPart::Fixtures) {
            for [x, y, z] in built.lamps.clone().iter().map(|at| at.get()) {
                if !room_left(built) {
                    break;
                }
                let half = LAMP_SIZE / 2.0;
                let panel = DBounds::new(
                    DVec3::new(x - half, y - half, z - PANEL_THICK),
                    DVec3::new(x + half, y + half, z),
                );
                // Its face looks down: x is its texture's s, and -y its t.
                let surface = paints.fixture.on([panel.mins().x(), panel.mins().y()]);
                built.solids.push(Coat::all(&surface).boxed(panel)?);
            }
        }
        if self.takes(RoomPart::Beams) && room_left(built) {
            self.beams(paints, top, built)?;
        }
        if self.takes(RoomPart::Frames) {
            self.frames(&trim, built, start)?;
        }
        for &side in &bays {
            let out = self.plan.reach(side) + BAY_DEPTH / 2.0;
            let [fx, fy] = side.facing();
            // In the bay beside its brazier, or in its middle when it has none.
            let over = if self.takes(RoomPart::Braziers) {
                SPOT_INSET
            } else {
                0.0
            };
            built
                .spots
                .push(self.standing([fx * out - fy * over, fy * out + fx * over], floor));
        }
        Ok(())
    }

    /// Frames of `trim` around the room's doorways but those it leaves unframed, while the
    /// room's parts, from `start` in `built`, are within [`ROOM_BUDGET`].
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a brush that could not be made.
    fn frames(&self, trim: &Coat<'_>, built: &mut Built, start: usize) -> Result<(), BrushError> {
        for &WallDoor { side, offset } in self.doors {
            if built.solids.len().saturating_sub(start) >= ROOM_BUDGET {
                break;
            }
            if self.unframed.contains(&side) {
                continue;
            }
            let reach = self.plan.reach(side);
            let door = self.plan.door_floor(Heading::Wall(side));
            let out = [reach - FRAME_DEPTH, reach];
            let inner = PASSAGE_HALF_WIDTH;
            let outer = PASSAGE_HALF_WIDTH + FRAME_WIDTH;
            let lintel = door + PASSAGE_HEIGHT;
            for [a0, a1] in [[-outer, -inner], [inner, outer]] {
                let across = [offset + a0, offset + a1];
                built
                    .solids
                    .push(trim.boxed(self.wall_box(side, out, across, [door, lintel]))?);
            }
            built.solids.push(trim.boxed(self.wall_box(
                side,
                out,
                [offset - outer, offset + outer],
                [lintel, lintel + FRAME_WIDTH],
            ))?);
        }
        Ok(())
    }

    /// Whether the room is dressed with `part`.
    pub(super) fn takes(&self, part: RoomPart) -> bool {
        self.dress.contains(&part) && part.fits(self.plan.shape)
    }
}
