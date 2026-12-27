// SPDX-License-Identifier: GPL-3.0-or-later

//! The plan of a level: rooms on a grid of columns, each on a storey, joined into a path from
//! the start to the exit, with rooms off it. The path doubles back on itself in a hook: it
//! leaves a tall atrium on its floor, climbs a storey through two rooms and comes back onto a
//! balcony over the atrium, which the player sees before reaching it and drops from, one way,
//! back to its floor. Floors are in the plan from the start, as OBLIGE's author found a
//! generator for Quake needs (Doomworld topic 114383, 2020). What locks the way and where its
//! keys are is the mission's (`mission`).

use crate::DBounds;
use crate::kit::JUNCTION_HALF;
use crate::mission::{KeyColour, Role, Signal};
use crate::passage::{CORNER_HALF_WIDTH, Passage};
use crate::rng::Rng;
use crate::rooms::CHAMBER_CUT;
use crate::theme::{Hazard, Paints};
use crate::{GenError, RoomShape, Size};
use qs_units::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The distance between the middles of two rooms side by side.
pub(crate) const CELL: f64 = 768.0;
/// Half of [`CELL`].
pub(crate) const HALF_CELL: f64 = CELL / 2.0;

/// The halves a room's width may be.
const HALVES: &[f64] = &[192.0, 224.0, 256.0];
/// The halves of a room that needs space: the chamber, the pit and the room on two levels.
const WIDE_HALVES: &[f64] = &[224.0, 256.0];
/// The halves of a great room, as wide as its cell holds with a wall of 32 to spare; two side
/// by side are 64 apart, so the passage between them is an arch in a thick wall.
const GREAT_HALVES: &[f64] = &[288.0, 320.0, 352.0];
/// The most a half of the last room is in a level left by a passage past its wall: a room as wide
/// as its cell holds leaves rock for a stub 16 deep, and this one for 48.
const EXIT_BY_PASSAGE_HALF: f64 = 320.0;
/// A great room's height above an ordinary one's.
const GREAT_RISE: f64 = 64.0;
/// The chances in [`CHANCES`] that a room, and a courtyard, is a great one.
const GREAT_CHANCE: usize = 2;
const GREAT_COURT_CHANCE: usize = 6;
/// A junction's half, a corridor's turn, and its height.
const JUNCTION_HALVES: &[f64] = &[JUNCTION_HALF];
const JUNCTION_HEIGHT: f64 = 192.0;
/// The chances in [`CHANCES`] that a room of the path, not the start's nor the exit's, is a
/// junction where the corridor turns.
const JUNCTION_CHANCE: usize = 2;
/// The chances in [`CHANCES`] that a room of the path the way through turns in is a corridor
/// turning the corner, that one it runs straight through is an arcade, and that one between a
/// lower room and a higher is a stair tower.
const TURN_CHANCE: usize = 2;
const ARCADE_CHANCE: usize = 4;
const TOWER_CHANCE: usize = 3;
/// A corridor turning a corner and an arcade: their half-widths and their heights. An
/// arcade is long toward the side it is turned to and narrow across, a passage's width and a
/// frame's.
const TURN_HALF: f64 = 160.0;
const TURN_HEIGHT: f64 = 160.0;
const ARCADE_LONG: f64 = 192.0;
const ARCADE_ACROSS: f64 = 80.0;
const ARCADE_HEIGHT: f64 = 176.0;
/// A stair tower's half-width, and its height over its upper doorway's floor.
const TOWER_HALF: f64 = 192.0;
const TOWER_HEAD: f64 = 192.0;
/// The halves of a gallery's length.
const GALLERY_LONG: &[f64] = &[320.0, 352.0];
/// How far a gallery's corners are cut, which a doorway off the middle keeps from too.
pub(crate) const GALLERY_CUT: f64 = 64.0;
/// What a room gives way by when a passage is too short for its stairs, and the most times.
const FIT_STEP: f64 = 32.0;
const FIT_TRIES: usize = 16;
/// The rock a bend keeps from the end of the wall it runs in front of.
const BEND_ROCK: f64 = 16.0;
/// How far along a wall from its end a passage on the diagonal out of the cut corner there
/// reaches, outside the room: twice its half width, as it leaves at half a right angle.
const CORNER_CLEAR: f64 = CORNER_HALF_WIDTH + CORNER_HALF_WIDTH;
/// The latest place on the path a hub may be, and how many courtyards a canyon runs through.
const HUB_LATEST: usize = 3;
const CANYON_RUN: usize = 3;
/// The shapes the exit's room may be.
const EXIT_SHAPES: &[RoomShape] = &[RoomShape::Chamber, RoomShape::Hall, RoomShape::Vault];
/// The half a room has should a list above be empty.
const SPARE_HALF: f64 = 224.0;
/// The heights a room may have, floor to ceiling.
const HEIGHTS: &[f64] = &[192.0, 224.0, 256.0];
/// The height of a room on two levels, from its lower floor.
const SPLIT_HEIGHT: f64 = 288.0;
/// The height of a courtyard's walls.
const COURT_HEIGHT: f64 = 352.0;
/// The height of a vault at its ridge.
const VAULT_HEIGHT: f64 = 288.0;
/// How far one storey's floor is above the one below. A passage between rooms on storeys side
/// by side climbs it with a room on two levels' [`RAISE`] besides, 192 in all, which a
/// passage of the least length, 256, holds with its landings (`Passage::least_length`); and a
/// drop of it is one way, since a jump rises about 45 (`docs/agent-reference/maps.md`).
pub(crate) const STOREY: f64 = 128.0;
/// The highest and the lowest storey.
const STOREY_REACH: i32 = 2;
/// The height of an atrium above its balcony.
const ATRIUM_UPPER: f64 = 192.0;
/// How much higher the raised part of a room on two levels is.
pub(crate) const RAISE: f64 = 64.0;

/// The rooms of a small, a medium and a large level.
const SMALL_ROOMS: usize = 5;
const MEDIUM_ROOMS: usize = 8;
const LARGE_ROOMS: usize = 12;
/// The times a path is drawn again when it walks into a corner or, in a level of more than
/// [`SMALL_ROOMS`], has no hook.
const PATH_TRIES: usize = 256;
/// The chances in [`CHANCES`] that a step of the path climbs or falls a storey.
const STOREY_CHANCE: usize = 3;
/// The most loops a level is given besides its hook.
const MOST_LOOPS: usize = 2;
/// The chances in [`CHANCES`] that a passage that climbs a storey has a lift.
const LIFT_CHANCE: usize = 5;
/// The places a hook takes after its atrium, three, and one more for the exit after it.
const HOOK_PLACES: usize = 4;
/// The chances in [`CHANCES`] that a passage is arched, and that it has a door.
const ARCH_CHANCE: usize = 4;
const DOOR_CHANCE: usize = 3;
/// What a chance is out of.
const CHANCES: usize = 10;
/// How far off the middle of its wall a doorway may be, and the chances in [`CHANCES`] that
/// it is off it. A doorway off the middle breaks the line of sight from one room through the
/// next, as id's levels' doorways seldom line up.
const DOOR_OFFSETS: &[f64] = &[-128.0, -64.0, 64.0, 128.0];
const OFFSET_CHANCE: usize = 4;
/// What a doorway off the middle keeps from its wall's corner: its half width and a frame's.
const DOOR_KEEP: f64 = 72.0;
/// The chances in [`CHANCES`] that a passage bends: about the share of id1's passages that do,
/// 62% (`docs/level-study.md`, "passages that bend").
const BENT_CHANCE: usize = 6;
/// The chances in [`CHANCES`] that a step of the path, where it can, goes to the cell that
/// touches its own at a corner, by a passage on the diagonal.
const CORNER_CHANCE: usize = 3;
/// How thick the rock around a passage on the diagonal is, where it crosses the cells beside
/// the two it joins, which hold no room.
const CORNER_ROCK: f64 = 64.0;
/// The lowest and the highest a cell's block of rock reaches: below the deepest pit and above
/// the highest dome, with rock to spare.
const BLOCK_BOTTOM: f64 = -384.0;
const BLOCK_TOP: f64 = 704.0;

/// A side of a room, by the way it faces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Toward +x.
    #[default]
    East,
    /// Toward +y.
    North,
    /// Toward -x.
    West,
    /// Toward -y.
    South,
}

impl Side {
    /// Every side.
    pub(crate) const ALL: [Self; 4] = [Self::East, Self::North, Self::West, Self::South];

    /// The side across from it.
    pub(crate) const fn opposite(self) -> Self {
        match self {
            Self::East => Self::West,
            Self::North => Self::South,
            Self::West => Self::East,
            Self::South => Self::North,
        }
    }

    /// The way it faces, in x and y.
    pub(crate) const fn facing(self) -> [f64; 2] {
        match self {
            Self::East => [1.0, 0.0],
            Self::North => [0.0, 1.0],
            Self::West => [-1.0, 0.0],
            Self::South => [0.0, -1.0],
        }
    }

