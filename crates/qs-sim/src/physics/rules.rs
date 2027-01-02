// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules in which the engines move things differently (`docs/spec/engine/physics-rules.md`,
//! PRULE-1 and PRULE-2). [`PhysicsRules`] has the variant of each that one engine takes, and the physics
//! frame reads it where the engines differ.

use qc_progs::{Game, GameProfile};
use qc_vm::convert::double_to_float;
use qs_units::{DVec3, Vec3};

use crate::pmove::MoveRules;

/// The variant of each rule that an engine takes. Implements PRULE-1 and PRULE-2.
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
    /// When an entity runs in a frame.
    pub(crate) run: EntityRun,
    /// Whether the entity `newmis` names runs at once.
    pub(crate) new_missile: NewMissile,
    /// When `force_retouch` has each entity touch the triggers it is in.
    pub(crate) retouch: Retouch,
    /// How a thrown entity stops and bounces.
    pub(crate) toss: Toss,
    /// How a slide meets planes.
    pub(crate) slide: Slide,
    /// How a walking monster that stands or falls is moved.
    pub(crate) step: Step,
    /// Whether an entity goes through a portal.
    pub(crate) portals: Portals,
    /// What the engine tells the program as it calls it.
    pub(crate) calls: Calls,
    /// What a place moved on for a time is worked out in.
    pub(crate) precision: Precision,
    /// How a monster takes a step.
    pub(crate) monsters: Monsters,
    /// How a player that the frames move walks and swims.
    pub(crate) walk: Walk,
    /// Whose `SV_RunCmd` a command that moves a player is run by.
    pub(crate) commands: MoveRules,
}

/// What `sv_maxvelocity` holds (PRULE-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpeedLimit {
    /// Each part of the velocity.
    EachPart,
    /// The velocity's length.
    Length,
    /// FTEQW's: each part where the frames move the players, the length where commands do
    /// (PRULE-2.2).
    AsPlayers,
}

/// How often an entity thinks in a frame (PRULE-1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Thinks {
    /// Once.
    Once,
    /// Again while its next think falls in the frame.
    UntilFrameEnds,
    /// FTEQW's: the same, until a think sets one that is no later than itself (PRULE-2.3).
    UntilNotLater,
}

/// Whose gravity pulls an entity (PRULE-1.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gravity {
    /// `sv_gravity`, scaled by the entity's `gravity`.
    Scaled,
    /// The level's `movevars.gravity`, with no scale.
    Level,
    /// FTEQW's: as the first, along the entity's `gravitydir` or the program's (PRULE-2.4).
    Directed,
}

/// What a tossed entity on the ground does when it moves up (PRULE-1.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rising {
    /// It stays.
    Stays,
    /// It leaves the ground.
    Leaves,
    /// FTEQW's: it leaves the ground at 1/32 a second or more, and a stepping one does too
    /// (PRULE-2.5).
    LeavesFaster,
}

/// What a frame runs, and when (PRULE-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameOrder {
    /// Every edict in turn in each host frame, the clients among them.
    EveryEdict,
    /// Every edict but the clients on a clock of the server's own. The clients' packets move them.
    ClientsByPacket,
    /// FTEQW's for a program for QuakeWorld: as many frames as bring the edicts up to the server's
    /// clock (FTEBI-21.59).
    UpToClock,
}

/// How a pusher moves what is in its way (PRULE-1.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Push {
    /// By a trace, once the pusher's `ltime` has moved on.
    ByTrace,
    /// By adding to its origin. The pusher's `ltime` moves on after a push that nothing blocked.
    ByOrigin,
    /// FTEQW's: as the second, and what stays stuck is nudged on (PRULE-2.8, PRULE-2.10).
    Nudging,
}

/// What a pusher moved by its own think does (PRULE-1.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PusherThink {
    /// It moves alone.
    Alone,
    /// It pushes the others along that move.
    Pushes,
    /// FTEQW's: it pushes them along the move and the turn (PRULE-2.9).
    PushesAndTurns,
}

