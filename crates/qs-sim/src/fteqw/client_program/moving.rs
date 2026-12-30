// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_cs_SetOrigin, PF_cs_SetSize, cs_settracevars, PF_cs_traceline, PF_cs_tracebox, CS_Trace_Toss, PF_cs_tracetoss, PF_cs_pointcontents, PF_cs_pointcontentsmask, PF_cs_droptofloor, PF_cs_walkmove, PF_cs_movetogoal, PF_cs_runplayerphysics
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_main.c, CL_CheckServerInfo

//! How a client's program moves its own entities, and what its moves meet (CSM-12).

use qc_builtins::fte::Function;
use qc_builtins::info::InfoTable;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Bounds, Vec3};

use super::frame::MoveRules;
use crate::POINT;
use crate::builtins::{PARM3, PARM4, PARM5};
use crate::fteqw::command::{PMF_JUMP_HELD, Pace};
use crate::fteqw::map::MapCall;
use crate::fteqw::physics::{LevelMoves, STEP_HEIGHT, Toss};
use crate::fteqw::player::PMF_LADDER;
use crate::fteqw::pmove::{Kind, PlayerMove};
use crate::fteqw::trace::Impact;
use crate::fteqw::world::MoveFlags;
use crate::physics::MoveType;
use crate::player::{UserCmd, move_angle};
use crate::server::{FL_ONGROUND, ServerCall};
use crate::spawn::c_atof;