    /// The yaw of something that faces its way, as an `angle` key takes it.
    pub(crate) const fn yaw(self) -> &'static str {
        match self {
            Self::East => "0",
            Self::North => "90",
            Self::West => "180",
            Self::South => "270",
        }
    }

    /// Its name, as a message gives it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::East => "east",
            Self::North => "north",
            Self::West => "west",
            Self::South => "south",
        }
    }

    /// The segment of a stair tower's ring a doorway on this side starts: its middle is at
    /// the start of that segment.
    pub(crate) const fn segment(self) -> usize {
        match self {
            Self::East => 0,
            Self::North => QUARTER_SEGMENTS,
            Self::West => QUARTER_SEGMENTS + QUARTER_SEGMENTS,
            Self::South => QUARTER_SEGMENTS + QUARTER_SEGMENTS + QUARTER_SEGMENTS,
        }
    }

    /// The side a quarter turn anticlockwise from it.
    pub(crate) const fn left(self) -> Self {
        match self {
            Self::East => Self::North,
            Self::North => Self::West,
            Self::West => Self::South,
            Self::South => Self::East,
        }
    }

    /// The two sides a quarter turn from it.
    pub(crate) const fn across(self) -> [Self; 2] {
        match self {
            Self::East | Self::West => [Self::North, Self::South],
            Self::North | Self::South => [Self::East, Self::West],
        }
    }

    /// Whether it faces along x.
    const fn along_x(self) -> bool {
        match self {
            Self::East | Self::West => true,
            Self::North | Self::South => false,
        }
    }
}

/// A corner of a room, by the way a doorway cut in it faces: a chamber's corners are cut at
/// half a right angle, and a passage on the diagonal leaves by one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Corner {
    /// +x and +y.
    NorthEast,
    /// -x and +y.
    NorthWest,
    /// -x and -y.
    SouthWest,
    /// +x and -y.
    SouthEast,
}

impl Corner {
    /// Every corner.
    pub(crate) const ALL: [Self; 4] = [
        Self::NorthEast,
        Self::NorthWest,
        Self::SouthWest,
        Self::SouthEast,
    ];

    /// The corner across from it.
    const fn opposite(self) -> Self {
        match self {
            Self::NorthEast => Self::SouthWest,
            Self::NorthWest => Self::SouthEast,
            Self::SouthWest => Self::NorthEast,
            Self::SouthEast => Self::NorthWest,
        }
    }

    /// The two sides it is between.
    pub(crate) const fn sides(self) -> [Side; 2] {
        match self {
            Self::NorthEast => [Side::East, Side::North],
            Self::NorthWest => [Side::West, Side::North],
            Self::SouthWest => [Side::West, Side::South],
            Self::SouthEast => [Side::East, Side::South],
        }
    }
}

/// The way a passage leaves a room: through the middle of a wall, or through a cut corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heading {
    /// Through the middle of the wall on a side.
    Wall(Side),
    /// Through a cut corner, on the diagonal.
    Corner(Corner),
}

impl Heading {
    /// The heading across from it, by which a passage reaches its second room.
    pub(crate) const fn opposite(self) -> Self {
        match self {
            Self::Wall(side) => Self::Wall(side.opposite()),
            Self::Corner(corner) => Self::Corner(corner.opposite()),
        }
    }

    /// The way it points, in x and y: a unit along an axis, or one unit in x and one in y on
    /// the diagonal, so that every point a whole number of them away is on whole units.
    pub(crate) const fn facing(self) -> [f64; 2] {
        match self {
            Self::Wall(side) => side.facing(),
            Self::Corner(corner) => {
                let [[ax, ay], [bx, by]] = [corner.sides()[0].facing(), corner.sides()[1].facing()];
                [ax + bx, ay + by]
            }
        }
    }

    /// The yaw of something that faces its way, as an `angle` key takes it.
    pub(crate) const fn yaw(self) -> &'static str {
        match self {
            Self::Wall(side) => side.yaw(),
            Self::Corner(Corner::NorthEast) => "45",
            Self::Corner(Corner::NorthWest) => "135",
            Self::Corner(Corner::SouthWest) => "225",
            Self::Corner(Corner::SouthEast) => "315",
        }
    }
}

/// A doorway through a wall: its side, and how far along the wall its middle is from the
/// wall's middle, a quarter turn anticlockwise from the way the wall faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WallDoor {
    /// The side of the wall.
    pub(crate) side: Side,
    /// How far along the wall from its middle.
    pub(crate) offset: f64,
}

/// Which way a bent passage first turns, seen from its first room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lean {
    /// A quarter turn anticlockwise from the way it leaves.
    Left,
    /// A quarter turn clockwise.
    Right,
}

impl Lean {
    /// How far across the passage a step to this side goes: +1 to the left, -1 to the right.
    pub(crate) const fn sign(self) -> f64 {
        match self {
            Self::Left => 1.0,
            Self::Right => -1.0,
        }
    }
}

/// The form a passage takes between its two doorways, which stand opposite each other.
/// Ritual's article on its levels breaks long sightlines with S-shaped corridors, so that
/// quake.exe draws fewer polygons; a bent passage does that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// One straight run.
    Straight,
    /// Out at half a right angle to one side, on, and back to the middle line the same way.
    Jog(Lean),
    /// Out at a right angle to one side, on, and back the same way: an S of square bends.
    Elbow(Lean),
}

impl Form {
    /// The form of a passage that leaves by `heading`: on the diagonal straight, which keeps
    /// it between the two cells it crosses; through a wall drawn by `rng`.
    fn of(heading: Heading, rng: &mut Rng) -> Self {
        match heading {
            Heading::Wall(_) => Self::draw(rng),
            Heading::Corner(_) => Self::Straight,
        }
    }

    /// A form drawn by `rng`: bent [`BENT_CHANCE`] times in [`CHANCES`], half of those a jog.
    fn draw(rng: &mut Rng) -> Self {
        if !rng.chance(BENT_CHANCE, CHANCES) {
            return Self::Straight;
        }
        let lean = if rng.chance(1, 2) {
            Lean::Left
        } else {
            Lean::Right
        };
        if rng.chance(1, 2) {
            Self::Jog(lean)
        } else {
            Self::Elbow(lean)
        }
    }
}

/// How far from the grid's middle a room may be, in cells each way. The game sends a position
/// as the short `(int) (f * 8)` (NET-1.1), which holds less than 4096: four cells of 768 and
/// half a cell more is 3456, and a fifth would pass it.
const GRID_REACH: i32 = 4;

/// A place on the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    x: i32,
    y: i32,
}

impl Cell {
    /// The grid's middle, where the first room is.
    const ORIGIN: Self = Self { x: 0, y: 0 };

    /// The cell beside it on `side`.
    pub(crate) const fn beside(self, side: Side) -> Self {
        match side {
            Side::East => Self {
                x: self.x.saturating_add(1),
                y: self.y,
            },
            Side::North => Self {
                x: self.x,
                y: self.y.saturating_add(1),
            },
            Side::West => Self {
                x: self.x.saturating_sub(1),
                y: self.y,
            },
            Side::South => Self {
                x: self.x,
                y: self.y.saturating_sub(1),
            },
        }
    }

    /// The cell `heading` leads to: beside it, or touching it at a corner.
    const fn toward(self, heading: Heading) -> Self {
        match heading {
            Heading::Wall(side) => self.beside(side),
            Heading::Corner(corner) => {
                let [a, b] = corner.sides();
                self.beside(a).beside(b)
            }
        }
    }

    /// The heading from it to `other`, a cell beside it or touching it at a corner.
    fn heading_to(self, other: Self) -> Option<Heading> {
        Side::ALL
            .into_iter()
            .map(Heading::Wall)
            .chain(Corner::ALL.into_iter().map(Heading::Corner))
            .find(|&heading| self.toward(heading) == other)
    }

    /// Its block of rock, from below the deepest pit to above the highest dome.
    fn block(self) -> DBounds {
        let [x, y] = self.middle();
        DBounds::new(
            DVec3::new(x - HALF_CELL, y - HALF_CELL, BLOCK_BOTTOM),
            DVec3::new(x + HALF_CELL, y + HALF_CELL, BLOCK_TOP),
        )
    }

    /// Whether a room may be there: within [`GRID_REACH`] of the grid's middle.
    const fn in_reach(self) -> bool {
        self.x.abs() <= GRID_REACH && self.y.abs() <= GRID_REACH
    }

    /// Its middle, in map units.
    pub(crate) fn middle(self) -> [f64; 2] {
        [f64::from(self.x) * CELL, f64::from(self.y) * CELL]
    }
}

/// A room of the plan, by its place in [`Plan::rooms`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RoomId(pub(crate) usize);

impl RoomId {
    /// Its place in [`Plan::rooms`].
    pub(crate) const fn place(self) -> usize {
        self.0
    }
}

