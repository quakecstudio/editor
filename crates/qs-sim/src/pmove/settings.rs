// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/pmove.h, movevars_t
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pmove.h, movevars_t, pmtype_t

//! What a player's move goes by: the numbers of the level (QW-10.1), and the rules and the settings
//! that only FTEQW has (PRULE-2.26, PRULE-2.27).

use qc_progs::GameProfile;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};

use super::HALF;
use crate::clients::Role;
use crate::player::motion::STEP_HEIGHT;

/// `movevars_t` (QW-10.1): the level's movement settings, with the client's gravity scale and
/// top speed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveVars {
    /// `gravity`, `sv_gravity`.
    pub gravity: f32,
    /// `stopspeed`, `sv_stopspeed`.
    pub stopspeed: f32,
    /// `maxspeed`: `sv_maxspeed`, and in a move the client's own.
    pub maxspeed: f32,
    /// `spectatormaxspeed`, `sv_spectatormaxspeed`.
    pub spectatormaxspeed: f32,
    /// `accelerate`, `sv_accelerate`.
    pub accelerate: f32,
    /// `airaccelerate`, `sv_airaccelerate`, which no move reads.
    pub airaccelerate: f32,
    /// `wateraccelerate`, `sv_wateraccelerate`.
    pub wateraccelerate: f32,
    /// `friction`, `sv_friction`.
    pub friction: f32,
    /// `waterfriction`, `sv_waterfriction`.
    pub waterfriction: f32,
    /// `entgravity`: 1, and in a move the client's own.
    pub entgravity: f32,
    /// Whose player's move it is.
    pub rules: MoveRules,
    /// What FTEQW lets a server set, which is as QuakeWorld has it in every other engine.
    pub settings: MoveSettings,
}

/// Whose `PlayerMove` a player moves by, where the two differ (PRULE-2.26).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoveRules {
    /// id's.
    #[default]
    QuakeWorld,
    /// FTEQW's `PM_PlayerMove`.
    Fteqw,
}

impl From<GameProfile> for MoveRules {
    fn from(profile: GameProfile) -> Self {
        if profile.runs_fte_vm() {
            Self::Fteqw
        } else {
            Self::QuakeWorld
        }
    }
}

/// The settings of a player's move that only FTEQW has (PRULE-2.27). The default is how QuakeWorld
/// moves, and how FTEQW does when none is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveSettings {
    /// `stepheight`, `pm_stepheight`: the highest step.
    pub step_height: f32,
    /// `coordtype`: the places that the clients can be told of.
    pub coordinates: Coordinates,
    /// `bunnyspeedcap`: how many times its top speed a player may gain in the air, 0 for any.
    pub bunny_speed_cap: f32,
    /// `ktjump`: how much of a jump's speed a player that falls gets all the same, at most 1.
    pub kt_jump: f32,
    /// `watersinkspeed`: how fast a swimmer sinks that does nothing.
    pub sink_speed: f32,
    /// `flyfriction`.
    pub fly_friction: f32,
    /// `edgefriction`: how many times the friction there is at an edge.
    pub edge_friction: f32,
    /// What the edge is looked for with.
    pub edge_look: EdgeLook,
    /// `walljump`.
    pub wall_jump: WallJump,
    /// `slidefix`: gravity pulls a player on the ground too.
    pub slide_fix: bool,
    /// `airstep`: a player in the air goes up steps.
    pub air_step: bool,
    /// `pground`: being on the ground lasts until the player leaves it.
    pub keeps_ground: bool,
    /// `stepdown`: a player that runs off a step stays on the ground.
    pub step_down: bool,
    /// `slidyslopes`: a player that stands on a slope slides down it.
    pub slidy_slopes: bool,
    /// `bunnyfriction`: the ground slows a player before it jumps.
    pub bunny_friction: bool,
    /// `autobunny`: a player that holds the button jumps again and again.
    pub auto_bunny: bool,
}

impl Default for MoveSettings {
    fn default() -> Self {
        Self {
            step_height: STEP_HEIGHT,
            coordinates: Coordinates::Any,
            bunny_speed_cap: 0.0,
            kt_jump: 0.0,
            sink_speed: WATER_DRIFT,
            fly_friction: FLY_FRICTION,
            edge_friction: EDGE_FRICTION,
            edge_look: EdgeLook::Box,
            wall_jump: WallJump::Slides,
            slide_fix: false,
            air_step: false,
            keeps_ground: false,
            step_down: false,
            slidy_slopes: false,
            bunny_friction: false,
            auto_bunny: false,
        }
    }
}

impl MoveSettings {
    /// What a level begins with, `SV_SetMoveVars`. `read` gives nothing for a setting that is empty.
    #[must_use]
    pub fn of_level(read: impl Fn(&str) -> Option<f32>) -> Self {
        let usual = Self::default();
        let height = read("pm_stepheight").unwrap_or(usual.step_height);
        Self {
            // `movevars.stepheight` is an `int`.
            step_height: int_to_float(float_to_int(height)),
            sink_speed: read("pm_watersinkspeed").unwrap_or(usual.sink_speed),
            fly_friction: read("pm_flyfriction").unwrap_or(usual.fly_friction),
            edge_friction: read("pm_edgefriction").unwrap_or(usual.edge_friction),
            edge_look: EdgeLook::with(read("pm_edgefriction")),
            ..usual
        }
    }

