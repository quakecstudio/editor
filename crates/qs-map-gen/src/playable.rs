// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether a compiled map can be finished (L-77, MAP-36): from the player start, the exit is
//! reached, and from every place and state a player reaches the exit can still be reached, the
//! property AG(EF(exit)) of Mawhorter and Smith's softlock detection (FDG 2021); and which of its
//! keys, weapons, items and secrets are never reached. It reads what the game reads: the BSP's
//! hulls, its entity lump and its brush models' bounds, which `setmodel` gives an entity.
//!
//! A player's moves are a choice ([`Moves`]). Both walk, up a step of at most `STEPSIZE` (18,
//! PHYS-8.3), and fall, which is one way; ride a lift (`func_plat`) up from its bottom, which
//! carries the player up at once, and walk off its edge at its top, where it stays up under the
//! player; are sent by a teleporter to its destination (`teleport_touch`), one way; swim in any
//! direction in a liquid, out of which they fall back, and climb out over a rim at most
//! [`crate::CLIMB_OUT`] above its surface whose wall reaches down to a swimmer's waist under it,
//! as a bridge with water under it does not (`CheckWaterJump`). The generator's moves
//! stop there, so a level made to pass them holds no trap a jump would hide; a player's also jump
//! onto a ledge up to [`JUMP`] higher, measured from id's `PlayerJump` in `qs-sim`. Lava kills
//! before a player climbs out (`client.qc`, `WaterMove`): a player who reaches it is dead, not
//! trapped.
//!
//! What opens what is id's QuakeC (`doors.qc`, `buttons.qc`, `triggers.qc`, `items.qc`, at
//! id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73, `qcc/v101qc/`):
//!
//! - a door opens to a player with its key (`DOOR_SILVER_KEY` 16, `DOOR_GOLD_KEY` 8), or in a Hexen
//!   II map its puzzle pieces, and what its keys mean is that game's (`Rules`, BOT-2.17); one with
//!   a `targetname` once something fires it; one with `health` once a player sees it, to shoot
//!   it; any other when touched. Doors that touch are linked and open together (`LinkDoors`),
//!   unless `DOOR_DONT_LINK` (4). An open door is solid where it opened to, `lip` short of its
//!   whole size along its `angle` (`pos2`); one that stays open (`wait -1`, or a key door) stays
//!   there, and any other comes back, after `wait` or, for `DOOR_TOGGLE`, at its next firing, so
//!   a player passes where either place leaves room; a `DOOR_TOGGLE` fired once at most stays
//!   there too (BOT-2.10). One that starts open (`DOOR_START_OPEN`, 1) is drawn shut and spawns
//!   open, and firing it shuts it, as a bridge that rises.
//!   A key is taken to open every door of its kind: the check does not count keys.
//! - a secret door (`func_door_secret`) with a `targetname` opens once it is fired; one with
//!   none, or with `SECRET_YES_SHOOT` (16), once a player sees it.
//! - a button fires its targets when a player comes beside it, or sees it when it has `health`;
//!   a `trigger_once`, `trigger_multiple` or `trigger_secret` when a player walks into it,
//!   unless it is `notouch` (1), or sees it when it has `health`; an item or a weapon when it is
//!   picked up; a monster when it dies, which it is taken to do once a player sees it, or, for
//!   one whose `targetname` something's `target` names, which waits in a closet until fired,
//!   once it is fired.
//! - a mod's `target2`, `target3` and `target4` are fired as `target` is (BOT-2.12).
//! - a relay, a trigger, a button or a door that is fired fires its own targets, and a counter
//!   does once as many of what fires it have as it counts.
//! - a `func_wall` and a `func_bossgate` are solid; a `func_episodegate` is not in a new game
//!   (`misc.qc`: `if (!(serverflags & self.spawnflags)) return`).
//! - Hipnotic's `func_togglewall` (`hip_part.qc`), drawn or not, is solid until it is fired, or
//!   with `START_OFF` (1) from then on; a later firing puts it back, so once fired it is passed.
//!
//! - a train (`func_train`) spawns at its first corner (`func_train_find`) and waits there
//!   when it has a `targetname` until fired; a player on it, or a step below its top at a
//!   corner, rides it to each of its corners. Where it is between corners is not followed: it
//!   is taken to be out of the way once it moves, until it comes to a corner with a `wait` below
//!   0, where it stays (BOT-2.45). On its way up to its next corner it carries a player who
//!   stands or swims over it there (BOT-2.28).
//!
//! - a plat of Dissolution of Eternity (`func_new_plat`, `newplats.qc`) moves as its kind does,
//!   from stop to stop (`NewPlat`, BOT-2.5), and its `func_elvtr_button` fires as a button does,
//!   and is the one thing that moves an elevator.
//!
//! - a button is pressed from beside it, and one that goes up or down bears a player on its top
//!   (`Button`, BOT-2.18).
//!
//! - a `trigger_push` that is always on is not moved through against the way it pushes (BOT-2.31),
//!   and carries a player who touches it or jumps into it, frame by frame, to where it lands
//!   (BOT-2.32).
//!
//! An entity of any other class, a mod's or id's `misc_teleporttrain`, which moves a player in
//! ways the check does not follow, is listed as not judged (PRIN-8), and so is a train, whose
//! rides between corners the check does not follow, and a `trigger_push`, whose flights the check
//! follows only for one that is always on.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use qs_bsp::{Bsp, BspFormat};
use qs_map::{Entity, MapFile};
use qs_sim::collision::{CONTENTS_SOLID, Hull, HullSet, Trace, recursive_hull_check};
use qs_sim::spawn::{Deathmatch, Hexen2Play, Inhibit, PlayerClass};
use qs_sim::{
    JUMP_SPEED, Motion, PLAYER_FEET as FEET, PLAYER_HALF_WIDTH as HALF, PLAYER_HEAD as HEAD,
    STEP_HEIGHT as CLIMB,
};
use qs_units::{Axis, Bounds, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod button;
mod flight;
mod graph;
mod locks;
mod new_plat;
use button::{BUTTONS, Button};
use flight::Launch;
pub use graph::{Avoid, Doorway, Graph, Place, Route, Wading};
use locks::{Lock, Rules, Tallies};
use new_plat::NewPlat;

/// The skill a map is played at, the `skill` setting (DIFF-3.2), which decides the entities the
/// game keeps (EDICT-8.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Skill {
    /// 0.
    Easy,
    /// 1, the game's own default.
    #[default]
    Normal,
    /// 2.
    Hard,
    /// 3.
    Nightmare,
}

/// The `skill` setting of nightmare, which the inhibition test reads as hard (EDICT-8.4).
const NIGHTMARE_LEVEL: i32 = 3;

impl Skill {
    /// The skill as the engine's inhibition test reads it, 0 to 3 (EDICT-8.4).
    #[must_use]
    pub const fn level(self) -> i32 {
        match self {
            Self::Easy => 0,
            Self::Normal => 1,
            Self::Hard => 2,
            Self::Nightmare => NIGHTMARE_LEVEL,
        }
    }

    /// The value of the `skill` setting.
    #[must_use]
    pub const fn setting(self) -> &'static str {
        match self {
            Self::Easy => "0",
            Self::Normal => "1",
            Self::Hard => "2",
            Self::Nightmare => "3",
        }
    }
}

/// How high a ledge a player gets onto with a jump, in map units: id's `PlayerJump` run in
/// `qs-sim` against ledges of each height (the jump test of `qs-tests`).
pub const JUMP: f32 = 43.0;

/// How high a ledge a QuakeWorld player gets onto with a jump, in map units: `PM_PlayerMove`'s
/// `JumpButton` run in `qs-sim` against ledges of each height (the QuakeWorld jump test of
/// `qs-game`'s agent walks).
pub const QW_JUMP: f32 = 40.0;

/// How wide a gap a running jump clears, in map units, edge to edge: id's `PlayerJump` run in
/// `qs-sim` by a player running at `sv_maxspeed` (the jump test of `qs-tests`).
pub const LEAP: f32 = 240.0;

/// What a player's jumps reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jumps {
    /// How high a ledge one gets onto.
    height: f32,
    /// How wide a level gap one clears at a run, edge to edge.
    width: f32,
}

impl Jumps {
    /// A jump onto a ledge up to `height` high under the settings id declares, [`JUMP`] or
    /// [`QW_JUMP`], and [`LEAP`] wide.
    #[must_use]
    pub const fn measured(height: f32) -> Self {
        Self {
            height,
            width: LEAP,
        }
    }

    /// The same jumps where a player moves by `motion` (BOT-2.40): a stronger gravity ends them
    /// sooner, so they are lower and shorter, and a slower run makes them shorter. They are no
    /// higher and no wider than measured under a weaker gravity or a faster run, where each of them
    /// still comes down on its far side.
    #[must_use]
    pub fn under(self, motion: &Motion) -> Self {
        let declared = Motion::DECLARED;
        // The height the speed up is worth, and the time in the air at the run's speed.
        let rises = |gravity: f32| JUMP_SPEED * JUMP_SPEED / (2.0 * gravity);
        let lost = (rises(declared.gravity) - rises(motion.gravity)).max(0.0);
        let flown = (declared.gravity / motion.gravity) * (motion.max_speed / declared.max_speed);
        Self {
            height: (self.height - lost).max(0.0),
            width: (self.width - HALF - HALF) * flown.clamp(0.0, 1.0) + HALF + HALF,
        }
    }

    /// How wide a gap a running jump clears, in map units, edge to edge, onto ground `rise` above
    /// where it began: its whole width when it is level, less when it is higher (BOT-2.4), more
    /// when it is lower (BOT-2.30), by the time the jump takes to come down to it; `None` higher
    /// than it reaches.
    #[must_use]
    pub fn onto(self, rise: f32) -> Option<f32> {
        let left = 1.0 - rise / self.height;
        (left >= 0.0).then(|| {
            let aloft = left.sqrt().midpoint(1.0);
            (self.width - HALF - HALF) * aloft + HALF + HALF
        })
    }

    /// How far a level running jump flies, middle to middle (BOT-2.34).
    fn flight(self) -> f32 {
        self.width - HALF - HALF
    }

    /// How high above where it began a running jump is `across` on from there (BOT-2.34): on the
    /// parabola through its start, its peak half a flight on and its end a flight on.
    fn arc(self, across: f32) -> f32 {
        let flown = across / self.flight();
        PARABOLA_PEAK * self.height * flown * (1.0 - flown)
    }

    /// Whether a running jump `across` on from where it began is past its peak (BOT-2.34).
    fn coming_down(self, across: f32) -> bool {
        across + across > self.flight()
    }
}

/// `s * (1 - s)` is a quarter at its peak, half way: four times it rises to 1 there.
const PARABOLA_PEAK: f32 = 4.0;

/// The most places and states a check visits before it stops, which a map larger than any
/// id or LibreQuake map would pass.
pub(crate) const MOST_PLACES: usize = 4_000_000;

/// `CONTENTS_WATER` and `CONTENTS_LAVA` (BSP-12.2): the liquids are water, slime and lava, -3
/// to -5.
const WATER: i32 = -3;
const SLIME: i32 = -4;
const LAVA: i32 = -5;
const LIQUIDS: std::ops::RangeInclusive<i32> = LAVA..=WATER;
/// How far apart a walk's paces are, and how finely heights are tried.
const PACE: f32 = 16.0;
/// The four level paces a player takes from a place, along the axes.
const FLAT: [[f32; 2]; 4] = [[PACE, 0.0], [-PACE, 0.0], [0.0, PACE], [0.0, -PACE]];
/// A pace each way across a corner, as a running player cuts it.
const CORNERS: [[f32; 2]; 4] = [[PACE, PACE], [PACE, -PACE], [-PACE, PACE], [-PACE, -PACE]];
const FINE: f32 = 2.0;
/// How many paces a run that crosses a sliding door may take to come onto it (BOT-2.37): from a
/// place beside it, the first.
const PACES_ONTO: usize = 2;
/// How many fine steps make a pace: a walk toward a trigger from a place tries each short of it.
const WALKED_INTO: u8 = 8;
/// How far within a plat's edge its trigger is (`plat_spawn_inside_trigger`: "`tmin = self.mins +
/// '25 25 0';`").
const TRIGGER_INSET: f32 = 25.0;
/// How far a plat's trigger reaches over its top ("`tmax = self.maxs - '25 25 -8';`",
/// `plat_spawn_inside_trigger`).
const TRIGGER_OVER: f32 = 8.0;
/// The `spawnflags` bit of a plat whose trigger stays low ("`float PLAT_LOW_TRIGGER = 1;`",
/// `plats.qc`).
const PLAT_LOW_TRIGGER: u32 = 1;
/// How near across a walker comes to a place of its route for the place to be come to (BOT-4.8).
pub const REACHED_ACROSS: f32 = 24.0;
/// How far below a walker may stand and still have come to a place of its route (BOT-4.8), at most
/// [`CLIMB`] above it.
pub const REACHED_HEIGHT: f32 = 48.0;
/// How near across a walker comes to its place on a lift that is to carry it up, and waits there
/// (BOT-4.8): the graph rides a plat only from a place so far within its trigger's reach.
pub const ABOARD: f32 = 4.0;
/// The middle of a player's box above its origin, where `SV_CheckWater` finds it waist deep
/// (PHYS-8.4).
const WAIST: f32 = (HEAD - FEET) / 2.0;
/// How far ahead `CheckWaterJump` looks for a wall, and how high above the origin it looks
/// for one and for room over it (`start_z = start_z + 8;`, `end = start + v_forward*24;`,
/// `start_z = start_z + self.maxs_z - 8;`; QW-10.11).
const WATER_JUMP_AHEAD: f32 = 24.0;
const WATER_JUMP_WAIST: f32 = 8.0;
const WATER_JUMP_HEAD: f32 = 32.0;
/// How high the player's eye is above its origin (`view_ofs`, `PutClientInServer`).
const EYE: f32 = 22.0;
/// How far `PlaceItem` raises an item before dropping it, and how far `droptofloor` drops it
/// (`items.qc`, `self.origin_z = self.origin_z + 6`; `PF_droptofloor`, 256).
const ITEM_LIFT: f32 = 6.0;
/// The `spawnflags` of a `puzzle_piece` that floats where `PlaceItem` raised it.
const PIECE_FLOATS: u32 = 2;
const ITEM_DROP: f32 = 256.0;
/// How far `SV_LinkEdict` grows an item's box across, "to make items easier to pick up", and
/// how high an item's box is (`items.qc`, `setsize`).
const ITEM_REACH: f32 = 15.0;
const ITEM_HEIGHT: f32 = 56.0;
/// How far above a door's top an item may be and still stand on it.
const ITEM_REST: f32 = 32.0;
/// How far a player may be from a point and have reached it.
const NEAR: f32 = 48.0;
/// What `SV_LinkEdict` adds to every side of an edict's box, its `absmin` and `absmax`
/// (WinQuake/world.c). A brush model's own bounds need no such change: qbsp writes them a unit
/// within its brushes (QBSP-13.5) and the engine spreads them back by as much when it loads them
/// (BSP-15.4), so the bounds `qs-bsp` reads are the brushes' own.
const LINK_MARGIN: f32 = 1.0;
/// How much lower a `func_plat` with no `height` goes than it is tall (`plats.qc`:
/// `self.pos2_z = self.origin_z - self.size_z + 8`).
const PLAT_LIP: f32 = 8.0;
/// How far above its origin an `info_teleport_destination` puts a player (`triggers.qc`:
/// `self.origin = self.origin + '0 0 27'`).
const DESTINATION_LIFT: f32 = 27.0;
/// How far across, each way, the ground under a place still bears the player: a walker comes
/// near a place, not onto it, so the edge of a ledge the box only just overhangs is not one.
const FOOTING: f32 = 8.0;
/// How many times a pace a wall stops is halved to find where the player's box meets the wall:
/// to within half a unit of a pace.
const WALL_HALVINGS: u32 = 5;
/// How far up a plane's normal points, past which the engine takes it for ground (PHYS-7.2).
const FLOOR_NORMAL: f32 = 0.7;
/// The most paces a player is followed slipping down: 2048 units across.
const MOST_SLIPS: usize = 128;
/// The farthest a move that is no leap goes across: two paces are 32, a diagonal one 22.6.
const LEAP_LEAST: f32 = 40.0;
/// How many times a fall's last fine step is halved to find the floor: to a 64th of a unit.
const REST_HALVINGS: u32 = 7;
/// The height of a cell of the search, in units.
const CELL_HEIGHT: f32 = 8.0;
/// The world hull a player's box collides with, and the one drawn (BSP-15).
const PLAYER_HULL: usize = 1;
const DRAWN_HULL: usize = 0;

/// `spawnflags` of a door (`doors.qc`).
/// Shub-Niggurath, whose death is the end of the game (`oldone.qc`).
const OLD_ONE: &str = "monster_oldone";
const DOOR_START_OPEN: u32 = 1;
const DOOR_DONT_LINK: u32 = 4;
/// `spawnflags` of a secret door that is shot open even when it is fired (`doors.qc`).
const SECRET_YES_SHOOT: u32 = 16;
/// `spawnflags` of a `func_togglewall` that blocks nothing until it is fired (`hip_part.qc`,
/// `START_OFF`).
const WALL_START_OFF: u32 = 1;
/// `spawnflags` of a trigger only something else fires (`triggers.qc`, `SPAWNFLAG_NOTOUCH`).
const NOTOUCH: u32 = 1;
/// The `angle` of an entity that moves up, and of one that moves down (`SetMovedir`).
const UP_ANGLE: f32 = -1.0;
const DOWN_ANGLE: f32 = -2.0;
/// Where a door is from where it is drawn before it opens: there.
const NOT_MOVED: Vec3 = Vec3::ZERO;
/// The keys a mod's entity names more targets by, which its `SUB_UseTargets` or its buttons fire as
/// `target` (BOT-2.12). Id's and the add-ons' programs have no such fields.
const MORE_TARGETS: [&[u8]; 3] = [b"target2", b"target3", b"target4"];
/// The most corners a train's path is followed round.
const MOST_STOPS: usize = 64;

/// What a train does at a `path_corner` it comes to (`train_wait`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AtCorner {
    /// It goes on, after the corner's `wait`.
    Passes,
    /// It stays for good: a `wait` below 0 sets its next think before its own time, which
    /// `SV_Physics_Pusher` never runs (BOT-2.45).
    Parks,
}

/// A `path_corner`: where it is, the next corner's name, and what a train does there.
struct Corner {
    origin: Vec3,
    next: Option<String>,
    at: AtCorner,
}
/// The most doors a check follows; one past them is taken as open and listed as not judged.
const MOST_DOORS: usize = 128;

/// The moves a player is taken to have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Moves {
    /// A player's: walking, swimming, lifts, teleporters and a jump of [`JUMP`].
    #[default]
    Player,
    /// The level generator's: a player's with no jump, so that a ledge or a rail a player
    /// could jump over counts as a wall.
    Generator,
}

impl Moves {
    /// How high a jump climbs, if the moves have one.
    const fn jump(self) -> Option<f32> {
        match self {
            Self::Player => Some(JUMP),
            Self::Generator => None,
        }
    }
}

/// Why a map could not be checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayError {
    /// The BSP's entity lump does not parse.
    Lump(qs_map::MapError),
    /// The BSP has no world model.
    NoWorld,
    /// The map has no `info_player_start`.
    NoStart,
    /// The search passed `MOST_PLACES`.
    TooLarge,
}

impl core::fmt::Display for PlayError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Lump(error) => write!(f, "the entity lump does not read: {error}"),
            Self::NoWorld => f.write_str("the BSP has no world model"),
            Self::NoStart => f.write_str("the map has no info_player_start to start from"),
            Self::TooLarge => write!(
                f,
                "the map has more than {MOST_PLACES} places and states to search"
            ),
        }
    }
}

impl core::error::Error for PlayError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Lump(error) => Some(error),
            Self::NoWorld | Self::NoStart | Self::TooLarge => None,
        }
    }
}

/// What the generator's check of a level found wrong.
#[derive(Clone, Debug, PartialEq)]
pub enum Trap {
    /// The exit is reached from nowhere the start reaches.
    NoExit,
    /// A place the start reaches from which the exit is not.
    Stuck(Vec3),
    /// Walking reaches lava.
    Lava(Vec3),
    /// The search passed `MOST_PLACES`.
    TooLarge,
}