/// A room as planned.
#[derive(Clone, Debug)]
pub(crate) struct RoomPlan {
    /// Its middle on the map.
    pub(crate) middle: [f64; 2],
    /// Its shape.
    pub(crate) shape: RoomShape,
    /// Its floor; the lower one of a room on two levels and of an atrium.
    pub(crate) floor: f64,
    /// Half its width in x and in y.
    pub(crate) half: [f64; 2],
    /// Floor to ceiling.
    pub(crate) height: f64,
    /// The side the room is turned to: the raised part of a room on two levels is on it, a
    /// vault's ridge and a cross's higher aisle run toward it, and an atrium's balcony is
    /// along it.
    pub(crate) turned: Side,
    /// How many rooms from the start it is.
    pub(crate) depth: usize,
    /// What it is to the level's mission.
    pub(crate) role: Role,
    /// How a stair tower climbs; `None` for any other room, and for a tower that climbs a
    /// storey from the side across from the one it is turned to.
    pub(crate) tower: Option<Tower>,
}

/// How a stair tower climbs: from its doorway on `foot`, at its floor, `rise` up to its
/// doorway on the side it is turned to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tower {
    /// The side of its lower doorway.
    pub(crate) foot: Side,
    /// How far it climbs, a storey or two.
    pub(crate) rise: f64,
}

/// The segments of a stair tower's ring, each [`SEGMENT_DEGREES`] round; a doorway's middle is
/// between two segments, and its opening takes [`DOOR_SEGMENTS`] each side.
pub(crate) const TOWER_SEGMENTS: usize = 24;
pub(crate) const SEGMENT_DEGREES: f64 = 15.0;
pub(crate) const DOOR_SEGMENTS: usize = 2;
/// The segments in a quarter turn.
const QUARTER_SEGMENTS: usize = 6;
/// How high a step of a stair tower is: below the 18 a player steps up (PHYS-8.3).
pub(crate) const TOWER_STEP: f64 = 16.0;
/// What a player needs over a step to walk under a landing above it: their height, 56, and a
/// step's.
const HEADROOM: f64 = 72.0;
/// How high a doorway's opening is in a stair tower's ring: a passage's height.
pub(crate) const DOOR_OPEN: f64 = 128.0;

/// The way a stair tower's stairs turn as they climb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turning {
    /// Anticlockwise, seen from above.
    Anticlockwise,
    /// Clockwise.
    Clockwise,
}

impl Turning {
    /// The side a quarter turn this way from `side`.
    const fn turn(self, side: Side) -> Side {
        match self {
            Self::Anticlockwise => side.left(),
            Self::Clockwise => side.left().opposite(),
        }
    }
}

/// A stair tower's stairs: they turn `way` from its lower doorway, one step to a segment from
/// the [`DOOR_SEGMENTS`]th segment past that doorway, `steps` of them, then a landing at the
/// top to the segment `landing_end` from the doorway, past the upper doorway's opening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spiral {
    /// The way they turn.
    pub(crate) way: Turning,
    /// How many steps.
    pub(crate) steps: usize,
    /// The last segment of the landing, counted from the lower doorway.
    pub(crate) landing_end: usize,
}

impl Tower {
    /// The stairs from its foot up to its doorway on `top`, `None` when none fit: a step to a
    /// segment, and a landing at the top, with headroom under the landing wherever it passes
    /// over the stairs or the lower doorway. One storey climbs to a doorway a half turn or
    /// three quarters round; two storeys to one a quarter round, the landing passing over the
    /// first steps, or three quarters round.
    pub(crate) fn spiral(self, top: Side) -> Option<Spiral> {
        let mut steps = 0_usize;
        let mut climbed = 0.0;
        while climbed < self.rise {
            climbed += TOWER_STEP;
            steps = steps.saturating_add(1);
        }
        let mut wrapped = None;
        for way in [Turning::Anticlockwise, Turning::Clockwise] {
            let mut side = self.foot;
            let mut quarters = 0_usize;
            while side != top && quarters < Side::ALL.len() {
                side = way.turn(side);
                quarters = quarters.saturating_add(1);
            }
            let round = quarters.saturating_mul(QUARTER_SEGMENTS);
            let gap = DOOR_SEGMENTS.saturating_add(DOOR_SEGMENTS);
            let landing_end = round.saturating_add(1);
            // The stairs end before the upper doorway's opening.
            if steps.saturating_add(gap) <= round {
                return Some(Spiral {
                    way,
                    steps,
                    landing_end,
                });
            }
            // Or the landing goes on past the lower doorway, over the first steps.
            let over = f64::from(u32::try_from(round).ok()?) * TOWER_STEP;
            let last = TOWER_SEGMENTS.saturating_sub(gap).saturating_add(1);
            let fits = self.rise - TOWER_STEP - over >= HEADROOM
                && self.rise - TOWER_STEP >= DOOR_OPEN
                && steps.saturating_add(DOOR_SEGMENTS) < last;
            if fits && wrapped.is_none() {
                wrapped = Some(Spiral {
                    way,
                    steps,
                    landing_end: landing_end.saturating_add(TOWER_SEGMENTS),
                });
            }
        }
        wrapped
    }
}

impl RoomPlan {
    /// How the room climbs, when it is a stair tower.
    pub(crate) fn tower(&self) -> Tower {
        self.tower.unwrap_or_else(|| Tower {
            foot: self.turned.opposite(),
            rise: STOREY,
        })
    }

    /// The walls a room that leads one way through has its only doorways on: a corridor
    /// turning a corner's, an arcade's and a stair tower's; `None` for a room that takes a
    /// doorway on any wall.
    pub(crate) fn door_walls(&self) -> Option<[Side; 2]> {
        match self.shape {
            RoomShape::Tower => Some([self.turned, self.tower().foot]),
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
            | RoomShape::Gallery => self.shape.door_walls(self.turned),
        }
    }

    /// How far its wall on `side` is from its middle.
    pub(crate) fn reach(&self, side: Side) -> f64 {
        let [x, y] = self.half;
        if side.along_x() { x } else { y }
    }

    /// The middle of its doorway by `heading`, on its floor: the middle of a wall, or of a cut
    /// corner, which only a chamber has (`Plan::draw`).
    pub(crate) fn door_at(&self, heading: Heading) -> [f64; 2] {
        let [mx, my] = self.middle;
        let [fx, fy] = heading.facing();
        let [hx, hy] = self.half;
        match heading {
            Heading::Wall(side) => {
                let reach = self.reach(side);
                [mx + fx * reach, my + fy * reach]
            }
            Heading::Corner(_) => {
                let cut = CHAMBER_CUT / 2.0;
                [mx + fx * (hx - cut), my + fy * (hy - cut)]
            }
        }
    }

    /// The middle of its doorway `door`, on its floor.
    pub(crate) fn wall_door_at(&self, door: WallDoor) -> [f64; 2] {
        let [x, y] = self.door_at(Heading::Wall(door.side));
        let [fx, fy] = door.side.facing();
        // Along the wall is a quarter turn anticlockwise from the way it faces.
        [x - fy * door.offset, y + fx * door.offset]
    }

    /// How far off the middle of its wall on `side` a doorway may be: none where the room is
    /// narrow there, a chamber's straight walls, a cross's aisles and a junction; none on a
    /// room on two levels' or an atrium's walls that run beside its raised part or balcony,
    /// which a doorway off the middle would open under or into.
    pub(crate) fn door_reach(&self, side: Side) -> f64 {
        let [hx, hy] = self.half;
        let along = if side.along_x() { hy } else { hx };
        let beside_raised = side != self.turned && side != self.turned.opposite();
        match self.shape {
            RoomShape::Hall
            | RoomShape::Pit
            | RoomShape::Court
            | RoomShape::Vault
            | RoomShape::Lake => along - DOOR_KEEP,
            RoomShape::Gallery => along - DOOR_KEEP - GALLERY_CUT,
            RoomShape::Split | RoomShape::Atrium if !beside_raised => along - DOOR_KEEP,
            RoomShape::Split
            | RoomShape::Atrium
            | RoomShape::Chamber
            | RoomShape::Cross
            | RoomShape::Junction
            | RoomShape::Turn
            | RoomShape::Tower
            | RoomShape::Arcade
            | RoomShape::Diamond => 0.0,
        }
    }

    /// The floor at its doorway by `heading`.
    pub(crate) fn door_floor(&self, heading: Heading) -> f64 {
        let wall = |side: Side| heading == Heading::Wall(side);
        match self.shape {
            RoomShape::Split if wall(self.turned) => self.floor + RAISE,
            RoomShape::Atrium if wall(self.turned) => self.floor + STOREY,
            RoomShape::Tower if wall(self.turned) => self.floor + self.tower().rise,
            RoomShape::Split
            | RoomShape::Atrium
            | RoomShape::Hall
            | RoomShape::Chamber
            | RoomShape::Pit
            | RoomShape::Court
            | RoomShape::Cross
            | RoomShape::Vault
            | RoomShape::Junction
            | RoomShape::Lake
            | RoomShape::Turn
            | RoomShape::Tower
            | RoomShape::Arcade
            | RoomShape::Diamond
            | RoomShape::Gallery => self.floor,
        }
    }
}

/// What stands in a passage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Doorway {
    /// Nothing: a square opening.
    Open,
    /// Nothing, under an arch.
    Arch,
    /// A door that opens when walked up to.
    Door,
    /// A door that needs a key.
    Locked(KeyColour),
    /// A door opened by something elsewhere: a button, or the death of an arena's monsters.
    Remote(Signal),
    /// A secret door, at the passage's first end, that opens when shot.
    Secret,
}

