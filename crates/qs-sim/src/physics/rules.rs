// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules in which the engines move things differently (`docs/spec/engine/physics-rules.md`,
//! PRULE-1). [`PhysicsRules`] has the variant of each that one engine takes, and the physics
//! frame reads it where the engines differ.

use qc_progs::{Game, GameProfile};

/// The variant of each rule that an engine takes. Implements PRULE-1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PhysicsRules {
    /// What `sv_maxvelocity` holds.
    pub(crate) speed_limit: SpeedLimit,
    /// How often an entity thinks in a frame.
    pub(crate) thinks: Thinks,
    /// Whose gravity pulls an entity.
    pub(crate) gravity: Gravity,
    /// What a tossed entity on the ground does when it moves up.
    pub(crate) rising: Rising,
    /// What a frame runs, and when.
    pub(crate) order: FrameOrder,
    /// How a pusher moves what is in its way.
    pub(crate) push: Push,
    /// What a pusher moved by its own think does.
    pub(crate) pusher_think: PusherThink,
    /// What an `avelocity` does to a pusher.
    pub(crate) pusher_turn: PusherTurn,
    /// How a player that flies or swims moves in the frame.
    pub(crate) flight: Flight,
    /// Which movetypes the server knows, and the cases of the moves they make.
    pub(crate) movetypes: MoveTypes,
    /// Whether an entity's `movechain` moves with it.
    pub(crate) chain: Chain,
    /// The sounds of a splash and a landing.
    pub(crate) sounds: MoverSounds,
    /// What a slide does with no velocity.
    pub(crate) still_slide: StillSlide,
}

/// What `sv_maxvelocity` holds (PRULE-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpeedLimit {
    /// Each part of the velocity.
    EachPart,
    /// The velocity's length.
    Length,
}

/// How often an entity thinks in a frame (PRULE-1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Thinks {
    /// Once.
    Once,
    /// Again while its next think falls in the frame.
    UntilFrameEnds,
}

/// Whose gravity pulls an entity (PRULE-1.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gravity {
    /// `sv_gravity`, scaled by the entity's `gravity`.
    Scaled,
    /// The level's `movevars.gravity`, with no scale.
    Level,
}

/// What a tossed entity on the ground does when it moves up (PRULE-1.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rising {
    /// It stays.
    Stays,
    /// It leaves the ground.
    Leaves,
}

/// What a frame runs, and when (PRULE-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameOrder {
    /// Every edict in turn in each host frame, the clients among them.
    EveryEdict,
    /// Every edict but the clients on a clock of the server's own. The clients' packets move them.
    ClientsByPacket,
}

/// How a pusher moves what is in its way (PRULE-1.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Push {
    /// By a trace, once the pusher's `ltime` has moved on.
    ByTrace,
    /// By adding to its origin. The pusher's `ltime` moves on after a push that nothing blocked.
    ByOrigin,
}

/// What a pusher moved by its own think does (PRULE-1.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PusherThink {
    /// It moves alone.
    Alone,
    /// It pushes the others along that move.
    Pushes,
}

/// What an `avelocity` does to a pusher (PRULE-1.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PusherTurn {
    /// Nothing.
    Ignored,
    /// The pusher turns, and carries what rides it.
    Turns,
}

/// How a player that flies or swims moves in the frame (PRULE-1.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flight {
    /// A flying player slides. A swimming one stops the server.
    Slides,
    /// Both slide, then hover (`SV_FlyExtras`).
    Hovers,
}

/// Which movetypes the server knows, and the cases of the moves they make (PRULE-1.10,
/// PRULE-1.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoveTypes {
    /// id's.
    Id,
    /// id's, `MOVETYPE_BOUNCEMISSILE`, `MOVETYPE_PUSHPULL` and `MOVETYPE_SWIM`, with
    /// `SOLID_PHASE`.
    Hexen2,
}

/// Whether an entity's `movechain` moves with it (PRULE-1.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chain {
    /// There are no chains.
    None,
    /// The chain moves.
    Moves,
}

/// The sounds of a splash and a landing (PRULE-1.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoverSounds {
    /// Quake's.
    Quake,
    /// Hexen II's, whose monsters land without one.
    Hexen2,
}

/// What a slide does with no velocity (PRULE-1.19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StillSlide {
    /// It ends before it traces.
    Ends,
    /// It traces from where the entity stands.
    Traces,
}

impl PhysicsRules {
    /// WinQuake's.
    const QUAKE: Self = Self {
        speed_limit: SpeedLimit::EachPart,
        thinks: Thinks::Once,
        gravity: Gravity::Scaled,
        rising: Rising::Stays,
        order: FrameOrder::EveryEdict,
        push: Push::ByTrace,
        pusher_think: PusherThink::Alone,
        pusher_turn: PusherTurn::Ignored,
        flight: Flight::Slides,
        movetypes: MoveTypes::Id,
        chain: Chain::None,
        sounds: MoverSounds::Quake,
        still_slide: StillSlide::Ends,
    };

    /// id's QuakeWorld server's.
    const QUAKEWORLD: Self = Self {
        thinks: Thinks::UntilFrameEnds,
        gravity: Gravity::Level,
        rising: Rising::Leaves,
        order: FrameOrder::ClientsByPacket,
        push: Push::ByOrigin,
        pusher_think: PusherThink::Pushes,
        still_slide: StillSlide::Traces,
        ..Self::QUAKE
    };

    /// uHexen2's.
    const HEXEN2: Self = Self {
        speed_limit: SpeedLimit::Length,
        pusher_turn: PusherTurn::Turns,
        flight: Flight::Hovers,
        movetypes: MoveTypes::Hexen2,
        chain: Chain::Moves,
        sounds: MoverSounds::Hexen2,
        ..Self::QUAKE
    };
}

impl From<GameProfile> for PhysicsRules {
    /// The rules of the profile's game, for each of its engines. FTEQW's own (PRULE-2) are
    /// Phase 10's.
    fn from(profile: GameProfile) -> Self {
        match profile.game() {
            Game::Quake => Self::QUAKE,
            Game::QuakeWorld => Self::QUAKEWORLD,
            Game::Hexen2 => Self::HEXEN2,
        }
    }
}