impl core::fmt::Display for Trap {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoExit => f.write_str("the exit is reached from nowhere the start reaches"),
            Self::Stuck(at) => {
                let [x, y, z] = at.get();
                write!(f, "a player who comes to {x} {y} {z} cannot reach the exit")
            }
            Self::Lava(at) => {
                let [x, y, z] = at.get();
                write!(f, "walking reaches lava at {x} {y} {z}")
            }
            Self::TooLarge => write!(
                f,
                "the level has more than {MOST_PLACES} places and states to search"
            ),
        }
    }
}

/// A brush model's box, as `setmodel` gives an entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    /// The box.
    pub bounds: Bounds,
}

impl Volume {
    /// The bounds of brush model `model` of `bsp`, as `setmodel` gives an entity.
    fn of_model(bsp: &Bsp<'_>, model: usize) -> Option<Self> {
        bsp.models.get(model).map(|m| Self {
            bounds: Bounds::new(Vec3::from(m.mins), Vec3::from(m.maxs)),
        })
    }

    /// Whether `at` is over the box or under it, its sides grown by `margin`.
    fn reaches_across(&self, at: Vec3, margin: f32) -> bool {
        let (min, max) = (self.bounds.mins(), self.bounds.maxs());
        (min.x() - margin..=max.x() + margin).contains(&at.x())
            && (min.y() - margin..=max.y() + margin).contains(&at.y())
    }

    /// Whether a player's box with its origin at `at`, grown by `margin` on every side,
    /// touches the box.
    fn touched(&self, at: Vec3, margin: f32) -> bool {
        let player = Bounds::new(
            at - Vec3::new(HALF, HALF, FEET),
            at + Vec3::new(HALF, HALF, HEAD),
        );
        player.grown(Vec3::splat(margin)).touches(self.bounds)
    }

    /// Whether a player's origin going straight from `from` to `to` touches the box with the
    /// player's box on the way.
    fn passed(&self, from: Vec3, to: Vec3) -> bool {
        let origins = Bounds::new(
            self.bounds.mins() - Vec3::new(HALF, HALF, HEAD),
            self.bounds.maxs() + Vec3::new(HALF, HALF, FEET),
        );
        graph::line_enters_box(from, to, origins).is_some()
    }
}

/// The doors a player holds open, a bit for each. Their order is only a route search's tie break.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct Held(u128);

impl Held {
    /// Door `n`'s bit.
    fn door(n: usize) -> Self {
        Self(
            u32::try_from(n)
                .ok()
                .and_then(|n| 1u128.checked_shl(n))
                .unwrap_or(0),
        )
    }

    fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn has(self, door: Self) -> bool {
        self.0 & door.0 != 0
    }

    fn covers(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// How much of the places and states a search visits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Search {
    /// Every state at every place, as a trap needs: a player may come to a place before
    /// opening what leads out of it.
    Whole,
    /// A state at a place only when no state already there opens all it opens, a move to it
    /// taken as one to the state that covers it: what is reached at all, since opening more
    /// never closes a way (but for a door that starts open and is shut by firing it). A trap
    /// found this way is a place no state leads out of: one that holds only for a player who
    /// comes there before opening what leads out is not found.
    Covering,
    /// One state at a place, all that has been opened by any way there, searched again each
    /// time that grows: every place reached and every move made in some state, as the bots'
    /// graph needs, with at most a state per place for each door, where the states of
    /// [`Search::Covering`] grow as the doors' combinations do.
    Merged,
}

/// Where a player sets a firing off.
#[derive(Clone, Copy, Debug)]
enum Where {
    /// Touching an item's box at either place, as an item is picked up: the middle of its box
    /// where it lies, and where it lies once the door it stands on has moved. The box reaches
    /// `below` under the item's origin.
    Item { at: [Vec3; 2], below: f32 },
    /// Inside a volume, as a trigger is touched.
    Inside(Volume),
    /// Beside a solid volume, as a button is pressed: within a pace of it.
    Beside(Volume),
    /// Where a player sees a box, to shoot what is there: a point's box is the point.
    Seen(Bounds),
}

/// What a player opens by reaching a place.
#[derive(Clone, Copy, Debug)]
struct Firing {
    at: Where,
    opens: Held,
}

impl Firing {
    /// A firing at `at` that opens `opens`.
    const fn new(at: Where, opens: Held) -> Self {
        Self { at, opens }
    }
}

/// A door that something opens: its brush model and its bit.
#[derive(Clone, Copy, Debug)]
struct Door {
    model: usize,
    /// How far it is from where it is drawn before it opens: a train spawns at its first
    /// corner (`func_train_find`).
    from: Vec3,
    /// What opens it; `None` for one taken as open from the start.
    opener: Option<Held>,
    /// Where it is when open.
    open: Open,
    /// Whether it stays open.
    stays: Stays,
    /// Where it starts.
    starts: Starts,
}

/// A door that a player's touch does not open (BOT-2.23): only something firing it, a shot or a
/// `killtarget` does. Its brush model, and its origin where the map places it, which is where it
/// stands shut.
#[derive(Clone, Copy, Debug)]
struct ShutDoor {
    model: usize,
    rest: Vec3,
}

/// Where a door starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Starts {
    /// Where it is drawn.
    Shut,
    /// Where it opens to (`DOOR_START_OPEN`): firing it moves it to where it is drawn.
    Open,
}

/// Whether a door stays where it opens to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stays {
    /// It does: `wait -1`, which a key door always has, or a `DOOR_TOGGLE` fired once at most.
    Open,
    /// It comes back after `wait` seconds (`door_hit_top`), so a player passes where either place
    /// leaves room.
    Returns,
    /// A `DOOR_TOGGLE` comes back at its next firing when there can be one (BOT-2.10), so a
    /// player passes where either place leaves room.
    Toggles,
}

/// Where a door is when open.
#[derive(Clone, Copy, Debug)]
enum Open {
    /// Moved by this much from where it is drawn, and as solid there (`func_door`).
    By(Vec3),
    /// Out of the way (`func_door_secret`, whose two moves the check does not follow).
    Gone,
}

impl Door {
    /// Whether the door, as it is with `held`, holds the point `at` of the player's hull.
    fn holds(&self, ground: &Ground<'_>, held: Held, at: Vec3) -> bool {
        // A door nothing need fire opens when touched.
        let fired = self.opener.is_none_or(|opener| held.has(opener));
        let at = at - self.from;
        let drawn = || ground.solid_in(PLAYER_HULL, self.model, at);
        let moved = || match self.open {
            Open::By(by) => ground.solid_in(PLAYER_HULL, self.model, at - by),
            Open::Gone => false,
        };
        match (self.starts, fired, self.stays) {
            (Starts::Shut, false, _) | (Starts::Open, true, Stays::Open) => drawn(),
            (Starts::Shut, true, Stays::Open) | (Starts::Open, false, _) => moved(),
            (Starts::Shut | Starts::Open, true, Stays::Returns | Stays::Toggles) => {
                drawn() && moved()
            }
        }
    }

    /// Where a door that comes back, by itself or at its next firing, stands while it is away
    /// (BOT-2.33, BOT-2.48), as how far it is from where it is drawn, once `held` has fired it;
    /// `None` for any other door.
    fn away(&self, held: Held) -> Option<Vec3> {
        let (Stays::Returns | Stays::Toggles, Open::By(by), Some(opener)) =
            (self.stays, self.open, self.opener)
        else {
            return None;
        };
        held.has(opener).then_some(match self.starts {
            Starts::Shut => self.from + by,
            Starts::Open => self.from,
        })
    }

    /// Where a player falling from `at` comes down on a door that comes back, where firing moved it
    /// (BOT-2.33, BOT-2.48): a bridge that rises for its `wait`, or until it is fired again, bears
    /// the player meanwhile.
    fn catches(&self, ground: &Ground<'_>, held: Held, at: Vec3) -> Option<f32> {
        let away = self.away(held)?;
        let on = Volume::of_model(ground.bsp, self.model)?.bounds.maxs().z() + away.z() + FEET;
        let [x, y, _] = at.get();
        (on <= at.z() + FINE
            && [
                [FOOTING, 0.0],
                [-FOOTING, 0.0],
                [0.0, FOOTING],
                [0.0, -FOOTING],
            ]
            .into_iter()
            .all(|[dx, dy]| {
                ground.solid_in(
                    PLAYER_HULL,
                    self.model,
                    Vec3::new(x + dx, y + dy, on - FINE) - away,
                )
            }))
        .then_some(on)
    }

    /// What firing the door gave, when the door stays where firing moves it and a running game has
    /// its entity there, `origin` from where it is drawn (BOT-2.26); `None` otherwise.
    fn fired_at(&self, origin: Vec3) -> Option<Held> {
        let (Stays::Open, Open::By(by), Some(opener)) = (self.stays, self.open, self.opener) else {
            return None;
        };
        let fired = match self.starts {
            Starts::Shut => self.from + by,
            Starts::Open => self.from,
        };
        let [x, y, z] = (origin - fired).get();
        (x.abs().max(y.abs()).max(z.abs()) <= FINE).then_some(opener)
    }

    /// Where a door that something fires, and that then stays, may stand with `held`, each as how
    /// far it is from where it is drawn (BOT-2.7): where it starts, and once fired where that
    /// moves it; `None` for any other door.
    fn stands(&self, held: Held) -> Option<Vec<Vec3>> {
        let fired = held.has(self.opener?);
        let (Stays::Open, Open::By(by)) = (self.stays, self.open) else {
            return None;
        };
        let moved = self.from + by;
        let (first, then) = match self.starts {
            Starts::Shut => (self.from, moved),
            Starts::Open => (moved, self.from),
        };
        let mut stands = vec![first];
        if fired {
            stands.push(then);
        }
        Some(stands)
    }
}

/// `SetMovedir` (`subs.qc`): the way an entity of `angles` moves, `'0 -1 0'` up and `'0 -2 0'`
/// down, else `makevectors (self.angles)`'s `v_forward`.
#[expect(
    clippy::float_cmp_const,
    reason = "SetMovedir compares the angles exactly: `if (self.angles == '0 -1 0')`"
)]
fn movedir([pitch, yaw, _]: [f32; 3]) -> Vec3 {
    if pitch == 0.0 && yaw == UP_ANGLE {
        return Vec3::new(0.0, 0.0, 1.0);
    }
    if pitch == 0.0 && yaw == DOWN_ANGLE {
        return Vec3::new(0.0, 0.0, -1.0);
    }
    let (pitch, yaw) = (pitch.to_radians(), yaw.to_radians());
    Vec3::new(
        pitch.cos() * yaw.cos(),
        pitch.cos() * yaw.sin(),
        -pitch.sin(),
    )
}

/// A lift (`func_plat`): the box over which it moves, the height of its top when up, as it is
/// drawn, and when down, its `height` lower (`pos2_z = self.origin_z - self.height`).
#[derive(Clone, Copy, Debug)]
struct Lift {
    /// What sends it down from its top for the first time, when it waits to be fired.
    opener: Option<Held>,
    /// The brush model of a plat, by which a running game's [`LiftTravel`] finds it.
    plat: Option<usize>,
    min: [f32; 2],
    max: [f32; 2],
    top: f32,
    bottom: f32,
    /// How far above where it is drawn it stands down.
    down: f32,
    /// How far under its bottom a player is still on it: a door's height, as the check takes a
    /// door that moves as open where it passes, so a player there stands on the floor under it;
    /// 0 for a plat.
    depth: f32,
    /// What sends a plat up (BOT-2.13); a door has none.
    trigger: Option<LiftTrigger>,
    rises: Rises,
}

/// When a lift that has been fired rises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rises {
    /// After it has gone down: a plat, or a door that firing lowers and that comes back.
    Again,
    /// As it is fired, a door that firing raises. It carries only a player who fires it from on
    /// it, by a touch or otherwise (BOT-2.48).
    AsFired,
}

/// The box of the trigger that sends a plat up from its bottom (BOT-2.13).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiftTrigger {
    /// Its least and greatest corners.
    pub bounds: Bounds,
}

/// How high a plat's trigger reaches (`PLAT_LOW_TRIGGER`, `plats.qc`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TriggerReach {
    /// To [`TRIGGER_OVER`] over the plat's top where it stands up.
    Travel,
    /// To [`TRIGGER_OVER`] over its top where it stands down ("`tmax_z = tmin_z + 8;`").
    Low,
}

impl LiftTrigger {
    /// Id's, of a plat drawn as `plat` that goes down `height`: [`TRIGGER_INSET`] within its
    /// edge, or a unit wide in its middle along an axis where that leaves nothing, and from its
    /// top where it stands down as high as `reach` has it (`plat_spawn_inside_trigger`).
    fn of_plat(plat: Bounds, height: f32, reach: TriggerReach) -> Self {
        let along = |min: f32, max: f32| {
            if max - min <= 2.0 * TRIGGER_INSET {
                let middle = min.midpoint(max);
                (middle, middle + 1.0)
            } else {
                (min + TRIGGER_INSET, max - TRIGGER_INSET)
            }
        };
        let ([min_x, min_y, _], [max_x, max_y, top]) = (plat.mins().get(), plat.maxs().get());
        let ((low_x, high_x), (low_y, high_y)) = (along(min_x, max_x), along(min_y, max_y));
        let low = top - height;
        let high = match reach {
            TriggerReach::Travel => top + TRIGGER_OVER,
            TriggerReach::Low => low + TRIGGER_OVER,
        };
        Self {
            bounds: Bounds::new(
                Vec3::new(low_x, low_y, low),
                Vec3::new(high_x, high_y, high),
            ),
        }
    }

    /// Whether the box of a player anywhere within [`ABOARD`] across of `at` touches it.
    fn touched_near(&self, at: Vec3) -> bool {
        let reach = HALF - ABOARD;
        let (min, max) = (self.bounds.mins(), self.bounds.maxs());
        (min.x() - reach..=max.x() + reach).contains(&at.x())
            && (min.y() - reach..=max.y() + reach).contains(&at.y())
            && at.z() - FEET <= max.z()
            && at.z() + HEAD >= min.z()
    }
}

/// How far above where it is drawn a running game's `func_plat` stands up and down, its `pos1_z`
/// and `pos2_z` (BOT-2.11).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiftTravel {
    /// Its brush model, `*n`'s `n`.
    pub model: usize,
    /// When up, 0 for id's plat.
    pub up: f32,
    /// When down, its `height` below 0 for id's plat.
    pub down: f32,
    /// The trigger that sends it up, when the game has one of its own for it (BOT-2.13).
    pub trigger: Option<LiftTrigger>,
}

/// A button or trigger of a running game, and the brush models touching it moves, as the level's
/// QuakeC does it (BOT-11.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    /// The edict touched.
    pub by: usize,
    /// How a player sets it off.
    pub touched: Touched,
    /// Its box in the world, `absmin` to `absmax`: where a player's box touches it
    /// (`SV_TouchLinks`). Its brush model's name is no guide, as id's `InitTrigger` clears a
    /// trigger's `model` once it is linked.
    pub at: Bounds,
    /// The brush models the touch moves or removes.
    pub moves: Vec<usize>,
}

/// How a player sets off what it touches (BOT-11.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touched {
    /// By coming into its box, as a trigger (`SOLID_TRIGGER`).
    Inside,
    /// By running into it, as a button (`SOLID_BSP`).
    Beside,
}

/// What a lift is built from, which says whether a player at its bottom can only be carried
/// up or may walk on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bears {
    /// A `func_plat`: whoever stands on it at its bottom is taken up at once.
    Plat,
    /// A `func_door` that moves up or down, with depth: the place under it is its doorway too.
    Door,
}

impl Lift {
    /// What it is built from: a plat has no depth, a door has its height.
    fn bears(&self) -> Bears {
        if self.depth > 0.0 {
            Bears::Door
        } else {
            Bears::Plat
        }
    }

    /// Whether a player's middle at `at` is over the lift.
    fn holds(&self, at: Vec3) -> bool {
        (self.min[0]..=self.max[0]).contains(&at.x())
            && (self.min[1]..=self.max[1]).contains(&at.y())
    }

    /// Whether a player that stands at `at`, or up to [`ABOARD`] from it, sends the lift up from
    /// its bottom (BOT-2.13): one that touches a plat's trigger, and any on a door.
    fn sends_up(&self, at: Vec3) -> bool {
        self.trigger.is_none_or(|trigger| trigger.touched_near(at))
    }

    /// Whether a player at `at` stands on the lift up.
    fn at_top(&self, at: Vec3) -> bool {
        self.holds(at) && (at.z() - (self.top + FEET)).abs() < FINE
    }

    /// Whether a player at `at` stands on the lift down: on it, on the floor of its shaft at
    /// most a step below its top, from where a player steps onto it, or on a floor over it below
    /// where it stops at its top (BOT-2.28). A lift passes through the world (`MOVETYPE_PUSH`),
    /// and as it rises it pushes up a player standing over it.
    fn at_bottom(&self, at: Vec3) -> bool {
        let on = self.bottom + FEET;
        self.holds(at) && (on - CLIMB - self.depth..self.top + FEET - FINE).contains(&at.z())
    }
}

/// A `func_door` that comes back by itself and slides sideways when fired, as a bridge drawn
/// back into a wall (BOT-2.37).
#[derive(Clone, Copy, Debug)]
struct Slide {
    /// What fires it.
    opener: Held,
    /// Its box where it is drawn, as it starts.
    bounds: Bounds,
    /// Which way firing moves it, and how far.
    by: Vec3,
    /// How fast it moves: its `speed`, or [`Slide::SPEED`].
    speed: f32,
}

impl Slide {
    /// How fast a door with no `speed` moves: "`if (!self.speed) self.speed = 100;`"
    /// (`func_door`, `doors.qc`).
    const SPEED: f32 = 100.0;

    /// Whether a player at `at` stands at the height of its top where it is drawn.
    fn level(&self, at: Vec3) -> bool {
        (at.z() - (self.bounds.maxs().z() + FEET)).abs() < FINE
    }

    /// The least of its corners along `ahead`: its back edge as it moves that way.
    fn back(&self, ahead: Vec3) -> f32 {
        let (min, max) = (self.bounds.mins(), self.bounds.maxs());
        [
            [min.x(), min.y()],
            [min.x(), max.y()],
            [max.x(), min.y()],
            [max.x(), max.y()],
        ]
        .into_iter()
        .map(|[x, y]| Vec3::new(x, y, 0.0).dot(ahead))
        .fold(f32::INFINITY, f32::min)
    }

    /// Whether a player's box at `at` is over its top where it is drawn.
    fn under(&self, at: Vec3) -> bool {
        let (min, max) = (self.bounds.mins(), self.bounds.maxs());
        (min.x() - HALF..max.x() + HALF).contains(&at.x())
            && (min.y() - HALF..max.y() + HALF).contains(&at.y())
    }
}

/// How a player comes to where a move ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// On foot, swimming, falling or carried there.
    Gone,
    /// By a running jump across a gap (`Ground::leaps`).
    Leapt,
    /// Sent there by a teleporter, which it came to at this place.
    Sent(Vec3),
    /// Carried there by a `trigger_push`, having walked or jumped into it (BOT-2.32).
    Flown(Launch),
}

/// Where a move ends, how the player comes there, and the doors opened by what it set off on the
/// way.
#[derive(Clone, Copy, Debug)]
struct Landing {
    at: Vec3,
    way: Way,
    crossed: Crossed,
}

/// The doors opened by the triggers a move passes (BOT-2.20): those a player's box touches on the
/// way; and whether it passes through an exit (BOT-2.39).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Crossed {
    touched: Held,
    exit: Exit,
}

impl Crossed {
    /// What either move opens, and whether either passes through an exit.
    fn with(self, other: Self) -> Self {
        Self {
            touched: self.touched.with(other.touched),
            exit: if self.exit == Exit::Touched {
                Exit::Touched
            } else {
                other.exit
            },
        }
    }
}

/// Whether a move passes through an exit, a `trigger_changelevel`, on its way (BOT-2.39).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Exit {
    #[default]
    Missed,
    Touched,
}

impl Landing {
    /// A move to `at` that sets nothing off on the way.
    fn still(at: Vec3) -> Self {
        Self {
            at,
            way: Way::Gone,
            crossed: Crossed::default(),
        }
    }