/// Two rooms joined.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    /// The room it leaves.
    pub(crate) from: RoomId,
    /// The room it reaches.
    pub(crate) to: RoomId,
    /// The way it leaves `from`.
    pub(crate) heading: Heading,
    /// What stands in it.
    pub(crate) doorway: Doorway,
    /// How it climbs between its floors.
    pub(crate) climb: Climb,
    /// How wide it is.
    pub(crate) span: Span,
    /// The form it takes.
    pub(crate) form: Form,
    /// Where it meets `from` and `to`, across it from the middles of their doorway walls, a
    /// quarter turn anticlockwise from `heading`: both 0 for doorways opposite each other in
    /// the middles of their walls.
    pub(crate) over: [f64; 2],
}

impl Link {
    /// The way it reaches the room `place`, out of that room; `None` when it does not reach it.
    fn heading_at(&self, place: usize) -> Option<Heading> {
        if self.from.0 == place {
            Some(self.heading)
        } else if self.to.0 == place {
            Some(self.heading.opposite())
        } else {
            None
        }
    }

    /// The side of the room `place` it leaves by when that is a wall.
    fn wall_at(&self, place: usize) -> Option<Side> {
        self.door_at(place).map(|door| door.side)
    }

    /// Its doorway in the wall of the room `place`, when it leaves that room by a wall.
    fn door_at(&self, place: usize) -> Option<WallDoor> {
        let Heading::Wall(side) = self.heading else {
            return None;
        };
        let [first, second] = self.over;
        // The second room's wall faces the other way, so along it is the other way too.
        if self.from.0 == place {
            Some(WallDoor {
                side,
                offset: first,
            })
        } else if self.to.0 == place {
            Some(WallDoor {
                side: side.opposite(),
                offset: -second,
            })
        } else {
            None
        }
    }
}

/// How a passage climbs from one floor to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Climb {
    /// By stairs.
    Stairs,
    /// By a lift (`func_plat`), for a climb of a storey or more.
    Lift,
}

/// A level as planned.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
    /// The rooms: the path from the start to the exit, then the rooms off it.
    pub(crate) rooms: Vec<RoomPlan>,
    /// Each room's column on the grid, in the rooms' order.
    pub(crate) cells: Vec<Cell>,
    /// The columns a passage on the diagonal crosses, beside the two it joins: they hold no
    /// room, so nothing stands in its way.
    pub(crate) kept: Vec<Cell>,
    /// The passages: the path's first, in its order, then the others.
    pub(crate) links: Vec<Link>,
    /// How many rooms the path has: the last of them holds the exit.
    pub(crate) path: usize,
    /// Each hook: the atrium, and the room of the path whose passage reaches its balcony.
    pub(crate) hooks: Vec<(RoomId, RoomId)>,
    /// The level's form.
    pub(crate) form: LevelForm,
    /// The hub, in a level of that form.
    pub(crate) hub: Option<RoomId>,
    /// The canyon's courtyards, in a level of that form.
    pub(crate) canyon: Vec<RoomId>,
}

/// What the plan can paint: a pit needs a liquid and a courtyard a sky.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Has {
    /// Whether the game has a liquid.
    pub(crate) liquid: Liquid,
    /// Whether the game has a sky.
    pub(crate) sky: Sky,
    /// How a level of the game is left.
    pub(crate) exit: ExitBy,
}

/// How a level is left, which its last room is sized for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitBy {
    /// From inside the room: Quake's slipgate.
    Room,
    /// By a passage past one of its walls (L-258): Hexen II's.
    Passage,
}

/// Whether the game has a liquid texture, and whether a player who falls in it lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Liquid {
    /// Water, which a lake may hold.
    Water,
    /// Slime or lava, which a pit may hold, railed when it kills.
    Harmful,
    /// It has none.
    Missing,
}

/// Whether the game has a sky texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sky {
    /// It has.
    There,
    /// It has none.
    Missing,
}

impl Has {
    /// What `paints` can paint.
    pub(crate) fn of(paints: &Paints) -> Self {
        Self {
            liquid: match paints.liquid.as_ref().map(Hazard::of) {
                Some(Hazard::Harmless) => Liquid::Water,
                Some(Hazard::Survivable | Hazard::Deadly) => Liquid::Harmful,
                None => Liquid::Missing,
            },
            sky: if paints.sky.is_some() {
                Sky::There
            } else {
                Sky::Missing
            },
            exit: ExitBy::Room,
        }
    }

    /// It, for a level that is left by `exit`.
    pub(crate) const fn left_by(self, exit: ExitBy) -> Self {
        Self { exit, ..self }
    }
}

/// The form a level takes besides its hook, as Unexplored's cycle types give its dungeons
/// theirs (Boris the Brave, "Dungeon Generation in Unexplored", 2021).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LevelForm {
    /// The hook alone.
    #[default]
    Hook,
    /// A great room early on the path, the rooms that hold its keys and buttons off it.
    Hub,
    /// A great courtyard on the path open to the sky, a lake of water in its middle and a walk
    /// around it.
    Lake,
    /// A run of great courtyards on one floor, joined by openings as wide as they are and open
    /// to the sky: an outdoor canyon across several cells.
    Canyon,
}

impl LevelForm {
    /// A form drawn by `rng` from those `has` allows: a lake needs water and a sky, a canyon a
    /// sky.
    fn draw(has: Has, rng: &mut Rng) -> Self {
        let mut forms = vec![Self::Hook, Self::Hub];
        if has.sky == Sky::There {
            forms.push(Self::Canyon);
            if has.liquid == Liquid::Water {
                forms.push(Self::Lake);
            }
        }
        rng.pick(&forms).copied().unwrap_or(Self::Hook)
    }
}

/// How wide a passage is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Span {
    /// A doorway's width and height: a corridor.
    Corridor,
    /// As wide as the narrower of its rooms and open to the sky: a canyon's.
    Open,
}

/// How large a room is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scale {
    /// As the room's draw has it: now and then great.
    Drawn,
    /// Great: as wide as its cell holds.
    Great,
}

impl Size {
    /// How many rooms a level of this size has.
    pub(crate) const fn rooms(self) -> usize {
        match self {
            Self::Small => SMALL_ROOMS,
            Self::Medium => MEDIUM_ROOMS,
            Self::Large => LARGE_ROOMS,
        }
    }
}

/// A place of the path: its column and its storey.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    cell: Cell,
    storey: i32,
}

/// A path as walked: its places, and its hooks as places in it.
#[derive(Clone, Debug, Default)]
struct Walk {
    steps: Vec<Step>,
    /// Each hook's atrium and the place whose passage reaches the balcony.
    hooks: Vec<(usize, usize)>,
    /// The columns kept clear for the passages on the diagonal.
    kept: Vec<Cell>,
}

/// How the path runs through a place: the sides toward the place before it and the place
/// after it, and those places' storeys.
#[derive(Clone, Copy, Debug)]
struct Through {
    /// The side toward the place before.
    back: Side,
    /// The side toward the place after.
    on: Side,
    /// The storeys of the place before and the place after.
    storeys: [i32; 2],
    /// The place's own storey.
    here: i32,
}

impl Through {
    /// A room the way runs through from one doorway to the other and nowhere else, drawn by
    /// `rng`, with the side it is turned to, how it climbs if it is a stair tower, and its
    /// storey: a stair tower between a lower place and a higher one, a storey or two apart,
    /// where its stairs fit, always for two; an arcade where the way runs straight on; a corridor turning the
    /// corner where it turns. `None` for a room of any shape.
    fn room(self, rng: &mut Rng) -> Option<(RoomShape, Side, Option<Tower>, i32)> {
        let [before, after] = self.storeys;
        let (foot, top) = if after > before {
            (self.back, self.on)
        } else {
            (self.on, self.back)
        };
        let storeys = after.abs_diff(before);
        if (1..=2).contains(&storeys) {
            let tower = Tower {
                foot,
                rise: f64::from(storeys) * STOREY,
            };
            // A climb of two storeys through one place is a tower's wherever its stairs fit.
            let chance = if storeys == 2 { CHANCES } else { TOWER_CHANCE };
            if tower.spiral(top).is_some() && rng.chance(chance, CHANCES) {
                return Some((RoomShape::Tower, top, Some(tower), before.min(after)));
            }
        }
        if self.on == self.back.opposite() {
            return rng.chance(ARCADE_CHANCE, CHANCES).then_some((
                RoomShape::Arcade,
                self.on,
                None,
                self.here,
            ));
        }
        let turned = if self.back.left() == self.on {
            self.back
        } else {
            self.on
        };
        rng.chance(TURN_CHANCE, CHANCES)
            .then_some((RoomShape::Turn, turned, None, self.here))
    }
}

impl Walk {
    /// How the path runs through `place`; `None` at either end of it, or where a step into
    /// or out of it is on the diagonal.
    fn through(&self, place: usize) -> Option<Through> {
        let here = self.steps.get(place)?;
        let before = self.steps.get(place.checked_sub(1)?)?;
        let after = self.steps.get(place.saturating_add(1))?;
        let side = |to: &Step| match here.cell.heading_to(to.cell)? {
            Heading::Wall(side) => Some(side),
            Heading::Corner(_) => None,
        };
        Some(Through {
            back: side(before)?,
            on: side(after)?,
            storeys: [before.storey, after.storey],
            here: here.storey,
        })
    }

