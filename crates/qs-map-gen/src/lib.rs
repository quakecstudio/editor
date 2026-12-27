// SPDX-License-Identifier: GPL-3.0-or-later

//! The level maker: a random playable map from a seed (L-48).
//!
//! [`Request::generate`] plans a level as OBLIGE does, rooms on a grid joined into a path from
//! the start to the exit with a key and its door on the way, then builds it: each room's cell
//! starts as a block of rock, and every room and passage is taken out of the rock, so the
//! level is sealed by what was never removed. The rooms are the stock shapes of id's levels:
//! a pillared hall, an eight-sided chamber under a stepped dome, a hall around a pit crossed
//! by bridges, a room on two levels, and a courtyard under the sky.
//!
//! One seed gives one level: nothing here reads a clock or the machine.

mod kit;
mod layout;
mod mass;
mod mission;
mod passage;
mod populate;
mod rng;
mod rooms;
mod score;
#[cfg(test)]
mod tests;
mod theme;

use qs_units::{DBounds, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

use qs_map::{Brush, BrushError, Entity, Item, MapError, MapFile};

pub use kit::{
    Arch, Door, KIT_MIN_WALL, KIT_WALL, KitError, Opening, PassageKit, PassageParts, RoomKit,
    RoomParts, Textures, WallLights,
};
use layout::{Doorway, ExitBy, Form, HALF_CELL, Has, Heading, Plan, RoomPlan, WallDoor};
pub use layout::{LevelForm, Side};
use mass::{Coat, Mass};
pub use mission::{LockKind, Report};
use mission::{Mission, Role, Signal};
use passage::Passage;
pub use populate::Roster;
use populate::{Armoury, Depth, Muster, Placed, Skills};
use rng::Rng;
pub use rooms::RoomPart;
use rooms::{Part, Room};
use score::Score;
use theme::Paints;

/// How large a level is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    /// Five rooms.
    Small,
    /// Eight rooms.
    #[default]
    Medium,
    /// Twelve rooms.
    Large,
}

impl Size {
    /// Its name, as a level's default file name holds it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }
}

/// The shape of a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoomShape {
    /// Four pillars in from its corners, the ceiling raised in the middle, pilasters with
    /// torches. At least 192 in each half-width and 192 high.
    Hall,
    /// Eight walls under a dome of two steps, a dais of two steps in the middle; as wide as
    /// long. At least 224 in each half-width and 192 high.
    Chamber,
    /// A walk around a pit of liquid, two bridges crossing in its middle. At least 224 in
    /// each half-width and 192 high.
    Pit,
    /// The part toward the side it is turned to raised by 64, stairs up to it in the middle.
    /// At least 224 in each half-width and 256 high.
    Split,
    /// High walls open to the sky, an obelisk in the middle. At least 192 in each half-width
    /// and 256 high.
    Court,
    /// Two aisles 256 wide through the middle, the one toward the side it is turned to the
    /// higher, a lantern over their crossing. At least 224 in each half-width and 192 high.
    Cross,
    /// A long room under a pitched ceiling, its ridge toward the side it is turned to. At
    /// least 192 in each half-width and 224 high.
    Vault,
    /// Two storeys high, a balcony 128 up along the side it is turned to, whose doorway is at
    /// the balcony and which a player drops from to the floor and does not climb back to. At
    /// least 224 in each half-width and 320 high.
    Atrium,
    /// A small room where a corridor turns: a doorway on any side, a lamp. At least 96 in each
    /// half-width and 192 high.
    Junction,
    /// A courtyard under the sky with a lake of water in its middle and a walk around it; needs
    /// a sky and a water texture. At least 288 in each half-width and 256 high.
    Lake,
    /// A corridor turning a corner, the corner cut at 45 degrees: doorways only on the side it
    /// is turned to and a quarter turn anticlockwise from it; as wide as long. At least 160 in
    /// each half-width and 160 high.
    Turn,
    /// A round stair tower: a ring wall, a pillar in the middle and spiral stairs round it,
    /// climbing 128 from a doorway on the side across from the one it is turned to up to a
    /// doorway on that side; doorways only there; as wide as long. At least 192 in each
    /// half-width and 320 high.
    Tower,
    /// A low corridor under a run of round arches, doorways only on the side it is turned to
    /// and across from it. At least 80 in each half-width and 176 high.
    Arcade,
    /// A hall turned 45 degrees: eight walls, four long ones at 45 degrees and four short ones
    /// 192 long where doorways go; as wide as long. At least 224 in each half-width and 192
    /// high.
    Diamond,
    /// A long hall with its corners cut at 45 degrees, pilasters with torches. At least 192 in
    /// each half-width and 192 high.
    Gallery,
}

impl RoomShape {
    /// Its name, as a summary gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hall => "hall",
            Self::Chamber => "chamber",
            Self::Pit => "pit",
            Self::Split => "split",
            Self::Court => "court",
            Self::Cross => "cross",
            Self::Vault => "vault",
            Self::Atrium => "atrium",
            Self::Junction => "junction",
            Self::Lake => "lake",
            Self::Turn => "turn",
            Self::Tower => "tower",
            Self::Arcade => "arcade",
            Self::Diamond => "diamond",
            Self::Gallery => "gallery",
        }
    }
}

/// The entity classes the game defines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Classes {
    /// Not known: every class of id's game is taken to be there.
    #[default]
    Any,
    /// These, by classname.
    Named(BTreeSet<String>),
}

impl Classes {
    /// Whether the game defines `classname`.
    #[must_use]
    pub fn has(&self, classname: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Named(names) => names.contains(classname),
        }
    }
}

/// Why a level could not be made.
#[derive(Debug)]
pub enum GenError {
    /// The game has no texture to paint a wall with.
    NoTextures,
    /// No path of rooms could be drawn.
    Layout,
    /// A brush could not be made.
    Brush(BrushError),
    /// An entity could not be written.
    Map(MapError),
    /// A room or a passage cannot be built as asked.
    Kit(KitError),
}

impl fmt::Display for GenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTextures => write!(f, "the game has no texture to paint a wall with"),
            Self::Layout => write!(f, "no path of rooms could be drawn"),
            Self::Brush(error) => write!(f, "a brush could not be made: {error}"),
            Self::Map(error) => write!(f, "an entity could not be written: {error}"),
            Self::Kit(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for GenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NoTextures | Self::Layout => None,
            Self::Brush(error) => Some(error),
            Self::Map(error) => Some(error),
            Self::Kit(error) => Some(error),
        }
    }
}