    /// Where the player goes itself: to a teleporter that sends it on, else to where the move ends.
    const fn gone_to(&self) -> Vec3 {
        match self.way {
            Way::Sent(from) => from,
            Way::Gone | Way::Leapt | Way::Flown(_) => self.at,
        }
    }
}

/// Whether a train goes round its corners for ever, or comes to one it stays at (BOT-2.45).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Round {
    /// It goes on from every corner.
    Loops,
    /// It stays at the stop of this index once it comes there: its corner's `wait` is below 0.
    ParksAt(usize),
}

/// A train (`func_train`): its brush model's bounds as drawn, each corner it stops at as how
/// far it is then from where it is drawn, what starts it when it waits to be fired, and whether
/// it comes to a stop it stays at.
#[derive(Clone, Debug)]
struct Train {
    model: usize,
    volume: Volume,
    stops: Vec<Vec3>,
    opener: Option<Held>,
    round: Round,
}

impl Train {
    /// The indexes of the stops of `made` the train comes to after the one of index `from`, in
    /// order (`train_next`): round to `from` again, or up to the one it stays at (BOT-2.45). It
    /// goes on from none once it stays.
    fn onward(&self, made: &[Vec3], from: usize) -> impl Iterator<Item = usize> {
        let parks = match self.round {
            Round::ParksAt(at) if at < made.len() => Some(at),
            Round::ParksAt(_) | Round::Loops => None,
        };
        let count = if parks == Some(from) { 0 } else { made.len() };
        (0..made.len())
            .cycle()
            .skip(from.saturating_add(1))
            .take(count)
            .scan(false, move |parked, stop| {
                (!*parked).then(|| {
                    *parked = parks == Some(stop);
                    stop
                })
            })
    }

    /// The stops it comes to with `held`: its first alone until what it waits for fires it.
    fn stops_made(&self, held: Held) -> &[Vec3] {
        if self.opener.is_none_or(|opener| held.has(opener)) {
            &self.stops
        } else {
            self.stops.get(..1).unwrap_or_default()
        }
    }

    /// The stops, in order, at which a player at `at` stands on the train, or on the floor at
    /// most a step below its top there, from where a player steps onto it.
    fn boarded(&self, at: Vec3, held: Held) -> impl Iterator<Item = usize> {
        (0..)
            .zip(self.stops_made(held))
            .filter_map(move |(stop, by)| {
                let [dx, dy, dz] = by.get();
                let on = self.volume.bounds.maxs().z() + dz + FEET;
                ((self.volume.bounds.mins().x() + dx..=self.volume.bounds.maxs().x() + dx)
                    .contains(&at.x())
                    && (self.volume.bounds.mins().y() + dy..=self.volume.bounds.maxs().y() + dy)
                        .contains(&at.y())
                    && (on - CLIMB..=on + FINE).contains(&at.z()))
                .then_some(stop)
            })
    }

    /// The stop from which the train, on its way up to its next, comes under a player at `at`
    /// and carries it (BOT-2.28): the player is over its top there, and below where a player
    /// stands on it at the next. A train moves through the world (PHYS-3.2), so it may rise from
    /// under a floor.
    fn rises_under(&self, at: Vec3, held: Held) -> Option<usize> {
        let (min, max) = (self.volume.bounds.mins(), self.volume.bounds.maxs());
        let made = self.stops_made(held);
        (0..)
            .zip(made)
            .filter_map(|(stop, by)| {
                let then = made.get(self.onward(made, stop).next()?)?;
                Some((stop, (by, then)))
            })
            .find_map(|(stop, (by, then))| {
                let [x, y, _] = (at - *by).get();
                ((min.x()..=max.x()).contains(&x)
                    && (min.y()..=max.y()).contains(&y)
                    && (max.z() + by.z() + FEET - FINE..max.z() + then.z() + FEET)
                        .contains(&at.z()))
                .then_some(stop)
            })
    }

    /// Where a player falling from `at` comes down on the train at one of the stops it makes
    /// with `held` (BOT-2.35): the highest of its tops there under the player's middle, as a
    /// running jump onto a moving bridge lands.
    fn catches(&self, held: Held, at: Vec3) -> Option<f32> {
        let (min, max) = (self.volume.bounds.mins(), self.volume.bounds.maxs());
        self.stops_made(held)
            .iter()
            .filter(|by| {
                let [x, y, _] = (at - **by).get();
                (min.x()..=max.x()).contains(&x) && (min.y()..=max.y()).contains(&y)
            })
            .map(|by| max.z() + by.z() + FEET)
            .filter(|&on| on <= at.z() + FINE)
            .max_by(f32::total_cmp)
    }
}

/// A door, a train, a plat or a button that alone bears a player at a place (BOT-2.7): its brush
/// model, and how far it is then from where it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bearer {
    model: usize,
    moved: Vec3,
    /// Whether it stays where it goes, or comes back there by itself, as a plat once fired does.
    stays: Stays,
}

/// Where a running game has a brush model's entity (BOT-2.7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mover {
    /// Its `origin`: how far it is from where it is drawn.
    pub origin: Vec3,
    /// Its `nextthink`, 0 when nothing it does is due: a plat that moves, or that waits to go
    /// back down, has one, and one not yet fired has none.
    pub nextthink: f32,
    /// Its `velocity`: `SUB_CalcMove` sets it as the entity moves, and `SUB_CalcMoveDone` sets it
    /// to `'0 0 0'` once it is there.
    pub velocity: Vec3,
    /// Whether the walker's touch opens it (BOT-2.27).
    pub touch: Touch,
}

/// Whether a walker's touch opens a door, as the game's `door_touch` has it (BOT-2.27).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Touch {
    /// It does not: the door has no key, or the walker lacks it.
    #[default]
    Shut,
    /// It does: a key door, and the walker holds its key.
    Opens,
}

/// A push that is always on (`trigger_push`, BOT-2.31): its volume, and the way it pushes.
#[derive(Clone, Copy, Debug)]
struct Push {
    volume: Volume,
    way: Vec3,
    /// The velocity each touch gives a player: "`other.velocity = self.speed * self.movedir *
    /// 10;`" (BOT-2.32).
    velocity: Vec3,
}

impl Push {
    /// The flags of a `trigger_push`: `PUSH_ONCE` (1), after which it is gone, and those the
    /// mods add, some of which turn it off or let a player go against it. Those above are the
    /// skills and modes it is in.
    const FLAGS: u32 = 0xff;
    /// How fast one with no `speed` pushes, a tenth of it: "`if (!self.speed) self.speed =
    /// 1000;`".
    const SPEED: f32 = 1000.0;
    /// The `speed` at which its speed, ten times that, is more than a player gets back in a
    /// frame: `sv_accelerate` 10 times `sv_maxspeed` 320 in 1/72 s is 44, its friction less.
    const LEAST: f32 = 10.0;
    /// How many times its `speed` a push's velocity is.
    const TIMES: f32 = 10.0;

    /// The push `r` makes; `None` when a firing or a flag may turn it off, or a player may go
    /// against it.
    fn new(r: &Read<'_>, volume: Volume) -> Option<Self> {
        let off = r.number(b"spawnflags") & Self::FLAGS != 0
            || r.text(b"targetname").is_some()
            || r.text(b"target").is_some();
        // `InitTrigger`: "`if (self.angles != '0 0 0') SetMovedir ();`".
        let turned = r.angles().iter().any(|angle| angle.abs() > 0.0);
        let speed = r.float(b"speed").filter(|speed| speed.abs() > 0.0);
        let speed = speed.unwrap_or(Self::SPEED);
        let way = movedir(r.angles());
        (!off && turned && speed > Self::LEAST).then(|| Self {
            volume,
            way,
            velocity: way * (speed * Self::TIMES),
        })
    }

    /// Whether a player going straight from `from` to `to` touches it, going against it:
    /// "`other.velocity = self.speed * self.movedir * 10;`" each time it does.
    fn stops(&self, from: Vec3, to: Vec3) -> bool {
        let by = to - from;
        let along: f32 = Axis::ALL
            .into_iter()
            .map(|axis| by[axis] * self.way[axis])
            .sum();
        if along > -FINE {
            return false;
        }
        let length = by.get().iter().map(|by| by.abs()).fold(0.0, f32::max);
        let mut gone = 0.0;
        while gone < length {
            let part = gone / length;
            let at = from + by * part;
            if self.volume.touched(at, 0.0) {
                return true;
            }
            gone += PACE;
        }
        self.volume.touched(to, 0.0)
    }
}

/// A teleporter: its volume and where it sends a player.
#[derive(Clone, Copy, Debug)]
struct Teleport {
    volume: Volume,
    to: Vec3,
    /// What starts it when it has a `targetname`: until then it sends no one (`teleport_touch`:
    /// "not fired yet").
    opener: Option<Held>,
}

impl Teleport {
    /// Whether it sends a player who holds `held`.
    fn works(&self, held: Held) -> bool {
        self.opener.is_none_or(|opener| held.has(opener))
    }
}

/// What a sought entity is.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Sought {
    /// A key (`item_key1`, `item_key2`), or a Hexen II `puzzle_piece`.
    Key,
    /// A weapon (`weapon_*`).
    Weapon,
    /// Any other item (`item_*`).
    Item,
    /// A secret (`trigger_secret`).
    Secret,
}

/// An entity a player should reach.
#[derive(Clone, Debug)]
struct Wanted {
    entity: usize,
    kind: Sought,
    classname: String,
    at: Where,
    point: Vec3,
    /// What sets it off when something fires it, as a secret with a `targetname` is.
    fired: Option<Held>,
}

/// A place in whole units, with its height in eighths: a cell of the search.
type Cell = [u32; 3];

/// A place, and what is held there.
type Node = (Cell, Held);

/// The cell `at` is in.
fn cell(at: Vec3) -> Cell {
    // Adding 0 makes a negative zero positive, so that one cell has one key.
    [at.x(), at.y(), at.z() / CELL_HEIGHT].map(|c| (c.floor() + 0.0).to_bits())
}

/// The places and states a search has still to move from. A covering search moves first from
/// those that have opened the most, so that a place reached with less open later is covered
/// and not searched again; a whole search goes in the order the states were found.
#[derive(Default)]
struct Queue {
    /// The states, by their places in the search, by how many doors each has opened.
    by_opened: BTreeMap<u32, VecDeque<u32>>,
}

impl Queue {
    fn push(&mut self, id: u32, node: Node, search: Search) {
        let rank = match search {
            Search::Whole => 0,
            Search::Covering | Search::Merged => node.1.0.count_ones(),
        };
        self.by_opened.entry(rank).or_default().push_back(id);
    }

    fn pop(&mut self) -> Option<u32> {
        let mut most = self.by_opened.last_entry()?;
        let node = most.get_mut().pop_front();
        if most.get().is_empty() {
            most.remove();
        }
        node
    }
}

/// What a search from a start found.
struct Explored {
    /// Each place and state reached, in the order found, and where in it.
    nodes: Vec<(Node, Vec3)>,
    /// Each move made: the state it reaches and the state it is from, by their places in
    /// `nodes`.
    moves: Vec<(u32, u32)>,
    /// Those of them that are leaps (`Ground::leaps`).
    leapt: HashSet<(u32, u32)>,
    /// Where the player comes to the teleporter that makes the move, for those that one does.
    sent: HashMap<(u32, u32), Vec3>,
    /// Those that a push makes (BOT-2.32).
    flown: HashSet<(u32, u32)>,
    /// Whether each state is in lava, where the player died.
    dead: Vec<bool>,
    /// Whether a move to each state passes through an exit on its way (BOT-2.39).
    exited: Vec<Exit>,
}

/// An entity of the lump as the check reads it.
struct Read<'e> {
    /// Its place in the lump.
    place: usize,
    entity: &'e Entity,
    classname: String,
    model: Option<usize>,
}

impl Read<'_> {
    fn text(&self, key: &[u8]) -> Option<String> {
        self.entity
            .value(key)
            .filter(|value| !value.is_empty())
            .map(|value| String::from_utf8_lossy(value).into_owned())
    }

    /// A whole number a key holds, 0 for none or one that is not a number.
    fn number(&self, key: &[u8]) -> u32 {
        self.text(key)
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0)
    }

    /// The names firing the entity fires: its `target`, and a mod's [`MORE_TARGETS`] (BOT-2.12).
    fn targets(&self) -> impl Iterator<Item = String> {
        std::iter::once(&b"target"[..])
            .chain(MORE_TARGETS)
            .filter_map(|key| self.text(key))
    }

    /// What firing the entity fires: its `target`s, and its `killtarget` removed
    /// (`SUB_UseTargets`).
    fn fired(&self) -> Vec<Event> {
        let mut fired: Vec<Event> = self.targets().map(Event::Name).collect();
        // `elvtr_use` moves an elevator by the button that fires it (`elvButnDir`, `btnPos`).
        if self.classname == "func_elvtr_button" {
            fired.extend(self.text(b"target").map(Event::Floor));
        }
        fired.extend(self.text(b"killtarget").map(Event::Kill));
        fired
    }

    /// The number a key holds, if it holds one.
    fn float(&self, key: &[u8]) -> Option<f32> {
        self.text(key)
            .and_then(|text| text.trim().parse::<f32>().ok())
    }

    /// The vector `key` holds, 0 for each part that is missing or no number.
    fn vector(&self, key: &[u8]) -> Option<Vec3> {
        let text = self.text(key)?;
        let mut parts = text
            .split_whitespace()
            .map(|p| p.parse::<f32>().unwrap_or(0.0));
        let mut next = || parts.next().unwrap_or(0.0);
        Some(Vec3::new(next(), next(), next()))
    }

    /// How far a door or a button goes along `way`, by `along` when given or else by its size that
    /// way, less its `lip`, which is `lip` when it has none (`pos2` of `func_door` and
    /// `func_button`).
    fn slides(&self, way: Vec3, volume: Volume, along: Option<f32>, lip: f32) -> Vec3 {
        let size = volume.bounds.maxs() - volume.bounds.mins();
        let lip = self.float(b"lip").filter(|lip| *lip != 0.0).unwrap_or(lip);
        let by = along.unwrap_or_else(|| way.dot(size).abs()) - lip;
        way * by
    }

    /// How far the entity moves by its `movedir` key (BOT-2.9), which the rerelease's add-ons
    /// take for a door in place of the way of its `angles`; `None` with none, or one of 0.
    fn movedir(&self) -> Option<Vec3> {
        self.vector(b"movedir").filter(|way| !way.is_zero())
    }

    /// The entity's `angles`, or its `angle` as the yaw, as `ED_ParseEdict` reads it.
    fn angles(&self) -> [f32; 3] {
        (self
            .vector(b"angles")
            .unwrap_or_else(|| Vec3::new(0.0, self.float(b"angle").unwrap_or(0.0), 0.0)))
        .get()
    }

    /// Whether it stays as firing it leaves it: a `wait` below 0.
    fn waits_forever(&self) -> bool {
        self.float(b"wait").is_some_and(|wait| wait < 0.0)
    }

    /// Whether a key holds a number other than 0, as QuakeC's `if (self.health)` reads it.
    fn set(&self, key: &[u8]) -> bool {
        self.text(key)
            .and_then(|text| text.trim().parse::<f32>().ok())
            .is_some_and(|value| value != 0.0)
    }

    fn origin(&self) -> Vec3 {
        self.entity.origin().to_f32()
    }
}

/// How the check takes an entity's class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// One it follows.
    Known,
    /// One whose effect on a player it does not follow.
    Unjudged,
}

impl Class {
    /// id's classes whose effect on a player the check follows, or which have none: decoration,
    /// sound, light, monsters, paths and the like.
    const KNOWN: [&'static str; 34] = [
        "worldspawn",
        "air_bubbles",
        "event_lightning",
        "func_bossgate",
        "func_button",
        "func_door",
        "func_door_secret",
        "func_elvtr_button",
        "func_episodegate",
        "func_illusionary",
        "func_new_plat",
        "func_plat",
        "func_togglewall",
        "func_wall",
        "misc_explobox",
        "misc_explobox2",
        "misc_fireball",
        "misc_noisemaker",
        "noclass",
        "path_corner",
        "puzzle_piece",
        "trigger_changelevel",
        "trigger_counter",
        "trigger_hurt",
        "trigger_monsterjump",
        "trigger_multiple",
        "trigger_once",
        "trigger_onlyregistered",
        "trigger_relay",
        "trigger_secret",
        "trigger_setskill",
        "trigger_teleport",
        "viewthing",
        "info_teleport_destination",
    ];
    /// Prefixes of id's classes of the same kind.
    const KNOWN_PREFIXES: [&'static str; 7] = [
        "ambient_", "info_", "item_", "light", "monster_", "trap_", "weapon_",
    ];

    fn of(classname: &str) -> Self {
        if Self::KNOWN.contains(&classname)
            || Self::KNOWN_PREFIXES
                .iter()
                .any(|prefix| classname.starts_with(prefix))
        {
            Self::Known
        } else {
            Self::Unjudged
        }
    }
}

/// What is fired: a name, the elevators of a name by an elevator's button, the entities of a name
/// removed (`killtarget`, `SUB_UseTargets`), or a door opened.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Event {
    Name(String),
    Floor(String),
    Kill(String),
    Door(usize),
}

/// What firing each name or opening each door fires in turn.
#[derive(Default)]
struct Chains(BTreeMap<Event, BTreeSet<Event>>);

impl Chains {
    fn link(&mut self, from: Event, to: Event) {
        self.0.entry(from).or_default().insert(to);
    }

    /// The doors `events` open, through every chain.
    fn opens(&self, events: impl IntoIterator<Item = Event>) -> Held {
        let mut seen = BTreeSet::new();
        let mut queue: Vec<Event> = events.into_iter().collect();
        let mut held = Held::default();
        while let Some(event) = queue.pop() {
            if !seen.insert(event.clone()) {
                continue;
            }
            if let Event::Door(n) = event {
                held = held.with(Held::door(n));
            }
            queue.extend(self.0.get(&event).into_iter().flatten().cloned());
        }
        held
    }
}

/// Each `func_door`'s group of linked doors (`LinkDoors`): those that touch, unless one is
/// `DOOR_DONT_LINK`, are one door.
fn linked_doors(doors: &[(usize, Volume, u32)]) -> Vec<usize> {
    let mut group: Vec<usize> = (0..doors.len()).collect();
    let root = |group: &[usize], mut n: usize| {
        while let Some(&up) = group.get(n) {
            if up == n {
                break;
            }
            n = up;
        }
        n
    };
    for (a, (_, va, fa)) in doors.iter().enumerate() {
        for (b, (_, vb, fb)) in doors.iter().enumerate().skip(a.saturating_add(1)) {
            let touching = va.bounds.touches(vb.bounds);
            if touching && fa & DOOR_DONT_LINK == 0 && fb & DOOR_DONT_LINK == 0 {
                let (ra, rb) = (root(&group, a), root(&group, b));
                if let Some(slot) = group.get_mut(rb) {
                    *slot = ra;
                }
            }
        }
    }
    (0..doors.len()).map(|n| root(&group, n)).collect()
}

/// What a compiled map is to a moving player.
pub struct Ground<'a> {
    hulls: HullSet,
    bsp: &'a Bsp<'a>,
    moves: Moves,
    /// What a jump reaches, if the moves have one: [`JUMP`] high, or [`QW_JUMP`] in QuakeWorld.
    jump: Option<Jumps>,
    doors: Vec<Door>,
    /// The doors a player's touch does not open, which a route keeps out of while the game has
    /// them shut (BOT-2.23).
    shut: Vec<ShutDoor>,
    /// The brush models that are always solid.
    walls: Vec<usize>,
    firings: Vec<Firing>,
    lifts: Vec<Lift>,
    slides: Vec<Slide>,
    /// The numbers a player moves by: the gravity, and how fast it runs (BOT-2.40).
    motion: Motion,
    new_plats: Vec<NewPlat>,
    buttons: Vec<Button>,
    trains: Vec<Train>,
    teleports: Vec<Teleport>,
    pushes: Vec<Push>,
    /// The world's bounds: past its sides and under its bottom is the void, as good as solid
    /// to a walker.
    world: Volume,
    /// The player start, if the map has one.
    start: Option<Vec3>,
    /// Where a player spawns: every `info_player_start`, `info_player_coop` and
    /// `info_player_deathmatch`, in the lump's order.
    spawns: Vec<Vec3>,
    /// Each `trigger_changelevel`'s volume and its entity.
    exits: Vec<(usize, Volume)>,
    wanted: Vec<Wanted>,
    /// The entities not judged, by place in the lump, with their classnames.
    unjudged: Vec<(usize, String)>,
    /// What each entity not judged that names a `target` or a `killtarget` fires, as though it
    /// fired once a player sees it; kept apart until [`Ground::fire_unjudged`].
    unjudged_firings: Vec<Firing>,
    /// What opens to a player that holds all it needs (BOT-2.17).
    locks: Vec<Lock>,
    /// The most places and states a search takes before it gives up: [`MOST_PLACES`] unless
    /// [`Ground::with_most_places`] lowers it.
    most_places: usize,
    /// What a running game has opened for good (BOT-2.26): each search starts holding it.
    open_now: Held,
}

