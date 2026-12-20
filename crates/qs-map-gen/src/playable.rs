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
//!   a `trigger_once`, `trigger_multiple` or `trigger_secret` when a player walks, falls or rides
//!   into it (BOT-2.20), unless it is `notouch` (1), or sees it when it has `health`; an item or
//!   a weapon when it is picked up; a monster when it dies, which it is taken to do once a player
//!   sees it, or, for one whose `targetname` something's `target` names, which waits in a closet
//!   until fired, once it is fired.
//! - a mod's `target2`, `target3` and `target4` are fired as `target` is (BOT-2.12).
//! - a relay, a counter, a trigger, a button or a door that is fired fires its own targets (a
//!   counter is taken to fire at its first firing: the check does not count).
//! - a `func_wall` and a `func_bossgate` are solid; a `func_episodegate` is not in a new game
//!   (`misc.qc`: `if (!(serverflags & self.spawnflags)) return`).
//! - Hipnotic's `func_togglewall` (`hip_part.qc`), drawn or not, is solid until it is fired, or
//!   with `START_OFF` (1) from then on; a later firing puts it back, so once fired it is passed.
//!
//! - a train (`func_train`) spawns at its first corner (`func_train_find`) and waits there
//!   when it has a `targetname` until fired; a player on it, or a step below its top at a
//!   corner, rides it to each of its corners. Where it is between corners is not followed: it
//!   is taken to be out of the way once it moves.
//!
//! - a plat of Dissolution of Eternity (`func_new_plat`, `newplats.qc`) moves as its kind does,
//!   from stop to stop (`NewPlat`, BOT-2.5), and its `func_elvtr_button` fires as a button does,
//!   and is the one thing that moves an elevator.
//!
//! - a button is pressed from beside it, and one that goes up or down bears a player on its top
//!   (`Button`, BOT-2.18).
//!
//! - a `trigger_push` that is always on is not moved through against the way it pushes (BOT-2.8).
//!
//! An entity of any other class, a mod's or id's `misc_teleporttrain`, which moves a player in
//! ways the check does not follow, is listed as not judged (PRIN-8), and so is a train, whose
//! rides between corners the check does not follow, and a `trigger_push`, which may carry a
//! player where it could not go itself.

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
mod graph;
mod locks;
mod new_plat;
use button::{BUTTONS, Button};
pub use graph::{Avoid, Graph, Linked, Place, Route, Shut, Wading};
use locks::{Lock, Rules};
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

    /// The same jumps where a player moves by `motion` (BOT-2.19): a stronger gravity ends them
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
    /// where it began (BOT-2.4): its whole width when it is no higher, less when it is, as the jump
    /// is over its landing for a shorter time on its way down; `None` higher than it reaches.
    #[must_use]
    pub fn onto(self, rise: f32) -> Option<f32> {
        let left = 1.0 - rise.max(0.0) / self.height;
        (left >= 0.0).then(|| {
            let aloft = left.sqrt().midpoint(1.0);
            (self.width - HALF - HALF) * aloft + HALF + HALF
        })
    }
}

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
/// How far along the gap a running jump clears on the level it is at the top of its jump: a
/// fall's arc is the same either side of its top (BOT-2.20).
const APEX_ALONG: f32 = 0.5;
const FINE: f32 = 2.0;
/// How finely a walk up to a trigger is tried for what stands in its way (BOT-2.21).
const WALK_STEP: f32 = 1.0;

/// How far apart two boxes touch at most (EDICT-12.2): the engine links each widened by 1 on every
/// axis, so a walker against a door touches a trigger that starts at the door's face.
const TOUCH_GAP: f32 = 2.0;
/// How far within a plat's edge its trigger is (`plat_spawn_inside_trigger`: "`tmin = self.mins +
/// '25 25 0';`").
const TRIGGER_INSET: f32 = 25.0;
/// How near across a walker comes to its place on a lift that is to carry it up, and waits there
/// (BOT-4.8): the graph rides a plat only from a place so far within its trigger's reach.
pub const ABOARD: f32 = 4.0;
/// How near across a walker comes to a place of its route where the route sets a trigger off, and
/// to the place before it (BOT-2.21, BOT-4.8). So the route counts a trigger as touched only where
/// a walker that comes so near surely touches it.
pub const FIRED_ACROSS: f32 = 4.0;
/// How far each side of a door's trigger field reaches past the door's box (`spawn_field`:
/// "`setsize (trigger, t1 - '60 60 8', t2 + '60 60 8');`").
const FIELD_REACH: [f32; 3] = [60.0, 60.0, 8.0];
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

    /// Where a player stands who touches the box or walks up to it, as [`Ground::toward`] has
    /// it: its sides grown by half a player, a [`PACE`] and the [`TOUCH_GAP`].
    fn walked_up_from(self) -> Bounds {
        let reach = HALF + PACE + TOUCH_GAP;
        self.bounds.grown(Vec3::new(reach, reach, 0.0))
    }

    /// The box moved by `by`.
    fn moved(self, by: Vec3) -> Self {
        Self {
            bounds: self.bounds.moved(by),
        }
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

    /// Whether a player's box, grown by `margin` on every side, touches the box anywhere on its
    /// way as its origin goes straight from `from` to `to` (BOT-2.20).
    fn swept(&self, from: Vec3, to: Vec3, margin: Vec3) -> bool {
        let reach = Bounds::new(
            self.bounds.mins() - Vec3::new(HALF, HALF, HEAD) - margin,
            self.bounds.maxs() + Vec3::new(HALF, HALF, FEET) + margin,
        );
        graph::line_meets_box(from, to, reach)
    }
}

/// The doors a player holds open, a bit for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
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

    /// The doors both hold.
    fn shared(self, other: Self) -> Self {
        Self(self.0 & other.0)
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
    /// Where a player sees a point, to shoot what is there.
    Seen(Vec3),
}

/// What a player opens by reaching a place.
#[derive(Clone, Copy, Debug)]
struct Firing {
    at: Where,
    opens: Held,
    /// Those of `opens` it opens as it is reached (BOT-2.21): none through a `trigger_counter`,
    /// which fires only once its count runs out (`counter_use`), or through anything with a
    /// `delay`, which fires that long after (`SUB_UseTargets`).
    now: Held,
    /// Which way a player must face for its touch to set it off.
    touch: Touch,
}

/// Which way a player must face for its touch to set a trigger off (BOT-2.21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Touch {
    /// Any way.
    Any,
    /// Along the trigger's `angles`: `InitTrigger` sets its `movedir` from them, and
    /// `multi_touch` does nothing for a player facing against it ("`if (v_forward *
    /// self.movedir < 0)`").
    Facing,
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
    /// Whether a player that walks into it gets through.
    through: Through,
}

/// Whether a player that walks into a door gets through it (BOT-2.21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Through {
    /// It does: the door opens at its touch, as one with a trigger field or a key door to a
    /// player with its key, or it moves on by itself, as a train or a plat once fired.
    Walked,
    /// It does not: only a firing, a shot or a removal opens it. `LinkDoors` spawns no trigger
    /// field for a door with `health` or a `targetname` ("shootable, fired, or key doors just
    /// needed the owner/enemy links, they don't spawn a field"), `door_touch` opens only a key
    /// door ("`if (!self.items) return;`"), and `secret_touch` only prints its message.
    Shut,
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
    /// It comes back after `wait` seconds, or at its next firing for `DOOR_TOGGLE`
    /// (`door_hit_top`) when there can be one (BOT-2.10), so a player passes where either place
    /// leaves room.
    Returns,
}

/// Where a door is when open.
#[derive(Clone, Copy, Debug)]
enum Open {
    /// Moved by this much from where it is drawn, and as solid there (`func_door`).
    By(Vec3),
    /// Out of the way (`func_door_secret`, whose two moves the check does not follow).
    Gone,
    /// Turned out of the way on its hinges (Hexen II's `func_door` with a `v_angle`), so where its
    /// origin is does not show whether it is open.
    Turns,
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
            Open::Gone | Open::Turns => false,
        };
        match (self.starts, fired, self.stays) {
            (Starts::Shut, false, _) | (Starts::Open, true, Stays::Open) => drawn(),
            (Starts::Shut, true, Stays::Open) | (Starts::Open, false, _) => moved(),
            (Starts::Shut | Starts::Open, true, Stays::Returns) => drawn() && moved(),
        }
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
}