/// What an `avelocity` does to a pusher (PRULE-1.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PusherTurn {
    /// Nothing.
    Ignored,
    /// Hexen II's: the pusher turns, and carries what rides it.
    Turns,
    /// FTEQW's: so it does, and what it carries turns on every angle too (PRULE-2.10).
    TurnsRiders,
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
    /// FTEQW's: Hexen II's and its own, in every game. An unknown one does nothing (PRULE-2.16,
    /// PRULE-2.17).
    Fteqw,
}

/// Whether an entity's `movechain` moves with it (PRULE-1.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chain {
    /// There are no chains.
    None,
    /// Hexen II's: ten entities at most move, and none is linked.
    Moves,
    /// FTEQW's: sixteen at most move, and each is linked (PRULE-2.18).
    MovesAndLinks,
}

/// The sounds of a splash and a landing (PRULE-1.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoverSounds {
    /// Quake's.
    Quake,
    /// Hexen II's, whose monsters land without one.
    Hexen2,
    /// FTEQW's: the ones that its settings name. Hexen II's monsters land without one
    /// (PRULE-2.12).
    Settings,
}

/// What a slide does with no velocity (PRULE-1.19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StillSlide {
    /// It ends before it traces.
    Ends,
    /// It traces from where the entity stands.
    Traces,
}

/// When an entity runs in a frame (PRULE-1.5, PRULE-2.15, PRULE-2.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntityRun {
    /// In its turn.
    InTurn,
    /// QuakeWorld's: once for each value of the clock.
    OncePerClock,
    /// FTEQW's: once a frame, with its `customphysics` in place of its `movetype`.
    OncePerFrame,
}

/// Whether the entity `newmis` names runs at once, for a twentieth of a second (PRULE-1.5,
/// PRULE-2.15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NewMissile {
    /// There is no `newmis`.
    None,
    /// QuakeWorld's: the entities after it run for a twentieth of a second too.
    KeepsTime,
    /// FTEQW's, for a program that has `newmis`: the frame's time is then the program's
    /// `frametime` again.
    RestoresTime,
}

/// When `force_retouch` has each entity touch the triggers it is in (PRULE-2.15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Retouch {
    /// As each entity's turn comes, while it is not 0.
    WhileSet,
    /// FTEQW's: in the whole frame, when it is 1 or more as the entities begin.
    FromStart,
}

/// How a thrown entity stops and bounces (PRULE-2.2, PRULE-2.6, PRULE-2.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Toss {
    /// As Quake's.
    Id,
    /// FTEQW's: by its own `bouncefactor` and `bouncestop`. One that does not move traces nothing.
    Fteqw,
}

/// How a slide meets planes (PRULE-2.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slide {
    /// As Quake's.
    Id,
    /// FTEQW's: a plane like the first is passed over, and a crease has a length of 1.
    Fteqw,
}

/// How a walking monster that stands or falls is moved (PRULE-2.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// As Quake's.
    Id,
    /// FTEQW's: a swimmer falls out of water, and only one that moved is checked for water.
    Fteqw,
}

/// Whether an entity goes through a portal (PRULE-2.19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Portals {
    /// There are none.
    None,
    /// It comes out on the other side.
    Pass,
}

/// What the engine tells the program as it calls it (PRULE-2.15, PRULE-2.28).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Calls {
    /// As Quake's.
    Id,
    /// FTEQW's: a touch is told of the trace, a missing think is no error, and `EndFrame` runs.
    Fteqw,
}

/// What a place moved on for a time is worked out in (PRULE-2.29).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Precision {
    /// `float`, as a C function that takes one does.
    Single,
    /// FTEQW's `double`, as a C macro does.
    Double,
}

/// How a monster takes a step (PRULE-2.30).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Monsters {
    /// Quake's.
    Quake,
    /// Hexen II's.
    Hexen2,
    /// FTEQW's: along its own gravity, by the height of a step that a setting gives.
    Fteqw,
}