impl<'a> Ground<'a> {
    /// The ground with its searches giving up past `most` places and states, or past
    /// [`MOST_PLACES`] when that is fewer. A study of many large levels bounds its time so.
    #[must_use]
    pub fn with_most_places(mut self, most: usize) -> Self {
        self.most_places = most.min(MOST_PLACES);
        self
    }

    /// Takes each entity not judged that names a `target` or a `killtarget` to fire it, or remove
    /// what it names, once a player sees it, as a
    /// monster with a `target` is (BOT-2.4): a door only it opens, through any relays, opens
    /// then. The check itself never does, so what it finds stays what it follows.
    pub fn fire_unjudged(&mut self) {
        self.firings.append(&mut self.unjudged_firings);
    }

    /// Takes each door that stays open, and that the running game has where firing moves it, to
    /// be open from every start (BOT-2.26). `origins` gives each brush model's entity in the game
    /// and its `origin`. Such a door does not shut again, so a graph made from where the player
    /// stands does not take the player to stand in it.
    pub fn opened_now(&mut self, origins: &[(usize, Vec3)]) {
        for &(model, origin) in origins {
            for door in self.doors.iter().filter(|door| door.model == model) {
                if let Some(opener) = door.fired_at(origin) {
                    self.open_now = self.open_now.with(opener);
                }
            }
        }
    }

    /// Takes each of `openings`, measured in the running game, to open the doors it moves once a
    /// player reaches it (BOT-11.4), besides what the check reads from the entities.
    pub fn opened_in_play(&mut self, openings: &[Opening]) {
        for opening in openings {
            let opens = self
                .doors
                .iter()
                .filter(|door| opening.moves.contains(&door.model))
                .filter_map(|door| door.opener)
                .fold(Held::default(), Held::with);
            let volume = Volume { bounds: opening.at };
            if opens != Held::default() {
                let at = match opening.touched {
                    Touched::Inside => Where::Inside(volume),
                    Touched::Beside => Where::Beside(volume),
                };
                self.firings.push(Firing::new(at, opens));
            }
        }
    }

    /// Takes a player to move by `motion`, the numbers of the running game (BOT-2.40).
    pub fn moves_by(&mut self, motion: &Motion) {
        self.jump = self.jump.map(|jump| jump.under(motion));
        self.motion = *motion;
    }

    /// Takes each lift of `travels` to be sent up by the trigger the running game has for it
    /// (BOT-2.13), and to go between where it has it up and down, in place of where its `height`
    /// puts it as id's `func_plat` reads it: a mod's may be drawn at its bottom (BOT-2.11). One
    /// that waits to be fired stands at that top until it is.
    pub fn lifts_travel(&mut self, travels: &[LiftTravel]) {
        for lift in &mut self.lifts {
            let Some(travel) = travels
                .iter()
                .find(|travel| lift.plat == Some(travel.model))
            else {
                continue;
            };
            // A plat is up where it is drawn until told otherwise.
            let drawn = lift.top;
            lift.top = drawn + travel.up;
            lift.bottom = drawn + travel.down;
            lift.down = travel.down;
            lift.trigger = travel.trigger.or(lift.trigger);
            for door in &mut self.doors {
                if door.model == travel.model {
                    door.from = Vec3::new(0.0, 0.0, travel.up);
                }
            }
        }
    }

    /// The ground of `bsp`, from its entity lump as a single player game at `skill` spawns it,
    /// for a player with `moves`: in a Hexen II map, the Paladin.
    ///
    /// # Errors
    ///
    /// [`PlayError::Lump`] when the lump does not parse and [`PlayError::NoWorld`] for a BSP
    /// with no models.
    pub fn new(bsp: &'a Bsp<'a>, moves: Moves, skill: Skill) -> Result<Self, PlayError> {
        let skill = skill.level();
        let inhibit = match bsp.format {
            BspFormat::Quake => Inhibit::Quake {
                deathmatch: Deathmatch::Off,
                skill,
            },
            BspFormat::Hexen2 => Inhibit::Hexen2 {
                play: Hexen2Play::Single(PlayerClass::PALADIN),
                skill,
            },
        };
        Self::in_game(bsp, moves, inhibit)
    }