    /// Whether `cell` is free: no place of the path is in its column, and no passage on the
    /// diagonal crosses it.
    fn free(&self, cell: Cell) -> bool {
        cell.in_reach()
            && self.steps.iter().all(|step| step.cell != cell)
            && !self.kept.contains(&cell)
    }

    /// The places at either end of a step on the diagonal: each room there is a chamber,
    /// whose cut corner the passage leaves by.
    fn cornered(&self) -> Vec<usize> {
        let mut places = Vec::new();
        for (place, pair) in self.steps.windows(2).enumerate() {
            let [from, to] = pair else { continue };
            if matches!(from.cell.heading_to(to.cell), Some(Heading::Corner(_))) {
                places.extend([place, place.saturating_add(1)]);
            }
        }
        places
    }

    /// The cells a step from `cell` may go to: those beside it that are free, and, with the
    /// chance [`CORNER_CHANCE`] in [`CHANCES`], those touching it at a corner that are free
    /// with both cells beside it and them.
    fn next_cells(&self, cell: Cell, rng: &mut Rng) -> Vec<Cell> {
        let mut free: Vec<Cell> = Side::ALL
            .into_iter()
            .map(|side| cell.beside(side))
            .filter(|&next| self.free(next))
            .collect();
        if rng.chance(CORNER_CHANCE, CHANCES) {
            let corners: Vec<Cell> = Corner::ALL
                .into_iter()
                .filter(|corner| {
                    corner
                        .sides()
                        .iter()
                        .all(|&side| self.free(cell.beside(side)))
                })
                .map(|corner| cell.toward(Heading::Corner(corner)))
                .filter(|&next| self.free(next))
                .collect();
            if !corners.is_empty() {
                free = corners;
            }
        }
        free
    }

    /// Goes from its last place to `cell`, on `storey`, keeping clear the cells beside a step
    /// on the diagonal.
    fn step_to(&mut self, cell: Cell, storey: i32) {
        if let Some(last) = self.steps.last()
            && let Some(Heading::Corner(corner)) = last.cell.heading_to(cell)
        {
            let at = last.cell;
            self.kept.extend(corner.sides().map(|side| at.beside(side)));
        }
        self.steps.push(Step { cell, storey });
    }

    /// A storey a step from `storey`: mostly the same, now and then one up or down.
    fn next_storey(storey: i32, rng: &mut Rng) -> i32 {
        if !rng.chance(STOREY_CHANCE, CHANCES) {
            return storey;
        }
        let next = if rng.chance(1, 2) {
            storey.saturating_add(1)
        } else {
            storey.saturating_sub(1)
        };
        next.clamp(-STOREY_REACH, STOREY_REACH)
    }

    /// Hooks the path at its last place, the atrium, when the three columns the hook takes
    /// are free and the storey above is there: out by `out`, a quarter turn along `along`
    /// and back beside the atrium, the last two a storey up. `false` when it cannot.
    fn hook(&mut self, rng: &mut Rng) -> bool {
        let Some(&Step { cell, storey }) = self.steps.last() else {
            return false;
        };
        // An atrium has no cut corner to be reached by on the diagonal.
        let atrium = self.steps.len().saturating_sub(1);
        let up = storey.saturating_add(1);
        if up > STOREY_REACH || self.cornered().contains(&atrium) {
            return false;
        }
        let mut sides = Side::ALL;
        rng.shuffle(&mut sides);
        for out in sides {
            let mut alongs = out.across();
            rng.shuffle(&mut alongs);
            for along in alongs {
                let first = cell.beside(out);
                let second = first.beside(along);
                let third = cell.beside(along);
                if !(self.free(first) && self.free(second) && self.free(third)) {
                    continue;
                }
                self.steps.push(Step {
                    cell: first,
                    storey,
                });
                self.steps.push(Step {
                    cell: second,
                    storey: up,
                });
                self.steps.push(Step {
                    cell: third,
                    storey: up,
                });
                self.hooks
                    .push((atrium, self.steps.len().saturating_sub(1)));
                return true;
            }
        }
        false
    }

    /// A path of `length` places from the grid's middle that never crosses itself, hooked
    /// where it can be; `None` when it walks into a corner.
    fn of(length: usize, rng: &mut Rng) -> Option<Self> {
        let mut walk = Self {
            steps: vec![Step {
                cell: Cell::ORIGIN,
                storey: 0,
            }],
            hooks: Vec::new(),
            kept: Vec::new(),
        };
        // Where along the path the hook is: anywhere it fits, the first place it can be from
        // there on; the start is no atrium, and the exit comes after the hook.
        let last_hook = length.saturating_sub(HOOK_PLACES);
        let hook_at = rng.below(last_hook.max(1)).max(1);
        while walk.steps.len() < length {
            let place = walk.steps.len().saturating_sub(1);
            let room_for_hook = place >= hook_at && place.saturating_add(HOOK_PLACES) < length;
            if room_for_hook && walk.hooks.is_empty() && walk.hook(rng) {
                continue;
            }
            let last = *walk.steps.last()?;
            let free = walk.next_cells(last.cell, rng);
            let cell = *rng.pick(&free)?;
            let storey = Self::next_storey(last.storey, rng);
            walk.step_to(cell, storey);
        }
        Some(walk)
    }
}

/// Where a level's form is on its path, by place.
struct Placed {
    /// The form it came to: a canyon with no run of places for it is a hook alone.
    form: LevelForm,
    lake: Option<usize>,
    hub: Option<usize>,
    canyon: Vec<usize>,
}

impl Placed {
    /// Where `form` goes on `walk`, a path of `path` places: never at the start, the exit or a
    /// hook's places.
    fn of(form: LevelForm, walk: &Walk, path: usize, rng: &mut Rng) -> Self {
        // A chamber at either end of a step on the diagonal is no great room of a form.
        let hooked: Vec<usize> = walk
            .hooks
            .iter()
            .flat_map(|&(atrium, upper)| atrium..=upper)
            .chain(walk.cornered())
            .collect();
        let free =
            |place: usize| place > 0 && place.saturating_add(1) < path && !hooked.contains(&place);
        let mut placed = Self {
            form,
            lake: None,
            hub: None,
            canyon: Vec::new(),
        };
        match form {
            LevelForm::Hook => {}
            LevelForm::Hub => {
                let early: Vec<usize> = (1..=HUB_LATEST).filter(|&place| free(place)).collect();
                placed.hub = rng.pick(&early).copied();
            }
            LevelForm::Lake => {
                let places: Vec<usize> = (0..path).filter(|&place| free(place)).collect();
                placed.lake = rng.pick(&places).copied();
            }
            LevelForm::Canyon => {
                let runs: Vec<usize> = (0..path)
                    .filter(|&first| {
                        let mut run = first..first.saturating_add(CANYON_RUN);
                        let storey = walk.steps.get(first).map(|step| step.storey);
                        run.all(|place| {
                            free(place) && walk.steps.get(place).map(|step| step.storey) == storey
                        })
                    })
                    .collect();
                if let Some(&first) = rng.pick(&runs) {
                    placed.canyon = (first..first.saturating_add(CANYON_RUN)).collect();
                }
            }
        }
        let missing = match form {
            LevelForm::Hook => false,
            LevelForm::Hub => placed.hub.is_none(),
            LevelForm::Lake => placed.lake.is_none(),
            LevelForm::Canyon => placed.canyon.is_empty(),
        };
        if missing {
            placed.form = LevelForm::Hook;
        }
        placed
    }
}

