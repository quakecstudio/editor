// SPDX-License-Identifier: GPL-3.0-or-later

//! One room or one passage on its own (L-49): the shapes the level maker builds, for a map
//! that is being built by hand or by an agent. A room is its own block of rock with its space
//! taken out, sealed but for the doorways asked for; a passage joins two doorways, with stairs
//! where their floors differ. Rooms and passages that meet at a doorway seal each other.

use qs_map::{Brush, Surface, TexDef};
use qs_units::{DBounds, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::layout::{Doorway, Form, Heading, RoomPlan, STOREY, Side, WallDoor};
use crate::mass::Mass;
use crate::mission::{KeyColour, Role};
use crate::passage::Passage;
use crate::rng::Rng;
use crate::rooms::RoomPart;
use crate::rooms::{Block, Part, Room};
use crate::theme::{Hazard, surface};
use crate::theme::{Paints, WorldType};
use crate::{GenError, RoomShape};

/// The grid a room's and a passage's numbers are on: every corner the kit makes is then on
/// whole units (MAP-3.3).
pub(crate) const KIT_GRID: f64 = 16.0;
/// The thinnest a shell's rock is around its space.
pub const KIT_MIN_WALL: f64 = 32.0;
/// The thickest a shell's rock is around its space.
pub(crate) const KIT_MAX_WALL: f64 = 256.0;
/// How thick a shell's rock is when none is asked for.
pub const KIT_WALL: f64 = 64.0;
/// The widest a room's half-width may be.
pub(crate) const KIT_MAX_HALF: f64 = 1024.0;
/// The highest a room may be, floor to ceiling.
pub(crate) const KIT_MAX_HEIGHT: f64 = 1024.0;
/// The longest a passage may be.
pub(crate) const KIT_MAX_LENGTH: f64 = 2048.0;
/// The most a passage may climb between its ends' floors.
pub(crate) const KIT_MAX_CLIMB: f64 = 512.0;

/// The least half-width and the least height of each shape: what stands in it needs them.
const SMALL_HALF: f64 = 192.0;
const WIDE_HALF: f64 = 224.0;
const LOW_HEIGHT: f64 = 192.0;
const VAULT_HEIGHT: f64 = 224.0;
const HIGH_HEIGHT: f64 = 256.0;
/// A junction holds a doorway and its frame on each side: half a passage's width, 56, and a
/// frame's 16, with room to spare.
pub(crate) const JUNCTION_HALF: f64 = 96.0;
/// A lake's walk around its water, and the water: its least half-width.
const LAKE_HALF: f64 = 288.0;
/// An atrium's balcony is a storey up, and a doorway's height above it.
const ATRIUM_HEIGHT: f64 = STOREY + LOW_HEIGHT;
/// A corridor turning a corner: its arms reach out from the turn to its doorways. And its
/// height: a doorway's and its frame's, with room to spare.
const TURN_HALF: f64 = 160.0;
const TURN_HEIGHT: f64 = 160.0;
/// An arcade is as narrow as a doorway and its frame, and high enough for its arches over a
/// doorway's height.
const ARCADE_HALF: f64 = 80.0;
const ARCADE_HEIGHT: f64 = 176.0;
/// A stair tower holds its ring of stairs round its pillar, and climbs a storey with a
/// doorway's height and more over its landing.
const TOWER_HALF: f64 = 192.0;
const TOWER_HEIGHT: f64 = STOREY + LOW_HEIGHT;

impl RoomShape {
    /// Every shape.
    pub const ALL: [Self; 15] = [
        Self::Hall,
        Self::Chamber,
        Self::Pit,
        Self::Split,
        Self::Court,
        Self::Cross,
        Self::Vault,
        Self::Atrium,
        Self::Junction,
        Self::Lake,
        Self::Turn,
        Self::Tower,
        Self::Arcade,
        Self::Diamond,
        Self::Gallery,
    ];

    /// The walls a room of the shape turned to `turned` has its only doorways on: a
    /// corridor's turn's on that side and a quarter turn anticlockwise, an arcade's and a stair
    /// tower's on that side and across from it; `None` for a shape that takes a doorway on any
    /// wall. The kit's stair tower climbs a storey to its doorway on `turned`.
    #[must_use]
    pub const fn door_walls(self, turned: Side) -> Option<[Side; 2]> {
        match self {
            Self::Turn => Some([turned, turned.left()]),
            Self::Arcade | Self::Tower => Some([turned, turned.opposite()]),
            Self::Hall
            | Self::Chamber
            | Self::Pit
            | Self::Split
            | Self::Court
            | Self::Cross
            | Self::Vault
            | Self::Atrium
            | Self::Junction
            | Self::Lake
            | Self::Diamond
            | Self::Gallery => None,
        }
    }

    /// The least half-width a room of the shape has, in x and in y.
    #[must_use]
    pub const fn least_half(self) -> f64 {
        match self {
            Self::Hall | Self::Court | Self::Vault | Self::Gallery => SMALL_HALF,
            Self::Chamber
            | Self::Pit
            | Self::Split
            | Self::Cross
            | Self::Atrium
            | Self::Diamond => WIDE_HALF,
            Self::Junction => JUNCTION_HALF,
            Self::Lake => LAKE_HALF,
            Self::Turn => TURN_HALF,
            Self::Tower => TOWER_HALF,
            Self::Arcade => ARCADE_HALF,
        }
    }

    /// The least height a room of the shape has, floor to ceiling.
    #[must_use]
    pub const fn least_height(self) -> f64 {
        match self {
            Self::Hall
            | Self::Chamber
            | Self::Pit
            | Self::Cross
            | Self::Junction
            | Self::Diamond
            | Self::Gallery => LOW_HEIGHT,
            Self::Vault => VAULT_HEIGHT,
            Self::Turn => TURN_HEIGHT,
            Self::Tower => TOWER_HEIGHT,
            Self::Arcade => ARCADE_HEIGHT,
            Self::Split | Self::Court | Self::Lake => HIGH_HEIGHT,
            Self::Atrium => ATRIUM_HEIGHT,
        }
    }
}

/// The textures a room or a passage is painted with, by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Textures {
    /// The walls.
    pub wall: String,
    /// The floors.
    pub floor: String,
    /// The ceilings.
    pub ceiling: String,
    /// Pillars, steps, frames and platforms' sides.
    pub trim: String,
    /// Doors.
    pub door: String,
    /// What a pit holds; a pit needs one.
    pub liquid: Option<String>,
    /// The sky; a courtyard needs one.
    pub sky: Option<String>,
    /// What lights a room's walls.
    pub wall_lights: WallLights,
}