/// The box across of the trigger that sends a plat up from its bottom (BOT-2.13).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiftTrigger {
    /// Its least x and y.
    pub min: [f32; 2],
    /// Its greatest x and y.
    pub max: [f32; 2],
}

impl LiftTrigger {
    /// Id's, of a plat whose `mins` and `maxs` are `min` and `max`: [`TRIGGER_INSET`] within its
    /// edge, or a unit wide in its middle along an axis where that leaves nothing
    /// (`plat_spawn_inside_trigger`).
    fn of_plat([min_x, min_y]: [f32; 2], [max_x, max_y]: [f32; 2]) -> Self {
        let along = |min: f32, max: f32| {
            if max - min <= 2.0 * TRIGGER_INSET {
                let middle = min.midpoint(max);
                (middle, middle + 1.0)
            } else {
                (min + TRIGGER_INSET, max - TRIGGER_INSET)
            }
        };
        let ((low_x, high_x), (low_y, high_y)) = (along(min_x, max_x), along(min_y, max_y));
        Self {
            min: [low_x, low_y],
            max: [high_x, high_y],
        }
    }

    /// Whether the box of a player anywhere within [`ABOARD`] of `[x, y, _]` touches it.
    fn touched_near(&self, at: Vec3) -> bool {
        let [x, y, _] = at.get();
        let reach = HALF - ABOARD;
        let ([min_x, min_y], [max_x, max_y]) = (self.min, self.max);
        (min_x - reach..=max_x + reach).contains(&x) && (min_y - reach..=max_y + reach).contains(&y)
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

    /// Whether a player at `at` stands on the lift down: on it, or on the floor of its shaft
    /// at most a step below its top, from where a player steps onto it.
    fn at_bottom(&self, at: Vec3) -> bool {
        let on = self.bottom + FEET;
        self.holds(at) && (on - CLIMB - self.depth..=on + FINE).contains(&at.z())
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
}

/// Where a move ends, how the player comes there, and the doors opened by what it set off on the
/// way.
#[derive(Clone, Debug)]
struct Landing {
    at: Vec3,
    way: Way,
    crossed: Crossing,
    /// The legs the player's box goes along, for a move that does not go straight there: a leap's
    /// arc and fall, or a ride by the train's corners. Empty for one that does.
    path: Vec<Vec3>,
}

/// What a move sets off on its way (BOT-2.20): the doors that the triggers the player's box passes
/// open, and those triggers, each by its place in the ground's firings, in order.
#[derive(Clone, Debug, Default, PartialEq)]
struct Crossing {
    opens: Held,
    triggers: Vec<usize>,
}

impl Crossing {
    /// It and `other` both.
    fn with(&self, other: &Self) -> Self {
        let mut triggers = self.triggers.clone();
        triggers.extend(&other.triggers);
        triggers.sort_unstable();
        triggers.dedup();
        Self {
            opens: self.opens.with(other.opens),
            triggers,
        }
    }

    /// What it and `other` both set off: the triggers both pass, and the doors both open.
    fn shared(&self, other: &Self) -> Self {
        Self {
            opens: self.opens.shared(other.opens),
            triggers: self
                .triggers
                .iter()
                .copied()
                .filter(|&n| other.passes(n))
                .collect(),
        }
    }

    /// Whether it passes the trigger of the ground's firing `firing`.
    fn passes(&self, firing: usize) -> bool {
        self.triggers.binary_search(&firing).is_ok()
    }
}

/// How a player at a place comes to touch a trigger (BOT-2.21), the nearer way first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Approach {
    /// Its box touches the trigger there.
    Inside,
    /// It walks a pace or less across, through nothing solid, and touches the trigger.
    WalkUp,
}

/// Where a player at a place touches a trigger, whatever stands in the way (BOT-2.21).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Toward {
    /// Its box touches the trigger there.
    Inside,
    /// It walks this way, a pace or less across, and touches the trigger at its end.
    To(Walk),
}

/// A straight walk up to a trigger (BOT-2.21).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Walk {
    from: Vec3,
    to: Vec3,
}

/// What a player at a place opens there (BOT-2.21), as [`Ground::openings_at`] gives it.
#[derive(Clone, Debug, Default)]
struct Openings {
    /// What it opens whatever it holds.
    now: Held,
    /// What it opens by walking up to a trigger, each with the walk there.
    up: Vec<(Walk, Held)>,
}

impl Openings {
    /// What a player that holds `held` opens there: a walk up to a trigger is stopped by what
    /// stands in the way in `held`.
    fn opened(&self, ground: &Ground<'_>, held: Held) -> Held {
        self.up
            .iter()
            .filter(|&&(walk, _)| ground.walks(held, walk))
            .fold(self.now, |all, &(_, opens)| all.with(opens))
    }
}

/// What every way of making each move sets off (BOT-2.20). A move made several ways, as a step and
/// a leap or from several states, passes only the triggers that each way passes: so a route counts
/// only on what any walker making the move sets off.
#[derive(Debug, Default)]
struct Crossings {
    /// The moves each way of which passes a trigger, with what all their ways share.
    every: HashMap<(u32, u32), Crossing>,
    /// The moves one way of which passes no trigger.
    plain: HashSet<(u32, u32)>,
}

impl Crossings {
    /// Counts one way of making the move `pair`, which sets off `crossed`.
    fn add(&mut self, pair: (u32, u32), crossed: &Crossing) {
        if self.plain.contains(&pair) {
            return;
        }
        if *crossed == Crossing::default() {
            self.every.remove(&pair);
            self.plain.insert(pair);
            return;
        }
        match self.every.entry(pair) {
            std::collections::hash_map::Entry::Occupied(mut all) => {
                let shared = all.get().shared(crossed);
                *all.get_mut() = shared;
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(crossed.clone());
            }
        }
    }

    /// What every way of making the move `pair` sets off; `None` when one way sets off nothing.
    fn get(&self, pair: (u32, u32)) -> Option<&Crossing> {
        self.every.get(&pair)
    }
}

/// The legs of each move every way of which goes along legs of its own (BOT-2.21): a leap or a
/// ride, each way's legs. A move one way of which goes straight there is walked, and judged by
/// that way.
#[derive(Debug, Default)]
struct Paths {
    every: HashMap<(u32, u32), Vec<Vec<Vec3>>>,
    plain: HashSet<(u32, u32)>,
}

impl Paths {
    /// Counts one way of making the move `pair`, along `legs`: none for a way straight there.
    fn add(&mut self, pair: (u32, u32), legs: Vec<Vec3>) {
        if self.plain.contains(&pair) {
            return;
        }
        if legs.is_empty() {
            self.every.remove(&pair);
            self.plain.insert(pair);
            return;
        }
        let ways = self.every.entry(pair).or_default();
        if !ways.contains(&legs) {
            ways.push(legs);
        }
    }

    /// The legs of each way of the move `pair`, `None` when one way of it goes straight there.
    fn get(&self, pair: (u32, u32)) -> Option<&[Vec<Vec3>]> {
        self.every.get(&pair).map(Vec::as_slice)
    }
}

impl Landing {
    /// A move to `at` that sets nothing off on the way.
    fn still(at: Vec3) -> Self {
        Self {
            at,
            way: Way::Gone,
            crossed: Crossing::default(),
            path: Vec::new(),
        }
    }

    /// Where the player goes itself: to a teleporter that sends it on, else to where the move ends.
    const fn gone_to(&self) -> Vec3 {
        match self.way {
            Way::Sent(from) => from,
            Way::Gone | Way::Leapt => self.at,
        }
    }
}