impl From<BrushError> for GenError {
    fn from(error: BrushError) -> Self {
        Self::Brush(error)
    }
}

impl From<MapError> for GenError {
    fn from(error: MapError) -> Self {
        Self::Map(error)
    }
}

/// What to make.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    /// The seed: one seed, one level.
    pub seed: u64,
    /// How large.
    pub size: Size,
    /// The names of the textures the game has.
    pub textures: &'a [String],
    /// The entity classes the game defines.
    pub classes: &'a Classes,
    /// Whose classes it is filled with: the game's (H2-30.2 to H2-30.6).
    pub roster: Roster,
    /// The level's own name, as `map` takes it: its exit leads back to it.
    pub name: &'a str,
}

/// One room of a level made.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomMade {
    /// Its shape.
    pub shape: RoomShape,
    /// Where the player's box stands in it, on its floor and clear of what is built there.
    pub stand: DVec3,
    /// Where the player's box stands at the top of a stair tower's stairs, inside its upper
    /// doorway; `None` for any other room.
    pub landing: Option<DVec3>,
}

/// The form a passage of a level made takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassageForm {
    /// Straight, through the middle of a wall.
    Straight,
    /// Out at half a right angle to one side, on, and back.
    Jog,
    /// Out at a right angle to one side, on, and back: an S of square bends.
    Elbow,
    /// Straight on the diagonal, from a chamber's cut corner to another's.
    Diagonal,
}

impl PassageForm {
    /// Its name, as a summary gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Straight => "straight",
            Self::Jog => "jog",
            Self::Elbow => "elbow",
            Self::Diagonal => "diagonal",
        }
    }
}

/// One passage of a level made.
#[derive(Clone, Debug, PartialEq)]
pub struct PassageMade {
    /// Its form.
    pub form: PassageForm,
    /// Where the player's box stands at its bend, or in the middle of a straight one, on its
    /// floor and its middle line.
    pub bend: DVec3,
}

/// A level made.
#[derive(Clone, Debug)]
pub struct Level {
    /// The map.
    pub map: MapFile,
    /// The theme it is painted in.
    pub theme: &'static str,
    /// Its rooms: the first holds the start, and [`Level::exit`] says which holds the exit.
    pub rooms: Vec<RoomMade>,
    /// The place in [`Level::rooms`] of the room the exit is in.
    pub exit: usize,
    /// Its passages, the path's first.
    pub passages: Vec<PassageMade>,
    /// Whether a door on the way needs a key.
    pub locked: bool,
    /// How many monsters it holds.
    pub monsters: usize,
    /// How many items, the key among them.
    pub items: usize,
    /// How many brushes its world has.
    pub brushes: usize,
    /// What its mission came to: its floors, loops, locks, teasers and secrets.
    pub report: Report,
}

/// The key that opens a locked door: `item_key1` is the silver key (`items.qc`), and
/// `DOOR_SILVER_KEY = 16` (`doors.qc`).
const KEY: &str = "item_key1";
/// The `spawnflags` of a door that needs the silver key: `DOOR_SILVER_KEY = 16` (`doors.qc`).
pub const DOOR_SILVER_KEY: &str = "16";
/// The `spawnflags` of a door that needs the gold key: `DOOR_GOLD_KEY = 8` (`doors.qc`).
pub(crate) const DOOR_GOLD_KEY: &str = "8";
/// How high above a liquid's surface the edge of a pool may be for a swimming player to climb
/// out (`client.qc`, `CheckWaterJump`), measured by the water-escape test of `qs-tests`.
pub const CLIMB_OUT: f64 = 28.0;
/// The lift (`plats.qc`).
pub const PLAT: &str = "func_plat";
/// The door (`doors.qc`).
pub const DOOR: &str = "func_door";
/// A light, whose `light` key the light tool reads (`misc.qc`).
const LIGHT: &str = "light";
/// Where the player starts (`client.qc`).
const PLAYER_START: &str = "info_player_start";
/// The exit, which ends the level (`client.qc`).
const CHANGE_LEVEL: &str = "trigger_changelevel";
/// The world (`world.qc`).
const WORLDSPAWN: &str = "worldspawn";
/// The torch on a wall (`misc.qc`).
pub const TORCH: &str = "light_torch_small_walltorch";
/// How bright a torch on a wall is, as its `light` key.
pub const TORCH_LIGHT: &str = "250";
/// The `angle` of a door that opens upward (`SetMovedir`, `subs.qc`).
pub const UP: &str = "-1";
/// Half the width of the exit's trigger, its height, and its posts' place, half-width and
/// height.
const EXIT_HALF: f64 = 32.0;
const EXIT_HEIGHT: f64 = 64.0;
const POST_AT: f64 = 48.0;
const POST_HALF: f64 = 8.0;
const POST_HEIGHT: f64 = 72.0;
/// Half the width of the slipgate the exit stands on, inside its trigger, and how deep it is.
const GATE_HALF: f64 = 24.0;
const GATE_DEPTH: f64 = 4.0;
/// How far above the floor the exit's light is, and how bright.
const EXIT_LIGHT_LIFT: f64 = 96.0;
const EXIT_LIGHT: f64 = 300.0;
/// A Hexen II exit's way out (L-258): how far its passage runs past the exit room's wall at
/// most, and at least; how much rock is left past its end, inside the room's cell; how far
/// inside the wall it starts, so it cuts through what stands at the wall; and the depth of its
/// trigger. Raven's exit triggers are 6 to 14 units deep, across a doorway or passage.
const EXIT_WAY_DEEP: f64 = 64.0;
const EXIT_WAY_LEAST: f64 = 48.0;
const EXIT_WAY_ROCK: f64 = 16.0;
const EXIT_WAY_INSIDE: f64 = 8.0;
const EXIT_TRIGGER_DEEP: f64 = 8.0;