    /// These, with what `read` gives for each setting that FTEQW looks at again for every command.
    /// It gives nothing for one that is empty.
    #[must_use]
    pub fn with(self, read: impl Fn(&str) -> Option<f32>) -> Self {
        let value = |name: &str| read(name).unwrap_or(0.0);
        let is_on = |name: &str| value(name) != 0.0;
        Self {
            bunny_speed_cap: value("pm_bunnyspeedcap"),
            kt_jump: value("pm_ktjump").min(1.0),
            sink_speed: read("pm_watersinkspeed").unwrap_or(WATER_DRIFT),
            fly_friction: read("pm_flyfriction").unwrap_or(FLY_FRICTION),
            edge_friction: read("pm_edgefriction").unwrap_or(EDGE_FRICTION),
            edge_look: EdgeLook::with(read("pm_edgefriction")),
            wall_jump: WallJump::of(float_to_int(value("pm_walljump"))),
            slide_fix: is_on("pm_slidefix"),
            air_step: is_on("pm_airstep"),
            keeps_ground: is_on("pm_pground"),
            step_down: is_on("pm_stepdown"),
            slidy_slopes: is_on("pm_slidyslopes"),
            bunny_friction: is_on("pm_bunnyfriction"),
            auto_bunny: is_on("pm_autobunny"),
            ..self
        }
    }
}

/// `wishvel[2] -= 60;`, the drift down of a swimmer giving no move (QW-10.9).
const WATER_DRIFT: f32 = 60.0;
/// `friction *= 2;`, at a drop-off ahead (QW-10.10).
const EDGE_FRICTION: f32 = 2.0;
/// `*pm_flyfriction.string?pm_flyfriction.value:4` (PRULE-2.27).
const FLY_FRICTION: f32 = 4.0;

/// The places that a server's clients can be told of (FTEBI-21.61).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Coordinates {
    /// Any: a player is moved from where it is.
    #[default]
    Any,
    /// Whole eighths: a player is moved from the nearest.
    Eighths,
}

impl Coordinates {
    /// The place nearest to `part` that a client can be told of, a half away from 0.
    pub(super) fn nearest(self, part: f32) -> f32 {
        match self {
            Self::Any => part,
            Self::Eighths => {
                (part * EIGHTHS + double_to_float(HALF).copysign(part)).trunc() / EIGHTHS
            }
        }
    }
}

/// `(qintptr_t)(base[i]*8+0.5f) / 8.0`.
const EIGHTHS: f32 = 8.0;

/// `floor(x*8 + 0.5)/8.0`: a place beyond a portal (FTEBI-21.49).
pub(crate) fn to_eighth(part: f32) -> f32 {
    let steps = f64::from(part * EIGHTHS) + HALF;
    double_to_float(steps.floor() / f64::from(EIGHTHS))
}

/// What the ground's edge is looked for with (FTEBI-21.52).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeLook {
    /// `MOVEFLAG_QWEDGEBOX`: the player's box, as QuakeWorld does.
    Box,
    /// A line, as Quake does.
    Line,
}

impl EdgeLook {
    /// How the edge is looked for when `pm_edgefriction` is `setting`, which is nothing when it is
    /// empty.
    #[must_use]
    pub const fn with(setting: Option<f32>) -> Self {
        match setting {
            None => Self::Box,
            Some(_) => Self::Line,
        }
    }
}

/// What a player that runs into a wall does (FTEBI-21.50).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallJump {
    /// It goes along the wall.
    Slides,
    /// It jumps off when it holds the jump button.
    Jumps,
    /// "pinball": it bounces.
    Bounces,
}

impl WallJump {
    /// `movevars.walljump`, `pm_walljump` as a whole number.
    const fn of(setting: i32) -> Self {
        match setting {
            0 => Self::Slides,
            2 => Self::Bounces,
            _ => Self::Jumps,
        }
    }
}

/// `pmtype_t`: how a player moves. QuakeWorld's own has the first three.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// `PM_NORMAL`.
    #[default]
    Normal,
    /// `PM_DEAD`: it gains no speed of its own, `pmove.dead` (QW-10.7).
    Dead,
    /// `PM_OLD_SPECTATOR`: through walls, and not at all while it slows down (QW-10.12).
    OldSpectator,
    /// `PM_SPECTATOR`: through walls.
    Spectator,
    /// `PM_FLY`: through the air, and not through walls.
    Fly,
    /// `PM_NONE`.
    Still,
    /// `PM_WALLWALK`: what it walks on is down.
    WallWalk,
    /// `PM_6DOF`: it flies, and turns every way.
    SixDegrees,
}

impl Kind {
    /// How QuakeWorld moves a client of this `role` with this `health`.
    #[must_use]
    pub fn quake_worlds(role: Role, health: f32) -> Self {
        match role {
            Role::Spectator => Self::OldSpectator,
            Role::Player if health <= 0.0 => Self::Dead,
            Role::Player => Self::Normal,
        }
    }

    pub(super) const fn flies(self) -> bool {
        match self {
            Self::Fly | Self::SixDegrees => true,
            Self::Normal
            | Self::Dead
            | Self::OldSpectator
            | Self::Spectator
            | Self::Still
            | Self::WallWalk => false,
        }
    }
}