/// A train (`func_train`): its brush model's bounds as drawn, each corner it stops at as how
/// far it is then from where it is drawn, and what starts it when it waits to be fired.
#[derive(Clone, Debug)]
struct Train {
    model: usize,
    volume: Volume,
    stops: Vec<Vec3>,
    /// Where it goes from its last stop.
    after: After,
    opener: Option<Held>,
}

/// Where a train goes from its last stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    /// To this one, the corner its last corner targets (`train_next`): its first, or a later one
    /// where its corners loop back partway. A corner is known by its `targetname`, so two corners
    /// at one point are two stops.
    Back(usize),
    /// Nowhere the check follows: its corners end, or there are more than [`MOST_STOPS`].
    Ends,
}

impl Train {
    /// The stops it comes to with `held`: its first alone until what it waits for fires it.
    fn stops_made(&self, held: Held) -> &[Vec3] {
        if self.opener.is_none_or(|opener| held.has(opener)) {
            &self.stops
        } else {
            self.stops.get(..1).unwrap_or_default()
        }
    }

    /// The stops it comes to after stop `on`, in order, each once, with `held` (BOT-2.20): to the
    /// next corner each time (`train_next`, "`self.target = targ.target;`"), and from its last
    /// to the one that corner targets.
    fn ahead(&self, on: usize, held: Held) -> Vec<usize> {
        let count = self.stops_made(held).len();
        let next = |stop: usize| {
            let after = stop.saturating_add(1);
            if after < count {
                Some(after)
            } else {
                match self.after {
                    After::Back(back) if back < count => Some(back),
                    After::Back(_) => Some(0),
                    After::Ends => None,
                }
            }
        };
        let mut ahead = Vec::new();
        let mut stop = next(on);
        while let Some(at) = stop.filter(|&at| at != on && !ahead.contains(&at)) {
            ahead.push(at);
            stop = next(at);
        }
        ahead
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
}

/// A door, a train, a plat or a button that alone bears a player at a place (BOT-2.7): its brush
/// model, and how far it is then from where it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bearer {
    model: usize,
    /// The origin the game has its entity at where it bears the player: where its `origin` key
    /// puts it, moved by as far as it has gone.
    moved: Vec3,
    /// Whether it stays where it goes, or comes back there by itself, as a plat once fired does.
    stays: Stays,
}

/// Where a running game has a brush model's entity (BOT-2.7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mover {
    /// Its `origin`: its `origin` key, moved by as far as it has gone from where it is drawn.
    pub origin: Vec3,
    /// Its `nextthink`, 0 when nothing it does is due: a plat that moves, or that waits to go
    /// back down, has one, and one not yet fired has none.
    pub nextthink: f32,
    /// Its `velocity`: the way it moves now, none when it stands.
    pub velocity: Vec3,
}

impl Mover {
    /// Whether, as a door that a player does not walk through, it is moving out of the way
    /// (BOT-2.21): away from `rest`, the origin it has where it is drawn, where it stands in the
    /// way. A door that starts open (`DOOR_START_OPEN`) is fired into that place too. One that
    /// stands, as a `func_door_secret` between its moves, does not: what it does next does not
    /// show.
    #[must_use]
    pub fn clears(self, rest: Vec3) -> bool {
        !self.velocity.is_zero() && self.velocity.dot(self.origin - rest) >= 0.0
    }
}

impl From<&qs_sim::Body> for Mover {
    /// Where the game has `body`, a brush model's entity, and how it moves.
    fn from(body: &qs_sim::Body) -> Self {
        Self {
            origin: body.origin,
            nextthink: body.nextthink,
            velocity: body.velocity,
        }
    }
}

/// A push that is always on (`trigger_push`, BOT-2.8): its volume, and the way it pushes.
#[derive(Clone, Copy, Debug)]
struct Push {
    volume: Volume,
    way: Vec3,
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