    /// The ground of `bsp` as a game that frees the entities `inhibit` names spawns it, for a
    /// player with `moves`.
    ///
    /// # Errors
    ///
    /// As [`Ground::new`].
    #[expect(
        clippy::too_many_lines,
        reason = "one pass over the lump reads every class the check follows"
    )]
    pub fn in_game(bsp: &'a Bsp<'a>, moves: Moves, inhibit: Inhibit) -> Result<Self, PlayError> {
        let lump = MapFile::parse(bsp.entity_lump).map_err(PlayError::Lump)?;
        let world = Volume::of_model(bsp, 0).ok_or(PlayError::NoWorld)?;
        // The entities the engine keeps in the game: it frees the rest before their spawn
        // functions run (EDICT-8.4, QW-7.2, H2-13.8); never the world.
        let read: Vec<Read<'_>> = lump
            .entities
            .iter()
            .enumerate()
            .filter(|&(place, entity)| {
                let flags = entity
                    .value(b"spawnflags")
                    .and_then(|text| std::str::from_utf8(text).ok()?.trim().parse::<f32>().ok())
                    .unwrap_or(0.0);
                place == 0 || !inhibit.inhibits(flags)
            })
            .map(|(place, entity)| Read {
                place,
                entity,
                classname: entity
                    .classname()
                    .map_or_default(|name| String::from_utf8_lossy(name).into_owned()),
                model: entity
                    .value(b"model")
                    .and_then(|model| std::str::from_utf8(model.strip_prefix(b"*")?).ok())
                    .and_then(|n| n.parse().ok()),
            })
            .collect();
        let mut ground = Self {
            hulls: HullSet::new(bsp),
            bsp,
            moves,
            jump: moves.jump().map(|jump| {
                Jumps::measured(match inhibit {
                    Inhibit::QuakeWorld => QW_JUMP,
                    Inhibit::Quake { .. } | Inhibit::Hexen2 { .. } => jump,
                })
            }),
            doors: Vec::new(),
            shut: Vec::new(),
            walls: Vec::new(),
            firings: Vec::new(),
            lifts: Vec::new(),
            slides: Vec::new(),
            motion: Motion::DECLARED,
            new_plats: Vec::new(),
            buttons: Vec::new(),
            trains: Vec::new(),
            teleports: Vec::new(),
            pushes: Vec::new(),
            world,
            start: None,
            spawns: Vec::new(),
            exits: Vec::new(),
            wanted: Vec::new(),
            unjudged: Vec::new(),
            unjudged_firings: Vec::new(),
            locks: Vec::new(),
            most_places: MOST_PLACES,
            open_now: Held::default(),
        };
        let rules = Rules::of(inhibit);
        // The doors, linked, each group a bit, and the names that fire them.
        let mut chains = Chains::default();
        let doors: Vec<(usize, Volume, u32)> = read
            .iter()
            .enumerate()
            .filter(|(_, r)| r.classname == "func_door")
            .filter_map(|(at, r)| {
                let volume = Volume::of_model(bsp, r.model?)?;
                Some((at, volume, r.number(b"spawnflags")))
            })
            .collect();
        let groups = linked_doors(&doors);
        let mut bits: BTreeMap<usize, usize> = BTreeMap::new();
        // The bit of each key or puzzle piece something needs, before the doors' bits, and what each
        // locked door or trigger needs.
        let needed: BTreeSet<String> = read.iter().flat_map(|r| rules.needs(r)).collect();
        let pieces: BTreeMap<String, usize> =
            (0..).zip(needed).map(|(n, name)| (name, n)).collect();
        let mut locked: Vec<(Held, Vec<Event>)> = Vec::new();
        let mut shot: BTreeMap<usize, Volume> = BTreeMap::new();
        let mut closed: BTreeSet<usize> = BTreeSet::new();
        // The doors a player opens by coming to them, by their places in the lump.
        let mut touched: BTreeSet<usize> = BTreeSet::new();
        // The groups a player opens by a key or a shot, as often as it likes.
        let mut shut_again: BTreeSet<usize> = BTreeSet::new();
        for (&(at, volume, _), &group) in doors.iter().zip(&groups) {
            let Some(r) = read.get(at) else { continue };
            let needs = Held::all(&rules.needs(r), &pieces);
            let targetname = r.text(b"targetname");
            let health = r.set(b"health");
            if needs.is_none() && targetname.is_none() && !rules.shot_open(r) {
                continue;
            }
            closed.insert(group);
            if needs.is_some() || health {
                shut_again.insert(group);
            }
            let next = pieces.len().saturating_add(bits.len());
            let bit = *bits.entry(group).or_insert(next);
            if let Some(needs) = needs {
                locked.push((needs, vec![Event::Door(bit)]));
            }
            if let Some(name) = targetname {
                chains.link(Event::Kill(name.clone()), Event::Door(bit));
                chains.link(Event::Name(name), Event::Door(bit));
            }
            if health {
                shot.entry(bit)
                    .and_modify(|v| v.bounds = v.bounds.joined(volume.bounds))
                    .or_insert(volume);
            }
        }
        let doors_end = pieces.len().saturating_add(bits.len());
        let tallies = Tallies::of(&read, doors_end, MOST_DOORS);
        for (&(at, volume, flags), &group) in doors.iter().zip(&groups) {
            let Some(r) = read.get(at) else { continue };
            let offset = rules.opens_by(r, volume);
            let open = offset.map_or(Open::Gone, Open::By);
            // `if (!self.wait) self.wait = 3`, and `if (self.items) self.wait = -1`.
            // A toggle door is moved back by its next firing, so it is either place, unless there
            // is none.
            let stays = if rules.toggles(flags) {
                let mut named = doors
                    .iter()
                    .zip(&groups)
                    .filter(|&(_, of)| *of == group)
                    .filter_map(|(&(at, ..), _)| read.get(at)?.text(b"targetname"));
                match (named.next(), named.next()) {
                    (Some(name), None)
                        if !shut_again.contains(&group) && rules.fired_once(&name, &read) =>
                    {
                        Stays::Open
                    }
                    (Some(_) | None, _) => Stays::Toggles,
                }
            } else if !rules.needs(r).is_empty() || r.waits_forever() {
                Stays::Open
            } else {
                Stays::Returns
            };
            let bit = bits.get(&group).copied();
            let opener = match bit {
                Some(bit) if closed.contains(&group) => {
                    if bit >= MOST_DOORS {
                        ground.unjudged.push((r.place, r.classname.clone()));
                        None
                    } else {
                        Some(Held::door(bit))
                    }
                }
                Some(_) | None => None,
            };
            // A door that moves up or down carries a player standing on it, as a lift does:
            // from the lower of its tops to the higher, once whatever opens it has. One whose
            // firing moves it down rises again only by itself, or by a touch of the player on it
            // that fires a toggle door again (BOT-2.46). A door that starts open spawns where
            // firing moves it, and firing moves it back to where it is drawn.
            let rises_again = match stays {
                Stays::Returns => true,
                Stays::Toggles => !closed.contains(&group),
                Stays::Open => false,
            };
            if let Some([0.0, 0.0, up]) = offset.map(Vec3::get)
                && up != 0.0
                && let raised = (up > 0.0) != (flags & DOOR_START_OPEN != 0)
                && (raised || rises_again)
            {
                let drawn = volume.bounds.maxs().z();
                ground.lifts.push(Lift {
                    opener,
                    plat: None,
                    min: [volume.bounds.mins().x(), volume.bounds.mins().y()],
                    max: [volume.bounds.maxs().x(), volume.bounds.maxs().y()],
                    top: drawn.max(drawn + up),
                    bottom: drawn.min(drawn + up),
                    down: up.min(0.0),
                    depth: volume.bounds.maxs().z() - volume.bounds.mins().z(),
                    trigger: None,
                    rises: if raised { Rises::AsFired } else { Rises::Again },
                });
            }
            // A door that slides sideways and comes back by itself bears a player standing on it
            // for a time once fired (BOT-2.37).
            if let (Some(by), Some(opener), Stays::Returns) = (offset, opener, stays)
                && by.z() == 0.0
                && !by.is_zero()
                && flags & DOOR_START_OPEN == 0
            {
                ground.slides.push(Slide {
                    opener,
                    bounds: volume.bounds,
                    by,
                    speed: r
                        .float(b"speed")
                        .filter(|speed| *speed > 0.0)
                        .unwrap_or(Slide::SPEED),
                });
            }
            if let Some(model) = r.model {
                let starts = if flags & DOOR_START_OPEN == 0 {
                    Starts::Shut
                } else {
                    Starts::Open
                };
                // `door_touch` opens only a key door, with the whole group linked to it, and only
                // to a player with its key, which the running game tells (BOT-2.27). `LinkDoors`
                // spawns no trigger field for a door with a `targetname` or `health`
                // ("shootable, fired, or key doors just needed the owner/enemy links, / they don't
                // spawn a field"). A door that turns on its hinges keeps its origin, so where it
                // stands does not show it shut.
                // One past `MOST_DOORS` has no opener, and is left unjudged. Firing one that starts
                // open (`DOOR_START_OPEN`) moves it to where it is drawn, which shuts it.
                if opener.is_some() && starts == Starts::Shut && offset.is_some() {
                    ground.shut.push(ShutDoor {
                        model,
                        rest: r.origin(),
                    });
                }
                // One a player's touch moves, that starts open, comes to where it is drawn as a
                // player comes within its trigger field, and stays there while the player is in
                // the field: so it stands where it is drawn for a player beside it or on it
                // (BOT-2.42).
                if opener.is_none() && starts == Starts::Open && !closed.contains(&group) {
                    ground.walls.push(model);
                } else {
                    ground.doors.push(Door {
                        model,
                        from: NOT_MOVED,
                        opener,
                        open,
                        stays,
                        starts,
                    });
                }
            }
            let Some(bit) = bit.filter(|_| opener.is_some()) else {
                if !closed.contains(&group) {
                    touched.insert(r.place);
                }
                continue;
            };
            for event in tallies.fired(r) {
                chains.link(Event::Door(bit), event);
            }
        }
        let mut next_bit = doors_end.saturating_add(tallies.by.len());
        for r in &read {
            if r.classname != "func_door_secret" {
                continue;
            }
            let Some(model) = r.model else { continue };
            let bit = next_bit;
            next_bit = next_bit.saturating_add(1);
            if bit >= MOST_DOORS {
                ground.unjudged.push((r.place, r.classname.clone()));
                continue;
            }
            let targetname = r.text(b"targetname");
            if let Some(name) = &targetname {
                chains.link(Event::Kill(name.clone()), Event::Door(bit));
                chains.link(Event::Name(name.clone()), Event::Door(bit));
            }
            if (targetname.is_none() || r.number(b"spawnflags") & SECRET_YES_SHOOT != 0)
                && let Some(volume) = Volume::of_model(bsp, model)
            {
                shot.insert(bit, volume);
            }
            for event in tallies.fired(r) {
                chains.link(Event::Door(bit), event);
            }
            // `secret_touch` only prints the door's message.
            ground.shut.push(ShutDoor {
                model,
                rest: r.origin(),
            });
            ground.doors.push(Door {
                model,
                from: NOT_MOVED,
                opener: Some(Held::door(bit)),
                open: Open::Gone,
                stays: Stays::Open,
                starts: Starts::Shut,
            });
        }
        // What fires what in turn.
        const RELAYS: [&str; 7] = [
            "trigger_relay",
            "trigger_counter",
            "trigger_once",
            "trigger_multiple",
            "trigger_secret",
            "func_button",
            "func_elvtr_button",
        ];
        // The names something fires (`target`), as against only removes (`killtarget`).
        let targeted: BTreeSet<String> = read.iter().flat_map(Read::targets).collect();
        // What each trigger that needs a piece is held by once a player touches it: it fires to a
        // player that has the piece too. One that something else fires is not followed there: in
        // Raven's 1.11 it then looks for the piece on what fired it, and in the mission pack on no
        // one.
        let mut tried: BTreeMap<usize, Held> = BTreeMap::new();
        for r in read.iter().filter(|r| r.classname != "func_door") {
            let Some(needs) = Held::all(&rules.needs(r), &pieces) else {
                continue;
            };
            let is_fired = r
                .text(b"targetname")
                .is_some_and(|name| targeted.contains(&name));
            if is_fired || next_bit >= MOST_DOORS {
                ground.unjudged.push((r.place, r.classname.clone()));
            }
            if next_bit >= MOST_DOORS {
                tried.insert(r.place, Held::default());
                continue;
            }
            let bit = Held::door(next_bit);
            tried.insert(r.place, bit);
            locked.push((needs.with(bit), tallies.fired(r)));
            next_bit = next_bit.saturating_add(1);
        }
        for r in read.iter().filter(|r| !tried.contains_key(&r.place)) {
            // A monster whose `targetname` something fires comes to the player then, out of a
            // closet or teleported in, and is taken to be killed, so its death fires its
            // targets.
            let fired_monster = r.classname.starts_with("monster_")
                && r.text(b"targetname")
                    .is_some_and(|name| targeted.contains(&name));
            // A counter fires once enough of what fires it has, by its lock.
            let counts = tallies.counters.contains_key(&r.place);
            if (RELAYS.contains(&r.classname.as_str()) || fired_monster)
                && !counts
                && let Some(name) = r.text(b"targetname")
            {
                for event in tallies.fired(r) {
                    chains.link(Event::Name(name.clone()), event);
                }
            }
        }
        // A wall something removes (`killtarget`) is a door that opens out of the way; a button is
        // gone.
        let killed: BTreeSet<String> = read.iter().filter_map(|r| r.text(b"killtarget")).collect();
        let mut removable: BTreeSet<usize> = BTreeSet::new();
        let mut removed: BTreeMap<usize, Held> = BTreeMap::new();
        for r in &read {
            let (Some(model), Some(name)) = (r.model, r.text(b"targetname")) else {
                continue;
            };
            let is_button = BUTTONS.contains(&r.classname.as_str());
            if !(is_button || matches!(r.classname.as_str(), "func_wall" | "func_bossgate"))
                || !killed.contains(&name)
                || next_bit >= MOST_DOORS
            {
                continue;
            }
            let bit = Held::door(next_bit);
            chains.link(Event::Kill(name), Event::Door(next_bit));
            next_bit = next_bit.saturating_add(1);
            if is_button {
                removed.insert(model, bit);
                continue;
            }
            // A wall a `killtarget` removes is gone from the game once it is.
            ground.shut.push(ShutDoor {
                model,
                rest: r.origin(),
            });
            ground.doors.push(Door {
                model,
                from: NOT_MOVED,
                opener: Some(bit),
                open: Open::Gone,
                stays: Stays::Open,
                starts: Starts::Shut,
            });
            removable.insert(model);
        }
        // Before the items, one of which may lie on a button.
        ground.buttons = read
            .iter()
            .filter(|r| BUTTONS.contains(&r.classname.as_str()))
            .filter_map(|r| Button::new(r, bsp, removed.get(&r.model?).copied()))
            .collect();
        // A plat with a `targetname` waits at its top until fired (`plats.qc`: `self.state =
        // STATE_UP`), and a train spawns at its first corner, where it stays until fired
        // when it has one (`func_train_find`), and is out of the way once it moves.
        // Each corner: where it is, and the corner after it.
        let corners: BTreeMap<String, Corner> = read
            .iter()
            .filter(|r| r.classname == "path_corner")
            .filter_map(|r| {
                let at = if r.float(b"wait").is_some_and(|wait| wait < 0.0) {
                    AtCorner::Parks
                } else {
                    AtCorner::Passes
                };
                let corner = Corner {
                    origin: r.origin(),
                    next: r.text(b"target"),
                    at,
                };
                Some((r.text(b"targetname")?, corner))
            })
            .collect();
        let mut plat_bits: BTreeMap<usize, Held> = BTreeMap::new();
        // What starts each teleporter with a `targetname`, and what shooting each trigger with
        // `health` does to it, by its place in the lump.
        let mut fired_bits: BTreeMap<usize, Held> = BTreeMap::new();
        // A secret something fires is found when it fires (`multi_use`), as one a player
        // does not touch is (`notouch`).
        let mut secret_bits: BTreeMap<usize, Held> = BTreeMap::new();
        for r in &read {
            if r.classname == "trigger_secret"
                && let Some(name) = r.text(b"targetname").filter(|_| next_bit < MOST_DOORS)
            {
                chains.link(Event::Name(name), Event::Door(next_bit));
                secret_bits.insert(r.place, Held::door(next_bit));
                next_bit = next_bit.saturating_add(1);
            }
        }
        for r in &read {
            let Some(model) = r.model else { continue };
            let name = r.text(b"targetname");
            let (fired, past_the_doors) = if next_bit < MOST_DOORS {
                (name, None)
            } else {
                (None, name)
            };
            match r.classname.as_str() {
                "func_plat" | "func_togglewall" | "trigger_teleport"
                    if past_the_doors.is_some() =>
                {
                    // What fires it is followed no more, so it is left as it spawns.
                    ground.unjudged.push((r.place, r.classname.clone()));
                }
                _ => {}
            }
            match r.classname.as_str() {
                "func_plat" => {
                    // It waits at its top, solid there as it is drawn, until fired.
                    if let Some(name) = fired {
                        chains.link(Event::Name(name), Event::Door(next_bit));
                        let bit = Held::door(next_bit);
                        plat_bits.insert(model, bit);
                        ground.doors.push(Door {
                            model,
                            from: NOT_MOVED,
                            opener: Some(bit),
                            open: Open::Gone,
                            stays: Stays::Open,
                            starts: Starts::Shut,
                        });
                        next_bit = next_bit.saturating_add(1);
                    }
                }
                // Hipnotic's wall, seen or not, which each firing puts up or takes away
                // (`blocker_use`); with no name one that is up stays up.
                "func_togglewall" => {
                    let starts = if r.number(b"spawnflags") & WALL_START_OFF == 0 {
                        Starts::Shut
                    } else {
                        Starts::Open
                    };
                    let opener = fired.map(|name| {
                        chains.link(Event::Name(name), Event::Door(next_bit));
                        let bit = Held::door(next_bit);
                        next_bit = next_bit.saturating_add(1);
                        bit
                    });
                    match (opener, starts) {
                        (None, Starts::Open) => {}
                        (None, Starts::Shut) => ground.walls.push(model),
                        (Some(opener), starts) => ground.doors.push(Door {
                            model,
                            from: NOT_MOVED,
                            opener: Some(opener),
                            open: Open::Gone,
                            stays: Stays::Returns,
                            starts,
                        }),
                    }
                }
                "func_new_plat" => {
                    let mut left = true;
                    let plat = NewPlat::new(r, bsp, &mut chains, || {
                        left = next_bit < MOST_DOORS;
                        let bit = left.then(|| Held::door(next_bit));
                        next_bit = next_bit.saturating_add(usize::from(left));
                        bit
                    });
                    if !left {
                        ground.unjudged.push((r.place, r.classname.clone()));
                    }
                    ground.new_plats.extend(plat);
                }
                "trigger_teleport" => {
                    if let Some(name) = fired {
                        chains.link(Event::Name(name), Event::Door(next_bit));
                        fired_bits.insert(r.place, Held::door(next_bit));
                        next_bit = next_bit.saturating_add(1);
                    }
                }
                // A trigger with `health` is solid until shot (`trigger_multiple`: `SOLID_BBOX`),
                // and then fires and is gone.
                "trigger_once"
                | "trigger_multiple"
                | "trigger_secret"
                | "trigger_onlyregistered"
                    if r.set(b"health") && next_bit < MOST_DOORS =>
                {
                    let bit = Held::door(next_bit);
                    fired_bits.insert(r.place, bit);
                    ground.doors.push(Door {
                        model,
                        from: NOT_MOVED,
                        opener: Some(bit),
                        open: Open::Gone,
                        stays: Stays::Open,
                        starts: Starts::Shut,
                    });
                    next_bit = next_bit.saturating_add(1);
                }
                "trigger_push" => {
                    let volume = Volume::of_model(bsp, model);
                    ground
                        .pushes
                        .extend(volume.and_then(|volume| Push::new(r, volume)));
                }
                "func_train" => {
                    // Its corners in the order it goes round them (`train_next`), each as how
                    // far it is from where it is drawn: `targ.origin - self.mins`, up to the
                    // first it comes to and stays at (BOT-2.45). A corner's `wait` is kept as
                    // the train comes to it, so not that of the one it spawns at.
                    let Some(volume) = Volume::of_model(bsp, model) else {
                        continue;
                    };
                    let mut stops: Vec<Vec3> = Vec::new();
                    let mut parked = None;
                    let mut round = Round::Loops;
                    let mut name = r.text(b"target");
                    while let Some(corner) = name.as_ref().and_then(|n| corners.get(n)) {
                        let stop = corner.origin - volume.bounds.mins();
                        if !stops.is_empty() && corner.at == AtCorner::Parks {
                            if !stops.contains(&stop) {
                                stops.push(stop);
                            }
                            if let Some(at) = stops.iter().position(|&made| made == stop) {
                                round = Round::ParksAt(at);
                            }
                            parked = Some(stop);
                            break;
                        }
                        if stops.contains(&stop) || stops.len() >= MOST_STOPS {
                            break;
                        }
                        stops.push(stop);
                        name.clone_from(&corner.next);
                    }
                    let Some(&first) = stops.first() else {
                        continue;
                    };
                    let opener = fired.map(|name| {
                        chains.link(Event::Name(name), Event::Door(next_bit));
                        let bit = Held::door(next_bit);
                        next_bit = next_bit.saturating_add(1);
                        bit
                    });
                    ground.doors.push(Door {
                        model,
                        from: first,
                        opener,
                        open: parked.map_or(Open::Gone, |parked| Open::By(parked - first)),
                        stays: Stays::Open,
                        starts: Starts::Shut,
                    });
                    ground.trains.push(Train {
                        model,
                        volume,
                        stops,
                        opener,
                        round,
                    });
                }
                _ => {}
            }
        }
        ground.locks = locked
            .into_iter()
            .map(|(needs, events)| Lock::all(needs, chains.opens(events)))
            .collect();
        for r in &read {
            if let Some(&(of, least)) = tallies.counters.get(&r.place) {
                let opens = chains.opens(tallies.fired(r));
                ground.locks.push(Lock { of, least, opens });
            }
        }
        let fires = |r: &Read<'_>| {
            tried
                .get(&r.place)
                .copied()
                .unwrap_or_else(|| chains.opens(tallies.fired(r)))
        };
        // The teleporters' destinations.
        let destinations: BTreeMap<String, Vec3> = read
            .iter()
            .filter(|r| r.classname == "info_teleport_destination")
            .filter_map(|r| {
                let mut at = r.origin();
                at[Axis::Z] += DESTINATION_LIFT;
                Some((r.text(b"targetname")?, at))
            })
            .collect();
        // The trains that a teleporter sends a player into, to telefrag Shub-Niggurath, on a map
        // that has it: its death is the end of the game (BOT-2.43).
        let finale_trains: BTreeSet<String> = if read.iter().any(|r| r.classname == OLD_ONE) {
            read.iter()
                .filter(|r| r.classname == "misc_teleporttrain")
                .filter_map(|r| r.text(b"targetname"))
                .collect()
        } else {
            BTreeSet::new()
        };
        for r in &read {
            let place = r.place;
            let volume = r.model.and_then(|model| Volume::of_model(bsp, model));
            let class = r.classname.as_str();
            match (class, volume) {
                ("info_player_start", _) => {
                    ground.start = ground.start.or_else(|| Some(r.origin()));
                    ground.spawns.push(r.origin());
                }
                ("info_player_coop" | "info_player_deathmatch", _) => {
                    ground.spawns.push(r.origin());
                }
                ("trigger_changelevel", Some(volume)) => ground.exits.push((place, volume)),
                ("func_wall" | "func_bossgate", Some(_)) => {
                    ground
                        .walls
                        .extend(r.model.filter(|model| !removable.contains(model)));
                }
                ("func_plat", Some(volume)) => {
                    let top = volume.bounds.maxs().z();
                    let height = r
                        .text(b"height")
                        .and_then(|text| text.trim().parse::<f32>().ok())
                        .filter(|height| *height != 0.0)
                        .unwrap_or_else(|| {
                            volume.bounds.maxs().z() - volume.bounds.mins().z() - PLAT_LIP
                        });
                    let min = [volume.bounds.mins().x(), volume.bounds.mins().y()];
                    let max = [volume.bounds.maxs().x(), volume.bounds.maxs().y()];
                    let reach = if r.number(b"spawnflags") & PLAT_LOW_TRIGGER == 0 {
                        TriggerReach::Travel
                    } else {
                        TriggerReach::Low
                    };
                    ground.lifts.push(Lift {
                        opener: r.model.and_then(|model| plat_bits.get(&model).copied()),
                        plat: r.model,
                        min,
                        max,
                        top,
                        bottom: top - height,
                        down: -height,
                        depth: 0.0,
                        // The QuakeC reads the bounds the engine has, its brushes' own.
                        trigger: Some(LiftTrigger::of_plat(volume.bounds, height, reach)),
                        rises: Rises::Again,
                    });
                }
                ("trigger_teleport", Some(volume))
                    if r.text(b"target")
                        .is_some_and(|name| finale_trains.contains(&name)) =>
                {
                    ground.exits.push((place, volume));
                }
                ("trigger_teleport", Some(volume)) => {
                    match r.text(b"target").and_then(|name| destinations.get(&name)) {
                        Some(&to) => ground.teleports.push(Teleport {
                            volume,
                            to,
                            opener: fired_bits.get(&place).copied(),
                        }),
                        None => ground.unjudged.push((place, r.classname.clone())),
                    }
                }
                ("func_button" | "func_elvtr_button", Some(volume)) => {
                    let at = if r.set(b"health") {
                        Where::Seen(volume.bounds)
                    } else {
                        Where::Beside(volume)
                    };
                    ground.firings.push(Firing::new(at, fires(r)));
                }
                // "`SUB_UseTargets();`" as it opens (`door_go_up`).
                ("func_door", Some(volume))
                    if touched.contains(&place) && !r.fired().is_empty() =>
                {
                    ground
                        .firings
                        .push(Firing::new(Where::Beside(volume), fires(r)));
                }
                (
                    "trigger_once"
                    | "trigger_multiple"
                    | "trigger_secret"
                    | "trigger_onlyregistered",
                    Some(volume),
                ) => {
                    let shot = r.set(b"health");
                    let at = if shot {
                        Some(Where::Seen(volume.bounds))
                    } else if r.number(b"spawnflags") & NOTOUCH == 0 {
                        Some(Where::Inside(volume))
                    } else {
                        None
                    };
                    if let Some(at) = at {
                        let gone = fired_bits.get(&place).copied().unwrap_or_default();
                        ground.firings.push(Firing::new(at, fires(r).with(gone)));
                    }
                    if class == "trigger_secret" {
                        ground.wanted.push(Wanted {
                            entity: place,
                            kind: Sought::Secret,
                            classname: r.classname.clone(),
                            at: if shot {
                                Where::Seen(volume.bounds)
                            } else {
                                Where::Inside(volume)
                            },
                            point: volume.bounds.centre(),
                            fired: secret_bits.get(&place).copied(),
                        });
                    }
                }
                _ if class.starts_with("item_")
                    || class.starts_with("weapon_")
                    || class == "puzzle_piece" =>
                {
                    let kind = match class {
                        "item_key1" | "item_key2" | "puzzle_piece" => Sought::Key,
                        _ if class.starts_with("weapon_") => Sought::Weapon,
                        _ => Sought::Item,
                    };
                    // A key or a piece nothing needs has no bit.
                    let piece = rules.gives(r).and_then(|name| pieces.get(&name).copied());
                    let opens = fires(r).with(piece.map_or_default(Held::door));
                    // A key, a sigil or an artifact's box reaches 24 below its origin, as the
                    // player's does; any other item's sits on its origin (`items.qc`).
                    let below = if class.starts_with("item_key")
                        || class.starts_with("item_artifact")
                        || class == "item_sigil"
                    {
                        FEET
                    } else {
                        0.0
                    };
                    // Health, ammo and `item_weapon` boxes reach from their origin 32 along x and
                    // y (`setsize (self, '0 0 0', '32 32 56')`); any other is centred on it.
                    let corner = matches!(
                        class,
                        "item_health"
                            | "item_shells"
                            | "item_spikes"
                            | "item_rockets"
                            | "item_cells"
                            | "item_weapon"
                    );
                    let across = if corner { HALF } else { 0.0 };
                    let [ox, oy, oz] = r.origin().get();
                    let middle =
                        if class == "puzzle_piece" && r.number(b"spawnflags") & PIECE_FLOATS != 0 {
                            Some(Vec3::new(ox, oy, oz + ITEM_LIFT))
                        } else {
                            ground.dropped(Vec3::new(ox + across, oy + across, oz), below)
                        };
                    // The game removes an item with no floor in reach.
                    let Some(middle) = middle else {
                        continue;
                    };
                    let at = Where::Item {
                        at: [middle, ground.carried(middle)],
                        below,
                    };
                    ground.firings.push(Firing::new(at, opens));
                    let [mx, my, mz] = middle.get();
                    ground.wanted.push(Wanted {
                        entity: place,
                        kind,
                        classname: r.classname.clone(),
                        at,
                        point: Vec3::new(mx - across, my - across, mz),
                        fired: None,
                    });
                }
                // One whose `targetname` something's `target` names waits in a closet and dies
                // once fired (the relays); any other, a name only a `killtarget` uses included,
                // once a player sees it. Shub-Niggurath dies only by a telefrag, which ends the
                // game (BOT-2.43).
                _ if class.starts_with("monster_")
                    && class != OLD_ONE
                    && r.targets().next().is_some()
                    && !r
                        .text(b"targetname")
                        .is_some_and(|name| targeted.contains(&name)) =>
                {
                    ground
                        .firings
                        .push(Firing::new(Where::Seen(Bounds::at(r.origin())), fires(r)));
                }
                _ => {}
            }
            if Class::of(class) == Class::Unjudged {
                ground.unjudged.push((place, r.classname.clone()));
                if !r.fired().is_empty() {
                    ground.unjudged_firings.push(Firing::new(
                        Where::Seen(volume.map_or_else(|| Bounds::at(r.origin()), |v| v.bounds)),
                        fires(r),
                    ));
                }
            }
        }
        for (bit, volume) in shot {
            ground.firings.push(Firing::new(
                Where::Seen(volume.bounds),
                chains.opens([Event::Door(bit)]),
            ));
        }
        ground.unjudged.sort_unstable();
        ground.unjudged.dedup();
        Ok(ground)
    }

    /// Where an item spawned at `origin`, whose box reaches `below` under it, comes to rest:
    /// `PlaceItem` raises it [`ITEM_LIFT`] and `droptofloor` drops it at most [`ITEM_DROP`];
    /// `None` when it finds no floor, and the game removes it.
    fn dropped(&self, at: Vec3, below: f32) -> Option<Vec3> {
        let [x, y, z] = at.get();
        // The player's box reaches FEET below its origin: an item's box bottom is where a
        // player standing there would have its feet.
        let top = z + ITEM_LIFT - below + FEET;
        let [_, _, rest] = (self.rest(Held::default(), Vec3::new(x, y, top))).get();
        (top - rest <= ITEM_DROP).then_some(Vec3::new(x, y, rest - FEET + below))
    }

    /// Where an item at `point` lies once the door it stands on, if any, has moved: an item
    /// rides down with its floor (`MOVETYPE_TOSS`).
    fn carried(&self, point: Vec3) -> Vec3 {
        for door in &self.doors {
            let (Open::By(by), Some(volume)) = (door.open, Volume::of_model(self.bsp, door.model))
            else {
                continue;
            };
            // Where the door starts, and how far firing moves it: a door that starts open is
            // moved back to where it is drawn.
            let (start, moves) = match door.starts {
                Starts::Shut => (door.from, by),
                Starts::Open => (door.from + by, -by),
            };
            let [sx, sy, sz] = start.get();
            let [x, y, z] = point.get();
            let under = (volume.bounds.mins().x() + sx..=volume.bounds.maxs().x() + sx)
                .contains(&x)
                && (volume.bounds.mins().y() + sy..=volume.bounds.maxs().y() + sy).contains(&y)
                && (volume.bounds.maxs().z() + sz - LINK_MARGIN
                    ..=volume.bounds.maxs().z() + sz + ITEM_REST)
                    .contains(&z);
            if under {
                return point + moves;
            }
        }
        point
    }

    /// Hull `index` of brush model `model`, and its first node.
    fn hull(&self, index: usize, model: usize) -> Option<(Hull<'_>, i32)> {
        let heads = &self.bsp.models.get(model)?.headnode;
        Some((self.hulls.hull(index, heads), *heads.get(index)?))
    }

    /// Whether `at` is in the solid of hull `index` of `model`; a hull that cannot be read is
    /// taken as solid.
    fn solid_in(&self, index: usize, model: usize, at: Vec3) -> bool {
        // A brush entity's player hull is its bounds grown by the player's box: a point outside
        // that is out of it, and the hull need not be walked.
        if model != 0
            && index == PLAYER_HULL
            && let Some(volume) = Volume::of_model(self.bsp, model)
        {
            let (min, max) = (volume.bounds.mins(), volume.bounds.maxs());
            let [x, y, z] = at.get();
            if x < min.x() - HALF
                || x > max.x() + HALF
                || y < min.y() - HALF
                || y > max.y() + HALF
                || z < min.z() - HEAD
                || z > max.z() + FEET
            {
                return false;
            }
        }
        self.hull(index, model).is_none_or(|(hull, head)| {
            !hull
                .point_contents(head, at)
                .is_ok_and(|contents| contents != CONTENTS_SOLID)
        })
    }

    /// Whether the player's box at `at` is in the world's solid, a wall, or a door `held` does
    /// not open.
    fn blocked(&self, held: Held, at: Vec3) -> bool {
        // Past the sides or under the bottom: nothing moves up but a swimmer, so the top
        // needs no bound, and a map open to the sky stands under none.
        let (min, max) = (self.world.bounds.mins(), self.world.bounds.maxs());
        if at.x() < min.x()
            || at.x() > max.x()
            || at.y() < min.y()
            || at.y() > max.y()
            || at.z() < min.z()
        {
            return true;
        }
        self.solid_in(PLAYER_HULL, 0, at)
            || self
                .walls
                .iter()
                .any(|&model| self.solid_in(PLAYER_HULL, model, at))
            || self.doors.iter().any(|door| door.holds(self, held, at))
            || self
                .new_plats
                .iter()
                .any(|plat| plat.blocks(self, held, at))
            || self
                .buttons
                .iter()
                .any(|button| button.blocks(self, held, at))
    }

    /// The contents of the point `at`, as the world's drawn hull has them.
    fn contents(&self, at: Vec3) -> i32 {
        self.hull(DRAWN_HULL, 0)
            .and_then(|(hull, head)| hull.point_contents(head, at).ok())
            .unwrap_or(CONTENTS_SOLID)
    }

    /// Whether the player at `at` is waist deep in a liquid (PHYS-8.4): 1 above its feet, without
    /// which it is in none, and at its middle (BOT-2.49).
    fn swimming(&self, at: Vec3) -> bool {
        [1.0 - FEET, WAIST]
            .into_iter()
            .all(|up| LIQUIDS.contains(&self.contents(at.with_z(at.z() + up))))
    }

    /// Whether a player whose origin is at `at` is hurt where it stands: the contents 1 above
    /// its feet, its `watertype` (PHYS-8.4), are slime or lava, which `WaterMove` hurts
    /// (`client.qc`: `T_Damage (self, world, world, 10*self.waterlevel)` in lava,
    /// `4*self.waterlevel` in slime) (BOT-2.4).
    pub(crate) fn hurts(&self, at: Vec3) -> bool {
        matches!(self.contents(at.with_z(at.z() - FEET + 1.0)), SLIME | LAVA)
    }

    /// Whether any of the player's box at `at` is in lava, from the feet up.
    fn in_lava(&self, at: Vec3) -> bool {
        let mut z = at.z() - FEET + 1.0;
        while z <= at.z() + HEAD {
            if self.contents(at.with_z(z)) == LAVA {
                return true;
            }
            z += PACE;
        }
        false
    }

    /// Whether a player whose origin is at `at` sees the box `target`, to shoot it: nothing of
    /// the world's drawn hull on the line from its eye toward the box's middle before the line
    /// meets the box (BOT-2.41).
    fn sees(&self, at: Vec3, target: Bounds) -> bool {
        let Some((hull, head)) = self.hull(DRAWN_HULL, 0) else {
            return false;
        };
        let eye = at.with_z(at.z() + EYE);
        let middle = target.centre();
        let point = graph::line_enters_box(eye, middle, target)
            .map_or(middle, |along| eye.scaled_add(along, middle - eye));
        let mut trace = Trace::new(point);
        recursive_hull_check(&hull, head, (eye, point), &mut trace).is_ok()
            && !trace.startsolid
            && trace.fraction >= 1.0
    }

    /// Where the box at `[x, y, z]` comes to rest falling from there: on a floor, on a plat at
    /// its bottom, on a button, or at the first height in a liquid it falls into, since a swimmer
    /// is then held up.
    fn rest(&self, held: Held, at: Vec3) -> Vec3 {
        let below = self.rest_in_world(held, at);
        let [x, y, _] = at.get();
        self.caught(held, at)
            .filter(|&on| below.z() <= on)
            .map_or(below, |on| Vec3::new(x, y, on))
    }

    /// Whether something that moves, as a train at a stop, catches a player at `at` there and
    /// bears it whole, though its box overhangs the edge (BOT-2.35).
    fn is_caught(&self, held: Held, at: Vec3) -> bool {
        self.caught(held, at)
            .is_some_and(|on| (on - at.z()).abs() < FINE)
    }

    /// Where a player falling from `at` lands on the highest plat or button under it.
    fn caught(&self, held: Held, at: Vec3) -> Option<f32> {
        self.plats_down(held, at)
            .map(|lift| lift.bottom + FEET)
            .chain(
                self.new_plats
                    .iter()
                    .filter_map(|plat| plat.catches(held, at)),
            )
            .chain(
                self.buttons
                    .iter()
                    .filter_map(|button| button.catches(self, held, at)),
            )
            .chain(
                self.doors
                    .iter()
                    .filter_map(|door| door.catches(self, held, at)),
            )
            .chain(
                self.trains
                    .iter()
                    .filter_map(|train| train.catches(held, at)),
            )
            .filter(|&on| on <= at.z() + FINE)
            .max_by(f32::total_cmp)
    }

    /// The plats that stand at their bottom under a player at `at` holding `held`: a plat waits
    /// there (`plats.qc`: `setorigin (self, self.pos2)`), and goes back there after a ride
    /// (`plat_hit_top`), once one waiting at its top has been fired; a door, a lift with depth,
    /// is open where it passes.
    fn plats_down(&self, held: Held, at: Vec3) -> impl Iterator<Item = &Lift> {
        self.lifts.iter().filter(move |lift| {
            lift.depth == 0.0 && lift.holds(at) && lift.opener.is_none_or(|opener| held.has(opener))
        })
    }

    /// Whether a player at `at` holding `held` stands on a plat at its bottom, on a
    /// `func_new_plat` where it stops, or on a button.
    fn on_plat_down(&self, held: Held, at: Vec3) -> bool {
        self.plats_down(held, at)
            .any(|lift| (at.z() - (lift.bottom + FEET)).abs() < FINE)
            || self.new_plats.iter().any(|plat| plat.bears(held, at))
            || self
                .buttons
                .iter()
                .any(|button| button.bearers(self, held, at).next().is_some())
    }

    /// Where the box at `[x, y, z]` comes to rest falling from there through the world and its
    /// doors: on a floor, or at the first height in a liquid it falls into.
    fn rest_in_world(&self, held: Held, at: Vec3) -> Vec3 {
        let [x, y, mut z] = at.get();
        // A pace at a time, then finely: a floor in the player's hull is at least its height
        // thick, so a pace does not step over one.
        while !self.blocked(held, Vec3::new(x, y, z - PACE))
            && !self.swimming(Vec3::new(x, y, z - PACE))
        {
            z -= PACE;
        }
        while !self.blocked(held, Vec3::new(x, y, z - FINE)) && !self.swimming(Vec3::new(x, y, z)) {
            z -= FINE;
        }
        // The floor is within a fine step below: halved down to near it, so that how high a
        // player stands does not hang on where its fall began.
        if !self.swimming(Vec3::new(x, y, z)) {
            let mut low = z - FINE;
            for _ in 0..REST_HALVINGS {
                let middle = (low + z) / 2.0;
                if self.blocked(held, Vec3::new(x, y, middle)) {
                    low = middle;
                } else {
                    z = middle;
                }
            }
        }
        Vec3::new(x, y, z)
    }

    /// Where a player put at `at` by something other than a pace, a spawn, a teleporter or a
    /// train, is searched from: the nearest point of the lattice a pace apart from the map's
    /// origin, across, that the player's box fits at that height, so that every place is on one
    /// lattice and a pace links it to its neighbours; `at` itself when none of the four around
    /// it fits.
    fn on_lattice(&self, held: Held, at: Vec3) -> Vec3 {
        let [x, y, z] = at.get();
        let (low_x, low_y) = ((x / PACE).floor() * PACE, (y / PACE).floor() * PACE);
        let mut corners = [
            Vec3::new(low_x, low_y, z),
            Vec3::new(low_x + PACE, low_y, z),
            Vec3::new(low_x, low_y + PACE, z),
            Vec3::new(low_x + PACE, low_y + PACE, z),
        ];
        let across = |corner: &Vec3| (corner.x() - x).hypot(corner.y() - y);
        corners.sort_by(|a, b| across(a).total_cmp(&across(b)));
        corners
            .into_iter()
            .find(|&corner| !self.blocked(held, corner))
            .unwrap_or(at)
    }

    /// The ways a player that comes down at `at` may slip from there, none when it stands: down a
    /// floor too steep to stand on (`Ground::slopes_toward`), or off the edge of a ledge, the first
    /// of the four along the axes in which, with its box moved `FOOTING` that way, nothing is under
    /// it within a step down, as on a slope, and it meets no wall. What moves and catches the
    /// player there is under it too, as a bridge fired in a step below the ledge. A walker comes
    /// near a place and not onto it, so a ledge the box overhangs by less than that does not bear
    /// it.
    fn slips_toward(&self, held: Held, at: Vec3) -> Vec<[f32; 2]> {
        let [x, y, z] = at.get();
        let down = self.slopes_toward(at);
        if !down.is_empty() {
            return down;
        }
        [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]]
            .into_iter()
            .find(|[dx, dy]| {
                let beside = Vec3::new(x + dx * FOOTING, y + dy * FOOTING, z);
                let step_down = z - CLIMB;
                !self.blocked(held, beside.with_z(step_down))
                    && self.caught(held, beside).is_none_or(|on| on < step_down)
            })
            .into_iter()
            .collect()
    }

    /// The ways along the axes the world's floor under `at` falls, the steeper first, when it is too
    /// steep to stand on, else none: its plane's normal is not above [`FLOOR_NORMAL`] up, so the
    /// engine has no ground there (PHYS-7.2) and the player slides down it, and has nothing to jump
    /// from (BOT-2.16).
    fn slopes_toward(&self, at: Vec3) -> Vec<[f32; 2]> {
        let [x, y, z] = at.get();
        let Some((hull, head)) = self.hull(PLAYER_HULL, 0) else {
            return Vec::new();
        };
        let under = Vec3::new(x, y, z - FINE);
        let mut trace = Trace::new(under);
        let traced = recursive_hull_check(&hull, head, (at, under), &mut trace).is_ok();
        let [nx, ny, nz] = trace.plane.normal.get();
        if !traced || trace.fraction >= 1.0 || trace.startsolid || nz > FLOOR_NORMAL {
            return Vec::new();
        }
        let mut ways = [(nx, [nx.signum(), 0.0]), (ny, [0.0, ny.signum()])];
        ways.sort_by(|(a, _), (b, _)| b.abs().total_cmp(&a.abs()));
        ways.into_iter()
            .filter(|(along, _)| along.abs() > 0.0)
            .map(|(_, way)| way)
            .collect()
    }

    /// What bears a player standing at `at` (BOT-2.7): each place in which a door that something
    /// fires, or a train at one of its stops, or a plat that waits to be fired at its bottom, is
    /// under it; `None` when a floor that does not go, or a liquid, does. A place kept with what
    /// several ways to it opened (BOT-2.1) is borne by a door both as it starts and as it is then.
    fn bearers(&self, held: Held, at: Vec3) -> Option<Vec<Bearer>> {
        let under = at.with_z(at.z() - FINE);
        if self.swimming(at) || self.floor_bears(at) {
            return None;
        }
        let mut bearers = Vec::new();
        let is_train = |model: usize| self.trains.iter().any(|train| train.model == model);
        for door in self.doors.iter().filter(|door| !is_train(door.model)) {
            let Some(stands) = door.stands(held) else {
                if door.holds(self, held, under) {
                    return None;
                }
                if let Some(away) = door.away(held)
                    && self.solid_in(PLAYER_HULL, door.model, under - away)
                {
                    bearers.push(Bearer {
                        model: door.model,
                        moved: away,
                        stays: match door.stays {
                            // One due back is waited for; a toggle is not due anywhere.
                            Stays::Returns => Stays::Returns,
                            Stays::Toggles | Stays::Open => Stays::Open,
                        },
                    });
                }
                continue;
            };
            for moved in stands {
                if self.solid_in(PLAYER_HULL, door.model, under - moved) {
                    bearers.push(Bearer {
                        model: door.model,
                        moved,
                        stays: Stays::Open,
                    });
                }
            }
        }
        for train in &self.trains {
            for &moved in train.stops_made(held) {
                if self.solid_in(PLAYER_HULL, train.model, under - moved) {
                    bearers.push(Bearer {
                        model: train.model,
                        moved,
                        stays: Stays::Open,
                    });
                }
            }
        }
        let others = bearers.len();
        bearers.extend(
            self.buttons
                .iter()
                .flat_map(|button| button.bearers(self, held, at)),
        );
        // The search takes a floor beside a button and the button's top as one place when they are
        // in one cell, so that place is on the floor, whether the button is there or away.
        if bearers.len() > others {
            let floor = self.rest_in_world(held, at);
            if cell(floor) == cell(at) && self.floor_bears(floor) {
                return None;
            }
        }
        // A plat that waits at its top until fired is under no one at its bottom until then.
        for lift in &self.lifts {
            if let (Some(model), Some(opener)) = (lift.plat, lift.opener)
                && held.has(opener)
                && (at.z() - (lift.bottom + FEET)).abs() < FINE
                && self.solid_in(PLAYER_HULL, model, under.with_z(under.z() - lift.down))
            {
                bearers.push(Bearer {
                    model,
                    moved: Vec3::new(0.0, 0.0, lift.down),
                    stays: Stays::Returns,
                });
            }
        }
        Some(bearers)
    }

    /// Whether a player standing at `at` is at the edge of a drop (BOT-2.4): out of a liquid,
    /// with its box moved a pace across one of the four ways along the axes, nothing is under it
    /// within a step down and it meets no wall.
    fn at_a_drop(&self, held: Held, at: Vec3) -> bool {
        let [x, y, z] = at.get();
        !self.swimming(at)
            && [[PACE, 0.0], [-PACE, 0.0], [0.0, PACE], [0.0, -PACE]]
                .into_iter()
                .any(|[dx, dy]| !self.blocked(held, Vec3::new(x + dx, y + dy, z - CLIMB)))
    }

    /// Where a player that lands as `landing` comes to stand or swim: there, in a liquid, on a
    /// lift at its top or a plat at its bottom, which bears a player at its edge as the ground
    /// beside it does, or where it does not slip (`Ground::slips_toward`). Else it falls from a
    /// pace that way, as often as it slips, down a slope or from ledge to ledge, the first way that
    /// meets no wall; `None` when each does, or it still slips after [`MOST_SLIPS`].
    fn stands(&self, held: Held, mut landing: Landing) -> Option<Landing> {
        for _ in 0..=MOST_SLIPS {
            let at = landing.at;
            let [x, y, z] = at.get();
            if self.held_up(held, at) {
                return Some(landing);
            }
            let ways = self.slips_toward(held, at);
            if ways.is_empty() {
                return Some(landing);
            }
            let past = ways
                .into_iter()
                .map(|[dx, dy]| Vec3::new(x + dx * PACE, y + dy * PACE, z))
                .find(|&past| !self.blocked(held, past))?;
            let slipped = self.fall(held, past);
            landing = Landing {
                at: slipped.at,
                way: match (landing.way, slipped.way) {
                    (_, Way::Sent(_)) | (Way::Gone, _) => slipped.way,
                    (Way::Sent(_) | Way::Leapt | Way::Flown(_), _) => landing.way,
                },
                crossed: landing.crossed.with(slipped.crossed),
            };
        }
        None
    }

    /// Whether something other than the ground under it holds a player at `at` where it is: a
    /// liquid, a lift at its top, a plat at its bottom, or something that moves and catches it.
    fn held_up(&self, held: Held, at: Vec3) -> bool {
        self.swimming(at)
            || self.riding(at).is_some()
            || self.on_plat_down(held, at)
            || self.is_caught(held, at)
    }

    /// Whether a player that comes down at `at` stays there (`Ground::stands`).
    fn stays(&self, held: Held, at: Vec3) -> bool {
        self.held_up(held, at) || self.slips_toward(held, at).is_empty()
    }

    /// A fall from `top`: where it comes to rest, and the triggers the player falls through on
    /// the way; a teleporter on the way, the highest, sends the player on (`teleport_touch`).
    fn fall(&self, held: Held, top: Vec3) -> Landing {
        let [x, y, z] = (self.rest(held, top)).get();
        let column = Bounds::new(
            Vec3::new(x - HALF, y - HALF, z - FEET),
            Vec3::new(x + HALF, y + HALF, top.z() + HEAD),
        );
        let crossed = self.crossed_in(top, Vec3::new(x, y, z));
        let teleport = self
            .teleports
            .iter()
            .filter(|teleport| teleport.works(held) && teleport.volume.bounds.touches(column))
            .max_by(|a, b| {
                a.volume
                    .bounds
                    .maxs()
                    .z()
                    .partial_cmp(&b.volume.bounds.maxs().z())
                    .unwrap_or(core::cmp::Ordering::Equal)
            });
        let (at, way) = match teleport {
            Some(teleport) if top.z() > z => {
                let to = self.rest(held, self.on_lattice(held, teleport.to));
                (to, Way::Sent(Vec3::new(x, y, z)))
            }
            Some(_) | None => (Vec3::new(x, y, z), Way::Gone),
        };
        Landing { at, way, crossed }
    }

    /// The doors opened by the triggers a player passes, its origin going straight from `from` to
    /// `to`: those its box touches; and whether it passes through an exit.
    fn crossed_in(&self, from: Vec3, to: Vec3) -> Crossed {
        let mut crossed = Crossed::default();
        for firing in &self.firings {
            let Where::Inside(volume) = firing.at else {
                continue;
            };
            if !volume.passed(from, to) {
                continue;
            }
            crossed.touched = crossed.touched.with(firing.opens);
        }
        if self.exits.iter().any(|(_, volume)| volume.passed(from, to)) {
            crossed.exit = Exit::Touched;
        }
        crossed
    }

    /// A ride from `from` to `to`, on a lift, a plat, a door or a train: the player's box sets
    /// off every trigger it passes on the way, as in a fall (BOT-2.20). The way is taken as the
    /// line from its origin at one end to the other.
    fn ridden(&self, from: Vec3, to: Vec3) -> Landing {
        Landing {
            crossed: self.crossed_in(from, to),
            ..Landing::still(to)
        }
    }

    /// Where a player at `from` stands after a pace along `step` that climbs at most `climb`;
    /// `None` when a wall is in the way.
    fn paced(&self, held: Held, from: Vec3, step: [f32; 2], climb: f32) -> Option<Landing> {
        let (x, y) = (from.x() + step[0], from.y() + step[1]);
        let mut z = from.z() + climb;
        // The head must clear what the feet climb: the climb stops under a ceiling, as the
        // engine's step up stops where its trace up meets one (`SV_WalkMove`).
        while z > from.z() && self.blocked(held, from.with_z(z)) {
            z = (z - FINE).max(from.z());
        }
        // The highest room at most `climb` up, a pace at a time: any height in it falls to the
        // same floor.
        while self.blocked(held, Vec3::new(x, y, z)) {
            if z <= from.z() {
                return None;
            }
            z = (z - PACE).max(from.z());
        }
        let landing = self.fall(held, Vec3::new(x, y, z));
        // Up on a ledge too narrow to stand on, the player presses on to the wall behind it.
        if landing.at.z() > from.z() + FINE && !self.stays(held, landing.at) {
            return Some(
                self.pressed_to_wall(held, landing.at, step)
                    .unwrap_or(landing),
            );
        }
        Some(landing)
    }

    /// `landing` moved onto the lattice ([`Ground::on_lattice`]) when it is off it, as a pace
    /// from a ledge against a wall leaves it, and the player stands at the same height there: so
    /// the places off the lattice stay on the ledges that need them (BOT-2.44).
    fn back_on_lattice(&self, held: Held, landing: Landing) -> Landing {
        let at = landing.at;
        let across = |along: f32| (along / PACE).fract().abs() > f32::EPSILON;
        if !across(at.x()) && !across(at.y()) {
            return landing;
        }
        let snapped = self.rest(held, self.on_lattice(held, at));
        if (snapped.z() - at.z()).abs() <= FINE && self.stays(held, snapped) {
            Landing {
                at: snapped,
                ..landing
            }
        } else {
            landing
        }
    }

    /// Where a player that lands at `at` from a pace along `step` comes to when it presses on
    /// until a wall within a further pace stops it: against the wall, as the engine moves the
    /// player's box up to what it meets (`SV_FlyMove`). `None` when no wall stops it there, or
    /// it does not stand at the height it landed (BOT-2.44).
    fn pressed_to_wall(&self, held: Held, at: Vec3, [dx, dy]: [f32; 2]) -> Option<Landing> {
        let along = |share: f32| Vec3::new(at.x() + dx * share, at.y() + dy * share, at.z());
        if !self.blocked(held, along(1.0)) {
            return None;
        }
        let (mut fits, mut stops) = (0.0_f32, 1.0_f32);
        for _ in 0..WALL_HALVINGS {
            let middle = (fits + stops) / 2.0;
            if self.blocked(held, along(middle)) {
                stops = middle;
            } else {
                fits = middle;
            }
        }
        let landing = self.fall(held, along(fits));
        let stands = (landing.at.z() - at.z()).abs() <= FINE && self.stays(held, landing.at);
        stands.then_some(landing)
    }

    /// Where a walker comes to from `from` a pace `step` on, when the ground there is about as
    /// high and not too steep to stand on (BOT-2.16); `None` at an edge, a ledge or a wall.
    fn level_pace(&self, held: Held, from: Vec3, [dx, dy]: [f32; 2]) -> Option<Vec3> {
        let walked = self.paced(held, from, [dx, dy], CLIMB)?.at;
        let level = (walked.x() - (from.x() + dx)).abs() <= FINE
            && (walked.y() - (from.y() + dy)).abs() <= FINE
            && walked.z() >= from.z() - CLIMB;
        (level && self.slopes_toward(walked).is_empty()).then_some(walked)
    }

    /// Where a running jump from `at` along `step`, a pace or a diagonal one, lands across a gap:
    /// up to [`JUMP`] high, on ground across a gap whose sides, as the player's box meets them, are
    /// at most [`LEAP`] less the box's width apart, or farther onto ground below (BOT-2.30); none
    /// for the generator's moves, which take no jump. It flies an arc, from the edge or from up to
    /// half a level leap before it (BOT-2.34). It lands only past what a walker along `step` does
    /// not pass, a gap, a ledge or a wall, up to the first ground past it about as high as it began
    /// or higher, and in a liquid or on ground below before that: over level ground a player runs,
    /// and a jump there would carry it on past the place it is for.
    fn leaps(&self, held: Held, at: Vec3, [dx, dy]: [f32; 2]) -> Vec<Landing> {
        let mut landed = Vec::new();
        let Some(jump) = self.jump else {
            return landed;
        };
        let mut top = at.z() + jump.height;
        while self.blocked(held, at.with_z(top)) {
            top -= FINE;
            if top <= at.z() {
                return landed;
            }
        }
        // A leap down to the bottom of the world flies farthest (BOT-2.30).
        let lowest = self.world.bounds.mins().z();
        let widest = jump.onto(lowest - at.z()).unwrap_or(jump.width);
        // Paces of `step` while their length is within the gap a leap clears.
        let pace = dx.hypot(dy);
        let flight = jump.flight();
        // A running player may jump before the edge, from up to half a flight back across level
        // ground out of liquids, so its arc comes down under a lintel past the edge (BOT-2.34).
        let mut launches = vec![0.0];
        let mut behind = at;
        while let Some(last) = launches.last().copied()
            && last + pace <= flight / 2.0
            && let Some(back) = self.level_pace(held, behind, [-dx, -dy])
            && !self.swimming(back)
        {
            launches.push(last + pace);
            behind = back;
        }
        for back in launches {
            let mut over = [at.x(), at.y(), top];
            let mut across = back + pace;
            // Where a walker along `step` has come to, while the ground under the leap is level.
            let mut walker = Some(at);
            // Whether the flight has come down under something its peak would meet: from there
            // on it follows the arc.
            let mut under = false;
            while across <= widest - HALF - HALF {
                // A walker that comes to a gap farther than a level leap clears leaps from nearer.
                if walker.is_some() && across > jump.width - HALF - HALF {
                    break;
                }
                // The flight is taken at the jump's peak, as high as it may be anywhere. Past
                // half of it, where the full run's arc comes down, something there may meet the
                // peak and not the arc: the flight then follows the arc.
                let arc = at.z() + jump.arc(across);
                let [x, y, _] = over;
                over = [x + dx, y + dy, if under { arc } else { top }];
                if self.blocked(held, Vec3::from(over)) {
                    over[2] = arc;
                    if under
                        || !jump.coming_down(across)
                        || arc >= top
                        || self.blocked(held, Vec3::from(over))
                    {
                        break;
                    }
                    under = true;
                }
                walker = walker.and_then(|from| self.level_pace(held, from, [dx, dy]));
                if walker.is_none() && self.floor_above(held, Vec3::from(over), lowest) {
                    let mut landing = self.fall(held, Vec3::from(over));
                    if landing.way == Way::Gone {
                        landing.way = Way::Leapt;
                    }
                    let across_the_gap =
                        landing.at.z() >= at.z() - CLIMB && !self.swimming(landing.at);
                    // The edge of the ground across the gap, which the box only just overhangs,
                    // does not bear the player (BOT-2.4): the leap carries it on past.
                    let on_edge = across_the_gap
                        && !self.on_plat_down(held, landing.at)
                        && !self.is_caught(held, landing.at)
                        && !self.slips_toward(held, landing.at).is_empty();
                    let reached = jump
                        .onto(landing.at.z() - at.z())
                        .is_some_and(|widest| across <= widest - HALF - HALF);
                    // No one leaps into slime or lava (BOT-2.4): the player steps or falls in.
                    let known = landed.iter().any(|known: &Landing| known.at == landing.at);
                    if !self.hurts(landing.at) && !on_edge && reached && !known {
                        landed.push(landing);
                    }
                    // The first ground across the gap, about as high as the leap began or higher,
                    // ends the leap: on from there the player runs. Ground below, as a pit's
                    // bottom, is fallen to, and the leap goes on over it.
                    if across_the_gap && !on_edge {
                        break;
                    }
                }
                across += pace;
            }
        }
        landed
    }

    /// Whether a leap from `from` to `to` scrapes by something (BOT-2.4): flown [`FOOTING`] to one
    /// side of its line, where the player's box fits at its start, the box meets something on the
    /// way that it passes on the line. It is looked for every half of the box's width.
    fn scrapes(&self, held: Held, from: Vec3, to: Vec3) -> bool {
        let Some(jump) = self.jump else {
            return false;
        };
        let (x, y) = (to.x() - from.x(), to.y() - from.y());
        let length = x.hypot(y);
        if length <= LEAP_LEAST {
            return false;
        }
        let way = [x / length, y / length];
        let mut top = from.z() + jump.height;
        while top > from.z() && self.blocked(held, from.with_z(top)) {
            top -= FINE;
        }
        [FOOTING, -FOOTING].into_iter().any(|aside| {
            let at = |along: f32| {
                let [x, y] = [
                    from.x() + way[0] * along - way[1] * aside,
                    from.y() + way[1] * along + way[0] * aside,
                ];
                [x, y, top]
            };
            let mut along = 0.0;
            let mut meets = false;
            while !meets && along < length {
                meets = self.blocked(held, Vec3::from(at(along)));
                along += HALF;
            }
            meets && !self.blocked(held, Vec3::from(at(0.0)))
        })
    }

    /// Whether the box falling from `top` comes to rest above `lowest`.
    fn floor_above(&self, held: Held, top: Vec3, lowest: f32) -> bool {
        let [x, y, mut z] = top.get();
        if self.caught(held, top).is_some_and(|on| on >= lowest) {
            return true;
        }
        while !self.blocked(held, Vec3::new(x, y, z - PACE))
            && !self.swimming(Vec3::new(x, y, z - PACE))
        {
            z -= PACE;
            if z < lowest {
                return false;
            }
        }
        true
    }

    /// The surface of the liquid a swimmer at `at` is in: the first height above its middle
    /// that is out of it.
    fn surface(&self, at: Vec3) -> f32 {
        let mut z = at.z() + WAIST;
        while LIQUIDS.contains(&self.contents(at.with_z(z))) {
            z += FINE;
        }
        z
    }

    /// Whether a swimmer at `at` jumps out of the water along `step` (`CheckWaterJump`,
    /// QW-10.11): swum up to the highest it is waist deep and pressed to what is ahead, a wall
    /// is 24 ahead at 8 above its origin, and nothing is in the 24 ahead at 32 above it. A wall
    /// with water under it, as a bridge's side, meets neither the trace nor the point.
    fn jumps_out(&self, held: Held, at: Vec3, step: [f32; 2]) -> bool {
        let length = step[0].hypot(step[1]);
        if length <= 0.0 {
            return false;
        }
        let ahead = [step[0] / length, step[1] / length];
        // The highest a swimmer is waist deep: `waterlevel` 2 holds while the middle of its box,
        // `WAIST` above its origin, is under the surface (PHYS-8.4).
        let z = self.surface(at) - WAIST;
        let mut pressed = [at.x(), at.y(), z];
        // Under a bridge the swimmer cannot come up (BOT-2.14).
        if self.blocked(held, Vec3::from(pressed)) {
            return false;
        }
        let mut swum = 0.0;
        while swum < PACE {
            let next = [
                pressed[0] + ahead[0] * FINE,
                pressed[1] + ahead[1] * FINE,
                z,
            ];
            if self.blocked(held, Vec3::from(next)) {
                break;
            }
            pressed = next;
            swum += FINE;
        }
        let point = |along: f32, up: f32| {
            [
                pressed[0] + ahead[0] * along,
                pressed[1] + ahead[1] * along,
                z + up,
            ]
        };
        let wall =
            self.contents(Vec3::from(point(WATER_JUMP_AHEAD, WATER_JUMP_WAIST))) == CONTENTS_SOLID;
        let mut along = 0.0;
        let mut open = true;
        while open && along <= WATER_JUMP_AHEAD {
            open = self.contents(Vec3::from(point(along, WATER_JUMP_HEAD))) != CONTENTS_SOLID;
            along += FINE;
        }
        wall && open
    }

    /// Where a lift of `bears` carries a player at its bottom at `at` holding `held`, if one
    /// does: to its top, once whatever opens it has, where the player's box fits.
    fn carried_up(&self, held: Held, at: Vec3, bears: Bears) -> Option<Vec3> {
        self.lifts.iter().find_map(|lift| {
            let up = at.with_z(lift.top + FEET);
            (lift.bears() == bears
                && lift.at_bottom(at)
                && lift.sends_up(at)
                && lift.opener.is_none_or(|opener| {
                    held.has(opener)
                        && (lift.rises == Rises::Again || self.opened_at(at).has(opener))
                })
                && !self.blocked(held, up)
                && self.rises_clear(held, at, up))
            .then_some(up)
        })
    }

    /// Whether a player carried up from `at` to `up` meets nothing of the world or a wall on the
    /// way, standing at `at` or anywhere up to [`ABOARD`] from it across where it can stand
    /// (BOT-2.24). A rider the push leaves in solid blocks the lift (PHYS-3.5), and id's
    /// `plat_crush` sends it back down, so a player whose box hangs over the lift's edge under a
    /// ceiling rides up and down for good.
    fn rises_clear(&self, held: Held, at: Vec3, up: Vec3) -> bool {
        let rise = up.z() - at.z();
        let swept_clear = |model: usize, from: Vec3| {
            let to = from.with_z(from.z() + rise);
            self.hull(PLAYER_HULL, model).is_some_and(|(hull, head)| {
                let mut trace = Trace::new(to);
                recursive_hull_check(&hull, head, (from, to), &mut trace).is_ok()
                    && !trace.startsolid
                    && trace.fraction >= 1.0
            })
        };
        [
            [0.0, 0.0],
            [ABOARD, ABOARD],
            [ABOARD, -ABOARD],
            [-ABOARD, ABOARD],
            [-ABOARD, -ABOARD],
        ]
        .into_iter()
        .map(|[x, y]| Vec3::new(at.x() + x, at.y() + y, at.z()))
        .filter(|from| !self.blocked(held, *from))
        .all(|from| {
            std::iter::once(0)
                .chain(self.walls.iter().copied())
                .all(|model| swept_clear(model, from))
        })
    }

    /// Where a player at `at` runs to across a door that slides sideways, onto which the run
    /// sets out at the height of its top (BOT-2.37). The player fires it there, and it is back
    /// where it is drawn each time, as it comes back by itself. A player who fires it by a
    /// trigger over it walks out on it to the trigger first, as on a floor. `SV_PushMove` carries the
    /// player with the door until a wall stops the player (PHYS-3.3, PHYS-3.6). The door then
    /// slides from under the player, and bears the player until its back edge passes the
    /// player's box. Meanwhile the player runs at its top speed across its top in a straight
    /// line. The run ends on ground beyond the door at about its height, or in a running jump
    /// from the last place the door still bears the player (`Ground::leaps`). A door that carries
    /// the player all the way bears the player where it stops (BOT-2.33), and makes no such run.
    fn slid(&self, held: Held, at: Vec3) -> Vec<Landing> {
        let mut landings = Vec::new();
        for slide in self.slides.iter().filter(|slide| slide.level(at)) {
            let fired = held.with(slide.opener);
            let (ahead, length) = slide.by.normalize();
            let back = slide.back(ahead);
            for [dx, dy] in FLAT {
                let step = Vec3::new(dx, dy, 0.0);
                let paces = |from: f32| {
                    std::iter::successors(Some(from), |run| Some(run + PACE))
                        .map(move |run| at.scaled_add(run / PACE, step))
                };
                // Where the run comes onto the door, and how far a wall lets the door carry the
                // player from there.
                let Some(on) = paces(0.0)
                    .take_while(|to| !self.blocked(fired, *to))
                    .take(PACES_ONTO)
                    .find(|to| slide.under(*to))
                else {
                    continue;
                };
                let mut carried = 0.0;
                while carried < length && !self.blocked(fired, on.scaled_add(carried + FINE, ahead))
                {
                    carried += FINE;
                }
                if carried >= length {
                    continue;
                }
                let lane = ahead * carried;
                let reach = self.motion.max_speed
                    * (on.scaled_add(carried, ahead).dot(ahead) + HALF - back)
                    / slide.speed;
                // The last place on the door within the time it bears the player, from which a
                // running jump carries on past it.
                let mut last_on = None;
                for to in paces(PACE).map(|to| to + lane) {
                    if self.blocked(fired, to) {
                        break;
                    }
                    if (to - lane - at).length() - (on - at).length() > reach {
                        break;
                    }
                    if !slide.under(to) {
                        let landing = self.fall(fired, to);
                        if landing.at.z() >= to.z() - CLIMB {
                            landings.push(landing);
                        }
                        last_on = None;
                        break;
                    }
                    last_on = Some(to);
                }
                if let Some(from) = last_on {
                    landings.extend(self.leaps(fired, from, [dx, dy]));
                }
            }
        }
        landings
    }

    /// The lift whose top `at` stands on, if any.
    fn riding(&self, at: Vec3) -> Option<&Lift> {
        if self.floor_bears(at) {
            return None;
        }
        self.lifts.iter().find(|lift| lift.at_top(at))
    }

    /// Whether the world, or a wall that never moves, is under a player standing at `at`, so
    /// nothing that moves alone bears the player there (BOT-2.7): at a lift's edge, a player whose
    /// box is partly over the landing beside it stands on the landing. A floor the box is already
    /// in bears nothing: a lift's top a little lower than the landing beside it reaches under the
    /// landing's edge, and a player there stands on the lift.
    fn floor_bears(&self, at: Vec3) -> bool {
        let under = at.with_z(at.z() - FINE);
        let bears = |model: &usize| {
            !self.solid_in(PLAYER_HULL, *model, at) && self.solid_in(PLAYER_HULL, *model, under)
        };
        bears(&0) || self.walls.iter().any(bears)
    }

    /// Where the trains a player at `at` holding `held` stands on carry it, round their corners
    /// (`train_next`), and the steps it takes across their tops.
    fn train_rides(&self, held: Held, at: Vec3) -> Vec<Landing> {
        let across = |[dx, dy]: [f32; 2]| Vec3::new(at.x() + dx, at.y() + dy, at.z());
        let mut rides = Vec::new();
        for train in &self.trains {
            let boarded = train.boarded(at, held).next();
            // A train that rises to its next stop carries a player over it on the way, who
            // stands or swims there (BOT-2.28).
            let Some(on) = boarded.or_else(|| train.rises_under(at, held)) else {
                continue;
            };
            let Some(&stopped) = train.stops.get(on) else {
                continue;
            };
            let top = train.volume.bounds.maxs().z() + stopped.z() + FEET;
            // A player on the train where it has stopped may step anywhere across its top
            // (BOT-2.7). The search's collision has the train only at its first stop, where
            // the map draws it. So an ordinary step at any other stop finds nothing under
            // the player and falls.
            if boarded.is_some() {
                for step in FLAT {
                    let to = across(step).with_z(top);
                    if train.boarded(to, held).any(|stop| stop == on) && !self.blocked(held, to) {
                        rides.push(Landing::still(to));
                    }
                }
            }
            // It carries the player to its other stops only from where it alone holds the
            // player up at this one (BOT-2.7). A player on the floor beside it is not
            // carried, and a route makes no move from the floor while the train is away.
            let carried = boarded.is_none()
                || self.bearers(held, at).is_some_and(|bearers| {
                    bearers.iter().any(|bearer| bearer.model == train.model)
                });
            if !carried {
                continue;
            }
            // It goes round its corners in their order from the one it is at, so a ride to a
            // stop passes every corner before it.
            let made = train.stops_made(held);
            let mut was = at;
            let mut crossed = Crossed::default();
            for stop in train.onward(made, on).filter_map(|stop| made.get(stop)) {
                let riding = (at + *stop - stopped).with_z(top + stop.z() - stopped.z());
                crossed = crossed.with(self.ridden(was, riding).crossed);
                was = riding;
                let to = self.on_lattice(held, riding);
                if !self.blocked(held, to) {
                    rides.push(Landing {
                        crossed,
                        ..Landing::still(to)
                    });
                }
            }
        }
        rides
    }

    /// The places a player at `at` holding `held` moves to in one move.
    fn moves(&self, held: Held, at: Vec3) -> Vec<Landing> {
        // A teleporter sends a player whose box touches it at once (`teleport_touch`).
        if let Some(teleport) = self
            .teleports
            .iter()
            .find(|t| t.works(held) && t.volume.touched(at, 0.0))
        {
            return vec![Landing {
                way: Way::Sent(at),
                ..self.fall(held, self.on_lattice(held, teleport.to))
            }];
        }
        let held = self
            .new_plats
            .iter()
            .fold(held, |held, plat| plat.while_at(self, held, at));
        let mut next = Vec::new();
        // The point a level pace `[dx, dy]` from the player comes to.
        let across = |[dx, dy]: [f32; 2]| Vec3::new(at.x() + dx, at.y() + dy, at.z());
        if self.swimming(at) {
            // A swimmer climbs out onto ground whose top is at most CLIMB_OUT above the
            // surface, where it jumps out of the water (`CheckWaterJump`): a box standing there
            // has its origin FEET above that. Anywhere else it steps out as a walker does.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the game holds heights in single precision"
            )]
            let reach = self.surface(at) + crate::CLIMB_OUT as f32 + FEET - at.z();
            for step in FLAT {
                let climb = if self.jumps_out(held, at, step) {
                    reach.max(CLIMB)
                } else {
                    CLIMB
                };
                next.extend(self.paced(held, at, step, climb));
                // A stroke at the swimmer's own depth, as along a flooded tunnel, or where its
                // box does not fit there at the highest depth within a step below that it does,
                // as it swims down along a ceiling that slopes or steps down ahead (BOT-2.4).
                // Out of the liquid, the player falls back to where it rests.
                let mut level = across(step);
                while self.blocked(held, level) && level.z() > at.z() - CLIMB {
                    level[Axis::Z] -= FINE;
                }
                if !self.blocked(held, level) {
                    next.push(self.fall(held, level));
                }
            }
            for dz in [PACE, -PACE] {
                let to = at.with_z(at.z() + dz);
                if !self.blocked(held, to) {
                    next.push(self.fall(held, to));
                }
            }
            // A plat, a door that moves up or down, or a train that rises out of the water under
            // the swimmer carries it up (BOT-2.28, BOT-2.36); a train under a walker does so with
            // the walker's other moves.
            next.extend(
                [Bears::Plat, Bears::Door]
                    .into_iter()
                    .filter_map(|bears| self.carried_up(held, at, bears))
                    .map(|up| self.ridden(at, up)),
            );
            next.extend(self.train_rides(held, at));
            next.retain(|landing| !self.pushed_back(at, landing.gone_to()));
        } else if let Some(lift) = self.riding(at) {
            // On a lift at its top: across it at its height, or off it as from a floor. It
            // stays up while the player stands on it (`plat_center_touch`: "delay going down"),
            // so there is no way down but off its edge; its shaft is reached from beside it,
            // once it has gone down without the player (`plat_hit_top`).
            for step in FLAT {
                let to = across(step);
                if lift.holds(to) {
                    // Its top may reach under a wall beside its shaft, or stand a little lower
                    // than a floor there. A floor a step higher that reaches over its edge is
                    // stepped up onto as from a floor (BOT-2.25).
                    if !self.blocked(held, to) || !self.blocked(held, to.with_z(to.z() + FINE)) {
                        next.push(Landing::still(to));
                    } else {
                        next.extend(self.paced(held, at, step, CLIMB));
                    }
                    // A door holds nothing up for the player: where it may have moved from under
                    // the player's next pace, as a bridge lowered, that pace falls as from a floor.
                    if lift.bears() == Bears::Door {
                        next.extend(self.paced(held, at, step, CLIMB));
                    }
                } else {
                    next.extend(self.paced(held, at, step, CLIMB));
                }
            }
            // Its top bears the player as a floor does while the player stands on it, so a
            // running jump leaves it as one leaves a floor, across a corner too, toward a pace
            // off it (BOT-2.38).
            let edges: Vec<[f32; 2]> = FLAT
                .into_iter()
                .chain(CORNERS)
                .filter(|&step| !lift.holds(across(step)))
                .collect();
            for &step in &edges {
                next.extend(self.leaps(held, at, step));
            }
            next.extend(self.jumps(held, at, &edges));
        } else if let Some(up) = self.carried_up(held, at, Bears::Plat) {
            // On a plat at its bottom: it takes the player up at once (`plat_center_touch`),
            // so the player is taken to be carried up, and not to walk off it while it rises.
            next.push(self.ridden(at, up));
        } else {
            // On a door that moves up or down, at its lower top, the player is carried up as by
            // a plat once it opens; but the door is taken as open where it passes, so the player
            // may as well stand under it, in its doorway, and walk on. A door in a doorway,
            // whose top is in the wall over it, carries no one.
            next.extend(
                self.carried_up(held, at, Bears::Door)
                    .map(|up| self.ridden(at, up)),
            );
            next.extend(self.slid(held, at));
            // The paces that land beside the player at about its height.
            let mut level_steps: Vec<[f32; 2]> = Vec::new();
            // The paces a leap is tried along.
            let mut edges: Vec<[f32; 2]> = Vec::new();
            for step in FLAT {
                let walked = self.paced(held, at, step, CLIMB);
                // At an edge, or a wall, a running jump may clear a gap: anywhere a pace does
                // not land beside the player at about its height, as one into a teleporter.
                let level = |landing: &Landing| {
                    let [x, y, z] = landing.at.get();
                    let [to_x, to_y, _] = across(step).get();
                    (x - to_x).abs() <= FINE && (y - to_y).abs() <= FINE && z >= at.z() - CLIMB
                };
                // A ledge's last pace, which does not bear the player, is its edge.
                let is_level = walked
                    .and_then(|landing| self.stands(held, landing))
                    .as_ref()
                    .is_some_and(level);
                if is_level {
                    level_steps.push(step);
                }
                if !is_level {
                    next.extend(self.leaps(held, at, step));
                    edges.push(step);
                }
                next.extend(walked);
                if let Some(jump) = self.jump {
                    next.extend(self.paced(held, at, step, jump.height));
                }
            }
            // Across a corner, as a running player cuts it: a diagonal leap wherever either of
            // the paces it is between leaves level ground.
            for [dx, dy] in CORNERS {
                let corner = level_steps.contains(&[dx, 0.0]) && level_steps.contains(&[0.0, dy]);
                if !corner {
                    next.extend(self.leaps(held, at, [dx, dy]));
                    edges.push([dx, dy]);
                }
            }
            next.extend(self.jumps(held, at, &edges));
            // A walker slips off the edge of a ledge it barely stands on (BOT-2.4).
            next = next
                .into_iter()
                .filter_map(|landing| self.stands(held, landing))
                .filter(|landing| !self.pushed_back(at, landing.gone_to()))
                .collect();
            next.extend(self.train_rides(held, at));
        }
        // On a `func_new_plat`, or under one that comes down, in the water or out of it.
        for plat in &self.new_plats {
            next.extend(plat.rides(self, held, at));
        }
        // Into a push, which carries the player where it may not go itself (BOT-2.32).
        next.extend(self.flights(held, at));
        // A button come to may be pressed already, or go up or down with the player once it is.
        let pressed: Vec<Landing> = next
            .iter()
            .copied()
            .chain([Landing::still(at)])
            .flat_map(|landing| {
                self.buttons.iter().filter_map(move |button| {
                    let at = button.takes(self, held, landing.at)?;
                    Some(Landing { at, ..landing })
                })
            })
            .collect();
        next.extend(pressed);
        next.into_iter()
            .map(|landing| self.back_on_lattice(held, landing))
            .collect()
    }

    /// Whether a push stops a player that goes from `from` to `to` (BOT-2.31): up to the higher
    /// of the two, across, and down.
    fn pushed_back(&self, from: Vec3, to: Vec3) -> bool {
        let top = from.z().max(to.z());
        let (up, over) = ([from.x(), from.y(), top], [to.x(), to.y(), top]);
        self.pushes.iter().any(|push| {
            push.stops(from, Vec3::from(up))
                || push.stops(Vec3::from(up), Vec3::from(over))
                || push.stops(Vec3::from(over), to)
        })
    }

    /// What a player at `at` opens there, whatever it holds.
    fn opened_at(&self, at: Vec3) -> Held {
        self.firings
            .iter()
            .filter(|firing| self.reaches(at, firing.at))
            .fold(Held::default(), |held, firing| held.with(firing.opens))
    }

    /// Whether a player at `at` reaches `place`.
    fn reaches(&self, at: Vec3, place: Where) -> bool {
        match place {
            Where::Item { at: points, below } => {
                points.iter().any(|&point| item_touched(at, point, below))
            }
            Where::Inside(volume) => self.walks_into(at, volume),
            Where::Beside(volume) => volume.touched(at, PACE),
            Where::Seen(target) => self.sees(at, target),
        }
    }

    /// Whether a player at `at` touches the trigger `volume` there, or on a walk straight toward
    /// it of less than a pace, until something stops the walk (BOT-2.29). A place is on the
    /// lattice, and a player stands anywhere between places, up to where a wall or a door stops
    /// its box.
    fn walks_into(&self, at: Vec3, volume: Volume) -> bool {
        if volume.touched(at, 0.0) {
            return true;
        }
        if !volume.touched(at, PACE) {
            return false;
        }
        let (min, max) = (volume.bounds.mins(), volume.bounds.maxs());
        let toward = |from: f32, low: f32, high: f32| {
            if from + HALF < low {
                FINE
            } else if from - HALF > high {
                -FINE
            } else {
                0.0
            }
        };
        let step = Vec3::new(
            toward(at.x(), min.x(), max.x()),
            toward(at.y(), min.y(), max.y()),
            0.0,
        );
        let mut there = at;
        for _ in 1..WALKED_INTO {
            there += step;
            if self.blocked(Held::default(), there) {
                return false;
            }
            if volume.touched(there, 0.0) {
                return true;
            }
        }
        false
    }

    /// Every place and state a player at `start` reaches, each with those it is reached from
    /// in one move. Lava stops the search where it is reached: a player there is dead.
    fn explore(&self, start: Vec3, search: Search) -> Option<Explored> {
        let mut held_at: HashMap<Cell, Vec<Held>> = HashMap::new();
        let mut opened: HashMap<Cell, Held> = HashMap::new();
        let mut opened_at =
            |at: Vec3| *opened.entry(cell(at)).or_insert_with(|| self.opened_at(at));
        let landed = self.fall(self.open_now, self.on_lattice(self.open_now, start));
        let Landing {
            at: first, crossed, ..
        } = landed;
        let start: Node = (
            cell(first),
            opened_at(first)
                .with(self.open_now)
                .with(crossed.touched)
                .unlocked(&self.locks),
        );
        let mut ids: HashMap<Node, u32> = HashMap::from([(start, 0)]);
        let mut explored = Explored {
            nodes: vec![(start, first)],
            moves: Vec::new(),
            leapt: HashSet::new(),
            sent: HashMap::new(),
            flown: HashSet::new(),
            dead: vec![false],
            exited: vec![crossed.exit],
        };
        let mut queue = Queue::default();
        queue.push(0, start, search);
        while let Some(id) = queue.pop() {
            let Some(&((_, held), at)) = explored.nodes.get(usize::try_from(id).ok()?) else {
                continue;
            };
            // A player in lava is dying: not trapped there. The generator's moves end there; a
            // player's may dip in and out, as for an item at the bottom.
            if self.in_lava(at) {
                if let Some(dead) = usize::try_from(id)
                    .ok()
                    .and_then(|n| explored.dead.get_mut(n))
                {
                    *dead = true;
                }
                if self.moves == Moves::Generator {
                    continue;
                }
            }
            for landing in self.moves(held, at) {
                let Landing {
                    at: to,
                    way,
                    crossed,
                } = landing;
                let opened = held.with(opened_at(to)).with(crossed.touched);
                let mut next: Node = (cell(to), opened.unlocked(&self.locks));
                match search {
                    Search::Whole => {}
                    Search::Covering => {
                        let there = held_at.entry(next.0).or_default();
                        // A state the place already has one covering is taken as that one.
                        if let Some(&covering) = there.iter().find(|h| h.covers(next.1)) {
                            next.1 = covering;
                        } else {
                            there.push(next.1);
                        }
                    }
                    Search::Merged => {
                        let there = held_at.entry(next.0).or_default();
                        let merged = there.iter().fold(next.1, |all, h| all.with(*h));
                        let merged = merged.unlocked(&self.locks);
                        there.clear();
                        there.push(merged);
                        next.1 = merged;
                    }
                }
                let next_id = match ids.entry(next) {
                    std::collections::hash_map::Entry::Occupied(slot) => *slot.get(),
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        if explored.nodes.len() >= self.most_places {
                            return None;
                        }
                        let new = u32::try_from(explored.nodes.len()).ok()?;
                        slot.insert(new);
                        explored.nodes.push((next, to));
                        explored.dead.push(false);
                        explored.exited.push(Exit::Missed);
                        queue.push(new, next, search);
                        new
                    }
                };
                if crossed.exit == Exit::Touched
                    && let Some(exited) = usize::try_from(next_id)
                        .ok()
                        .and_then(|n| explored.exited.get_mut(n))
                {
                    *exited = Exit::Touched;
                }
                explored.moves.push((next_id, id));
                match way {
                    Way::Gone => {}
                    Way::Leapt => {
                        explored.leapt.insert((next_id, id));
                    }
                    Way::Sent(from) => {
                        explored.sent.entry((next_id, id)).or_insert(from);
                    }
                    Way::Flown(launch) => {
                        explored.flown.insert((next_id, id));
                        if launch == Launch::Jumped {
                            explored.leapt.insert((next_id, id));
                        }
                    }
                }
            }
        }
        Some(explored)
    }

    /// Every place a player at `start` reaches, in any state; `None` past `MOST_PLACES`.
    #[must_use]
    pub fn reached(&self, start: Vec3) -> Option<Vec<Vec3>> {
        self.explore(start, Search::Covering)
            .map(|explored| explored.nodes.into_iter().map(|(_, at)| at).collect())
    }

    /// Checks, as the level generator needs, that from every place and state reached from
    /// `start` the exit, near `exit`, can still be reached, and that walking reaches no lava.
    ///
    /// # Errors
    ///
    /// The [`Trap`] found.
    pub fn check(&self, start: Vec3, exit: Vec3) -> Result<(), Trap> {
        let explored = self.explore(start, Search::Whole).ok_or(Trap::TooLarge)?;
        if let Some(at) = explored
            .nodes
            .iter()
            .zip(&explored.dead)
            .filter(|(_, dead)| **dead)
            .map(|(&(_, at), _)| at)
            .min_by(|a, b| {
                a.get()
                    .partial_cmp(&b.get())
                    .unwrap_or(core::cmp::Ordering::Equal)
            })
        {
            return Err(Trap::Lava(at));
        }
        let goal = |at: Vec3| near(at, exit);
        match explored.regions(&goal).first() {
            None if !explored.reaches(&goal) => Err(Trap::NoExit),
            None => Ok(()),
            Some(region) => Err(Trap::Stuck(region.at)),
        }
    }

    /// Whether the map can be finished, and what of it is never reached, each entity named by
    /// `place` from its place in the BSP's entity lump, as the map it was compiled from numbers
    /// it; one `place` names none of is left out.
    ///
    /// # Errors
    ///
    /// [`PlayError::NoStart`] for a map with no player start and [`PlayError::TooLarge`] past
    /// `MOST_PLACES`.
    pub fn playability<E>(
        &self,
        place: impl Fn(usize) -> Option<E>,
    ) -> Result<Playability<E>, PlayError> {
        let start = self.start.ok_or(PlayError::NoStart)?;
        let explored = self
            .explore(start, Search::Covering)
            .ok_or(PlayError::TooLarge)?;
        let reached: Vec<Vec3> = explored.nodes.iter().map(|&(_, at)| at).collect();
        let held_ever = explored
            .nodes
            .iter()
            .fold(Held::default(), |held, &((_, h), _)| held.with(h));
        let exits = &self.exits;
        let goal = |at: Vec3| exits.iter().any(|(_, volume)| volume.touched(at, 0.0));
        let exit = if exits.is_empty() {
            ExitReach::NoExit
        } else if explored.reaches(&goal) {
            ExitReach::Reached
        } else {
            ExitReach::NotReached
        };
        let traps = match exit {
            ExitReach::Reached => explored.regions(&goal),
            ExitReach::NotReached | ExitReach::NoExit => Vec::new(),
        };
        let unreached = self
            .wanted
            .iter()
            .filter(|wanted| !wanted.fired.is_some_and(|bit| held_ever.has(bit)))
            .filter(|wanted| !reached.iter().any(|&at| self.reaches(at, wanted.at)))
            .filter_map(|wanted| {
                Some(Unreached {
                    entity: place(wanted.entity)?,
                    kind: wanted.kind,
                    classname: wanted.classname.clone(),
                    at: wanted.point,
                })
            })
            .collect();
        Ok(Playability {
            moves: self.moves,
            exit,
            exits: self
                .exits
                .iter()
                .filter_map(|(entity, _)| place(*entity))
                .collect(),
            unreached,
            traps,
            not_judged: self
                .unjudged
                .iter()
                .filter_map(|(entity, classname)| {
                    Some(NotJudged {
                        entity: place(*entity)?,
                        classname: classname.clone(),
                    })
                })
                .collect(),
            places: explored.nodes.len(),
        })
    }
}