/// What lights a room's walls, where a theme has a say: a base is lit electrically.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WallLights {
    /// Torches, where the game has them.
    #[default]
    Torches,
    /// Lights with nothing to see.
    Lamps,
}

impl Textures {
    /// The textures of a theme chosen by `seed` from the names in `names`, as a generated
    /// level's are: one seed, one choice. A room of `shape` that is a lake has a water for its
    /// liquid, whatever the theme's pits hold.
    ///
    /// # Errors
    ///
    /// [`GenError::NoTextures`] when `names` holds no plain texture.
    pub fn themed(names: &[String], seed: u64, shape: Option<RoomShape>) -> Result<Self, GenError> {
        let paints = Paints::choose(names, &mut Rng::new(seed))?;
        let name = |surface: &Surface| String::from_utf8_lossy(&surface.texture).into_owned();
        let liquid = if shape == Some(RoomShape::Lake) {
            &paints.water
        } else {
            &paints.liquid
        };
        Ok(Self {
            wall: name(&paints.wall),
            floor: name(&paints.floor),
            ceiling: name(&paints.ceiling),
            trim: name(&paints.trim),
            door: name(&paints.door),
            liquid: liquid.as_ref().map(name),
            sky: paints.sky.as_ref().map(name),
            wall_lights: match paints.world {
                WorldType::Medieval | WorldType::Metal => WallLights::Torches,
                WorldType::Base => WallLights::Lamps,
            },
        })
    }
}