/// A button: half its width and height, how far it stands out of its wall, and how far above
/// the floor its bottom is, at a standing player's chest.
const BUTTON_HALF: f64 = 16.0;
const BUTTON_DEPTH: f64 = 8.0;
const BUTTON_LIFT: f64 = 32.0;
/// The `wait` of a door or button that stays where it moved to (`doors.qc`, `buttons.qc`).
const STAY_OPEN: &str = "-1";
/// The `spawnflags` of a secret door that stays open once opened and moves down first
/// (`doors.qc`: `SECRET_OPEN_ONCE` 1, `SECRET_1ST_DOWN` 4).
const SECRET_FLAGS: &str = "5";
/// Whether a monster wakes when another sees the player, or only when it sees the player
/// itself (`ai.qc`, `FindTarget`: "if the first spawnflag bit is set, the monster will only
/// wake up on really seeing the player, not another monster getting angry").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wake {
    OnAlarm,
    OnSight,
}
/// The `spawnflags` of a monster in ambush.
const AMBUSH: u32 = 1;
/// The first of id's music tracks on its CD, and how many there are.
const FIRST_TRACK: usize = 2;
const TRACKS: usize = 10;
/// The fewest units a room is high before its walls are banded: a lower band of another wall
/// [`LOWER_BAND`] high, a strip of trim [`STRIP`] high, and its own wall above, as the rooms of
/// id's levels are. With the rooms' own paints (`theme::Paints::for_room`), a level is painted
/// with 18 textures and 40% of its walls with the most used, against id1's 30 (20 to 51) and
/// 54% (27% to 76%) (`docs/level-study.md`, "textures", "walls in the most used texture").
const BANDED_HEIGHT: f64 = 192.0;
const LOWER_BAND: f64 = 64.0;
const STRIP: f64 = 16.0;
/// How bright a room is lit, as a share of its lights' brightness: rooms differ, but none is
/// dimmed so far that its lights no longer reach its walls (LIGHT-4.3). With these,
/// [`FILL_LIGHT`], [`FLOOR_GLOW`] and [`SPOT_LIGHT`], a level's faces are lit 81 on the mean,
/// 149 at the brightest tenth and 22 at the darkest, against id1's 58 (47 to 76), 117 (90 to 179)
/// and 14 (5 to 20) (`docs/level-study.md`, "mean light of the faces", "light of the brightest
/// tenth of the faces", "light of the darkest tenth of the faces").
const MOODS: &[f64] = &[0.7, 0.8, 0.9];
/// The most lights a room has before each is dimmed by the square root of how many more it has,
/// so a gallery of lamps is no brighter than a room of a few and a level's brightest tenth of
/// faces is lit 149, against id1's 117 (90 to 179) (`docs/level-study.md`, "light of the
/// brightest tenth of the faces").
const FEW_LIGHTS: f64 = 6.0;
/// A small light inside each doorway of a room, so the walls between its pools of light are not
/// black: id1's levels use more lights, and weaker, than the rooms' own (`docs/level-study.md`,
/// "lights", "light of the darkest tenth of the faces"). It stands [`FILL_INSET`] into the room
/// from the doorway's middle and [`FILL_LIFT`] above the floor.
const FILL_LIGHT: f64 = 200.0;
const FILL_INSET: f64 = 64.0;
const FILL_LIFT: f64 = 96.0;
/// How bright a room's light still is when its light reaches the floor under it. A light's
/// brightness falls by one for each unit it goes (LIGHT-4.3), so a light dimmed by its mood
/// under a high ceiling would leave the floor black: each light is at least as bright as its
/// height over the floor and this.
const FLOOR_GLOW: f64 = 48.0;
/// The chances in [`STYLE_CHANCES`] that one of a room's lights flickers: about 2% of the
/// lights, as id1's with a style (`docs/level-study.md`, "lights with a style").
const STYLE_CHANCE: usize = 1;
const STYLE_CHANCES: usize = 6;
/// The `style` of a flickering light: `lightstyle(1, "mmnmmommommnonmmonqnmmo")`, "FLICKER
/// (first variety)", and of a lamp's, `lightstyle(10, "mmamammmmammamamaaamammma")`,
/// "FLUORESCENT FLICKER" (id's `world.qc`, `qcc/v101qc`; the same in Hexen II's `world.hc`).
const FLICKER: &str = "1";
const FLUORESCENT_FLICKER: &str = "10";
/// Half the width of a teleporter's pad, and its height.
const PAD_HALF: f64 = 32.0;
/// How far a pad's middle keeps from the room's standing place, in x or in y: the pad's half and
/// a player's, so the box standing there clears the pad.
const PAD_CLEAR: f64 = PAD_HALF + qs_sim::PLAYER_HALF_WIDTH as f64;
const PAD_HEIGHT: f64 = 8.0;
/// Half the width of a secret room's trigger.
const SECRET_HALF: f64 = 64.0;

/// How many plans are drawn from a seed for the best to be kept.
const CANDIDATES: usize = 8;

/// What `light` does with a light's brightness (LIGHT-1.2): `scalecos`, the share of a light
/// that falls off with the angle it meets a face at (LIGHT-4.3), and `rangescale`, what each
/// lightmap byte is of the light a sample got (LIGHT-5.2).
const SCALECOS: f64 = 0.5;
const RANGESCALE: f64 = 0.5;
/// The light an item, weapon or monster stands in at the least, as a lightmap byte of the floor
/// under it: over the 24 below which the editor reports it dark (REND-4.11), with room for a wall
/// that shadows it from a light it was counted lit by.
const SEEN_LIGHT: f64 = 40.0;
/// How far under an origin its floor is taken to be: a room's spots stand a player's feet over
/// it ([`rooms::STAND`]); a passage's lie on it, and are lit more than reckoned.
const ORIGIN_OVER_FLOOR: f64 = rooms::STAND;
/// A small light over each thing placed in the dark, this far over its origin and bright enough
/// that the floor under it is lit [`SEEN_LIGHT`], as id's levels light their corners with small
/// lights: a level then has 181 lights, 43% of them below 200, against id1's 258 (149 to 400) and
/// 29% (20% to 45%) (`docs/level-study.md`, "lights", "lights below 200").
const SPOT_LIFT: f64 = 48.0;
const SPOT_LIGHT: f64 = SPOT_LIFT + ORIGIN_OVER_FLOOR + SEEN_LIGHT / RANGESCALE;

/// A level being put together.
struct Assembly<'a> {
    request: &'a Request<'a>,
    paints: Paints,
    mass: Mass,
    solids: Vec<Brush>,
    entities: Vec<Entity>,
    /// The origins of what a player comes to see placed: items, weapons, artifacts, keys and
    /// monsters, of either roster.
    seen: Vec<DVec3>,
}

/// An entity of `classname` with `pairs`.
fn entity(classname: &str, pairs: &[(&str, &str)]) -> Result<Entity, MapError> {
    let mut entity = Entity::new();
    entity.set(b"classname", classname.as_bytes())?;
    for (key, value) in pairs {
        entity.set(key.as_bytes(), value.as_bytes())?;
    }
    Ok(entity)
}

/// `point` as an `origin` key writes it.
fn written(at: DVec3) -> String {
    let [x, y, z] = at.get();
    format!("{x} {y} {z}")
}