impl Explored {
    /// Whether each state is at the goal: at a place `goal` holds, or come to by a move that
    /// passes through an exit on its way (BOT-2.39).
    fn at_goal(&self, goal: &dyn Fn(Vec3) -> bool) -> Vec<bool> {
        self.nodes
            .iter()
            .zip(&self.exited)
            .map(|(&(_, at), exited)| *exited == Exit::Touched || goal(at))
            .collect()
    }

    /// Whether any state reached is at the goal ([`Explored::at_goal`]).
    fn reaches(&self, goal: &dyn Fn(Vec3) -> bool) -> bool {
        self.at_goal(goal).contains(&true)
    }

    /// The regions of places reached, alive, from which no place `goal` holds is reached, each
    /// a set of such places joined by moves; none when the start reaches no goal.
    fn regions(&self, goal: &dyn Fn(Vec3) -> bool) -> Vec<TrapRegion> {
        let count = self.nodes.len();
        let mut leads = self.at_goal(goal);
        if !leads.contains(&true) {
            return Vec::new();
        }
        // The moves by the state they reach, to walk them back from the goal.
        let mut by_target: Vec<(u32, u32)> = self.moves.clone();
        by_target.sort_unstable();
        let index = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
        let from_of = |to: u32| {
            let first = by_target.partition_point(|&(t, _)| t < to);
            by_target
                .get(first..)
                .unwrap_or_default()
                .iter()
                .take_while(move |&&(t, _)| t == to)
                .map(|&(_, from)| from)
        };
        let mut queue: VecDeque<u32> = (0..count)
            .filter(|&n| leads.get(n).copied().unwrap_or(false))
            .filter_map(|n| u32::try_from(n).ok())
            .collect();
        while let Some(node) = queue.pop_front() {
            for from in from_of(node) {
                if let Some(slot) = leads.get_mut(index(from))
                    && !*slot
                {
                    *slot = true;
                    queue.push_back(from);
                }
            }
        }
        let stuck = |n: usize| {
            !leads.get(n).copied().unwrap_or(true) && !self.dead.get(n).copied().unwrap_or(true)
        };
        let mut parent: Vec<usize> = (0..count).collect();
        let root = |parent: &[usize], mut n: usize| {
            while let Some(&up) = parent.get(n) {
                if up == n {
                    break;
                }
                n = up;
            }
            n
        };
        let mut entries: HashSet<usize> = HashSet::new();
        for &(to, from) in &self.moves {
            let (t, f) = (index(to), index(from));
            if !stuck(t) {
                continue;
            }
            if stuck(f) {
                let (rt, rf) = (root(&parent, t), root(&parent, f));
                if let Some(slot) = parent.get_mut(rf) {
                    *slot = rt;
                }
            } else {
                entries.insert(t);
            }
        }
        let stuck: Vec<usize> = (0..count).filter(|&n| stuck(n)).collect();
        // Each region, and whether its point is a place it is entered at.
        let mut regions: BTreeMap<usize, (TrapRegion, bool)> = BTreeMap::new();
        for &i in &stuck {
            let Some(&(_, at)) = self.nodes.get(i) else {
                continue;
            };
            let (region, entered) = regions.entry(root(&parent, i)).or_insert((
                TrapRegion {
                    at,
                    min: at,
                    max: at,
                },
                false,
            ));
            let grown = Bounds::new(region.min, region.max).with(at);
            (region.min, region.max) = (grown.mins(), grown.maxs());
            // The place the region is entered at, the lowest first, is the point inside it.
            if entries.contains(&i) && (!*entered || at.get() < region.at.get()) {
                region.at = at;
                *entered = true;
            }
        }
        let mut regions: Vec<TrapRegion> = regions.into_values().map(|(r, _)| r).collect();
        regions.sort_by(|a, b| {
            a.at.get()
                .partial_cmp(&b.at.get())
                .unwrap_or(core::cmp::Ordering::Equal)
        });
        // The same place reached with other doors open is one trap.
        regions.dedup_by(|a, b| cell(a.at) == cell(b.at));
        regions
    }
}