impl From<&Textures> for Paints {
    fn from(textures: &Textures) -> Self {
        let surface = |name: &str| Surface {
            texture: name.as_bytes().to_vec(),
            texdef: TexDef::Standard {
                shift: [0.0, 0.0],
                rotate: 0.0,
                scale: [1.0, 1.0],
            },
        };
        Self::named(
            surface(&textures.wall),
            surface(&textures.floor),
            surface(&textures.ceiling),
            surface(&textures.trim),
            surface(&textures.door),
            textures.liquid.as_deref().map(surface),
            textures.sky.as_deref().map(surface),
        )
    }
}

/// How a passage's or a doorway's top is shaped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Arch {
    /// Square.
    #[default]
    Square,
    /// Its upper corners cut at half a right angle.
    #[serde(rename = "arch")]
    Cut,
}

/// What stands in a passage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Door {
    /// Nothing.
    #[default]
    None,
    /// A door that opens when walked up to.
    #[serde(rename = "door")]
    Plain,
    /// A door that needs the silver key, or in a Hexen II project the puzzle piece `piece` names.
    Locked,
}

/// A room to build.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomKit {
    /// Its shape.
    pub shape: RoomShape,
    /// Its middle, in x and y.
    pub middle: [f64; 2],
    /// Its floor; the lower one of a room on two levels.
    pub floor: f64,
    /// Half its width in x and in y.
    pub half: [f64; 2],
    /// Floor to ceiling.
    pub height: f64,
    /// The side it is turned to: the raised part of a room on two levels is on it, a vault's
    /// ridge and a cross's higher aisle run toward it.
    pub turned: Side,
    /// The sides it has a doorway on.
    pub doors: Vec<Side>,
    /// How its doorways' tops are shaped.
    pub arch: Arch,
    /// How thick the rock around its space is.
    pub wall: f64,
    /// The parts it is dressed with on top of its shape; a part its shape does not take is
    /// passed over.
    pub parts: Vec<RoomPart>,
}

/// A doorway of a room built: where a passage to it starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    /// The side of the room it is on.
    pub side: Side,
    /// The middle of the doorway on the shell's outer face, at the floor there.
    pub at: DVec3,
}

/// A room built.
#[derive(Clone, Debug)]
pub struct RoomParts {
    /// Its brushes, for the world.
    pub brushes: Vec<Brush>,
    /// Its doorways.
    pub openings: Vec<Opening>,
    /// Where a player's box stands in it, on its floor and clear of what is built there.
    pub stand: DVec3,
    /// Where other things may stand, each the origin of a box on the floor there.
    pub spots: Vec<DVec3>,
    /// Where its lights hang, each with how bright it is.
    pub lights: Vec<(DVec3, f64)>,
    /// Where torches burn on its walls.
    pub torches: Vec<DVec3>,
}

/// Why a room or a passage cannot be built as asked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KitError {
    /// A number is not a multiple of `KIT_GRID`.
    OffGrid,
    /// The room is smaller than its shape needs, or larger than a room may be.
    Size {
        /// The shape.
        shape: RoomShape,
        /// The least half-width it needs.
        least_half: f64,
        /// The least height it needs.
        least_height: f64,
    },
    /// A chamber, a diamond, a corridor's turn or a stair tower, the shape named, that is not
    /// as wide as it is long.
    NotSquare(RoomShape),
    /// A doorway on a wall a corridor's turn, an arcade or a stair tower has none on.
    Closed(Side),
    /// The wall is thinner than [`KIT_MIN_WALL`] or thicker than `KIT_MAX_WALL`.
    Wall,
    /// A side is given a doorway twice.
    DoorTwice,
    /// A pit with no liquid texture, or a courtyard with no sky texture.
    NeedsTexture(RoomShape),
    /// A passage whose ends are not in line along x or along y, or are one place.
    Askew,
    /// A passage longer than `KIT_MAX_LENGTH`, or that climbs more than `KIT_MAX_CLIMB`.
    TooFar,
    /// A passage too short for the stairs between its floors.
    TooSteep {
        /// The least length that holds them.
        least_length: f64,
    },
    /// Bays asked of a room whose wall is too thin to hold them.
    BayWall {
        /// The least wall that holds them.
        least_wall: f64,
    },
}