/// How far `droptofloor` looks.
const DROP: f32 = 512.0;
/// Milliseconds in a second.
const MS: f32 = 1000.0;
/// The most that one step of a player's move lasts, in milliseconds.
const LONGEST_STEP: f32 = 50.0;
/// How much of its look up or down a player's model shows.
const MODEL_PITCH: f32 = 1.0 / 3.0;

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that moves things; `None` when it is another's.
    pub(super) fn client_moving(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CsSetOrigin => self.put_at(),
            Function::CsSetSize => self.give_size(),
            Function::CsTraceline => self.client_trace([0, 1], None, [2, PARM3]),
            Function::CsTracebox => self.client_trace([0, PARM3], Some([1, 2]), [PARM4, PARM5]),
            Function::CsTracetoss => self.client_toss(),
            // What the server's does, in the world that the program has.
            Function::CsPointcontents => return self.place(Function::Pointcontents),
            Function::CsPointcontentsmask => return self.place(Function::Pointcontentsmask),
            Function::CsDroptofloor => self.drop_to_floor(),
            Function::CsWalkmove => {
                self.world().take_rules();
                return self.place(Function::Walkmove);
            }
            Function::CsMovetogoal => {
                self.world().take_rules();
                return self.place(Function::SvMovetogoal);
            }
            Function::CsRunplayerphysics => self.run_standard_physics(),
            _ => return None,
        })
    }

    /// `PF_cs_SetOrigin`.
    fn put_at(&mut self) -> Result<(), RunError> {
        let (n, place) = (self.entity(0)?, self.point(1)?);
        if self.call().is_read_only(EdictNumber::new(n)) {
            self.call().warn(&format!("setorigin on entity {n}\n"));
            return Ok(());
        }
        let mut world = self.world();
        world.set_vector(n, "origin", place);
        world.link(n)
    }

    /// `PF_cs_SetSize`.
    fn give_size(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let size = Bounds::new(self.point(1)?, self.point(2)?);
        let entity = EdictNumber::new(n);
        if self.call().is_free(entity) {
            self.call().warn("setsize edict was free\n");
            return Ok(());
        }
        if self.call().is_read_only(entity) {
            self.call().warn(&format!("setsize on entity {n}\n"));
            return Ok(());
        }
        let mut world = self.world();
        world.set_size(n, size);
        world.link(n)
    }

    /// `PF_cs_traceline` and `PF_cs_tracebox`: a move from and to the parameters of `ends`, of the
    /// box of `corners`, with the parameters of what it passes and whose it is last.
    fn client_trace(
        &mut self,
        [start, end]: [u16; 2],
        corners: Option<[u16; 2]>,
        [flags, whose]: [u16; 2],
    ) -> Result<(), RunError> {
        let (mins, maxs) = match corners {
            Some([mins, maxs]) => (self.point(mins)?, self.point(maxs)?),
            None => (POINT, POINT),
        };
        let line = (self.point(start)?, mins, maxs, self.point(end)?);
        let (flags, n) = (self.number_of(flags)?, self.entity(whose)?);
        let flags = MoveFlags::from_float(flags).with(MoveFlags::IGNORE_HULL);
        let mut world = self.world();
        let impact = world.world_move(line, flags, n)?;
        world.show_impact(&impact)
    }

    /// `PF_cs_tracetoss`.
    fn client_toss(&mut self) -> Result<(), RunError> {
        let (n, ignored) = (self.entity(0)?, self.entity(1)?);
        let mut world = self.world();
        if n == 0 {
            world.con_dprintf(b"tracetoss: can not use world entity\n")?;
        }
        let toss = Toss {
            gravity: 1.0,
            most: f32::INFINITY,
            origin: world.vector(n, "origin"),
            velocity: world.vector(n, "velocity"),
        };
        let impact = world.toss(n, ignored, toss)?;
        world.show_impact(&impact)
    }

    /// `PF_cs_droptofloor`.
    fn drop_to_floor(&mut self) -> Result<(), RunError> {
        let n = self.program_self();
        let mut world = self.world();
        let (start, size) = (world.vector(n, "origin"), world.size_of(n));
        let end = start.with_z(start.z() - DROP);
        let line = (start, size.mins(), size.maxs(), end);
        let trace = world.world_move(line, MoveFlags::NORMAL, n)?.trace;
        #[expect(clippy::float_cmp, reason = "spec CSM-12.5: FTE tests fraction == 1")]
        let is_open = trace.fraction == 1.0;
        let stands = !is_open && !trace.allsolid;
        if stands {
            world.set_vector(n, "origin", trace.endpos);
            world.link(n)?;
            world.stand_on(n, trace.ent.unwrap_or(0));
        }
        self.answer(stands.into())
    }

    /// `PF_cs_runplayerphysics` (CSM-12.6).
    fn run_standard_physics(&mut self) -> Result<(), RunError> {
        if self.call().argc() < 1 {
            self.world().deprecate("runplayerphysics with no ent");
            return Ok(());
        }
        let n = self.entity(0)?;
        if self.call().is_read_only(EdictNumber::new(n)) {
            self.world()
                .deprecate("runplayerphysics called on read-only entity");
            return Ok(());
        }
        self.world().move_as_player(n)
    }
}