/// Whether a player at `at` touches the box of an item whose box's middle is over `point`, and
/// which reaches `below` under it: the item's box is 32 across and 56 high (`items.qc`), grown
/// by [`ITEM_REACH`] across "to make items easier to pick up", and the player's by a unit on
/// every side (`SV_LinkEdict`, WinQuake/world.c).
fn item_touched(at: Vec3, point: Vec3, below: f32) -> bool {
    let across = HALF + LINK_MARGIN + HALF + ITEM_REACH;
    let bottom = point.z() - below;
    let top = bottom + ITEM_HEIGHT;
    (at.x() - point.x()).abs() <= across
        && (at.y() - point.y()).abs() <= across
        && at.z() - FEET - LINK_MARGIN <= top
        && at.z() + HEAD + LINK_MARGIN >= bottom
}

/// Whether `at` is within [`NEAR`] of `place` on each axis.
fn near(at: Vec3, place: Vec3) -> bool {
    Axis::ALL
        .into_iter()
        .all(|axis| (at[axis] - place[axis]).abs() <= NEAR)
}

/// Whether the start reaches an exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExitReach {
    /// A `trigger_changelevel` is reached.
    Reached,
    /// None is.
    NotReached,
    /// The map has none, so no place is a trap.
    NoExit,
}