/// How a player that the frames move walks and swims (PRULE-2.13, PRULE-2.14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Walk {
    /// As Quake's.
    Id,
    /// FTEQW's: along its own gravity, by the height of a step that a setting gives, on ladders,
    /// and at the top speed that the player's own fields say.
    Fteqw,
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
        run: EntityRun::InTurn,
        new_missile: NewMissile::None,
        retouch: Retouch::WhileSet,
        toss: Toss::Id,
        slide: Slide::Id,
        step: Step::Id,
        portals: Portals::None,
        calls: Calls::Id,
        precision: Precision::Single,
        monsters: Monsters::Quake,
        walk: Walk::Id,
        commands: MoveRules::QuakeWorld,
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
        run: EntityRun::OncePerClock,
        new_missile: NewMissile::KeepsTime,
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
        monsters: Monsters::Hexen2,
        ..Self::QUAKE
    };

    /// These, with FTEQW's own in place of the ones in which it differs from every game's.
    const fn on_fteqw(self) -> Self {
        Self {
            order: match self.order {
                FrameOrder::EveryEdict => FrameOrder::EveryEdict,
                FrameOrder::ClientsByPacket | FrameOrder::UpToClock => FrameOrder::UpToClock,
            },
            speed_limit: SpeedLimit::AsPlayers,
            thinks: Thinks::UntilNotLater,
            gravity: Gravity::Directed,
            rising: Rising::LeavesFaster,
            push: Push::Nudging,
            pusher_think: PusherThink::PushesAndTurns,
            pusher_turn: PusherTurn::TurnsRiders,
            movetypes: MoveTypes::Fteqw,
            chain: Chain::MovesAndLinks,
            sounds: MoverSounds::Settings,
            still_slide: StillSlide::Traces,
            run: EntityRun::OncePerFrame,
            new_missile: NewMissile::RestoresTime,
            retouch: Retouch::FromStart,
            toss: Toss::Fteqw,
            slide: Slide::Fteqw,
            step: Step::Fteqw,
            portals: Portals::Pass,
            calls: Calls::Fteqw,
            precision: Precision::Double,
            monsters: Monsters::Fteqw,
            walk: Walk::Fteqw,
            commands: MoveRules::Fteqw,
            ..self
        }
    }

    /// How far `velocity` goes in `time` seconds.
    pub(crate) fn way(self, time: f64, velocity: Vec3) -> Vec3 {
        match self.precision {
            Precision::Single => velocity * double_to_float(time),
            Precision::Double => (DVec3::from(velocity) * time).to_f32(),
        }
    }

    /// `from` moved on by `velocity` for `time` seconds.
    pub(crate) fn moved_on(self, from: Vec3, time: f64, velocity: Vec3) -> Vec3 {
        match self.precision {
            Precision::Single => from.scaled_add(double_to_float(time), velocity),
            Precision::Double => DVec3::from(from)
                .scaled_add(time, DVec3::from(velocity))
                .to_f32(),
        }
    }
}

impl From<GameProfile> for PhysicsRules {
    /// The rules of the profile's game, with FTEQW's own where it is the engine (PRULE-2).
    fn from(profile: GameProfile) -> Self {
        let rules = match profile.game() {
            Game::Quake => Self::QUAKE,
            Game::QuakeWorld => Self::QUAKEWORLD,
            Game::Hexen2 => Self::HEXEN2,
        };
        if profile.runs_fte_vm() {
            rules.on_fteqw()
        } else {
            rules
        }
    }
}

#[cfg(test)]
mod tests {
    use qs_units::Vec3;

    use super::PhysicsRules;

    // spec PHYS-2.3: the angles move by avelocity times the frame time, VectorMA
    #[test]
    fn angles_turn_by_their_velocity() {
        assert_eq!(
            PhysicsRules::QUAKE
                .moved_on(Vec3::new(10.0, 90.0, 0.0), 0.5, Vec3::new(4.0, -20.0, 2.0))
                .get(),
            [12.0, 80.0, 1.0]
        );
    }

    // spec PRULE-2.29: FTEQW works a place out in double, and rounds it once
    #[test]
    fn a_place_moved_on_is_rounded_once() {
        let moved = |rules: PhysicsRules| {
            let from = Vec3::splat(4096.3);
            rules.moved_on(from, 0.013, Vec3::splat(317.7)).x()
        };
        let exact = f64::from(4096.3_f32) + 0.013 * f64::from(317.7_f32);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test code: C's own rounding"
        )]
        let rounded = exact as f32;
        assert_eq!(
            moved(PhysicsRules::QUAKE.on_fteqw()).to_bits(),
            rounded.to_bits()
        );
    }
}
