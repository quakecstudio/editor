// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host.c, Host_ServerFrame
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_phys.c, SV_Physics, SV_Physics_Client, SV_Physics_Pusher, SV_PushMove, SV_RunThink
// Ported from Novum/vkQuake@27789d7333a46674474d871137bb71e056719628: Quake/sv_user.c, SV_ReadClientMessage

//! The server frame and the physics frame (DIFF-5), without the movement (DIFF-5.8).
//!
//! A server frame (DIFF-5.1) sets `frametime`, applies the scenario's input (DIFF-4.3), runs
//! its client commands through the progs' `SV_ParseClientCommand` (DIFF-4.4), runs a physics
//! frame (DIFF-5.3) and clears the muzzle-flash bit (DIFF-5.1). A physics frame runs
//! `StartFrame`, then gives each edict its turn: a client by DIFF-5.4, a pusher by DIFF-5.5,
//! and every other thinking movetype by DIFF-5.6. Nothing moves or collides (DIFF-5.8).

use qc_edict::EdictNumber;
use qc_edict::system::{SysField, SysGlobal};
use qc_progs::Progs;
use qc_types::{PROGS_OFS_PARM0, Slot};
use qc_vm::{ErrorKind, RunError};

use crate::scenario::Input;

use super::{
    EF_MUZZLEFLASH, FL_ITEM, Host, MOVETYPE_BOUNCE, MOVETYPE_FLY, MOVETYPE_FLYMISSILE,
    MOVETYPE_NOCLIP, MOVETYPE_NONE, MOVETYPE_PUSH, MOVETYPE_STEP, MOVETYPE_TOSS, MOVETYPE_WALK,
    f32_of, ftoi,
};

/// DIFF-4.4: whether `text` starts, in any case, with `spawn`, `begin` or `prespawn`: the
/// sign-on commands vkQuake keeps from `SV_ParseClientCommand` (`q_strncasecmp`).
fn is_signon(text: &[u8]) -> bool {
    [b"spawn".as_slice(), b"begin", b"prespawn"]
        .iter()
        .any(|word| {
            text.get(..word.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(word))
        })
}

/// The fatal error the physics frame raises on a bad movetype (DIFF-5.3, DIFF-5.4).
///
/// id's `Sys_Error`, raised by the host outside any run, so its error record has function 0
/// and statement -1 (DIFF-8.1); the trace records it here. The returned [`RunError`] is
/// [`ErrorKind::Fatal`] with the same message, so the host's error path ends the scenario with
/// no shutdown (DIFF-8.6).
fn bad_movetype(host: &mut Host<'_>, which: &str, movetype: i32) -> RunError {
    let message = format!("SV_Physics{which}: bad movetype {movetype}");
    host.trace.host_error(&host.machine, 0, -1, &message);
    RunError {
        kind: ErrorKind::Fatal { message },
        function: 0,
        statement: -1,
        trace: Vec::new(),
    }
}

