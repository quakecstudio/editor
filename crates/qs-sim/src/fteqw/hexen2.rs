// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_h2AdvanceFrame, PF_h2RewindFrame, PF_h2advanceweaponframe, PF_h2setclass, PF_h2v_factor, PF_h2v_factorrange, PF_h2plaque_draw, PF_h2concatv, PF_h2matchAngleToSlope, PF_h2updateinfoplaque, PF_h2starteffect, PF_h2endeffect, PF_h2getstring
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/translate.c, T_LoadString, T_GetString

//! Hexen II's builtins (FTEBI-40): a program of Hexen II's has its own engine's, and a program of
//! another game has what FTEQW does for them there.

use qc_builtins::fte::Function;
use qc_builtins::hexen2_frames::{FrameCycle, WeaponCycle};
use qc_builtins::hexen2_math::{Axes, SlopeMatch, concatv};
use qc_builtins::info::InfoTable;
use qc_progs::Game;
use qc_vm::convert::{float_to_int, float_to_uint};
use qc_vm::{Context, RunError};
use qs_units::Vec3;

use super::map::MapCall;
use crate::builtins::{PARM3, PARM4};
use crate::server::Server;

/// The place of a message that is for `msg_entity` alone.
const MSG_ONE: i32 = 1;
/// `svc_centerprint`.
const SVC_CENTERPRINT: u8 = 26;
/// The file with the lines that `getstring` gives.
const LINES: &[u8] = b"strings.txt";
/// `T_GetString` of a line that the file does not have.
const NO_LINE: &[u8] = b"BAD STRING";
/// What FTEQW puts before a text to have it drawn as a plaque.
const PLAQUE: &[u8] = b"/P";

/// The effects of `starteffect` that are not like the others, `ce_*`.
const RAIN: i32 = 1;
const FOUNTAIN: i32 = 2;
const WHITE_SMOKE: i32 = 4;
const GREEN_SMOKE: i32 = 20;
const GREY_SMOKE: i32 = 21;
const TELEPORTER_BODY: i32 = 39;
const SNOW: i32 = 43;
const CHUNK: i32 = 55;
/// The last effect that a program may ask for.
const LAST_EFFECT: i32 = 62;
/// `ce_teleporterbody_1`.
const OTHER_BODY: i32 = 63;
/// The colour of the only fountain that FTEQW draws.
const FOUNTAIN_COLOR: f32 = 407.0;
/// How long a picture of the smoke lasts, in hundredths of a second, and the effect that lasts so.
const SMOKE: [(i32, i32, i32); 11] = [
    (WHITE_SMOKE, 5, 64),
    (WHITE_SMOKE, 10, 65),
    (WHITE_SMOKE, 15, 66),
    (WHITE_SMOKE, 20, 67),
    (WHITE_SMOKE, 50, 68),
    (GREEN_SMOKE, 5, 69),
    (GREEN_SMOKE, 10, 70),
    (GREEN_SMOKE, 15, 71),
    (GREEN_SMOKE, 20, 72),
    (GREY_SMOKE, 15, 73),
    (GREY_SMOKE, 100, 74),
];
const HUNDREDTHS: f32 = 100.0;

/// Hexen II's number of each function that its own engine answers for its programs.
const HEXEN2S_OWN: [(Function, u32); 26] = [
    (Function::Lightstylestatic, 5),
    (Function::Sound, 8),
    (Function::Particle2, 42),
    (Function::Particle, 48),
    (Function::H2AdvanceFrame, 63),
    (Function::H2RewindFrame, 65),
    (Function::H2setclass, 66),
    (Function::Lightstylevalue, 71),
    (Function::Ambientsound, 74),
    (Function::H2plaqueDraw, 79),
    (Function::H2rainGo, 80),
    (Function::H2particleexplosion, 81),
    (Function::H2advanceweaponframe, 83),
    (Function::Particle3, 85),
    (Function::Particle4, 86),
    (Function::H2setPuzzleModel, 87),
    (Function::H2starteffect, 88),
    (Function::H2endeffect, 89),
    (Function::H2precachePuzzleModel, 90),
    (Function::H2concatv, 91),
    (Function::H2getstring, 92),
    (Function::H2spawnTemp, 93),
    (Function::H2vFactor, 94),
    (Function::H2vFactorrange, 95),
    (Function::H2matchAngleToSlope, 99),
    (Function::H2updateinfoplaque, 100),
];
const HEXEN2S_LATER: [(Function, u32); 3] = [
    (Function::H2whiteflash, 104),
    (Function::H2updatesoundpos, 105),
    (Function::StopSound, 106),
];

/// The lines of `strings.txt`, each with its `^` and `@` as new lines.
fn lines_of(file: &[u8]) -> Vec<Vec<u8>> {
    let text = file.split(|byte| *byte == 0).next().unwrap_or_default();
    let mut lines: Vec<&[u8]> = text.split(|byte| *byte == b'\n').collect();
    // What follows the last new line is no line.
    lines.pop();
    let line = |line: &[u8]| {
        let line = line.split(|byte| *byte == b'\r').next().unwrap_or_default();
        let shown = |byte: &u8| match *byte {
            b'^' | b'@' => b'\n',
            other => other,
        };
        line.iter().map(shown).collect()
    };
    lines.into_iter().map(line).collect()
}