impl Plan {
    /// A plan of `size`, drawn by `rng`: the path, its hooks, and its rooms. What locks it is
    /// the mission's (`mission::Mission::arrange`).
    ///
    /// # Errors
    ///
    /// [`GenError::Layout`] when no path could be drawn, which the tries make all but
    /// impossible.
    pub(crate) fn draw(size: Size, has: Has, rng: &mut Rng) -> Result<Self, GenError> {
        let path = size.rooms();
        let wants_hook = path > SMALL_ROOMS;
        let walk = (0..PATH_TRIES)
            .filter_map(|_| Walk::of(path, rng))
            .find(|walk| !wants_hook || !walk.hooks.is_empty())
            .ok_or(GenError::Layout)?;
        let form = LevelForm::draw(has, rng);
        let placed = Placed::of(form, &walk, path, rng);
        let mut plan = Self {
            rooms: Vec::new(),
            cells: walk.steps.iter().map(|step| step.cell).collect(),
            kept: walk.kept.clone(),
            links: Vec::new(),
            path,
            hooks: Vec::new(),
            form: placed.form,
            hub: placed.hub.map(RoomId),
            canyon: placed.canyon.iter().copied().map(RoomId).collect(),
        };
        let cornered = walk.cornered();
        for (place, step) in walk.steps.iter().enumerate() {
            let atrium = walk.hooks.iter().find(|(at, _)| *at == place);
            let mut tower = None;
            let mut floor = f64::from(step.storey) * STOREY;
            let (shape, turned, scale) = if cornered.contains(&place) {
                (RoomShape::Chamber, None, Scale::Drawn)
            } else if place.saturating_add(1) == path {
                (
                    rng.pick(EXIT_SHAPES).copied().unwrap_or(RoomShape::Chamber),
                    None,
                    Scale::Drawn,
                )
            } else if let Some(&(_, upper)) = atrium {
                let balcony = walk.steps.get(upper).and_then(|up| {
                    Side::ALL
                        .into_iter()
                        .find(|&s| step.cell.beside(s) == up.cell)
                });
                (RoomShape::Atrium, balcony, Scale::Drawn)
            } else if placed.lake == Some(place) {
                (RoomShape::Lake, None, Scale::Great)
            } else if placed.canyon.contains(&place) {
                (RoomShape::Court, None, Scale::Great)
            } else if placed.hub == Some(place) {
                let shape = if has.sky == Sky::There && rng.chance(1, 2) {
                    RoomShape::Court
                } else {
                    RoomShape::Hall
                };
                (shape, None, Scale::Great)
            } else if let Some((shape, side, climbs, storey)) = walk
                .through(place)
                .filter(|_| walk.hooks.iter().all(|&(_, upper)| upper != place))
                .and_then(|way| way.room(rng))
            {
                tower = climbs;
                floor = f64::from(storey) * STOREY;
                (shape, Some(side), Scale::Drawn)
            } else if place > 0 && rng.chance(JUNCTION_CHANCE, CHANCES) {
                (RoomShape::Junction, None, Scale::Drawn)
            } else {
                (Self::shape(has, rng), None, Scale::Drawn)
            };
            let mut room = Self::room(step.cell, shape, floor, place, scale, turned, rng);
            // A tower's head is over its upper doorway, a storey or two above its floor.
            if let Some(climbs) = tower {
                room.height = climbs.rise + TOWER_HEAD;
            }
            room.tower = tower;
            if place.saturating_add(1) == path && has.exit == ExitBy::Passage {
                room.half = room.half.map(|half| half.min(EXIT_BY_PASSAGE_HALF));
            }
            plan.rooms.push(room);
        }
        for (place, pair) in walk.steps.windows(2).enumerate() {
            let [from, to] = pair else { continue };
            let Some(heading) = from.cell.heading_to(to.cell) else {
                continue;
            };
            plan.links.push(Link {
                from: RoomId(place),
                to: RoomId(place.saturating_add(1)),
                heading,
                doorway: Self::doorway(rng),
                climb: Climb::Stairs,
                span: Span::Corridor,
                form: Form::of(heading, rng),
                over: [0.0, 0.0],
            });
        }
        for &(atrium, upper) in &walk.hooks {
            let Some(room) = plan.rooms.get(atrium) else {
                continue;
            };
            plan.links.push(Link {
                from: RoomId(upper),
                to: RoomId(atrium),
                heading: Heading::Wall(room.turned.opposite()),
                doorway: Doorway::Arch,
                climb: Climb::Stairs,
                span: Span::Corridor,
                form: Form::draw(rng),
                over: [0.0, 0.0],
            });
            plan.hooks.push((RoomId(atrium), RoomId(upper)));
        }
        Ok(plan)
    }

    /// A shape for a room that is not the exit's nor an atrium.
    fn shape(has: Has, rng: &mut Rng) -> RoomShape {
        let mut shapes = vec![
            RoomShape::Hall,
            RoomShape::Chamber,
            RoomShape::Split,
            RoomShape::Cross,
            RoomShape::Vault,
            RoomShape::Diamond,
            RoomShape::Gallery,
        ];
        match has.liquid {
            Liquid::Water | Liquid::Harmful => shapes.push(RoomShape::Pit),
            Liquid::Missing => {}
        }
        match has.sky {
            Sky::There => shapes.push(RoomShape::Court),
            Sky::Missing => {}
        }
        rng.pick(&shapes).copied().unwrap_or(RoomShape::Hall)
    }

    /// A room of `shape` at `cell`, its size drawn by `rng`: now and then a great room, as
    /// wide as its cell holds, more often for a courtyard, which is then an open place, so
    /// that great rooms stand beside ordinary ones, open beside cramped (Romero's contrast);
    /// a junction, a corridor's turn, an arcade and a tower are their own size. It is turned
    /// to `turned`, or to a side drawn by `rng`.
    fn room(
        cell: Cell,
        shape: RoomShape,
        floor: f64,
        depth: usize,
        scale: Scale,
        turned: Option<Side>,
        rng: &mut Rng,
    ) -> RoomPlan {
        let great_chance = match shape {
            RoomShape::Court => GREAT_COURT_CHANCE,
            RoomShape::Hall
            | RoomShape::Chamber
            | RoomShape::Pit
            | RoomShape::Split
            | RoomShape::Cross
            | RoomShape::Vault
            | RoomShape::Atrium
            | RoomShape::Diamond
            | RoomShape::Gallery => GREAT_CHANCE,
            RoomShape::Junction | RoomShape::Turn | RoomShape::Tower | RoomShape::Arcade => 0,
            RoomShape::Lake => CHANCES,
        };
        let great = scale == Scale::Great || rng.chance(great_chance, CHANCES);
        let halves = match shape {
            RoomShape::Junction => JUNCTION_HALVES,
            RoomShape::Turn => &[TURN_HALF],
            RoomShape::Tower => &[TOWER_HALF],
            RoomShape::Arcade => &[ARCADE_ACROSS],
            _ if great => GREAT_HALVES,
            RoomShape::Hall | RoomShape::Court | RoomShape::Vault | RoomShape::Gallery => HALVES,
            RoomShape::Chamber
            | RoomShape::Pit
            | RoomShape::Split
            | RoomShape::Cross
            | RoomShape::Atrium
            | RoomShape::Lake
            | RoomShape::Diamond => WIDE_HALVES,
        };
        let turned = match turned {
            Some(side) => side,
            None => rng.pick(&Side::ALL).copied().unwrap_or(Side::East),
        };
        let mut half = || rng.pick(halves).copied().unwrap_or(SPARE_HALF);
        // Long toward the side it is turned to.
        let long = |across: f64, along: f64| {
            if turned.along_x() {
                [along, across]
            } else {
                [across, along]
            }
        };
        let half = match shape {
            // A chamber is as wide as it is long, so its eight sides are even.
            RoomShape::Chamber
            | RoomShape::Junction
            | RoomShape::Turn
            | RoomShape::Tower
            | RoomShape::Diamond => {
                let both = half();
                [both, both]
            }
            RoomShape::Arcade => long(half(), ARCADE_LONG),
            RoomShape::Gallery => {
                let across = half();
                long(
                    across,
                    rng.pick(GALLERY_LONG).copied().unwrap_or(SPARE_HALF),
                )
            }
            RoomShape::Hall
            | RoomShape::Pit
            | RoomShape::Split
            | RoomShape::Court
            | RoomShape::Cross
            | RoomShape::Vault
            | RoomShape::Atrium
            | RoomShape::Lake => [half(), half()],
        };
        let raised = if great { GREAT_RISE } else { 0.0 };
        let height = raised
            + match shape {
                RoomShape::Split => SPLIT_HEIGHT,
                RoomShape::Court | RoomShape::Lake => COURT_HEIGHT,
                RoomShape::Vault => VAULT_HEIGHT,
                RoomShape::Atrium => STOREY + ATRIUM_UPPER,
                RoomShape::Junction => JUNCTION_HEIGHT,
                RoomShape::Turn => TURN_HEIGHT,
                RoomShape::Arcade => ARCADE_HEIGHT,
                RoomShape::Tower => STOREY + TOWER_HEAD,
                RoomShape::Hall
                | RoomShape::Chamber
                | RoomShape::Pit
                | RoomShape::Cross
                | RoomShape::Diamond
                | RoomShape::Gallery => rng.pick(HEIGHTS).copied().unwrap_or(SPLIT_HEIGHT),
            };
        RoomPlan {
            middle: cell.middle(),
            shape,
            floor,
            half,
            height,
            turned,
            depth,
            role: Role::Way,
            tower: None,
        }
    }

    /// What stands in a passage of the path.
    fn doorway(rng: &mut Rng) -> Doorway {
        if rng.chance(ARCH_CHANCE, CHANCES) {
            Doorway::Arch
        } else if rng.chance(DOOR_CHANCE, CHANCES) {
            Doorway::Door
        } else {
            Doorway::Open
        }
    }

    /// Whether a room is in `cell`'s column, or a passage on the diagonal crosses it.
    fn taken(&self, cell: Cell) -> bool {
        self.cells.contains(&cell) || self.kept.contains(&cell)
    }