impl core::fmt::Display for KitError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::OffGrid => write!(f, "every number must be a multiple of {KIT_GRID}"),
            Self::Size {
                shape,
                least_half,
                least_height,
            } => write!(
                f,
                "a {} is at least {least_half} in each half-width and {least_height} high, \
                 and at most {KIT_MAX_HALF} and {KIT_MAX_HEIGHT}",
                shape.name()
            ),
            Self::NotSquare(shape) => write!(f, "a {} is as wide as it is long", shape.name()),
            Self::Closed(side) => write!(
                f,
                "a turn, an arcade or a tower has no doorway on its {} wall: a turn's are on the \
                 side it is turned to and a quarter turn anticlockwise, an arcade's on that side \
                 and across, and a tower's on that side and across",
                side.name()
            ),
            Self::Wall => write!(f, "a wall is from {KIT_MIN_WALL} to {KIT_MAX_WALL} thick"),
            Self::DoorTwice => f.write_str("a side has one doorway"),
            Self::NeedsTexture(shape) => write!(
                f,
                "a {} needs a {} texture",
                shape.name(),
                match shape {
                    RoomShape::Court => "sky",
                    RoomShape::Lake => "sky and a water",
                    RoomShape::Hall
                    | RoomShape::Chamber
                    | RoomShape::Pit
                    | RoomShape::Split
                    | RoomShape::Cross
                    | RoomShape::Vault
                    | RoomShape::Atrium
                    | RoomShape::Junction
                    | RoomShape::Turn
                    | RoomShape::Tower
                    | RoomShape::Arcade
                    | RoomShape::Diamond
                    | RoomShape::Gallery => "liquid",
                }
            ),
            Self::Askew => {
                f.write_str("a passage's two ends are in line along x or along y, and apart")
            }
            Self::TooFar => write!(
                f,
                "a passage is at most {KIT_MAX_LENGTH} long and climbs at most {KIT_MAX_CLIMB}"
            ),
            Self::BayWall { least_wall } => {
                write!(f, "bays need a wall at least {least_wall} thick")
            }
            Self::TooSteep { least_length } => write!(
                f,
                "the passage is too short for its stairs: it needs a length of {least_length}"
            ),
        }
    }
}

impl core::error::Error for KitError {}

/// Whether every one of `numbers` is on the grid.
fn on_grid(numbers: &[f64]) -> bool {
    numbers.iter().all(|number| {
        let cells = number / KIT_GRID;
        number.is_finite() && (cells - cells.round()).abs() < f64::EPSILON
    })
}