impl Assembly<'_> {
    /// Adds a point entity of `classname` at `origin` with `pairs`.
    fn place(
        &mut self,
        classname: &str,
        origin: DVec3,
        pairs: &[(&str, &str)],
    ) -> Result<(), MapError> {
        let mut made = entity(classname, pairs)?;
        made.set(b"origin", written(origin).as_bytes())?;
        self.entities.push(made);
        Ok(())
    }

    /// Adds a point entity a player comes to see, as [`Assembly::place`], and keeps its origin
    /// for [`Assembly::light_the_dark`].
    fn place_seen(
        &mut self,
        classname: &str,
        origin: DVec3,
        pairs: &[(&str, &str)],
    ) -> Result<(), MapError> {
        self.seen.push(origin);
        self.place(classname, origin, pairs)
    }

    /// The boxes around what a thing placed must keep out of besides the rock: the world's
    /// solids, such as the exit's posts and a teleporter's pad, and each brush entity's
    /// brushes, such as the exit's trigger.
    fn keep_out(&self) -> Vec<DBounds> {
        let entities = self.entities.iter().flat_map(Entity::brushes);
        (self.solids.iter())
            .chain(entities)
            .filter_map(|brush| DBounds::around(&brush.vertices()))
            .collect()
    }

    /// Adds a brush entity of `classname` with `pairs`.
    fn place_brush(
        &mut self,
        classname: &str,
        brush: Brush,
        pairs: &[(&str, &str)],
    ) -> Result<(), MapError> {
        let mut made = entity(classname, pairs)?;
        made.items.push(Item::Brush(brush));
        self.entities.push(made);
        Ok(())
    }

    /// Adds a light of `brightness` at `origin`.
    fn light(&mut self, (origin, brightness): (DVec3, f64)) -> Result<(), MapError> {
        self.place(LIGHT, origin, &[("light", &format!("{brightness}"))])
    }

    /// Adds a light of `brightness` at `origin` that flickers: a lamp's light as a fluorescent
    /// tube does, any other as a flame.
    fn flickering(&mut self, (origin, brightness): (DVec3, f64)) -> Result<(), MapError> {
        let style = if self.paints.world.lit_by_lamps() {
            FLUORESCENT_FLICKER
        } else {
            FLICKER
        };
        self.place(
            LIGHT,
            origin,
            &[("light", &format!("{brightness}")), ("style", style)],
        )
    }

    /// Adds a torch at `origin` where the game has one and the level is no base, whose light
    /// is electric; a light of a torch's brightness otherwise.
    fn torch(&mut self, origin: DVec3) -> Result<(), MapError> {
        let burns = !self.paints.world.lit_by_lamps() && self.request.classes.has(TORCH);
        let classname = if burns { TORCH } else { LIGHT };
        self.place(classname, origin, &[("light", TORCH_LIGHT)])
    }

    /// Lights each item, weapon and monster that the level's lights leave in the dark, with a
    /// small light over it. A thing's light is what the brightest light it can be seen from adds
    /// on the floor under it, as `light` reckons it (LIGHT-4.3, LIGHT-5.2), with what hides it
    /// from a light found from the boxes around the rock and the solids, not their faces. The
    /// brightest, not the sum, as a light may yet be hidden by a slant the box does not show. A
    /// torch is not counted: it stands against a wall, which hides it from all on the wall's other
    /// side. Each light added counts for the things after it.
    fn light_the_dark(&mut self) -> Result<(), MapError> {
        let brightness = |made: &Entity| {
            let value = made.value(b"light")?;
            std::str::from_utf8(value).ok()?.parse::<f64>().ok()
        };
        let mut lights: Vec<(DVec3, f64)> = self
            .entities
            .iter()
            .filter(|made| made.classname() == Some(LIGHT.as_bytes()))
            .filter_map(|made| Some((made.origin(), brightness(made)?)))
            .collect();
        let seen = self.seen.clone();
        // What hides a thing from a light: the world's brushes (LIGHT-4.1), not a door's.
        let walls: Vec<DBounds> = (self.mass.piece_bounds().into_iter())
            .chain((self.solids.iter()).filter_map(|solid| DBounds::around(&solid.vertices())))
            .collect();
        for [x, y, z] in seen.into_iter().map(DVec3::get) {
            let floor = [x, y, z - ORIGIN_OVER_FLOOR];
            let seen_from = |at: DVec3| {
                walls
                    .iter()
                    .all(|wall| !mass::crosses(*wall, at, DVec3::new(x, y, z)))
            };
            // The light each light adds there, found before whether a wall hides it, which costs
            // more.
            let lit = lights
                .iter()
                .map(|&(at, light)| {
                    let [dx, dy, dz] = [at.x() - floor[0], at.y() - floor[1], at.z() - floor[2]];
                    // A light not over the floor lights nothing on it (LIGHT-4.2).
                    if dz <= 0.0 {
                        return (0.0, at);
                    }
                    let distance = dx.hypot(dy).hypot(dz);
                    let cos = dz / distance;
                    let amount = (light - distance).max(0.0);
                    (
                        amount * ((1.0 - SCALECOS) + SCALECOS * cos) * RANGESCALE,
                        at,
                    )
                })
                .filter(|&(amount, at)| amount >= SEEN_LIGHT && seen_from(at))
                .map(|(amount, _)| amount)
                .fold(0.0, f64::max);
            if lit < SEEN_LIGHT {
                let spot = (DVec3::new(x, y, z + SPOT_LIFT), SPOT_LIGHT);
                self.light(spot)?;
                lights.push(spot);
            }
        }
        Ok(())
    }

    /// Adds each of `placed`.
    fn place_all(&mut self, placed: &[Placed]) -> Result<(), MapError> {
        for one in placed {
            self.place_seen(one.classname, one.origin, &[])?;
        }
        Ok(())
    }

    /// A button in the middle of `room`'s wall on `side`, at a player's chest, that opens the
    /// door of `signal` and stays in (`buttons.qc`: `wait` -1 never returns). It moves into
    /// the wall, the way the wall faces out.
    fn button(&mut self, room: &RoomPlan, side: Side, signal: Signal) -> Result<(), GenError> {
        let [mx, my] = room.middle;
        let [fx, fy] = side.facing();
        let reach = room.reach(side);
        let (out, back) = (reach - BUTTON_DEPTH, reach);
        let wall = [mx + fx * out, my + fy * out];
        let deep = [mx + fx * back, my + fy * back];
        let across = [-fy * BUTTON_HALF, fx * BUTTON_HALF];
        let floor = room.door_floor(Heading::Wall(side));
        let min = DVec3::new(
            wall[0].min(deep[0]) - across[0].abs(),
            wall[1].min(deep[1]) - across[1].abs(),
            floor + BUTTON_LIFT,
        );
        let max = DVec3::new(
            wall[0].max(deep[0]) + across[0].abs(),
            wall[1].max(deep[1]) + across[1].abs(),
            floor + BUTTON_LIFT + BUTTON_HALF + BUTTON_HALF,
        );
        let brush = Coat::all(&self.paints.door).boxed(DBounds::new(min, max))?;
        self.place_brush(
            mission::BUTTON,
            brush,
            &[
                ("angle", side.yaw()),
                ("target", &signal.name()),
                ("wait", STAY_OPEN),
            ],
        )?;
        Ok(())
    }

    /// An arena's monsters, each firing at its death (`monster_death_use`) a counter at
    /// `stand` that opens the door of `signal` once all of them have (`trigger_counter`).
    fn arena(
        &mut self,
        signal: Signal,
        stand: DVec3,
        monsters: &[Placed],
        toward: [f64; 2],
    ) -> Result<(), GenError> {
        let counter = format!("{}_count", signal.name());
        for monster in monsters {
            let yaw = Self::yaw(monster.origin, toward);
            self.place_seen(
                monster.classname,
                monster.origin,
                &[("target", &counter), ("angle", &yaw)],
            )?;
        }
        let count = monsters.len().to_string();
        self.place(
            mission::COUNTER,
            stand,
            &[
                ("targetname", &counter),
                ("target", &signal.name()),
                ("count", &count),
            ],
        )?;
        Ok(())
    }

    /// The `angle` of something at `from` that faces `toward`, in whole degrees.
    fn yaw(point: DVec3, [tx, ty]: [f64; 2]) -> String {
        let [x, y, _] = point.get();
        format!("{:.0}", (ty - y).atan2(tx - x).to_degrees())
    }

    /// Each of `monsters`, facing `toward`, the doorway the player comes in by, and waking as
    /// `wake` says: a monster's `angle` is the way it looks for the player (`ai.qc`,
    /// `FindTarget` sees only ahead of it).
    fn monsters(
        &mut self,
        monsters: &[Placed],
        wake: Wake,
        toward: [f64; 2],
    ) -> Result<(), MapError> {
        for monster in monsters {
            let yaw = Self::yaw(monster.origin, toward);
            let woken = match wake {
                Wake::OnAlarm => 0,
                Wake::OnSight => AMBUSH,
            };
            let flags = woken | monster.skills.flags(self.request.roster);
            let written = flags.to_string();
            let mut pairs = vec![("angle", yaw.as_str())];
            if flags != 0 {
                pairs.push(("spawnflags", &written));
            }
            self.place_seen(monster.classname, monster.origin, &pairs)?;
        }
        Ok(())
    }

    /// A teleporter on a pad at `pad`, a box's origin there, back to `start`, where the player
    /// started, facing the way it faced: a `trigger_teleport` over a low plinth, and an
    /// `info_teleport_destination` on the start's floor, which the game raises by 27
    /// (`triggers.qc`).
    fn teleporter(
        &mut self,
        point: DVec3,
        (start, facing): (DVec3, Heading),
    ) -> Result<(), GenError> {
        let [x, y, z] = point.get();
        let floor = z - rooms::STAND;
        let name = "shortcut";
        let trim = Coat::all(&self.paints.trim);
        self.solids.push(trim.boxed(DBounds::new(
            DVec3::new(x - PAD_HALF, y - PAD_HALF, floor),
            DVec3::new(x + PAD_HALF, y + PAD_HALF, floor + PAD_HEIGHT),
        ))?);
        let trigger = Coat::all(self.paints.trigger()).boxed(DBounds::new(
            DVec3::new(x - PAD_HALF, y - PAD_HALF, floor + PAD_HEIGHT),
            DVec3::new(x + PAD_HALF, y + PAD_HALF, floor + PAD_HEIGHT + EXIT_HEIGHT),
        ))?;
        self.place_brush(mission::TELEPORT, trigger, &[("target", name)])?;
        let [sx, sy, sz] = start.get();
        self.place(
            mission::DESTINATION,
            DVec3::new(sx, sy, sz - rooms::STAND),
            &[("targetname", name), ("angle", facing.yaw())],
        )?;
        self.light((DVec3::new(x, y, floor + EXIT_LIGHT_LIFT), EXIT_LIGHT))?;
        Ok(())
    }

    /// A secret room's reward at `stand`, where the game has it, the roster's
    /// ([`Roster::reward`]), in a `trigger_secret` that counts it found.
    fn secret(&mut self, point: DVec3) -> Result<(), GenError> {
        let [x, y, z] = point.get();
        let floor = z - rooms::STAND;
        let trigger = Coat::all(self.paints.trigger()).boxed(DBounds::new(
            DVec3::new(x - SECRET_HALF, y - SECRET_HALF, floor),
            DVec3::new(x + SECRET_HALF, y + SECRET_HALF, floor + EXIT_HEIGHT),
        ))?;
        self.place_brush(mission::SECRET, trigger, &[])?;
        let reward = self.request.roster.reward();
        if !self.request.classes.has(reward.classname) {
            return Ok(());
        }
        self.place_seen(
            reward.classname,
            reward.origin_at(DVec3::new(x, y, z)),
            reward.pairs,
        )?;
        Ok(())
    }

    /// Builds and fills `plan`'s rooms, each as its role has it, counting what is placed in
    /// `level`. Returns the signals of arenas that had no monster, whose doors must open by
    /// touch.
    #[expect(
        clippy::too_many_lines,
        reason = "one room's build, light, fill and role in order, which read as one pass"
    )]
    fn rooms(
        &mut self,
        plan: &Plan,
        level: &mut Level,
        rng: &mut Rng,
    ) -> Result<Vec<Signal>, GenError> {
        let exit = level.exit;
        let deepest = plan.rooms.iter().map(|room| room.depth).max().unwrap_or(0);
        let mut unopened = Vec::new();
        // The rooms just past a lock, whose monsters lie in wait.
        let ambushed: Vec<usize> = plan
            .links
            .iter()
            .take(plan.path.saturating_sub(1))
            .filter(|link| matches!(link.doorway, Doorway::Locked(_) | Doorway::Remote(_)))
            .map(|link| link.to.place())
            .collect();
        let mut start = None;
        let mut armoury = Armoury::default();
        let mut muster = Muster::default();
        for (place, room_plan) in plan.rooms.iter().enumerate() {
            let part = if place == exit { Part::Exit } else { Part::Way };
            let mut doors = plan.doors_of(place);
            let exit_way = if place == exit {
                self.exit_way(room_plan, &doors)
            } else {
                None
            };
            doors.extend(exit_way.map(|(side, _)| WallDoor { side, offset: 0.0 }));
            let mut dress = self.paints.world.parts().to_vec();
            rng.shuffle(&mut dress);
            dress.truncate(rng.below(dress.len()).saturating_add(1));
            dress.extend(RoomPart::EVERY_ROOM);
            // A button stands in the middle of a whole wall, where a bay would be; an arena's
            // monsters stand where columns would take their places.
            match room_plan.role {
                Role::Button(_) => {
                    dress.retain(|part| !matches!(part, RoomPart::Bays | RoomPart::Braziers));
                }
                Role::Arena(_) => dress.retain(|part| *part != RoomPart::Columns),
                Role::Way | Role::Key(_) | Role::Secret | Role::Shortcut => {}
            }
            let unframed = plan.unframed(place);
            let open = plan.open_sides(place);
            let corners = plan.corners_of(place);
            let room = Room::new(room_plan, part)
                .dressed(&dress, &doors)
                .unframed(&unframed)
                .opened(&open)
                .cornered(&corners);
            // A secret door is painted as the level's wall (`Passage::build`), so the room it is
            // hidden in keeps the level's paints and no band, and the door is flush with a wall
            // like it.
            let hides_secret = plan
                .links
                .iter()
                .any(|link| link.doorway == Doorway::Secret && link.from.place() == place);
            let paints = if hides_secret {
                self.paints.clone()
            } else {
                self.paints.for_room(rng)
            };
            let mut built = room.build(&mut self.mass, &paints)?;
            // A round tower's wall is no rock to band; a low room has no height for one.
            if !hides_secret
                && room_plan.shape != RoomShape::Tower
                && room_plan.height >= BANDED_HEIGHT
            {
                let floor = room_plan.floor;
                self.mass.band(
                    room_plan.middle,
                    [floor, floor + LOWER_BAND, floor + LOWER_BAND + STRIP],
                    [&paints.lower, &paints.trim],
                )?;
            }
            self.solids.extend(built.solids.iter().cloned());
            // Rooms are lit unevenly, dim beside bright, as Romero's contrast has it.
            let mood = rng.pick(MOODS).copied().unwrap_or(1.0);
            let flickers = rng.chance(STYLE_CHANCE, STYLE_CHANCES);
            // A room of many lights, a gallery's lamps, lights each less, so it is no brighter
            // for its lamps than a room of a few.
            let count = f64::from(u32::try_from(built.lights.len()).unwrap_or(u32::MAX));
            let crowd = (FEW_LIGHTS / count).sqrt().min(1.0);
            for (index, (at, brightness)) in built.lights.iter().copied().enumerate() {
                let reach = at.z() - room_plan.floor + FLOOR_GLOW;
                let light = (at, (brightness * mood * crowd).max(reach).round());
                if flickers && index == 0 {
                    self.flickering(light)?;
                } else {
                    self.light(light)?;
                }
            }
            for [x, y] in plan.door_points(place) {
                let [mx, my] = room_plan.middle;
                let reach = (mx - x).hypot(my - y);
                if reach <= FILL_INSET {
                    continue;
                }
                let along = FILL_INSET / reach;
                let at = DVec3::new(
                    x + (mx - x) * along,
                    y + (my - y) * along,
                    room_plan.floor + FILL_LIFT,
                );
                self.light((at, FILL_LIGHT))?;
            }
            let entry = plan.entry(place);
            for &torch in &built.torches {
                self.torch(torch)?;
            }
            let stand = room.stand();
            level.rooms.push(RoomMade {
                shape: room_plan.shape,
                stand,
                landing: room.landing(),
            });
            if place == 0 {
                let facing = plan
                    .headings_of(place)
                    .first()
                    .copied()
                    .unwrap_or(Heading::Wall(Side::East));
                self.place(PLAYER_START, stand, &[("angle", facing.yaw())])?;
                start = Some((stand, facing));
            }
            // A teleporter's pad takes the place things would stand in that is farthest from
            // the room's doorways, so no one is sent back who only passes through, and clear
            // of where the player, the key or the exit stands.
            let pad = match room_plan.role {
                Role::Shortcut => {
                    let doors = plan.door_points(place);
                    let clear = |point: DVec3| {
                        let [x, y, _] = point.get();
                        doors
                            .iter()
                            .map(|[dx, dy]| (x - dx).hypot(y - dy))
                            .fold(f64::INFINITY, f64::min)
                    };
                    let [sx, sy, _] = stand.get();
                    let off_stand = |&i: &usize| {
                        built.spots.get(i).is_some_and(|point| {
                            let [x, y, _] = point.get();
                            (x - sx).abs() > PAD_CLEAR || (y - sy).abs() > PAD_CLEAR
                        })
                    };
                    let far = (0..built.spots.len()).filter(off_stand).max_by(|&a, &b| {
                        let at = |i: usize| built.spots.get(i).copied().map_or(0.0, clear);
                        at(a).total_cmp(&at(b))
                    });
                    far.map(|index| built.spots.remove(index))
                }
                Role::Way | Role::Key(_) | Role::Button(_) | Role::Arena(_) | Role::Secret => None,
            };
            let wake = if ambushed.contains(&place) {
                Wake::OnSight
            } else {
                Wake::OnAlarm
            };
            if place == exit {
                match exit_way {
                    Some((side, deep)) => self.exit_doorway(room_plan, side, deep, &paints)?,
                    None => self.exit(stand)?,
                }
            }
            let depth = Depth {
                rooms: room_plan.depth,
                deepest,
            };
            // A weapon is handed out on the way: a secret room is missed and the exit ends the
            // level, so one that waits for a room with a free place never goes to either.
            let hands_out = place != exit && room_plan.role != Role::Secret;
            let keep_out = self.keep_out();
            let clear = |space: &DBounds| {
                self.mass.clear(space)
                    && built.clear(space)
                    && keep_out.iter().all(|kept| !kept.overlaps(*space))
            };
            let floor = populate::Floor {
                spots: &built.spots,
                clear: &clear,
            };
            let filled = self.request.classes.fill(
                self.request.roster,
                depth,
                &floor,
                hands_out.then_some(&mut armoury),
                &mut muster,
                rng,
            );
            self.place_all(&filled.items)?;
            level.items = level.items.saturating_add(filled.items.len());
            level.monsters = level.monsters.saturating_add(filled.monsters.len());
            match room_plan.role {
                Role::Way => self.monsters(&filled.monsters, wake, entry)?,
                Role::Key(colour) => {
                    self.monsters(&filled.monsters, wake, entry)?;
                    self.place_seen(colour.classname(), stand, &[])?;
                    level.items = level.items.saturating_add(1);
                }
                Role::Button(signal) => {
                    self.monsters(&filled.monsters, wake, entry)?;
                    // On a wall with no doorway: the room grew no bay, so every such wall is
                    // whole. Its one doorway is its parent's; a loop may have added another.
                    let wall = Side::ALL
                        .into_iter()
                        .find(|&side| doors.iter().all(|door| door.side != side))
                        .unwrap_or(Side::East);
                    self.button(room_plan, wall, signal)?;
                }
                Role::Arena(signal) => {
                    let mut monsters = filled.monsters.clone();
                    if monsters.is_empty()
                        && let Some(classname) =
                            self.request.classes.guard(self.request.roster, depth, rng)
                    {
                        monsters.push(Placed {
                            classname,
                            origin: stand,
                            skills: Skills::Every,
                        });
                        level.monsters = level.monsters.saturating_add(1);
                    }
                    if monsters.is_empty() {
                        // No arena after all: its door opens on touch.
                        unopened.push(signal);
                        if let Some(at) = level
                            .report
                            .locks
                            .iter()
                            .position(|kind| *kind == LockKind::Arena)
                        {
                            level.report.locks.remove(at);
                        }
                    } else {
                        self.arena(signal, stand, &monsters, entry)?;
                    }
                }
                Role::Secret => {
                    self.monsters(&filled.monsters, wake, entry)?;
                    self.secret(stand)?;
                    level.items = level.items.saturating_add(1);
                }
                Role::Shortcut => {
                    self.monsters(&filled.monsters, wake, entry)?;
                    if let (Some(pad), Some(start)) = (pad, start) {
                        self.teleporter(pad, start)?;
                    } else {
                        level.report.shortcuts = level.report.shortcuts.saturating_sub(1);
                    }
                }
            }
        }
        Ok(unopened)
    }

    /// Builds `plan`'s passages and their doors: a remote door whose signal is in
    /// `unopened` opens by touch. Each passage as made, in the plan's order.
    fn passages(
        &mut self,
        plan: &Plan,
        unopened: &[Signal],
        level: &mut Level,
        rng: &mut Rng,
    ) -> Result<Vec<PassageMade>, GenError> {
        let mut made = Vec::new();
        for link in &plan.links {
            let Some(passage) = Passage::of(plan, link) else {
                continue;
            };
            let passed = passage.build(&mut self.mass, &self.paints)?;
            made.push(PassageMade {
                form: match (link.heading, link.form) {
                    (Heading::Corner(_), _) => PassageForm::Diagonal,
                    (Heading::Wall(_), Form::Straight) => PassageForm::Straight,
                    (Heading::Wall(_), Form::Jog(_)) => PassageForm::Jog,
                    (Heading::Wall(_), Form::Elbow(_)) => PassageForm::Elbow,
                },
                bend: passed.bend,
            });
            self.solids.extend(passed.solids);
            // Supplies lie in passages too, as id's do between their rooms: id1 has 1.3 items
            // for each monster (`docs/level-study.md`, "items for each monster").
            if let Some(spot) = passed.spot
                && let Some(item) = (self.request.classes).supply(self.request.roster, spot, rng)
            {
                self.place_all(&[item])?;
                level.items = level.items.saturating_add(1);
            }
            for light in passed.lights {
                self.light(light)?;
            }
            if let Some((plat, height)) = passed.lift {
                self.place_brush(PLAT, plat, &[("height", &format!("{height}"))])?;
            }
            let Some((door, doorway)) = passed.door else {
                continue;
            };
            match doorway {
                Doorway::Locked(colour) => self.place_brush(
                    DOOR,
                    door,
                    &[("angle", UP), ("spawnflags", colour.door_flags())],
                )?,
                Doorway::Remote(signal) if !unopened.contains(&signal) => {
                    self.place_brush(
                        DOOR,
                        door,
                        &[
                            ("angle", UP),
                            ("targetname", &signal.name()),
                            ("wait", STAY_OPEN),
                        ],
                    )?;
                }
                Doorway::Secret => self.place_brush(
                    mission::SECRET_DOOR,
                    door,
                    &[("angle", link.heading.yaw()), ("spawnflags", SECRET_FLAGS)],
                )?,
                Doorway::Door | Doorway::Remote(_) | Doorway::Open | Doorway::Arch => {
                    self.place_brush(DOOR, door, &[("angle", UP)])?;
                }
            }
        }
        Ok(made)
    }

    /// The wall of the exit's room that its way out leaves by, and how far that way runs past
    /// the wall, for a game whose exits are a way on: Hexen II's, whose players find the exit
    /// as a doorway to walk through, as in Raven's levels (L-258). It is the wall with no doorway
    /// in `doors` past which the way out runs furthest in the cell's rock, the first of several
    /// as good: a stub looks like the end of the room, and not like a way on. `None` for Quake, whose exit stands in
    /// the room on its slipgate, and when no wall has room.
    fn exit_way(&self, room: &RoomPlan, doors: &[WallDoor]) -> Option<(Side, f64)> {
        match self.request.roster {
            Roster::Quake => None,
            Roster::Hexen2 => Side::ALL
                .into_iter()
                .filter(|&side| doors.iter().all(|door| door.side != side))
                .map(|side| {
                    let rock = HALF_CELL - room.reach(side) - EXIT_WAY_ROCK;
                    (side, rock.min(EXIT_WAY_DEEP))
                })
                .filter(|&(_, deep)| deep >= EXIT_WAY_LEAST)
                .reduce(|best, next| if next.1 > best.1 { next } else { best }),
        }
    }

    /// The exit as a way on (L-258): a passage `deep` past the middle of `room`'s wall on
    /// `side`, a doorway's width and height, with a thin trigger across its doorway back to the
    /// level's own start, and a light there.
    fn exit_doorway(
        &mut self,
        room: &RoomPlan,
        side: Side,
        deep: f64,
        paints: &Paints,
    ) -> Result<(), GenError> {
        let [mx, my] = room.middle;
        let [fx, fy] = side.facing();
        let reach = room.reach(side);
        let floor = room.door_floor(Heading::Wall(side));
        let height = [floor, floor + passage::HEIGHT];
        let across = [
            (fy * passage::HALF_WIDTH).abs(),
            (fx * passage::HALF_WIDTH).abs(),
        ];
        let span = |[from, to]: [f64; 2]| {
            let [a, b] = [
                [mx + fx * from, my + fy * from],
                [mx + fx * to, my + fy * to],
            ];
            DBounds::new(
                DVec3::new(
                    a[0].min(b[0]) - across[0],
                    a[1].min(b[1]) - across[1],
                    height[0],
                ),
                DVec3::new(
                    a[0].max(b[0]) + across[0],
                    a[1].max(b[1]) + across[1],
                    height[1],
                ),
            )
        };
        let space = Coat::space(&paints.floor, &paints.ceiling, &paints.wall);
        self.mass
            .carve(&space.boxed(span([reach - EXIT_WAY_INSIDE, reach + deep]))?)?;
        // Across the doorway, just past the wall, so a player who steps into it leaves however
        // short the passage is.
        let trigger =
            Coat::all(self.paints.trigger()).boxed(span([reach, reach + EXIT_TRIGGER_DEEP]))?;
        self.place_brush(CHANGE_LEVEL, trigger, &[("map", self.request.name)])?;
        self.light((
            DVec3::new(mx + fx * reach, my + fy * reach, floor + EXIT_LIGHT_LIFT),
            EXIT_LIGHT,
        ))?;
        Ok(())
    }

    /// The exit at `stand`: a trigger back to the level's own start, between four posts
    /// under a light, on a slipgate when the game has one.
    fn exit(&mut self, point: DVec3) -> Result<(), GenError> {
        let [x, y, z] = point.get();
        let floor = z - rooms::STAND;
        if let Some(gate) = &self.paints.gate {
            self.solids.push(Coat::all(gate).boxed(DBounds::new(
                DVec3::new(x - GATE_HALF, y - GATE_HALF, floor),
                DVec3::new(x + GATE_HALF, y + GATE_HALF, floor + GATE_DEPTH),
            ))?);
        }
        let trim = Coat::all(&self.paints.trim);
        for (px, py) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
            let (cx, cy) = (x + px * POST_AT, y + py * POST_AT);
            self.solids.push(trim.boxed(DBounds::new(
                DVec3::new(cx - POST_HALF, cy - POST_HALF, floor),
                DVec3::new(cx + POST_HALF, cy + POST_HALF, floor + POST_HEIGHT),
            ))?);
        }
        let trigger = Coat::all(self.paints.trigger()).boxed(DBounds::new(
            DVec3::new(x - EXIT_HALF, y - EXIT_HALF, floor),
            DVec3::new(x + EXIT_HALF, y + EXIT_HALF, floor + EXIT_HEIGHT),
        ))?;
        self.place_brush(CHANGE_LEVEL, trigger, &[("map", self.request.name)])?;
        self.light((DVec3::new(x, y, floor + EXIT_LIGHT_LIFT), EXIT_LIGHT))?;
        Ok(())
    }
}