    /// Adds a room of `role` off one of `parents`, on its storey, in a free column beside
    /// it, joined by a passage with `doorway`; `None` when none of them has a free column
    /// beside it. The shape is one of `shapes`.
    pub(crate) fn sprout(
        &mut self,
        parents: &[RoomId],
        shapes: &[RoomShape],
        role: Role,
        doorway: Doorway,
        rng: &mut Rng,
    ) -> Option<RoomId> {
        let mut order = parents.to_vec();
        rng.shuffle(&mut order);
        let (parent, side, cell) = order.into_iter().find_map(|parent| {
            let at = *self.cells.get(parent.0)?;
            let mut sides = Side::ALL;
            rng.shuffle(&mut sides);
            let side = sides.into_iter().find(|&side| {
                let beside = at.beside(side);
                beside.in_reach() && !self.taken(beside) && self.side_free(parent, side)
            })?;
            Some((parent, side, at.beside(side)))
        })?;
        let from = self.rooms.get(parent.0)?;
        let floor = from.door_floor(Heading::Wall(side));
        let depth = from.depth.saturating_add(1);
        let shape = rng.pick(shapes).copied().unwrap_or(RoomShape::Hall);
        let id = RoomId(self.rooms.len());
        let mut room = Self::room(cell, shape, floor, depth, Scale::Drawn, None, rng);
        room.role = role;
        self.cells.push(cell);
        self.rooms.push(room);
        self.links.push(Link {
            from: parent,
            to: id,
            heading: Heading::Wall(side),
            doorway,
            climb: Climb::Stairs,
            span: Span::Corridor,
            form: Form::draw(rng),
            over: [0.0, 0.0],
        });
        Some(id)
    }

    /// Whether no passage leaves `room` by `side`, and it is no atrium's balcony, whose
    /// passage is the hook's alone.
    fn side_free(&self, room: RoomId, side: Side) -> bool {
        let Some(plan) = self.rooms.get(room.0) else {
            return false;
        };
        let balcony = plan.shape == RoomShape::Atrium && plan.turned == side;
        // A room that leads one way through has no wall to spare.
        let through = plan.door_walls().is_some();
        !balcony && !through && self.doors_of(room.0).iter().all(|door| door.side != side)
    }

    /// Joins up to [`MOST_LOOPS`] pairs of rooms in columns side by side that no passage
    /// joins yet, a storey apart at most, for which `allowed` says yes: each passage closes a
    /// loop. The exit's room is left as it is: the level ends there.
    pub(crate) fn close_loops(&mut self, allowed: impl Fn(RoomId, RoomId) -> bool, rng: &mut Rng) {
        let exit = RoomId(self.path.saturating_sub(1));
        let mut pairs = Vec::new();
        for (a, &cell) in self.cells.iter().enumerate() {
            for side in [Side::East, Side::North] {
                let Some(b) = self
                    .cells
                    .iter()
                    .position(|&other| other == cell.beside(side))
                else {
                    continue;
                };
                pairs.push((RoomId(a), RoomId(b), side));
            }
        }
        rng.shuffle(&mut pairs);
        let mut added = 0;
        for (a, b, side) in pairs {
            if added >= MOST_LOOPS {
                break;
            }
            let joined = self
                .links
                .iter()
                .any(|link| (link.from, link.to) == (a, b) || (link.from, link.to) == (b, a));
            let (Some(ra), Some(rb)) = (self.rooms.get(a.0), self.rooms.get(b.0)) else {
                continue;
            };
            let heading = Heading::Wall(side);
            let climb = (ra.door_floor(heading) - rb.door_floor(heading.opposite())).abs();
            let usable = !joined
                && a != exit
                && b != exit
                && climb <= STOREY
                && self.side_free(a, side)
                && self.side_free(b, side.opposite())
                && allowed(a, b);
            if usable {
                self.links.push(Link {
                    from: a,
                    to: b,
                    heading,
                    doorway: Doorway::Arch,
                    climb: Climb::Stairs,
                    span: Span::Corridor,
                    form: Form::draw(rng),
                    over: [0.0, 0.0],
                });
                added = added.saturating_add(1);
            }
        }
    }

    /// Gives a lift, with the chance [`LIFT_CHANCE`] in [`CHANCES`], to each straight
    /// passage that climbs a storey or more between its rooms' doorways: a lift's shaft is the
    /// passage's whole length between its landings.
    pub(crate) fn lifts(&mut self, rng: &mut Rng) {
        let rooms = &self.rooms;
        for link in &mut self.links {
            let (Some(from), Some(to)) = (rooms.get(link.from.0), rooms.get(link.to.0)) else {
                continue;
            };
            let climb =
                (from.door_floor(link.heading) - to.door_floor(link.heading.opposite())).abs();
            // A lift is a box on the axes, as the playability check and the bots take it, so
            // none goes on the diagonal.
            let square = matches!(link.heading, Heading::Wall(_));
            if square
                && link.form == Form::Straight
                && climb >= STOREY
                && rng.chance(LIFT_CHANCE, CHANCES)
            {
                link.climb = Climb::Lift;
            }
        }
    }

    /// Shrinks rooms until every passage holds its form and what it climbs, stairs and their
    /// landings (`Form::least_length`): two great rooms side by side are close, which a
    /// passage on one floor takes as an arch in a thick wall and one between floors cannot.
    /// The larger of the two rooms gives way, a step of [`FIT_STEP`] at a time, down to its
    /// shape's least, and then the other. A bent passage whose bends do not keep in front of
    /// its rooms' walls ([`Plan::bends_in_front`]), or that still does not fit, is made
    /// straight, its rooms given back the size they had before it, and fitted again. A bent
    /// passage a later fit shrank a room under is made straight at the end.
    pub(crate) fn fit_passages(&mut self) {
        for index in 0..self.links.len() {
            let sizes: Vec<[f64; 2]> = self.rooms.iter().map(|room| room.half).collect();
            for _ in 0..FIT_TRIES {
                let Some(&link) = self.links.get(index) else {
                    break;
                };
                let in_front = self.bends_in_front(&link);
                if in_front && self.shortfall(&link).is_none_or(|short| short <= 0.0) {
                    break;
                }
                let (Some(from), Some(to)) =
                    (self.rooms.get(link.from.0), self.rooms.get(link.to.0))
                else {
                    break;
                };
                let larger_first = match link.heading {
                    Heading::Wall(side) => from.reach(side) >= to.reach(side.opposite()),
                    Heading::Corner(_) => from.half >= to.half,
                };
                let (larger, smaller) = if larger_first {
                    (link.from, link.to)
                } else {
                    (link.to, link.from)
                };
                if in_front
                    && (self.shrink(larger, link.heading) || self.shrink(smaller, link.heading))
                {
                    continue;
                }
                // A passage that does not fit runs straight, between doorways in the middles of
                // their walls, which always keeps in front of them.
                let plain = link.form == Form::Straight && link.over == [0.0, 0.0];
                match self.links.get_mut(index) {
                    Some(bent) if !plain => {
                        bent.form = Form::Straight;
                        bent.over = [0.0, 0.0];
                    }
                    Some(_) | None => break,
                }
                for id in [link.from, link.to] {
                    if let (Some(room), Some(&half)) = (self.rooms.get_mut(id.0), sizes.get(id.0)) {
                        room.half = half;
                    }
                }
            }
        }
        for index in 0..self.links.len() {
            let Some(&link) = self.links.get(index) else {
                break;
            };
            if !self.bends_in_front(&link)
                && let Some(bent) = self.links.get_mut(index)
            {
                bent.form = Form::Straight;
                bent.over = [0.0, 0.0];
            }
        }
    }

    /// Whether `link`'s bends keep in front of the walls of both its rooms, [`BEND_ROCK`] from
    /// their ends, and clear of a passage on the diagonal out of a cut corner of either; and
    /// whether each doorway off the middle is still where its wall is whole
    /// ([`RoomPlan::door_reach`]). A passage on another wall of the room keeps in front of that
    /// wall, so no two passages meet outside a room.
    fn bends_in_front(&self, link: &Link) -> bool {
        let Heading::Wall(side) = link.heading else {
            return true;
        };
        let reach = link.form.reach_aside(link.over) + BEND_ROCK;
        let [first, second] = link.over;
        [(link.from, side, first), (link.to, side.opposite(), second)]
            .into_iter()
            .all(|(id, wall, over)| {
                let Some(room) = self.rooms.get(id.0) else {
                    return false;
                };
                let [across, _] = wall.across();
                let corners = if self.corners_of(id.0).is_empty() {
                    0.0
                } else {
                    CORNER_CLEAR
                };
                // A doorway off the middle stays where its wall is whole, as the room is now:
                // a room shrunk since its doorways were placed may have brought a cut corner
                // or a wall's end closer.
                reach + corners <= room.reach(across) && over.abs() <= room.door_reach(wall)
            })
    }

    /// How long `link`'s passage is, doorway to doorway, in steps of its heading's
    /// [`Heading::facing`]; `None` for a link to a room the plan does not have.
    pub(crate) fn length_of(&self, link: &Link) -> Option<f64> {
        let (from, to) = (self.rooms.get(link.from.0)?, self.rooms.get(link.to.0)?);
        let [fx, fy] = link.heading.facing();
        let [ax, ay] = from.door_at(link.heading);
        let [bx, by] = to.door_at(link.heading.opposite());
        Some(((bx - ax) * fx + (by - ay) * fy) / (fx * fx + fy * fy))
    }