/// `PF_h2AdvanceFrame`: the frame after `frame` from `start` to `end`, and where it is in them. A
/// range may go down, which Hexen II's own does not (FTEBI-40.2).
#[expect(
    clippy::float_cmp,
    reason = "spec FTEBI-40.2: PF_h2AdvanceFrame compares the frames exactly"
)]
fn advance(frame: f32, start: f32, end: f32) -> (f32, f32) {
    let (least, most) = (start.min(end), start.max(end));
    if start != end && (frame < least || frame > most) {
        return (start, FrameCycle::Stepped.value());
    }
    if frame == end {
        return (start, FrameCycle::Wrapped.value());
    }
    if start == end {
        return (end, FrameCycle::Wrapped.value());
    }
    let next = if end > start {
        frame + 1.0
    } else {
        frame - 1.0
    };
    let cycle = if next == end {
        FrameCycle::Ended
    } else {
        FrameCycle::Stepped
    };
    (next, cycle.value())
}

impl Server {
    /// Answers `function` as Hexen II's own engine does, for one of its programs (FTEBI-40.1).
    pub(super) fn hexen2s_own(
        &mut self,
        function: Function,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), RunError>> {
        match context.machine_view().edicts().layout().game() {
            Game::Hexen2 => {}
            Game::Quake | Game::QuakeWorld => return None,
        }
        let mut own = HEXEN2S_OWN.iter().chain(&HEXEN2S_LATER);
        let (_, number) = own.find(|(known, _)| *known == function)?;
        Some(self.id_call(*number, context))
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one of Hexen II's.
    pub(super) fn hexen2_answer(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::H2AdvanceFrame => self.step_frame("frame", advance),
            Function::H2RewindFrame => self.step_frame("frame", |frame, start, end| {
                let (frame, cycle) = FrameCycle::rewind(frame, start, end);
                (frame, cycle.value())
            }),
            Function::H2advanceweaponframe => {
                self.step_frame("weaponframe", |frame, start, end| {
                    let (frame, cycle) = WeaponCycle::advance(frame, start, end);
                    (frame, cycle.value())
                })
            }
            Function::H2setclass => self.setclass(),
            Function::H2vFactor => self.v_factor(),
            Function::H2vFactorrange => self.v_factorrange(),
            Function::H2plaqueDraw => self.plaque_draw(),
            Function::H2concatv => self.concatv(),
            Function::H2matchAngleToSlope => self.match_angle_to_slope(),
            Function::H2updateinfoplaque => self.update_objectives(),
            Function::H2starteffect => self.starteffect(),
            Function::H2endeffect => self.endeffect(),
            Function::H2getstring => self.line_of(0).and_then(|line| self.give_text(line)),
            _ => return None,
        })
    }

    /// `PF_h2updateinfoplaque` (FTEBI-40.7).
    fn update_objectives(&mut self) -> Result<(), RunError> {
        let number = float_to_uint(self.number_of(0)?);
        let how = float_to_int(self.number_of(1)?).cast_unsigned();
        let objectives = &mut self.server.builtins.engine_mut().objectives;
        // FTE leaves a number of 64 or more alone, where uHexen2 ends the game.
        let _past_the_last = objectives.update(number, how);
        Ok(())
    }

    /// Moves the frame of `self` by `step` in the range that the call gives.
    fn step_frame(
        &mut self,
        field: &str,
        step: impl FnOnce(f32, f32, f32) -> (f32, f32),
    ) -> Result<(), RunError> {
        let (start, end) = (self.number_of(0)?, self.number_of(1)?);
        let n = self.read(|call| Ok(call.call().self_entity()))?.index();
        let mut world = self.world();
        let (frame, cycle) = step(world.float(n, field), start, end);
        world.set_float(n, field, frame);
        self.read(|call| call.call().return_float(cycle))
    }

    /// `PF_h2setclass` (FTEBI-40.3).
    fn setclass(&mut self) -> Result<(), RunError> {
        let (n, class) = (self.entity(0)?, self.number_of(1)?);
        let mut world = self.world();
        let Some(id) = world.client_of(n) else {
            return world.con_printf(b"tried to change class of a non-client\n");
        };
        world.set_extra(n, "playerclass", class);
        let text = float_to_int(class).to_string();
        let table = InfoTable::User(id.info_slot());
        world.set_quietly(table, b"cl_playerclass", text.as_bytes());
        world.tell_userinfo(id, b"cl_playerclass")
    }

    fn give_vector(&mut self, value: [f32; 3]) -> Result<(), RunError> {
        self.read(|call| call.call().return_vector(value))
    }

    /// The directions that `makevectors` left.
    fn axes(&mut self) -> Axes {
        let world = self.world();
        Axes {
            forward: world.global_vector("v_forward").get(),
            right: world.global_vector("v_right").get(),
            up: world.global_vector("v_up").get(),
        }
    }

    fn v_factor(&mut self) -> Result<(), RunError> {
        let factor = self.point(0)?;
        let along = self.axes().v_factor(factor.get());
        self.give_vector(along)
    }

    fn v_factorrange(&mut self) -> Result<(), RunError> {
        let (least, most) = (self.point(0)?, self.point(1)?);
        let rng = &mut self.server.builtins.engine_mut().rng;
        let draws = [rng.next_rand(), rng.next_rand(), rng.next_rand()];
        let axes = self.axes();
        self.give_vector(axes.v_factorrange(least.get(), most.get(), draws))
    }

    fn concatv(&mut self) -> Result<(), RunError> {
        let (value, range) = (self.point(0)?, self.point(1)?);
        self.give_vector(concatv(value.get(), range.get()))
    }

    fn match_angle_to_slope(&mut self) -> Result<(), RunError> {
        let (slope, n) = (self.point(0)?, self.entity(1)?);
        let mut world = self.world();
        let angles = world.angles(n, "angles");
        let matched = SlopeMatch::of(slope.get(), angles);
        world.set_global_vector("v_right", Vec3::from(matched.v_right));
        world.set_global_vector("v_up", Vec3::from(matched.v_up));
        let [_, yaw, _] = angles;
        world.set_angles(n, "angles", [matched.pitch, yaw, matched.roll]);
        self.give_vector(matched.angles)
    }

    /// The line of `strings.txt` that the last parameter counts from 1 (FTEBI-40.5).
    fn line_of(&mut self, n: u16) -> Result<Vec<u8>, RunError> {
        let line = self.int_of(n)?;
        let file = self.server.builtins.engine().fte.host.system().read(LINES);
        let lines = lines_of(&file.unwrap_or_default());
        let at = usize::try_from(line)
            .ok()
            .and_then(|line| line.checked_sub(1));
        let found = at.and_then(|at| lines.get(at).cloned());
        Ok(found.unwrap_or_else(|| NO_LINE.to_vec()))
    }

    /// `PF_h2plaque_draw` (FTEBI-40.4).
    fn plaque_draw(&mut self) -> Result<(), RunError> {
        let dest = self.int_of(0)?;
        let mut text = Vec::new();
        if self.number_of(1)? != 0.0 {
            let line = self.line_of(1)?;
            if !line.is_empty() {
                text.extend_from_slice(PLAQUE);
                text.extend_from_slice(&line);
            }
        }
        if dest == MSG_ONE {
            let mut world = self.world();
            let n = world.edict_of(world.global("msg_entity").as_i32());
            return world.print_centre(n, text);
        }
        let bytes = [&[SVC_CENTERPRINT], text.as_slice(), &[0]].concat();
        self.write_to(dest, &bytes)
    }

    fn endeffect(&mut self) -> Result<(), RunError> {
        let effect = self.int_of(1)?;
        let line = format!("Stop effect {effect}\n");
        self.world().con_dprintf(line.as_bytes())
    }

    /// `PF_h2starteffect` (FTEBI-40.6): FTEQW has these effects for Hexen II alone.
    fn starteffect(&mut self) -> Result<(), RunError> {
        let asked = self.int_of(0)?;
        self.read(|call| call.call().return_float(0.0))?;
        let effect = match asked {
            RAIN | SNOW => return Ok(()),
            FOUNTAIN => {
                #[expect(
                    clippy::float_cmp_const,
                    reason = "spec FTEBI-40.6: PF_h2starteffect compares the colour exactly"
                )]
                let is_known = self.number_of(PARM4)? == FOUNTAIN_COLOR;
                if is_known {
                    return Ok(());
                }
                let line = b"FTE-H2 FIXME: ce_fountain not supported!\n";
                return self.world().con_printf(line);
            }
            CHUNK => {
                let kind = self.int_of(2)?;
                let line = format!("FTE-H2 FIXME: ce_chunk type={kind} not supported!\n");
                return self.world().con_printf(line.as_bytes());
            }
            TELEPORTER_BODY if self.number_of(PARM3)? != 0.0 => OTHER_BODY,
            WHITE_SMOKE | GREEN_SMOKE | GREY_SMOKE => {
                let lasts = float_to_int(self.number_of(PARM3)? * HUNDREDTHS);
                let mut smoke = SMOKE.iter();
                let timed = smoke.find(|(kind, time, _)| (*kind, *time) == (asked, lasts));
                timed.map_or(asked, |(_, _, effect)| *effect)
            }
            RAIN..=LAST_EFFECT => asked,
            _ => return self.refuse("PF_h2starteffect: bad effect"),
        };
        let line = format!(
            "FTE-H2 FIXME: Effect {effect} doesn't have an effect registered\nTell Spike!\n"
        );
        self.world().con_printf(line.as_bytes())
    }
}