impl ServerCall<'_, '_, '_> {
    /// `cs_settracevars` (CSM-12.3).
    fn show_impact(&mut self, impact: &Impact) -> Result<(), RunError> {
        self.set_impact_globals(impact)?;
        let fraction = Slot::from_f32(impact.trace.fraction);
        self.set_named_global("trace_fraction", [fraction]);
        let sent = impact.sent.unwrap_or(EdictNumber::WORLD).index();
        self.show_number("trace_networkentity", i32::try_from(sent).unwrap_or(0));
        Ok(())
    }

    /// A rule of the server's for how players move, `None` when it does not tell the clients one.
    fn told_rule(&self, name: &str) -> Option<f32> {
        let text = self.info_text(InfoTable::Server, name.as_bytes());
        (!text.is_empty()).then(|| c_atof(&text))
    }

    /// `movevars`, as the server has told the client of them.
    fn take_rules(&mut self) -> MoveRules {
        let step_height = self.told_rule("pm_stepheight").unwrap_or(STEP_HEIGHT);
        let rules = self.side().frame.rules;
        self.server.fteqw.level = Some(LevelMoves {
            stop_speed: rules.stop_speed,
            spectator_speed: rules.spectator_speed,
            accelerate: rules.accelerate,
            water_accelerate: rules.water_accelerate,
            friction: rules.friction,
            water_friction: rules.water_friction,
            step_height,
        });
        self.server.fteqw.coordinates = rules.coordinates;
        rules
    }

    /// Moves entity `n` as a player, by the command that the `input_` globals have, and touches
    /// nothing but the triggers where it ends.
    fn move_as_player(&mut self, n: usize) -> Result<(), RunError> {
        let rules = self.take_rules();
        let number = |call: &Self, name| call.named_global(name).map_or(0.0, Slot::as_f32);
        let vector = |call: &Self, name| call.named_global_vector(name).unwrap_or(Vec3::ZERO);
        let angles = vector(self, "input_angles").get();
        let [forward, side, up] = vector(self, "input_movevalues").get();
        let [buttons, ..] = float_to_int(number(self, "input_buttons")).to_le_bytes();
        let whole = |part: f32| int_to_float(float_to_int(part));
        let cmd = UserCmd {
            angles: angles.map(|angle| move_angle(Game::QuakeWorld, angle)),
            forward: whole(forward),
            side: whole(side),
            up: whole(up),
            buttons,
            ..UserCmd::default()
        };
        let sent_as = float_to_int(self.extra(n, "entnum"));
        let first = self.side().frame.seats.first().map(|seat| seat.pace);
        let own = self.side().player().filter(|seat| {
            usize::try_from(sent_as).is_ok_and(|n| Some(n) == seat.player.checked_add(1))
        });
        let mut pace = match own {
            Some(seat) => seat.pace,
            None => super::frame::Pace {
                gravity: 1.0,
                ..first.unwrap_or_default()
            },
        };
        let gravity = self.extra(n, "gravity");
        if gravity != 0.0 {
            pace.gravity = gravity;
        }
        let pace = Pace {
            top_speed: pace.top_speed,
            pull: rules.gravity * pace.gravity,
        };
        let vars = self.move_vars(pace, |name| self.told_rule(name));
        let mut state = PlayerMove {
            kind: match self.movetype(n) {
                MoveType::Noclip => Kind::Spectator,
                MoveType::Fly | MoveType::FlyWorldOnly => Kind::Fly,
                _ => Kind::Normal,
            },
            size: self.size_of(n),
            origin: self.vector(n, "origin"),
            velocity: self.vector(n, "velocity"),
            angles,
            down: self.extra_vector(n, "gravitydir"),
            on_ground: self.flags(n) & FL_ONGROUND != 0,
            jump_held: float_to_int(self.extra(n, "pmove_flags")) & PMF_JUMP_HELD != 0,
            ..PlayerMove::new(cmd, 0.0, vars)
        };
        let bodies = self.bodies_sent(n, sent_as)?;
        let mut left = number(self, "input_timelength") * MS;
        while left > 0.0 {
            state.msec = left.min(LONGEST_STEP);
            left -= state.msec;
            self.play_move(&bodies, &mut state)?;
        }
        let [pitch, yaw, roll] = state.angles;
        let pitch = pitch * (self.setting_named("r_meshpitch", -1.0) * MODEL_PITCH);
        self.set_angles(n, "angles", [pitch, yaw, roll]);
        self.set_vector(n, "origin", state.origin);
        self.set_vector(n, "velocity", state.velocity);
        let flags = self.flags(n);
        self.set_flags(
            n,
            if state.on_ground {
                flags | FL_ONGROUND
            } else {
                flags & !FL_ONGROUND
            },
        );
        let held = if state.jump_held { PMF_JUMP_HELD } else { 0 };
        let ladder = if state.on_ladder { PMF_LADDER } else { 0 };
        self.set_extra(n, "pmove_flags", int_to_float(held | ladder));
        self.link_and_touch(n)
    }
}