    /// The push `r` makes; `None` when a firing or a flag may turn it off, or a player may go
    /// against it.
    fn new(r: &Read<'_>, volume: Volume) -> Option<Self> {
        let off = r.number(b"spawnflags") & Self::FLAGS != 0
            || r.text(b"targetname").is_some()
            || r.text(b"target").is_some();
        // `InitTrigger`: "`if (self.angles != '0 0 0') SetMovedir ();`".
        let turned = r.angles().iter().any(|angle| angle.abs() > 0.0);
        let speed = r.float(b"speed").filter(|speed| speed.abs() > 0.0);
        (!off && turned && speed.unwrap_or(Self::SPEED) > Self::LEAST).then(|| Self {
            volume,
            way: movedir(r.angles()),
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
    /// Those of them that some landing makes on foot: walked, stepped, fallen or sent. One move
    /// may be made both ways, by two landings in the same place.
    walked: HashSet<(u32, u32)>,
    /// Where the player comes to the teleporter that makes the move, for those that one does.
    sent: HashMap<(u32, u32), Vec3>,
    /// What the triggers the player's box passes on the way set off, for each move every way of
    /// which passes one (BOT-2.20).
    crossed: Crossings,
    /// The legs of each move every way of which goes along legs of its own (BOT-2.21).
    paths: Paths,
    /// Whether each state is in lava, where the player died.
    dead: Vec<bool>,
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

    /// When it fires what it targets once it is set off.
    fn pace(&self) -> Pace {
        let delayed = self.float(b"delay").is_some_and(|delay| delay != 0.0);
        if self.classname == "trigger_counter" || delayed {
            Pace::Later
        } else {
            Pace::Now
        }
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

/// What firing each name or opening each door fires in turn: in `all`, every link; in `now`, the
/// links that fire at once.
#[derive(Default)]
struct Chains {
    all: BTreeMap<Event, BTreeSet<Event>>,
    now: BTreeMap<Event, BTreeSet<Event>>,
}

impl Chains {
    /// `from` fires `to`, as `pace` says.
    fn link(&mut self, from: Event, to: Event, pace: Pace) {
        match pace {
            Pace::Now => {
                self.now.entry(from.clone()).or_default().insert(to.clone());
            }
            Pace::Later => {}
        }
        self.all.entry(from).or_default().insert(to);
    }

    /// The doors `events` open, through every chain.
    fn opens(&self, events: impl IntoIterator<Item = Event>) -> Held {
        Self::follow(&self.all, events)
    }

    /// The doors `events` open at once, through the chains that fire at once.
    fn opens_now(&self, events: impl IntoIterator<Item = Event>) -> Held {
        Self::follow(&self.now, events)
    }

    fn follow(
        links: &BTreeMap<Event, BTreeSet<Event>>,
        events: impl IntoIterator<Item = Event>,
    ) -> Held {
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
            queue.extend(links.get(&event).into_iter().flatten().cloned());
        }
        held
    }
}

/// When an entity fires what it targets once it is set off (BOT-2.21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pace {
    /// At once.
    Now,
    /// Later: a `trigger_counter` once its count runs out (`counter_use`), or anything with a
    /// `delay` that long after (`SUB_UseTargets`: "`t.nextthink = time + self.delay;`").
    Later,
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
    /// The brush models that are always solid.
    walls: Vec<usize>,
    /// Where each brush model is moved to by the `origin` key of the entity that has it, by
    /// model (BOT-2.21); a model with none is where its coordinates put it. A train is moved by its
    /// corners instead (`func_train_find`), so it has none here.
    placed: BTreeMap<usize, Vec3>,
    /// The brush models of the triggers with `health`, which the game links with `modelindex` 0
    /// (`InitTrigger`), so only their boxes name them (BOT-2.21).
    boxed: BTreeSet<usize>,
    firings: Vec<Firing>,
    lifts: Vec<Lift>,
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
    /// The box of each trigger with no `health`, where its model and `origin` key put it: a game
    /// that is running knows a trigger only by its box (BOT-2.21).
    trigger_boxes: Vec<Bounds>,
    /// What opens to a player that holds all it needs (BOT-2.17).
    locks: Vec<Lock>,
    /// The most places and states a search takes before it gives up: [`MOST_PLACES`] unless
    /// [`Ground::with_most_places`] lowers it.
    most_places: usize,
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

    /// Takes a player to move by `motion`, the numbers of the running game (BOT-2.19).
    pub fn moves_by(&mut self, motion: &Motion) {
        self.jump = self.jump.map(|jump| jump.under(motion));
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
            // The game's `pos1` and `pos2` are origins, which start where the `origin` key puts
            // the plat (BOT-2.21); the check measures from there.
            let placed = self
                .placed
                .get(&travel.model)
                .map_or(0.0, |placed| placed.z());
            let (up, down) = (travel.up - placed, travel.down - placed);
            // A plat is up where it is drawn until told otherwise.
            let drawn = lift.top;
            lift.top = drawn + up;
            lift.bottom = drawn + down;
            lift.down = down;
            lift.trigger = travel.trigger.or(lift.trigger);
            for door in &mut self.doors {
                if door.model == travel.model {
                    door.from = Vec3::new(0.0, 0.0, up);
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
            walls: Vec::new(),
            placed: read
                .iter()
                .filter(|r| r.classname != "func_train")
                .filter_map(|r| Some((r.model?, r.origin())))
                .filter(|&(model, origin)| model != 0 && !origin.is_zero())
                .collect(),
            boxed: BTreeSet::new(),
            firings: Vec::new(),
            lifts: Vec::new(),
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
            trigger_boxes: Vec::new(),
            locks: Vec::new(),
            most_places: MOST_PLACES,
        };
        let rules = Rules::of(inhibit);
        // The doors, linked, each group a bit, and the names that fire them. `LinkDoors` links
        // doors whose boxes touch as `EntitiesTouching` compares their `mins` and `maxs`, in their
        // models' own coordinates, whatever their `origin` keys.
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
        // The doors a player opens by coming to them, by their places in the lump, each with its
        // group.
        let mut touched: BTreeMap<usize, usize> = BTreeMap::new();
        // The trigger field of each group a touch opens, before it is grown (`spawn_field`).
        let mut fields: BTreeMap<usize, Volume> = BTreeMap::new();
        // The groups a player opens by a key or a shot, as often as it likes.
        let mut shut_again: BTreeSet<usize> = BTreeSet::new();
        // The groups a key opens at its touch (`door_touch`).
        let mut keyed: BTreeSet<usize> = BTreeSet::new();
        for (&(at, volume, flags), &group) in doors.iter().zip(&groups) {
            let Some(r) = read.get(at) else { continue };
            let volume = r
                .model
                .map_or(volume, |model| volume.moved(ground.placed(model)));
            let needs = Held::all(&rules.needs(r), &pieces);
            let targetname = r.text(b"targetname");
            let health = r.set(b"health");
            // `LinkDoors` spawns no trigger field for a door that links to none
            // ("`if (self.spawnflags & 4)`", "`return;`"), so a touch never opens it.
            let unlinked = flags & DOOR_DONT_LINK != 0;
            if needs.is_none() && targetname.is_none() && !rules.shot_open(r) && !unlinked {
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
                keyed.insert(group);
            }
            if let Some(name) = targetname {
                chains.link(Event::Kill(name.clone()), Event::Door(bit), Pace::Now);
                chains.link(Event::Name(name), Event::Door(bit), Pace::Now);
            }
            if health {
                shot.entry(bit)
                    .and_modify(|v| v.bounds = v.bounds.joined(volume.bounds))
                    .or_insert(volume);
            }
        }
        for (&(at, volume, flags), &group) in doors.iter().zip(&groups) {
            let Some(r) = read.get(at) else { continue };
            let volume = r
                .model
                .map_or(volume, |model| volume.moved(ground.placed(model)));
            let offset = rules.opens_by(r, volume);
            let open = offset.map_or(Open::Turns, Open::By);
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
                    (Some(_) | None, _) => Stays::Returns,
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
            // from the lower of its tops to the higher, once whatever opens it has.
            if let Some([0.0, 0.0, up]) = offset.map(Vec3::get)
                && up != 0.0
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
                });
            }
            if let Some(model) = r.model {
                let starts = if flags & DOOR_START_OPEN == 0 {
                    Starts::Shut
                } else {
                    Starts::Open
                };
                // A door with no bit of its own is judged open (`unjudged`), so a route goes
                // through it too.
                let through = if opener.is_some() && !keyed.contains(&group) {
                    Through::Shut
                } else {
                    Through::Walked
                };
                ground.doors.push(Door {
                    model,
                    from: NOT_MOVED,
                    opener,
                    open,
                    stays,
                    starts,
                    through,
                });
            }
            let Some(bit) = bit.filter(|_| opener.is_some()) else {
                if !closed.contains(&group) {
                    touched.insert(r.place, group);
                    // One field for the group, from its doors' joined bounds in their models'
                    // own coordinates ("`cmins`", "`cmaxs`", `LinkDoors`).
                    if let Some(drawn) = r.model.and_then(|model| Volume::of_model(bsp, model)) {
                        fields
                            .entry(group)
                            .and_modify(|v: &mut Volume| v.bounds = v.bounds.joined(drawn.bounds))
                            .or_insert(drawn);
                    }
                }
                continue;
            };
            for event in r.fired() {
                chains.link(Event::Door(bit), event, r.pace());
            }
        }
        let mut next_bit = pieces.len().saturating_add(bits.len());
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
                chains.link(Event::Kill(name.clone()), Event::Door(bit), Pace::Now);
                chains.link(Event::Name(name.clone()), Event::Door(bit), Pace::Now);
            }
            if (targetname.is_none() || r.number(b"spawnflags") & SECRET_YES_SHOOT != 0)
                && let Some(volume) = ground.volume(model)
            {
                shot.insert(bit, volume);
            }
            for event in r.fired() {
                chains.link(Event::Door(bit), event, r.pace());
            }
            ground.doors.push(Door {
                model,
                from: NOT_MOVED,
                opener: Some(Held::door(bit)),
                open: Open::Gone,
                stays: Stays::Open,
                starts: Starts::Shut,
                through: Through::Shut,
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
            locked.push((needs.with(bit), r.fired()));
            next_bit = next_bit.saturating_add(1);
        }
        for r in read.iter().filter(|r| !tried.contains_key(&r.place)) {
            // A monster whose `targetname` something fires comes to the player then, out of a
            // closet or teleported in, and is taken to be killed, so its death fires its
            // targets.
            let fired_monster = r.classname.starts_with("monster_")
                && r.text(b"targetname")
                    .is_some_and(|name| targeted.contains(&name));
            if (RELAYS.contains(&r.classname.as_str()) || fired_monster)
                && let Some(name) = r.text(b"targetname")
            {
                for event in r.fired() {
                    chains.link(Event::Name(name.clone()), event, r.pace());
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
            chains.link(Event::Kill(name), Event::Door(next_bit), Pace::Now);
            next_bit = next_bit.saturating_add(1);
            if is_button {
                removed.insert(model, bit);
                continue;
            }
            ground.doors.push(Door {
                model,
                from: NOT_MOVED,
                opener: Some(bit),
                open: Open::Gone,
                stays: Stays::Open,
                starts: Starts::Shut,
                through: Through::Shut,
            });
            removable.insert(model);
        }
        // Before the items, one of which may lie on a button.
        ground.buttons = read
            .iter()
            .filter(|r| BUTTONS.contains(&r.classname.as_str()))
            .filter_map(|r| Button::new(r, &ground, removed.get(&r.model?).copied()))
            .collect();
        // A plat with a `targetname` waits at its top until fired (`plats.qc`: `self.state =
        // STATE_UP`), and a train spawns at its first corner, where it stays until fired
        // when it has one (`func_train_find`), and is out of the way once it moves.
        // Each corner: where it is, and the corner after it.
        let corners: BTreeMap<String, (Vec3, Option<String>)> = read
            .iter()
            .filter(|r| r.classname == "path_corner")
            .filter_map(|r| Some((r.text(b"targetname")?, (r.origin(), r.text(b"target")))))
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
                chains.link(Event::Name(name), Event::Door(next_bit), Pace::Now);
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
                        chains.link(Event::Name(name), Event::Door(next_bit), Pace::Now);
                        let bit = Held::door(next_bit);
                        plat_bits.insert(model, bit);
                        ground.doors.push(Door {
                            model,
                            from: NOT_MOVED,
                            opener: Some(bit),
                            open: Open::Gone,
                            stays: Stays::Open,
                            starts: Starts::Shut,
                            through: Through::Walked,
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
                        chains.link(Event::Name(name), Event::Door(next_bit), Pace::Now);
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
                            through: Through::Shut,
                        }),
                    }
                }
                "func_new_plat" => {
                    let mut left = true;
                    let plat = NewPlat::new(r, &ground, &mut chains, || {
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
                        chains.link(Event::Name(name), Event::Door(next_bit), Pace::Now);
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
                    ground.boxed.insert(model);
                    ground.doors.push(Door {
                        model,
                        from: NOT_MOVED,
                        opener: Some(bit),
                        open: Open::Gone,
                        stays: Stays::Open,
                        starts: Starts::Shut,
                        through: Through::Shut,
                    });
                    next_bit = next_bit.saturating_add(1);
                }
                "trigger_push" => {
                    let volume = ground.volume(model);
                    ground
                        .pushes
                        .extend(volume.and_then(|volume| Push::new(r, volume)));
                }
                "func_train" => {
                    // Its corners in the order it goes round them (`train_next`), each as how
                    // far it is from where it is drawn: `targ.origin - self.mins`.
                    let Some(volume) = Volume::of_model(bsp, model) else {
                        continue;
                    };
                    let mut stops: Vec<Vec3> = Vec::new();
                    let mut names: Vec<String> = Vec::new();
                    let mut after = After::Ends;
                    let mut name = r.text(b"target");
                    while let Some((at, (corner, next))) = name
                        .as_ref()
                        .and_then(|n| Some((n.clone(), corners.get(n)?)))
                    {
                        if let Some(again) = names.iter().position(|made| *made == at) {
                            after = After::Back(again);
                            break;
                        }
                        if stops.len() >= MOST_STOPS {
                            break;
                        }
                        stops.push(*corner - volume.bounds.mins());
                        names.push(at);
                        name.clone_from(next);
                    }
                    let Some(&first) = stops.first() else {
                        continue;
                    };
                    let opener = fired.map(|name| {
                        chains.link(Event::Name(name), Event::Door(next_bit), Pace::Now);
                        let bit = Held::door(next_bit);
                        next_bit = next_bit.saturating_add(1);
                        bit
                    });
                    ground.doors.push(Door {
                        model,
                        from: first,
                        opener,
                        open: Open::Gone,
                        stays: Stays::Open,
                        starts: Starts::Shut,
                        through: Through::Walked,
                    });
                    ground.trains.push(Train {
                        model,
                        volume,
                        stops,
                        after,
                        opener,
                    });
                }
                _ => {}
            }
        }
        ground.locks = locked
            .into_iter()
            .map(|(needs, events)| Lock {
                needs,
                opens: chains.opens(events),
            })
            .collect();
        let fires = |r: &Read<'_>| {
            tried
                .get(&r.place)
                .copied()
                .unwrap_or_else(|| chains.opens(r.fired()))
        };
        // A trigger that needs a piece opens its lock's bit, which `Held::unlocked` turns into
        // the doors it opens. A route cannot tell what a walker holds, so the doors it opens at
        // once count as opened there too (BOT-2.21).
        let fires_now = |r: &Read<'_>| match r.pace() {
            Pace::Now => {
                let now = chains.opens_now(r.fired());
                tried.get(&r.place).map_or(now, |&bit| bit.with(now))
            }
            Pace::Later => Held::default(),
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
        for r in &read {
            let place = r.place;
            let volume = r.model.and_then(|model| ground.volume(model));
            let class = r.classname.as_str();
            if let Some(volume) = volume
                && class.starts_with("trigger_")
                && !r.set(b"health")
            {
                ground.trigger_boxes.push(volume.bounds);
            }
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
                    ground.lifts.push(Lift {
                        opener: r.model.and_then(|model| plat_bits.get(&model).copied()),
                        plat: r.model,
                        min,
                        max,
                        top,
                        bottom: top - height,
                        down: -height,
                        depth: 0.0,
                        // The QuakeC reads the bounds the engine has, its brushes' own, and spawns
                        // the trigger at origin 0 ("`trigger = spawn();`", "`tmin = self.mins +
                        // '25 25 0';`", `plat_spawn_inside_trigger`): where the model's own
                        // coordinates put it, whatever the plat's `origin` key.
                        trigger: r.model.and_then(|model| Volume::of_model(bsp, model)).map(
                            |drawn| {
                                LiftTrigger::of_plat(
                                    [drawn.bounds.mins().x(), drawn.bounds.mins().y()],
                                    [drawn.bounds.maxs().x(), drawn.bounds.maxs().y()],
                                )
                            },
                        ),
                    });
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
                        Where::Seen(volume.bounds.centre())
                    } else {
                        Where::Beside(volume)
                    };
                    ground.firings.push(Firing {
                        at,
                        opens: fires(r),
                        now: fires_now(r),
                        touch: Touch::Any,
                    });
                }
                // "`SUB_UseTargets();`" as it opens (`door_go_up`). Its group's one trigger field
                // is spawned at origin 0 from the linked doors' bounds (`spawn_field`: "`trigger =
                // spawn();`", "`setsize (trigger, t1 - '60 60 8', t2 + '60 60 8');`"), so it stays
                // where the models' coordinates put it, whatever a door's `origin` key (BOT-2.21).
                ("func_door", Some(_)) if !r.fired().is_empty() => {
                    let field = touched.get(&place).and_then(|group| fields.get(group));
                    if let Some(field) = field {
                        let reach = Vec3::from(FIELD_REACH);
                        ground.firings.push(Firing {
                            at: Where::Inside(Volume {
                                bounds: field.bounds.grown(reach),
                            }),
                            opens: fires(r),
                            now: fires_now(r),
                            touch: Touch::Any,
                        });
                    }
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
                        Some(Where::Seen(volume.bounds.centre()))
                    } else if r.number(b"spawnflags") & NOTOUCH == 0 {
                        Some(Where::Inside(volume))
                    } else {
                        None
                    };
                    if let Some(at) = at {
                        let gone = fired_bits.get(&place).copied().unwrap_or_default();
                        let now = match r.pace() {
                            Pace::Now => fires_now(r).with(gone),
                            Pace::Later => Held::default(),
                        };
                        let touch = if Vec3::from(r.angles()).is_zero() {
                            Touch::Any
                        } else {
                            Touch::Facing
                        };
                        ground.firings.push(Firing {
                            at,
                            opens: fires(r).with(gone),
                            now,
                            touch,
                        });
                    }
                    if class == "trigger_secret" {
                        ground.wanted.push(Wanted {
                            entity: place,
                            kind: Sought::Secret,
                            classname: r.classname.clone(),
                            at: if shot {
                                Where::Seen(volume.bounds.centre())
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
                    let piece = piece.map_or_default(Held::door);
                    let opens = fires(r).with(piece);
                    let now = fires_now(r).with(piece);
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
                    ground.firings.push(Firing {
                        at,
                        opens,
                        now,
                        touch: Touch::Any,
                    });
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
                // once a player sees it.
                _ if class.starts_with("monster_")
                    && r.targets().next().is_some()
                    && !r
                        .text(b"targetname")
                        .is_some_and(|name| targeted.contains(&name)) =>
                {
                    ground.firings.push(Firing {
                        at: Where::Seen(r.origin()),
                        opens: fires(r),
                        now: fires_now(r),
                        touch: Touch::Any,
                    });
                }
                _ => {}
            }
            if Class::of(class) == Class::Unjudged {
                ground.unjudged.push((place, r.classname.clone()));
                if !r.fired().is_empty() {
                    ground.unjudged_firings.push(Firing {
                        at: Where::Seen(volume.map_or_else(|| r.origin(), |v| v.bounds.centre())),
                        opens: fires(r),
                        now: fires_now(r),
                        touch: Touch::Any,
                    });
                }
            }
        }
        for (bit, volume) in shot {
            ground.firings.push(Firing {
                at: Where::Seen(volume.bounds.centre()),
                opens: chains.opens([Event::Door(bit)]),
                now: chains.opens_now([Event::Door(bit)]),
                touch: Touch::Any,
            });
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
            let (Open::By(by), Some(volume)) = (door.open, self.volume(door.model)) else {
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

    /// The box of brush model `model`, where the `origin` key of the entity that has it puts it
    /// (BOT-2.21).
    fn volume(&self, model: usize) -> Option<Volume> {
        Volume::of_model(self.bsp, model).map(|volume| volume.moved(self.placed(model)))
    }

    /// How far the `origin` key of the entity that has brush model `model` moves it (BOT-2.21).
    fn placed(&self, model: usize) -> Vec3 {
        self.placed.get(&model).copied().unwrap_or(Vec3::ZERO)
    }

    /// Hull `index` of brush model `model`, and its first node.
    fn hull(&self, index: usize, model: usize) -> Option<(Hull<'_>, i32)> {
        let heads = &self.bsp.models.get(model)?.headnode;
        Some((self.hulls.hull(index, heads), *heads.get(index)?))
    }

    /// Whether `at` is in the solid of hull `index` of `model`; a hull that cannot be read is
    /// taken as solid.
    fn solid_in(&self, index: usize, model: usize, at: Vec3) -> bool {
        // The hull is in the model's own coordinates, which the entity's origin moves.
        let at = at - self.placed(model);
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

    /// Whether the player's middle at `at` is in a liquid: waist deep (PHYS-8.4).
    fn swimming(&self, at: Vec3) -> bool {
        LIQUIDS.contains(&self.contents(at.with_z(at.z() + WAIST)))
    }

    /// Whether a player whose origin is at `at` is hurt where it stands: the contents 1 above
    /// its feet, its `watertype` (PHYS-8.4), are slime or lava, which `WaterMove` hurts
    /// (`client.qc`: `T_Damage (self, world, world, 10*self.waterlevel)` in lava,
    /// `4*self.waterlevel` in slime) (BOT-2.4).
    pub(crate) fn hurts(&self, at: Vec3) -> bool {
        matches!(self.contents(at.with_z(at.z() - FEET + 1.0)), SLIME | LAVA)
    }

    /// Whether a leap from `from` to `to` that falls short comes down in a place that hurts
    /// (BOT-2.22): a fall from the higher of its two heights, at a pace along it between them
    /// where the player's box fits, lands there. Only a pace within a pace across of one of
    /// `under`, the points of the places that hurt below the leap, is followed down; `fell` keeps
    /// what each fall followed came to, by what is held and the point it is from, for the leaps
    /// after.
    fn leaps_over_hurt(
        &self,
        held: Held,
        (from, to): (Vec3, Vec3),
        under: &[Vec3],
        fell: &mut HashMap<(Held, [u32; 3]), bool>,
    ) -> bool {
        if under.is_empty() {
            return false;
        }
        let height = from.z().max(to.z());
        let across = (to - from).with_z(0.0).length();
        let mut along = PACE;
        while along < across {
            let over = (from + (to - from) * (along / across)).with_z(height);
            let near = under
                .iter()
                .any(|&p| (p - over).with_z(0.0).length() <= PACE);
            if near {
                let [x, y, z] = over.get();
                let key = [x.to_bits(), y.to_bits(), z.to_bits()];
                let hurt = *fell.entry((held, key)).or_insert_with(|| {
                    !self.blocked(held, over) && self.hurts(self.rest(held, over))
                });
                if hurt {
                    return true;
                }
            }
            along += PACE;
        }
        false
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

    /// Whether a player whose origin is at `at` sees `point`: nothing of the world's drawn hull
    /// between its eye and it.
    fn sees(&self, at: Vec3, point: Vec3) -> bool {
        let Some((hull, head)) = self.hull(DRAWN_HULL, 0) else {
            return false;
        };
        let eye = at.with_z(at.z() + EYE);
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
    /// it within a step down, as on a slope, and it meets no wall. A walker comes near a place
    /// and not onto it, so a ledge the box overhangs by less than that does not bear it.
    fn slips_toward(&self, held: Held, at: Vec3) -> Vec<[f32; 2]> {
        let [x, y, z] = at.get();
        let down = self.slopes_toward(at);
        if !down.is_empty() {
            return down;
        }
        [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]]
            .into_iter()
            .find(|[dx, dy]| {
                !self.blocked(
                    held,
                    Vec3::new(x + dx * FOOTING, y + dy * FOOTING, z - CLIMB),
                )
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
        bearers.extend(
            self.buttons
                .iter()
                .flat_map(|button| button.bearers(self, held, at)),
        );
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
        // The game has each entity's origin where its `origin` key starts it, and moves it from
        // there.
        for bearer in &mut bearers {
            bearer.moved += self.placed(bearer.model);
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
            if self.swimming(at) || self.riding(at).is_some() || self.on_plat_down(held, at) {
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
                    (Way::Sent(_) | Way::Leapt, Way::Gone | Way::Leapt) => landing.way,
                    (Way::Gone, Way::Gone | Way::Leapt) | (_, Way::Sent(_)) => slipped.way,
                },
                crossed: landing.crossed.with(&slipped.crossed),
                // The path ends where a teleporter sends the player on, so a slip at the far end
                // adds no leg. Else the slip goes a pace across, then falls.
                path: match landing.way {
                    Way::Sent(_) => landing.path,
                    Way::Gone | Way::Leapt if landing.path.is_empty() => Vec::new(),
                    Way::Gone | Way::Leapt => {
                        [landing.path.as_slice(), &[past, slipped.gone_to()]].concat()
                    }
                },
            };
        }
        None
    }

    /// A fall from `top`: where it comes to rest, and the triggers the player falls through on
    /// the way; a teleporter on the way, the highest, sends the player on (`teleport_touch`).
    fn fall(&self, held: Held, top: Vec3) -> Landing {
        let [x, y, z] = (self.rest(held, top)).get();
        let crossed = self.crossed(&[top, Vec3::new(x, y, z)]);
        let teleport = self
            .teleports
            .iter()
            .filter(|teleport| {
                teleport.works(held) && teleport.volume.swept(top, Vec3::new(x, y, z), Vec3::ZERO)
            })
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
        Landing {
            at,
            way,
            crossed,
            path: Vec::new(),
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
        Some(self.fall(held, Vec3::new(x, y, z)))
    }

    /// Where a running jump from `at` along `step`, a pace or a diagonal one, lands across a gap:
    /// up to [`JUMP`] high, on ground across a gap whose sides, as the player's box meets them, are
    /// at most [`LEAP`] less the box's width apart, and not more than [`LEAP`] below; none for the
    /// generator's moves, which take no jump. It lands only past what a walker along `step` does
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
        let lowest = at.z() - LEAP;
        // Paces of `step` while their length is within the gap a leap clears.
        let pace = dx.hypot(dy);
        let mut over = [at.x(), at.y(), top];
        let mut across = pace;
        // Where a walker along `step` has come to, while the ground under the leap is level.
        let mut walker = Some(at);
        while across <= jump.width - HALF - HALF {
            over = [over[0] + dx, over[1] + dy, top];
            if self.blocked(held, Vec3::from(over)) {
                break;
            }
            walker = walker.and_then(|from| {
                let walked = self.paced(held, from, [dx, dy], CLIMB)?.at;
                let level = (walked.x() - (from.x() + dx)).abs() <= FINE
                    && (walked.y() - (from.y() + dy)).abs() <= FINE
                    && walked.z() >= from.z() - CLIMB;
                // There is no walking on from a floor too steep to stand on (BOT-2.16).
                (level && self.slopes_toward(walked).is_empty()).then_some(walked)
            });
            if walker.is_none() && self.floor_above(held, Vec3::from(over), lowest) {
                let mut landing = self.fall(held, Vec3::from(over));
                if landing.way == Way::Gone {
                    landing.way = Way::Leapt;
                }
                // The leap's arc passes what the fall does not (BOT-2.20). A running jump goes on
                // as it rises: it is at the top of its jump halfway along the run it clears on the
                // level, and goes across at that height from there to over where it comes down.
                let rise = across.min(jump.width * APEX_ALONG - HALF) / pace;
                let apex = Vec3::new(at.x() + dx * rise, at.y() + dy * rise, top);
                let arc = self.crossed(&[at, apex, Vec3::from(over)]);
                landing.crossed = landing.crossed.with(&arc);
                landing.path = vec![at, apex, Vec3::from(over), landing.gone_to()];
                let across_the_gap = landing.at.z() >= at.z() - CLIMB && !self.swimming(landing.at);
                // The edge of the ground across the gap, which the box only just overhangs,
                // does not bear the player (BOT-2.4): the leap carries it on past.
                let on_edge = across_the_gap
                    && !self.on_plat_down(held, landing.at)
                    && !self.slips_toward(held, landing.at).is_empty();
                let reached = jump
                    .onto(landing.at.z() - at.z())
                    .is_some_and(|widest| across <= widest - HALF - HALF);
                // No one leaps into slime or lava (BOT-2.4): the player steps or falls in.
                if !self.hurts(landing.at) && !on_edge && reached {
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
                && lift.opener.is_none_or(|opener| held.has(opener))
                && !self.blocked(held, up))
            .then_some(up)
        })
    }

    /// What the triggers open that a player's box passes through as a move carries its origin
    /// along `path`, from each point straight to the next (BOT-2.20): a fall, or a ride up on a
    /// lift or along a train's corners.
    fn crossed(&self, path: &[Vec3]) -> Crossing {
        let mut crossed = Crossing::default();
        // The box the player's box spans on the whole path, so most triggers are passed over
        // with one test.
        let Some(span) = Bounds::around(path) else {
            return crossed;
        };
        let span = Bounds::new(
            span.mins() - Vec3::new(HALF, HALF, FEET),
            span.maxs() + Vec3::new(HALF, HALF, HEAD),
        );
        for (n, firing) in self.firings.iter().enumerate() {
            let Where::Inside(volume) = firing.at else {
                continue;
            };
            let passed = volume.bounds.touches(span)
                && path.windows(2).any(|leg| match leg {
                    [from, to] => volume.swept(*from, *to, Vec3::ZERO),
                    _ => false,
                });
            if passed {
                crossed.opens = crossed.opens.with(firing.opens);
                crossed.triggers.push(n);
            }
        }
        crossed
    }

    /// A move that carries the player along `path` to its last point, with what the triggers on
    /// the way open (BOT-2.20); `None` for an empty path.
    fn ride(&self, path: &[Vec3]) -> Option<Landing> {
        Some(Landing {
            at: *path.last()?,
            way: Way::Gone,
            crossed: self.crossed(path),
            path: path.to_vec(),
        })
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

    /// The rides of a player at `at` holding `held` on a train (`train_next`): across its top where
    /// it has stopped, and to its other stops (BOT-2.7, BOT-2.20).
    fn on_trains(&self, held: Held, at: Vec3) -> Vec<Landing> {
        let flat = [[PACE, 0.0], [-PACE, 0.0], [0.0, PACE], [0.0, -PACE]];
        let across = |[dx, dy]: [f32; 2]| Vec3::new(at.x() + dx, at.y() + dy, at.z());
        let mut rides = Vec::new();
        for train in &self.trains {
            let Some(on) = train.boarded(at, held).next() else {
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
            for step in flat {
                let to = across(step).with_z(top);
                if train.boarded(to, held).any(|stop| stop == on) && !self.blocked(held, to) {
                    rides.push(Landing::still(to));
                }
            }
            // It carries the player to its other stops only from where it alone holds the
            // player up at this one (BOT-2.7). A player on the floor beside it is not
            // carried, and a route makes no move from the floor while the train is away.
            let carried = self
                .bearers(held, at)
                .is_some_and(|bearers| bearers.iter().any(|bearer| bearer.model == train.model));
            if !carried {
                continue;
            }
            // It goes from corner to corner in their order (`train_next`), so a ride passes
            // the triggers along every leg to the stop.
            let stops = train.stops_made(held);
            let ride_from = |on: usize| {
                let mut from = Vec::new();
                let mut path = vec![at];
                for stop in train.ahead(on, held).iter().filter_map(|&n| stops.get(n)) {
                    let carried_to = (at + *stop - stopped).with_z(top + stop.z() - stopped.z());
                    path.push(carried_to);
                    let to = self.on_lattice(held, carried_to);
                    if !self.blocked(held, to) {
                        let mut ridden = path.clone();
                        ridden.push(to);
                        from.extend(self.ride(&ridden));
                    }
                }
                from
            };
            // Corners at one point are stops of their own, and the train stopped there may be
            // at any of them. So a ride from there passes only what the ride from each passes.
            let mut shared = ride_from(on);
            for other in train
                .boarded(at, held)
                .filter(|&n| n != on && stops.get(n) == Some(&stopped))
            {
                let theirs = ride_from(other);
                // A ride the train makes from one corner only is still made, setting off nothing
                // the route can count on.
                for landing in &mut shared {
                    landing.crossed = theirs
                        .iter()
                        .find(|t| t.at == landing.at && t.way == landing.way)
                        .map_or_else(Crossing::default, |same| {
                            landing.crossed.shared(&same.crossed)
                        });
                }
            }
            rides.extend(shared);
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
        let flat = [[PACE, 0.0], [-PACE, 0.0], [0.0, PACE], [0.0, -PACE]];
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
            for step in flat {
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
            next.retain(|landing| !self.pushed_back(at, landing.gone_to()));
        } else if let Some(lift) = self.riding(at) {
            // On a lift at its top: across it at its height, or off it as from a floor. It
            // stays up while the player stands on it (`plat_center_touch`: "delay going down"),
            // so there is no way down but off its edge; its shaft is reached from beside it,
            // once it has gone down without the player (`plat_hit_top`).
            for step in flat {
                let to = across(step);
                if lift.holds(to) {
                    // Its top may reach under a wall beside its shaft, or stand a little lower
                    // than a floor there.
                    if !self.blocked(held, to) || !self.blocked(held, to.with_z(to.z() + FINE)) {
                        next.push(Landing::still(to));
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
        } else if let Some(up) = self.carried_up(held, at, Bears::Plat) {
            // On a plat at its bottom: it takes the player up at once (`plat_center_touch`),
            // so the player is taken to be carried up, and not to walk off it while it rises.
            next.extend(self.ride(&[at, up]));
        } else {
            // On a door that moves up or down, at its lower top, the player is carried up as by
            // a plat once it opens; but the door is taken as open where it passes, so the player
            // may as well stand under it, in its doorway, and walk on. A door in a doorway,
            // whose top is in the wall over it, carries no one.
            next.extend(
                self.carried_up(held, at, Bears::Door)
                    .and_then(|up| self.ride(&[at, up])),
            );
            // The paces that land beside the player at about its height.
            let mut level_steps: Vec<[f32; 2]> = Vec::new();
            for step in flat {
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
                    .clone()
                    .and_then(|landing| self.stands(held, landing))
                    .as_ref()
                    .is_some_and(level);
                if is_level {
                    level_steps.push(step);
                }
                if !is_level {
                    next.extend(self.leaps(held, at, step));
                }
                next.extend(walked);
                if let Some(jump) = self.jump {
                    next.extend(self.paced(held, at, step, jump.height));
                }
            }
            // Across a corner, as a running player cuts it: a diagonal leap wherever either of
            // the paces it is between leaves level ground.
            for dx in [PACE, -PACE] {
                for dy in [PACE, -PACE] {
                    let corner =
                        level_steps.contains(&[dx, 0.0]) && level_steps.contains(&[0.0, dy]);
                    if !corner {
                        next.extend(self.leaps(held, at, [dx, dy]));
                    }
                }
            }
            // A walker slips off the edge of a ledge it barely stands on (BOT-2.4).
            next = next
                .into_iter()
                .filter_map(|landing| self.stands(held, landing))
                .filter(|landing| !self.pushed_back(at, landing.gone_to()))
                .collect();
            next.extend(self.on_trains(held, at));
        }
        // On a `func_new_plat`, or under one that comes down, in the water or out of it.
        for plat in &self.new_plats {
            next.extend(plat.rides(self, held, at));
        }
        // A button come to may be pressed already, or go up or down with the player once it is.
        let pressed: Vec<Landing> = next
            .iter()
            .cloned()
            .chain([Landing::still(at)])
            .flat_map(|landing| {
                self.buttons.iter().filter_map(move |button| {
                    let at = button.takes(self, held, landing.at)?;
                    Some(Landing {
                        at,
                        ..landing.clone()
                    })
                })
            })
            .collect();
        next.extend(pressed);
        next
    }

    /// Whether a push stops a player that goes from `from` to `to` (BOT-2.8): up to the higher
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

    /// What a player at `at` opens there: what it opens whatever it holds, and the triggers it
    /// walks up to, each with the point it walks to, which what it holds may block.
    fn openings_at(&self, at: Vec3) -> Openings {
        let mut openings = Openings::default();
        for firing in &self.firings {
            match firing.at {
                Where::Inside(volume) => match self.toward(volume, at) {
                    None => {}
                    Some(Toward::Inside) => openings.now = openings.now.with(firing.opens),
                    Some(Toward::To(walk)) => openings.up.push((walk, firing.opens)),
                },
                place => {
                    if self.reaches(Held::default(), at, place) {
                        openings.now = openings.now.with(firing.opens);
                    }
                }
            }
        }
        openings
    }

    /// Whether a player at `at` that holds `held` reaches `place`.
    fn reaches(&self, held: Held, at: Vec3, place: Where) -> bool {
        match place {
            Where::Item { at: points, below } => {
                points.iter().any(|&point| item_touched(at, point, below))
            }
            Where::Inside(volume) => self.approach(held, volume, at).is_some(),
            Where::Beside(volume) => volume.touched(at, PACE),
            Where::Seen(point) => self.sees(at, point),
        }
    }

    /// How a player at `at` that holds `held` comes to touch the trigger of `volume` (BOT-2.21): it
    /// touches it there, or walks straight up to it within a [`PACE`] across, through nothing solid
    /// in `held`. Places stand a pace apart, so a trigger over a door or flush with it is touched by a
    /// walker that comes up against the door from the place before it, as no place stands touching
    /// it. `None` when it does neither.
    fn approach(&self, held: Held, volume: Volume, at: Vec3) -> Option<Approach> {
        match self.toward(volume, at)? {
            Toward::Inside => Some(Approach::Inside),
            Toward::To(walk) => self.walks(held, walk).then_some(Approach::WalkUp),
        }
    }

    /// Whether a player that holds `held` makes `walk`: whatever stands in the way anywhere along
    /// it in `held` stops it, the world, a wall, or a door, plat or button, so no trigger behind a
    /// closed door or past a corner is touched. It is tried every [`WALK_STEP`] along the way.
    fn walks(&self, held: Held, walk: Walk) -> bool {
        // The end first: what stops a walk mostly stands where it ends.
        if self.blocked(held, walk.to) {
            return false;
        }
        let way = walk.to - walk.from;
        let length = way.length();
        let mut along = WALK_STEP;
        while along < length {
            if self.blocked(held, walk.from + way * (along / length)) {
                return false;
            }
            along += WALK_STEP;
        }
        true
    }

    /// Where a player at `at` touches the trigger of `volume`, whatever stands in the way: there,
    /// or at the point a straight walk of a [`PACE`] across at most comes to; `None` when neither.
    fn toward(&self, volume: Volume, at: Vec3) -> Option<Toward> {
        if volume.touched(at, 0.0) {
            return Some(Toward::Inside);
        }
        let (min, max) = (volume.bounds.mins(), volume.bounds.maxs());
        let up_to = |side: f32, low: f32, high: f32| {
            if side + HALF + TOUCH_GAP < low {
                low - TOUCH_GAP - (side + HALF)
            } else if side - HALF - TOUCH_GAP > high {
                high + TOUCH_GAP - (side - HALF)
            } else {
                0.0
            }
        };
        let step = Vec3::new(
            up_to(at.x(), min.x(), max.x()),
            up_to(at.y(), min.y(), max.y()),
            0.0,
        );
        let to = at + step;
        (step.x().abs() <= PACE && step.y().abs() <= PACE && volume.touched(to, TOUCH_GAP))
            .then_some(Toward::To(Walk { from: at, to }))
    }

    /// Every place and state a player at `start` reaches, each with those it is reached from
    /// in one move. Lava stops the search where it is reached: a player there is dead.
    fn explore(&self, start: Vec3, search: Search) -> Option<Explored> {
        let mut held_at: HashMap<Cell, Vec<Held>> = HashMap::new();
        let mut openings: HashMap<Cell, Openings> = HashMap::new();
        // What a walk up to a trigger opens in each state, at the places that have one.
        let mut walked_up: HashMap<(Cell, Held), Held> = HashMap::new();
        let mut opened_at = |held: Held, at: Vec3| {
            let here = cell(at);
            let found = openings.entry(here).or_insert_with(|| self.openings_at(at));
            if found.up.is_empty() {
                found.now
            } else {
                *walked_up
                    .entry((here, held))
                    .or_insert_with(|| found.opened(self, held))
            }
        };
        let landed = self.fall(Held::default(), self.on_lattice(Held::default(), start));
        let Landing {
            at: first, crossed, ..
        } = landed;
        let start: Node = (
            cell(first),
            opened_at(Held::default(), first)
                .with(crossed.opens)
                .unlocked(&self.locks),
        );
        let mut ids: HashMap<Node, u32> = HashMap::from([(start, 0)]);
        let mut explored = Explored {
            nodes: vec![(start, first)],
            moves: Vec::new(),
            leapt: HashSet::new(),
            walked: HashSet::new(),
            sent: HashMap::new(),
            crossed: Crossings::default(),
            paths: Paths::default(),
            dead: vec![false],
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
                    path,
                } = landing;
                // A walk up to a trigger where the move lands goes through the doors it opened on
                // its way.
                let passed = held.with(crossed.opens).unlocked(&self.locks);
                let opened = passed.with(opened_at(passed, to));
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
                        queue.push(new, next, search);
                        new
                    }
                };
                explored.moves.push((next_id, id));
                explored.crossed.add((next_id, id), &crossed);
                explored.paths.add((next_id, id), path);
                match way {
                    Way::Gone => {
                        explored.walked.insert((next_id, id));
                    }
                    Way::Leapt => {
                        explored.leapt.insert((next_id, id));
                    }
                    Way::Sent(from) => {
                        explored.walked.insert((next_id, id));
                        explored.sent.entry((next_id, id)).or_insert(from);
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
            None if !explored.nodes.iter().any(|&(_, at)| goal(at)) => Err(Trap::NoExit),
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
        } else if reached.iter().any(|&at| goal(at)) {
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
            .filter(|wanted| {
                !explored
                    .nodes
                    .iter()
                    .any(|&((_, held), at)| self.reaches(held, at, wanted.at))
            })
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
    /// The regions of places reached, alive, from which no place `goal` holds is reached, each
    /// a set of such places joined by moves; none when the start reaches no goal.
    fn regions(&self, goal: &dyn Fn(Vec3) -> bool) -> Vec<TrapRegion> {
        let count = self.nodes.len();
        let mut leads: Vec<bool> = self.nodes.iter().map(|&(_, at)| goal(at)).collect();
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