impl RoomKit {
    /// Whether the room can be built as asked with `textures`.
    fn check(&self, textures: &Textures) -> Result<(), KitError> {
        let [mx, my] = self.middle;
        let [hx, hy] = self.half;
        if !on_grid(&[mx, my, hx, hy, self.floor, self.height, self.wall]) {
            return Err(KitError::OffGrid);
        }
        let (least_half, least_height) = (self.shape.least_half(), self.shape.least_height());
        let fits = self
            .half
            .iter()
            .all(|half| (least_half..=KIT_MAX_HALF).contains(half))
            && (least_height..=KIT_MAX_HEIGHT).contains(&self.height);
        if !fits {
            return Err(KitError::Size {
                shape: self.shape,
                least_half,
                least_height,
            });
        }
        if !(KIT_MIN_WALL..=KIT_MAX_WALL).contains(&self.wall) {
            return Err(KitError::Wall);
        }
        let least_wall = RoomPart::BAY_DEPTH + RoomPart::BAY_ROCK;
        let bays = self.parts.contains(&RoomPart::Bays) && RoomPart::Bays.fits(self.shape);
        if bays && self.wall < least_wall {
            return Err(KitError::BayWall { least_wall });
        }
        let twice = self.doors.iter().enumerate().any(|(place, side)| {
            self.doors
                .iter()
                .skip(place.saturating_add(1))
                .any(|s| s == side)
        });
        if twice {
            return Err(KitError::DoorTwice);
        }
        match self.shape {
            RoomShape::Chamber | RoomShape::Diamond | RoomShape::Turn | RoomShape::Tower
                if (hx - hy).abs() > f64::EPSILON =>
            {
                Err(KitError::NotSquare(self.shape))
            }
            RoomShape::Pit if textures.liquid.is_none() => {
                Err(KitError::NeedsTexture(RoomShape::Pit))
            }
            RoomShape::Court if textures.sky.is_none() => {
                Err(KitError::NeedsTexture(RoomShape::Court))
            }
            RoomShape::Lake
                if textures.sky.is_none()
                    || textures
                        .liquid
                        .as_deref()
                        .is_none_or(|name| Hazard::of(&surface(name)) != Hazard::Harmless) =>
            {
                Err(KitError::NeedsTexture(RoomShape::Lake))
            }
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
            | RoomShape::Tower
            | RoomShape::Arcade
            | RoomShape::Diamond
            | RoomShape::Gallery => Ok(()),
        }
    }

    /// Builds the room, painted with `textures`.
    ///
    /// # Errors
    ///
    /// [`GenError::Kit`] for a room that cannot be built as asked; [`GenError::Brush`] should
    /// not happen, and says what could not be made if it does.
    pub fn build(&self, textures: &Textures) -> Result<RoomParts, GenError> {
        self.check(textures).map_err(GenError::Kit)?;
        let paints = Paints::from(textures);
        let plan = RoomPlan {
            middle: self.middle,
            shape: self.shape,
            floor: self.floor,
            half: self.half,
            height: self.height,
            turned: self.turned,
            depth: 0,
            role: Role::Way,
            tower: None,
        };
        if let Some(walls) = plan.door_walls()
            && let Some(&side) = self.doors.iter().find(|side| !walls.contains(side))
        {
            return Err(GenError::Kit(KitError::Closed(side)));
        }
        let doors: Vec<WallDoor> = self
            .doors
            .iter()
            .map(|&side| WallDoor { side, offset: 0.0 })
            .collect();
        let room = Room::new(&plan, Part::Way)
            .in_block(Block::Walls(self.wall))
            .dressed(&self.parts, &doors);
        let [mx, my] = self.middle;
        let [hx, hy] = self.half;
        let [below, above] = room.beyond();
        let mut mass = Mass::of_blocks(
            &[DBounds::new(
                DVec3::new(
                    mx - hx - self.wall,
                    my - hy - self.wall,
                    self.floor - below - self.wall,
                ),
                DVec3::new(
                    mx + hx + self.wall,
                    my + hy + self.wall,
                    self.floor + self.height + above + self.wall,
                ),
            )],
            &paints.wall,
        )?;
        let built = room.build(&mut mass, &paints)?;
        let mut openings = Vec::new();
        let doorway = match self.arch {
            Arch::Square => Doorway::Open,
            Arch::Cut => Doorway::Arch,
        };
        for &side in &self.doors {
            let [fx, fy] = side.facing();
            let reach = plan.reach(side);
            let floor = plan.door_floor(Heading::Wall(side));
            let start = [mx + fx * reach, my + fy * reach];
            Passage::new(start, side, self.wall, [floor, floor], doorway)
                .build(&mut mass, &paints)?;
            let out = reach + self.wall;
            openings.push(Opening {
                side,
                at: DVec3::new(mx + fx * out, my + fy * out, floor),
            });
        }
        let mut brushes = mass.into_brushes();
        brushes.extend(built.solids);
        Ok(RoomParts {
            brushes,
            openings,
            stand: room.stand(),
            spots: built.spots,
            lights: built.lights,
            torches: built.torches,
        })
    }
}