impl Request<'_> {
    /// The best of [`CANDIDATES`] plans drawn by `rng`, each with its mission, by its
    /// [`Score`]; the first of the best when several score alike.
    ///
    /// # Errors
    ///
    /// [`GenError::Layout`] when no path could be drawn.
    fn best(&self, has: Has, rng: &mut Rng) -> Result<(Plan, Report), GenError> {
        let mut best: Option<(Score, Plan, Report)> = None;
        for _ in 0..CANDIDATES {
            let mut plan = Plan::draw(self.size, has, rng)?;
            let report = Mission::arrange(&mut plan, self.size, self.classes, rng);
            let score = Score::of(&plan, &report);
            if best.as_ref().is_none_or(|(kept, _, _)| score > *kept) {
                best = Some((score, plan, report));
            }
        }
        best.map(|(_, plan, report)| (plan, report))
            .ok_or(GenError::Layout)
    }

    /// Makes the level.
    ///
    /// # Errors
    ///
    /// [`GenError::NoTextures`] when the game has no plain texture; the others should not
    /// happen, and say what could not be made if one does.
    pub fn generate(&self) -> Result<Level, GenError> {
        let mut rng = Rng::new(self.seed);
        let paints = Paints::choose(self.textures, &mut rng)?;
        let has = Has::of(&paints).left_by(match self.roster {
            Roster::Quake => ExitBy::Room,
            Roster::Hexen2 => ExitBy::Passage,
        });
        let (mut plan, report) = self.best(has, &mut rng)?;
        plan.place_doorways(&mut rng);
        plan.fit_passages();
        if self.classes.has(PLAT) {
            plan.lifts(&mut rng);
        }
        if !self.classes.has(DOOR) {
            for link in &mut plan.links {
                if link.doorway == Doorway::Door {
                    link.doorway = Doorway::Open;
                }
            }
        }
        let mut assembly = Assembly {
            request: self,
            mass: Mass::of_blocks(&plan.rock(), &paints.wall)?,
            paints,
            solids: Vec::new(),
            entities: Vec::new(),
            seen: Vec::new(),
        };
        let exit = plan.path.saturating_sub(1);
        let mut level = Level {
            map: MapFile::new(),
            theme: assembly.paints.name,
            rooms: Vec::new(),
            exit,
            passages: Vec::new(),
            locked: report
                .locks
                .iter()
                .any(|kind| matches!(kind, LockKind::SilverKey | LockKind::GoldKey)),
            monsters: 0,
            items: 0,
            brushes: 0,
            report,
        };
        let unopened = assembly.rooms(&plan, &mut level, &mut rng)?;
        let passages = assembly.passages(&plan, &unopened, &mut level, &mut rng)?;
        level.passages = passages;
        assembly.light_the_dark()?;
        // The music: the server sends the world's `sounds` as the CD track (`svc_cdtrack`,
        // NET spec); id's music is tracks 2 to 11, track 1 being the data.
        let track = FIRST_TRACK.saturating_add(rng.below(TRACKS));
        let mut world = entity(
            WORLDSPAWN,
            &[
                (
                    self.roster.title_key(),
                    &format!("Random level {}", self.seed),
                ),
                ("worldtype", assembly.paints.world.value()),
                ("sounds", &track.to_string()),
            ],
        )?;
        let rock = assembly.mass.into_brushes();
        level.brushes = rock.len().saturating_add(assembly.solids.len());
        world
            .items
            .extend(rock.into_iter().chain(assembly.solids).map(Item::Brush));
        level.map.push_entity(world);
        for made in assembly.entities {
            level.map.push_entity(made);
        }
        Ok(level)
    }
}