impl Host<'_> {
    /// DIFF-5.1: one server frame of length `t`, applying the input of frame `frame`.
    pub(crate) fn server_frame(
        &mut self,
        progs: &Progs<'_>,
        t: f64,
        frame: u32,
    ) -> Result<(), RunError> {
        // DIFF-5.1: set frametime to (f32)t.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec DIFF-5.1: frametime is the f32 nearest the frame length"
        )]
        let frametime = t as f32;
        self.set_global(SysGlobal::Frametime, Slot::from_f32(frametime));

        // DIFF-5.1: empty the unreliable datagram, apply the frame's input and commands, run
        // the physics frame, empty the reliable datagram, clear the muzzle flashes.
        self.builtins.engine_mut().buffers.unreliable = 0;
        self.apply_inputs(frame);
        self.run_commands(progs, frame)?;
        self.physics(progs, t)?;
        self.builtins.engine_mut().buffers.reliable = 0;
        self.clear_muzzle_flashes();
        Ok(())
    }

    /// DIFF-4.3: apply the scenario's input lines for frame `frame`, in file order.
    fn apply_inputs(&mut self, frame: u32) {
        let inputs = self.scenario.inputs.clone();
        for input in &inputs {
            if input.frame() != frame {
                continue;
            }
            let edict = usize::try_from(input.edict()).unwrap_or(0);
            match *input {
                Input::Button0 { value, .. } => {
                    self.set_system_field(edict, SysField::Button0, Slot::from_f32(value));
                }
                Input::Button2 { value, .. } => {
                    self.set_system_field(edict, SysField::Button2, Slot::from_f32(value));
                }
                Input::Impulse { value, .. } => {
                    self.set_system_field(edict, SysField::Impulse, Slot::from_f32(value));
                }
                Input::VAngle { values, .. } => {
                    if let Some(base) = self.system_field_slot(SysField::VAngle) {
                        self.set_field(edict, base, Slot::from_f32(values[0]));
                        self.set_field(edict, base.saturating_add(1), Slot::from_f32(values[1]));
                        self.set_field(edict, base.saturating_add(2), Slot::from_f32(values[2]));
                    }
                }
            }
        }
    }

    /// DIFF-4.4: run the scenario's `command` lines for frame `frame`, in file order, as
    /// vkQuake's `SV_ReadClientMessage` runs a `clc_stringcmd`: a command not starting
    /// `spawn`, `begin` or `prespawn` in any case goes to the progs' `SV_ParseClientCommand`,
    /// with `PARM0` the command as an engine string, `time` the clock and `self` the client.
    /// Any other command, or every command of a progs without the function, runs nothing.
    fn run_commands(&mut self, progs: &Progs<'_>, frame: u32) -> Result<(), RunError> {
        let scenario = self.scenario;
        let mut commands = scenario
            .commands
            .iter()
            .filter(|c| c.frame == frame)
            .peekable();
        if commands.peek().is_none() {
            return Ok(());
        }
        // ED_FindFunction's search, keeping the index of the first function of the name.
        let Some(function) = progs
            .functions()
            .iter()
            .position(|f| progs.string(f.s_name) == Some(b"SV_ParseClientCommand".as_slice()))
            .and_then(|i| i32::try_from(i).ok())
        else {
            return Ok(());
        };
        for command in commands {
            if is_signon(&command.text) {
                continue;
            }
            let text = self.make_string(command.text.clone());
            self.set_global_slot(i32::from(PROGS_OFS_PARM0), Slot::from_i32(text));
            let time = f32_of(self.builtins.engine().clock);
            self.set_global(SysGlobal::Time, Slot::from_f32(time));
            self.set_self(usize::try_from(command.edict).unwrap_or(0));
            self.run_function(progs, function)?;
        }
        Ok(())
    }

    /// DIFF-5.3: a physics frame of length `t`, id's `SV_Physics` without the movement.
    pub(crate) fn physics(&mut self, progs: &Progs<'_>, t: f64) -> Result<(), RunError> {
        // DIFF-5.3: self and other to the world, time to (f32)clock, run StartFrame.
        self.set_self(0);
        self.set_other(0);
        let clock = self.builtins.engine().clock;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec DIFF-5.3: time is the f32 nearest the clock"
        )]
        let time = clock as f32;
        self.set_global(SysGlobal::Time, Slot::from_f32(time));
        self.run_named(progs, SysGlobal::Startframe)?;

        // DIFF-5.3: for i from 0 while i < num_edicts, reading num_edicts again each time.
        let mut i = 0;
        while i < self.machine.edicts().num_edicts() {
            // skip a free edict
            if self.machine.edicts().is_free(EdictNumber::new(i)) != Some(false) {
                i = i.saturating_add(1);
                continue;
            }
            // DIFF-5.3: link the edict if force_retouch is not 0 (DIFF-5.7): the mock link
            // writes absmin and absmax (EDICT-12.2), which is not a no-op even without
            // movement, so the oracle's settle-frame links show in its trace.
            let maxclients = self.machine.edicts().maxclients();
            if self.system_global(SysGlobal::ForceRetouch).as_f32() != 0.0 {
                self.link_edict(i);
            }
            let movetype = ftoi(self.system_field(i, SysField::Movetype).as_f32());
            if i >= 1 && i <= maxclients {
                self.physics_client(progs, i)?;
            } else if movetype == MOVETYPE_PUSH {
                self.physics_pusher(progs, i, t)?;
            } else if matches!(
                movetype,
                MOVETYPE_NONE
                    | MOVETYPE_NOCLIP
                    | MOVETYPE_STEP
                    | MOVETYPE_TOSS
                    | MOVETYPE_BOUNCE
                    | MOVETYPE_FLY
                    | MOVETYPE_FLYMISSILE
            ) {
                self.run_think(progs, i, t)?;
            } else {
                return Err(bad_movetype(self, "", movetype));
            }
            i = i.saturating_add(1);
        }

        // DIFF-5.3: after the last edict, when force_retouch is not 0 it is decreased by 1 in
        // f32; id's SV_Physics does this right before advancing the clock.
        let retouch = self.system_global(SysGlobal::ForceRetouch).as_f32();
        if retouch != 0.0 {
            self.set_global(SysGlobal::ForceRetouch, Slot::from_f32(retouch - 1.0));
        }

        // DIFF-5.3: the clock advances by t, in double.
        self.builtins.engine_mut().clock += t;
        Ok(())
    }

    /// DIFF-5.7: link edict `edict`, id's `SV_LinkEdict` without the area tree, writing
    /// `absmin` and `absmax` by EDICT-12.2 and running no `touch`. Not for the world (0) or a
    /// free edict. `absmin` is `origin + mins` and `absmax` is `origin + maxs`, each widened by
    /// 15 on x and y for an entity whose `flags` has `FL_ITEM` (256) and by 1 on every axis
    /// otherwise.
    fn link_edict(&mut self, edict: usize) {
        if edict == 0 || self.machine.edicts().is_free(EdictNumber::new(edict)) != Some(false) {
            return;
        }
        let origin = self.field_vector(edict, SysField::Origin);
        let mins = self.field_vector(edict, SysField::Mins);
        let maxs = self.field_vector(edict, SysField::Maxs);
        let flags = ftoi(self.system_field(edict, SysField::Flags).as_f32());
        // EDICT-12.2: FL_ITEM (256) widens by 15 on x and y and 0 on z; else by 1 on each axis.
        let widen = if flags & FL_ITEM != 0 {
            [15.0_f32, 15.0, 0.0]
        } else {
            [1.0, 1.0, 1.0]
        };
        let (Some(base_absmin), Some(base_absmax)) = (
            self.system_field_slot(SysField::Absmin),
            self.system_field_slot(SysField::Absmax),
        ) else {
            return;
        };
        for axis in 0..3 {
            let o = origin.get(axis).copied().unwrap_or(0.0);
            let mn = mins.get(axis).copied().unwrap_or(0.0);
            let mx = maxs.get(axis).copied().unwrap_or(0.0);
            let w = widen.get(axis).copied().unwrap_or(1.0);
            self.set_field(
                edict,
                base_absmin.saturating_add(axis),
                Slot::from_f32(o + mn - w),
            );
            self.set_field(
                edict,
                base_absmax.saturating_add(axis),
                Slot::from_f32(o + mx + w),
            );
        }
    }

    /// The three `f32` components of a vector field of `edict`, from its base slot.
    fn field_vector(&self, edict: usize, field: SysField) -> [f32; 3] {
        let Some(base) = self.system_field_slot(field) else {
            return [0.0; 3];
        };
        [0, 1, 2].map(|axis| self.field(edict, base.saturating_add(axis)).as_f32())
    }

    /// DIFF-5.4: a client edict's turn, id's `SV_Physics_Client` without the move.
    fn physics_client(&mut self, progs: &Progs<'_>, edict: usize) -> Result<(), RunError> {
        // The slot has a player only when it entered (DIFF-4.2); otherwise the turn is empty.
        let slot = edict.saturating_sub(1);
        if !self.builtins.engine().client_active(edict) {
            let _ = slot;
            return Ok(());
        }
        let clock = self.builtins.engine().clock;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec DIFF-5.4: time is the f32 nearest the clock"
        )]
        let time = clock as f32;
        self.set_global(SysGlobal::Time, Slot::from_f32(time));
        self.set_self(edict);
        self.run_named(progs, SysGlobal::Playerprethink)?;

        // DIFF-5.4: think by the movetype; 0/3/5/8 end the turn if the edict is then free,
        // 6/10 go on; any other value is the fatal SV_Physics_client error.
        let movetype = ftoi(self.system_field(edict, SysField::Movetype).as_f32());
        match movetype {
            MOVETYPE_NONE | MOVETYPE_WALK | MOVETYPE_FLY | MOVETYPE_NOCLIP => {
                self.run_think(progs, edict, self.scenario.frametime)?;
                if self.machine.edicts().is_free(EdictNumber::new(edict)) == Some(true) {
                    return Ok(());
                }
            }
            MOVETYPE_TOSS | MOVETYPE_BOUNCE => {
                self.run_think(progs, edict, self.scenario.frametime)?;
            }
            other => return Err(bad_movetype(self, "_client", other)),
        }

        // DIFF-5.4: link the edict (DIFF-5.7 writes absmin/absmax, EDICT-12.2), then
        // PlayerPostThink.
        self.link_edict(edict);
        let clock = self.builtins.engine().clock;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec DIFF-5.4: time is the f32 nearest the clock"
        )]
        let time = clock as f32;
        self.set_global(SysGlobal::Time, Slot::from_f32(time));
        self.set_self(edict);
        self.run_named(progs, SysGlobal::Playerpostthink)
    }

    /// DIFF-5.6: thinking, id's `SV_RunThink` (EDICT-10.3).
    fn run_think(&mut self, progs: &Progs<'_>, edict: usize, t: f64) -> Result<(), RunError> {
        let nextthink = self.system_field(edict, SysField::Nextthink).as_f32();
        let clock = self.builtins.engine().clock;
        // DIFF-5.6: runs when nextthink > 0 and <= clock + t (in double).
        if !(nextthink > 0.0 && f64::from(nextthink) <= clock + t) {
            return Ok(());
        }
        // time = nextthink, or (f32)clock if nextthink is less than the clock.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec DIFF-5.6: (f32)clock when nextthink is before the clock"
        )]
        let clock_f32 = clock as f32;
        let time = if f64::from(nextthink) < clock {
            clock_f32
        } else {
            nextthink
        };
        self.set_global(SysGlobal::Time, Slot::from_f32(time));
        // nextthink = 0, self = the edict, other = the world, run think.
        self.set_system_field(edict, SysField::Nextthink, Slot::from_f32(0.0));
        self.set_self(edict);
        self.set_other(0);
        let think = self.system_field(edict, SysField::Think).as_i32();
        self.run_function(progs, think)
    }

    /// DIFF-5.5: a `MOVETYPE_PUSH` edict's turn, id's `SV_Physics_Pusher` with the zero-velocity
    /// branch of `SV_PushMove`; nothing moves.
    fn physics_pusher(&mut self, progs: &Progs<'_>, edict: usize, t: f64) -> Result<(), RunError> {
        let ltime = self.system_field(edict, SysField::Ltime).as_f32();
        let thinktime = self.system_field(edict, SysField::Nextthink).as_f32();
        let old_ltime = ltime;
        // movetime: if thinktime < ltime + t (in double), thinktime - ltime (0 if negative),
        // else (f32)t.
        let movetime = if f64::from(thinktime) < f64::from(ltime) + t {
            let diff = thinktime - ltime;
            if diff < 0.0 { 0.0 } else { diff }
        } else {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "spec DIFF-5.5: movetime is the f32 nearest the frame length"
            )]
            let whole = t as f32;
            whole
        };
        let mut new_ltime = ltime;
        if movetime != 0.0 {
            new_ltime = ltime + movetime;
            self.set_system_field(edict, SysField::Ltime, Slot::from_f32(new_ltime));
        }
        // DIFF-5.5: if thinktime > old_ltime and <= ltime, think with time = (f32)clock,
        // self = the edict, other = the world.
        if thinktime > old_ltime && thinktime <= new_ltime {
            let clock = self.builtins.engine().clock;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "spec DIFF-5.5: time is the f32 nearest the clock"
            )]
            let time = clock as f32;
            self.set_global(SysGlobal::Time, Slot::from_f32(time));
            self.set_system_field(edict, SysField::Nextthink, Slot::from_f32(0.0));
            self.set_self(edict);
            self.set_other(0);
            let think = self.system_field(edict, SysField::Think).as_i32();
            self.run_function(progs, think)?;
        }
        Ok(())
    }

    /// DIFF-5.1: clear `EF_MUZZLEFLASH` in `effects` on edicts 1 to num_edicts - 1.
    fn clear_muzzle_flashes(&mut self) {
        let num = self.machine.edicts().num_edicts();
        let Some(effects_slot) = self.system_field_slot(SysField::Effects) else {
            return;
        };
        for edict in 1..num {
            let effects = ftoi(self.field(edict, effects_slot).as_f32());
            let cleared = effects & !EF_MUZZLEFLASH;
            if cleared != effects {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "spec DIFF-5.1: effects is converted to an integer and back (BUILTIN-2.2)"
                )]
                let value = cleared as f32;
                self.set_field(edict, effects_slot, Slot::from_f32(value));
            }
        }
    }
}