/// A passage to build, between two doorways.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassageKit {
    /// One end: the middle of a doorway, at its floor.
    pub from: DVec3,
    /// The other end.
    pub to: DVec3,
    /// How its top is shaped. A passage with a door is square whatever this says: a door is
    /// a box.
    pub arch: Arch,
    /// What stands in it.
    pub door: Door,
    /// How thick the rock around its space is.
    pub wall: f64,
}

/// A passage built.
#[derive(Clone, Debug)]
pub struct PassageParts {
    /// Its brushes, for the world.
    pub brushes: Vec<Brush>,
    /// Its door's brush, for a `func_door`, when it has one.
    pub door: Option<Brush>,
    /// Where its lights hang, each with how bright it is: one in its middle, and more along a
    /// long one.
    pub lights: Vec<(DVec3, f64)>,
    /// How many steps it climbs.
    pub steps: usize,
}

impl PassageKit {
    /// The side the passage leaves its first end by, and its length; `None` when its ends are
    /// not in line along an axis, or are one place.
    fn run(&self) -> Option<(Side, f64)> {
        let ([ax, ay, _], [bx, by, _]) = (self.from.get(), self.to.get());
        let (dx, dy) = (bx - ax, by - ay);
        let level = |d: f64| d.abs() < f64::EPSILON;
        match (level(dx), level(dy)) {
            (false, true) if dx > 0.0 => Some((Side::East, dx)),
            (false, true) => Some((Side::West, -dx)),
            (true, false) if dy > 0.0 => Some((Side::North, dy)),
            (true, false) => Some((Side::South, -dy)),
            (true, true) | (false, false) => None,
        }
    }

    /// Builds the passage, painted with `textures`.
    ///
    /// # Errors
    ///
    /// [`GenError::Kit`] for a passage that cannot be built as asked; [`GenError::Brush`]
    /// should not happen, and says what could not be made if it does.
    pub fn build(&self, textures: &Textures) -> Result<PassageParts, GenError> {
        let ([ax, ay, az], [bx, by, bz]) = (self.from.get(), self.to.get());
        if !on_grid(&[ax, ay, az, bx, by, bz, self.wall]) {
            return Err(GenError::Kit(KitError::OffGrid));
        }
        if !(KIT_MIN_WALL..=KIT_MAX_WALL).contains(&self.wall) {
            return Err(GenError::Kit(KitError::Wall));
        }
        let (side, length) = self.run().ok_or(GenError::Kit(KitError::Askew))?;
        let climb = (bz - az).abs();
        if length > KIT_MAX_LENGTH || climb > KIT_MAX_CLIMB {
            return Err(GenError::Kit(KitError::TooFar));
        }
        let least_length = Form::Straight.least_length(climb, [0.0, 0.0]);
        if length < least_length {
            return Err(GenError::Kit(KitError::TooSteep { least_length }));
        }
        let doorway = match (self.door, self.arch) {
            (Door::Plain, _) => Doorway::Door,
            (Door::Locked, _) => Doorway::Locked(KeyColour::Silver),
            (Door::None, Arch::Cut) => Doorway::Arch,
            (Door::None, Arch::Square) => Doorway::Open,
        };
        let paints = Paints::from(textures);
        let passage = Passage::new([ax, ay], side, length, [az, bz], doorway);
        let shell = passage
            .shell(self.wall)
            .ok_or(GenError::Kit(KitError::Askew))?;
        let mut mass = Mass::of_blocks(&[shell], &paints.wall)?;
        let passed = passage.build(&mut mass, &paints)?;
        let mut brushes = mass.into_brushes();
        // Each solid of a passage is a step.
        let steps = passed.solids.len();
        brushes.extend(passed.solids);
        Ok(PassageParts {
            brushes,
            door: passed.door.map(|(door, _)| door),
            lights: passed.lights,
            steps,
        })
    }
}