    /// How much shorter `link`'s passage is than its form and the stairs and landings of its
    /// climb need (`Form::least_length`), 0 or less when it holds them; `None` for a link to
    /// a room the plan does not have.
    pub(crate) fn shortfall(&self, link: &Link) -> Option<f64> {
        let (from, to) = (self.rooms.get(link.from.0)?, self.rooms.get(link.to.0)?);
        let climb = (from.door_floor(link.heading) - to.door_floor(link.heading.opposite())).abs();
        Some(link.form.least_length(climb, link.over) - self.length_of(link)?)
    }

    /// Shrinks the room `id` by [`FIT_STEP`] along `heading`'s axis, and across it too for a
    /// shape that is square; whether it was larger than its shape's least. A heading on the
    /// diagonal is a chamber's, which is square.
    fn shrink(&mut self, id: RoomId, heading: Heading) -> bool {
        let Some(room) = self.rooms.get_mut(id.0) else {
            return false;
        };
        let least = room.shape.least_half();
        let axis = match heading {
            Heading::Wall(side) => usize::from(!side.along_x()),
            Heading::Corner(_) => 0,
        };
        let Some(&half) = room.half.get(axis) else {
            return false;
        };
        if half - FIT_STEP < least {
            return false;
        }
        match room.shape {
            // Built to their size: a corridor's turn, an arcade's run of arches, a tower's
            // stairs.
            RoomShape::Turn | RoomShape::Tower | RoomShape::Arcade => return false,
            RoomShape::Chamber | RoomShape::Junction | RoomShape::Diamond => {
                room.half = room.half.map(|h| (h - FIT_STEP).max(least));
            }
            RoomShape::Hall
            | RoomShape::Pit
            | RoomShape::Split
            | RoomShape::Court
            | RoomShape::Cross
            | RoomShape::Vault
            | RoomShape::Atrium
            | RoomShape::Lake
            | RoomShape::Gallery => {
                if let Some(h) = room.half.get_mut(axis) {
                    *h -= FIT_STEP;
                }
            }
        }
        true
    }

    /// Opens the passages between the canyon's courtyards: as wide as the narrower and up to
    /// its sky, so the run reads as one place outdoors. A passage that holds a door or a lock
    /// is a corridor, and a canyon none of whose passages opens, all of them locked, is no
    /// canyon: the level takes the hook form, its courtyards great courtyards still.
    pub(crate) fn open_canyon(&mut self) {
        let canyon = self.canyon.clone();
        let rooms = &self.rooms;
        let mut opened = false;
        for link in &mut self.links {
            let both = canyon.contains(&link.from) && canyon.contains(&link.to);
            let plain = matches!(link.doorway, Doorway::Open | Doorway::Arch);
            let level = match (rooms.get(link.from.0), rooms.get(link.to.0)) {
                (Some(a), Some(b)) => (a.floor - b.floor).abs() < f64::EPSILON,
                _ => false,
            };
            if both && plain && level {
                link.span = Span::Open;
                link.doorway = Doorway::Open;
                link.form = Form::Straight;
                opened = true;
            }
        }
        if self.form == LevelForm::Canyon && !opened {
            self.form = LevelForm::Hook;
            self.canyon.clear();
        }
    }

    /// The room `id` names.
    pub(crate) fn room_of(&self, id: RoomId) -> Option<&RoomPlan> {
        self.rooms.get(id.0)
    }

    /// The middle of the doorway a player comes into the room at `place` by: the passage that
    /// reaches it, or for the start the first it leaves by.
    pub(crate) fn entry(&self, place: usize) -> [f64; 2] {
        let heading = self
            .links
            .iter()
            .find(|link| link.to.place() == place)
            .map(|link| link.heading.opposite())
            .or_else(|| self.headings_of(place).first().copied())
            .unwrap_or(Heading::Wall(Side::East));
        let Some(room) = self.rooms.get(place) else {
            return [0.0, 0.0];
        };
        let door = self
            .links
            .iter()
            .find(|link| link.to.place() == place)
            .and_then(|link| link.door_at(place));
        door.map_or_else(|| room.door_at(heading), |door| room.wall_door_at(door))
    }

    /// The ways out of the room at `place`: every passage it has, by wall or by cut corner.
    pub(crate) fn headings_of(&self, place: usize) -> Vec<Heading> {
        self.links
            .iter()
            .filter_map(|link| link.heading_at(place))
            .collect()
    }

    /// The cut corners of the room at `place` that a passage leaves by.
    pub(crate) fn corners_of(&self, place: usize) -> Vec<Corner> {
        self.headings_of(place)
            .into_iter()
            .filter_map(|heading| match heading {
                Heading::Corner(corner) => Some(corner),
                Heading::Wall(_) => None,
            })
            .collect()
    }

    /// The rock the level is taken out of: each room's cell, and around each passage on the
    /// diagonal, which crosses cells that hold no room, [`CORNER_ROCK`] of it.
    pub(crate) fn rock(&self) -> Vec<DBounds> {
        let mut blocks: Vec<DBounds> = self.cells.iter().map(|cell| cell.block()).collect();
        for link in &self.links {
            if let Heading::Corner(_) = link.heading
                && let Some(shell) =
                    Passage::of(self, link).and_then(|passage| passage.shell(CORNER_ROCK))
            {
                blocks.push(shell);
            }
        }
        blocks
    }

    /// The sides of the room at `place` whose doorways take no frame: a secret door's, which
    /// a frame would show, a lift passage's, which is open to its full height, and a canyon's
    /// opening, which is as wide as its courtyards.
    pub(crate) fn unframed(&self, place: usize) -> Vec<Side> {
        self.links
            .iter()
            .filter_map(|link| {
                let side = link.wall_at(place)?;
                let open = link.doorway == Doorway::Secret
                    || link.climb == Climb::Lift
                    || link.span == Span::Open;
                open.then_some(side)
            })
            .collect()
    }

    /// The sides of the room at `place` open to the room beside as wide as the narrower of the
    /// two, a canyon's.
    pub(crate) fn open_sides(&self, place: usize) -> Vec<Side> {
        self.links
            .iter()
            .filter(|link| link.span == Span::Open)
            .filter_map(|link| link.wall_at(place))
            .collect()
    }

    /// The doorways in the walls of the room at `place`.
    pub(crate) fn doors_of(&self, place: usize) -> Vec<WallDoor> {
        self.links
            .iter()
            .filter_map(|link| link.door_at(place))
            .collect()
    }

    /// The middle of each doorway of the room at `place`, by wall or by cut corner.
    pub(crate) fn door_points(&self, place: usize) -> Vec<[f64; 2]> {
        let Some(room) = self.rooms.get(place) else {
            return Vec::new();
        };
        self.links
            .iter()
            .filter_map(|link| match link.door_at(place) {
                Some(door) => Some(room.wall_door_at(door)),
                None => link.heading_at(place).map(|heading| room.door_at(heading)),
            })
            .collect()
    }

    /// Moves the doorways of passages through walls off the middles of their walls, each with
    /// the chance [`OFFSET_CHANCE`] in [`CHANCES`], as far as each room's [`RoomPlan::door_reach`]
    /// lets it. A passage whose doorways are no longer opposite each other bends: a straight
    /// one becomes an elbow toward the second doorway. A canyon's opening, as wide as its
    /// courtyards, stays where it is.
    pub(crate) fn place_doorways(&mut self, rng: &mut Rng) {
        let rooms = &self.rooms;
        for link in &mut self.links {
            let Heading::Wall(side) = link.heading else {
                continue;
            };
            if link.span == Span::Open {
                continue;
            }
            let ends = [(link.from, side), (link.to, side.opposite())];
            let mut offsets = [0.0; 2];
            for ((id, wall), offset) in ends.into_iter().zip(&mut offsets) {
                let Some(room) = rooms.get(id.0) else {
                    continue;
                };
                let reach = room.door_reach(wall);
                let fits: Vec<f64> = DOOR_OFFSETS
                    .iter()
                    .copied()
                    .filter(|at| at.abs() <= reach)
                    .collect();
                if rng.chance(OFFSET_CHANCE, CHANCES)
                    && let Some(&at) = rng.pick(&fits)
                {
                    *offset = at;
                }
            }
            let [first, second] = offsets;
            // The second room's wall faces back along the passage.
            link.over = [first, -second];
            let [a, b] = link.over;
            if link.form == Form::Straight && (a - b).abs() > 0.0 {
                link.form = Form::Elbow(if b > a { Lean::Left } else { Lean::Right });
            }
        }
    }

    /// How many loops the passages make: one for each passage more than a tree of the rooms
    /// has.
    pub(crate) fn loops(&self) -> usize {
        self.links
            .len()
            .saturating_add(1)
            .saturating_sub(self.rooms.len())
    }

    /// How many floors the level is on: each storey a room's floor or an atrium's balcony is
    /// on.
    pub(crate) fn floors(&self) -> usize {
        let mut heights: Vec<f64> = Vec::new();
        for room in &self.rooms {
            heights.push(room.floor);
            if room.shape == RoomShape::Atrium {
                heights.push(room.floor + STOREY);
            }
        }
        heights.sort_by(f64::total_cmp);
        heights.dedup_by(|a, b| (*a - *b).abs() < STOREY - RAISE / 2.0);
        heights.len()
    }
}