/// A key, weapon, item or secret never reached from the start, its entity an `E`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Unreached<E> {
    /// The entity.
    pub entity: E,
    /// What it is.
    pub kind: Sought,
    /// Its classname.
    pub classname: String,
    /// Where it is: an item's origin, a secret's middle.
    pub at: Vec3,
}

/// Places a player reaches from which the exit no longer is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrapRegion {
    /// A player's origin inside it: where a player first comes into it.
    pub at: Vec3,
    /// The least corner of the origins in it.
    pub min: Vec3,
    /// The greatest corner of the origins in it.
    pub max: Vec3,
}

/// An entity whose effect on a player the check does not follow, an `E`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NotJudged<E> {
    /// The entity.
    pub entity: E,
    /// Its classname.
    pub classname: String,
}

/// Whether a map can be finished, each entity named by an `E`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Playability<E> {
    /// The moves the player was taken to have.
    pub moves: Moves,
    /// Whether the start reaches an exit.
    pub exit: ExitReach,
    /// The map's exits, its `trigger_changelevel` entities.
    pub exits: Vec<E>,
    /// Each key, weapon, item and secret never reached.
    pub unreached: Vec<Unreached<E>>,
    /// Each place a player reaches from which the exit no longer is.
    pub traps: Vec<TrapRegion>,
    /// Each entity the check could not judge.
    pub not_judged: Vec<NotJudged<E>>,
    /// How many places and states the search visited.
    pub places: usize,
}

impl<E> Unreached<E> {
    /// What is wrong, in words.
    #[must_use]
    pub fn message(&self) -> String {
        let what = match self.kind {
            Sought::Key => "this key",
            Sought::Weapon => "this weapon",
            Sought::Item => "this item",
            Sought::Secret => "this secret",
        };
        format!(
            "{what} ({}) is never reached from the player start",
            self.classname
        )
    }
}

impl TrapRegion {
    /// What is wrong, in words.
    #[must_use]
    pub fn message(&self) -> String {
        let [x, y, z] = self.at.get();
        format!(
            "a player who comes to {x} {y} {z} can no longer reach the exit: nothing there leads \
             back out"
        )
    }
}

#[cfg(test)]
mod tests;
