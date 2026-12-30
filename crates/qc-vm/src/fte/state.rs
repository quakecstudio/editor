// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, StateOp, CStateOp, CWStateOp, ThinkTimeOp
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, ProgsToEdict
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32

//! What the server does for an opcode: animation frames, think times and random numbers
//! (FTEVM-16).

use qc_edict::EdictNumber;
use qc_edict::system::{SysField, SysGlobal};
use qc_progs::Game;
use qc_types::Slot;

use super::FteRun;
use super::operand::GlobalSlot;
use super::program::FteStatement;
use crate::convert::{double_to_float, int_to_float};
use crate::error::{Divergence, RunError};
use crate::ops::bool_slot;

/// How long a frame lasts, `pr_global_struct->time+0.1` (FTEVM-16.1).
const FRAME_TIME: f64 = 0.1;

/// How long a frame of Hexen II lasts, `pr_global_struct->time+0.05` (FTEVM-16.1).
const HEXEN2_FRAME_TIME: f64 = 0.05;

/// The bits of `rand ()` that are used, `rand ()&0x7fff` (FTEVM-16.5).
const RAND_BITS: u32 = 0x7FFF;

/// `(float)0x8000`: what a random number is divided by, so that it is never 1 (FTEVM-16.5).
const RAND_SCALE: f32 = 32_768.0;

/// `(float)0x7fff`: what each component of a random vector is divided by (FTEVM-16.6).
const RAND_VECTOR_SCALE: f32 = 32_767.0;

impl FteRun<'_, '_> {
    /// The entity `value` names, or the world with a message for one past the most there may be
    /// (FTEVM-16.2).
    fn state_entity(&mut self, value: i32) -> EdictNumber {
        let most = self.machine.edicts.capacity().get();
        let number = EdictNumber::from_i32(value).filter(|number| number.index() < most);
        if number.is_none() {
            self.builtins.warn(&format!("Bad entity index {value}\n"));
        }
        number.unwrap_or(EdictNumber::WORLD)
    }

    /// The global `global`, 0 for a program without it.
    fn system_global(&self, global: SysGlobal) -> Slot {
        self.machine
            .edicts
            .layout()
            .system_defs()
            .global_slot(global)
            .and_then(|slot| self.machine.globals.get(slot).copied())
            .unwrap_or(Slot::ZERO)
    }

    /// Stores `value` in the field `field` of entity `number`; a program without it has nowhere
    /// to store it.
    fn set_system_field(&mut self, number: EdictNumber, field: SysField, value: Slot) {
        let defs = self.machine.edicts.layout().system_defs();
        if let Some(slot) = defs.field_slot(field) {
            let _written = self.machine.edicts.set_field(number, slot, value);
        }
    }

    /// Has `self` think in one frame with `think`, and gives its number.
    fn think_next_frame(&mut self, think: Slot) -> EdictNumber {
        let number = self.state_entity(self.system_global(SysGlobal::SelfEntity).as_i32());
        let frame_time = match self.machine.edicts.layout().game() {
            Game::Quake | Game::QuakeWorld => FRAME_TIME,
            Game::Hexen2 => HEXEN2_FRAME_TIME,
        };
        let time = f64::from(self.system_global(SysGlobal::Time).as_f32()) + frame_time;
        let nextthink = Slot::from_f32(double_to_float(time));
        self.set_system_field(number, SysField::Nextthink, nextthink);
        self.set_system_field(number, SysField::Think, think);
        number
    }

    /// `StateOp`, `OP_STATE` (FTEVM-16.1).
    pub(super) fn state(&mut self, st: &FteStatement) -> Result<(), RunError> {
        let (frame, think) = (self.slot(st.a)?, self.slot(st.b)?);
        let number = self.think_next_frame(think);
        self.set_system_field(number, SysField::Frame, frame);
        Ok(())
    }

    /// `CStateOp`, `OP_CSTATE`, on `frame`, and `CWStateOp`, `OP_CWSTATE`, on `weaponframe`
    /// (FTEVM-16.3): one frame on from a towards b, and back to a past it.
    pub(super) fn cycle_state(
        &mut self,
        st: &FteStatement,
        cycled: SysField,
    ) -> Result<(), RunError> {
        let (first, last): (f32, f32) = (self.read(st.a)?, self.read(st.b)?);
        let think = Slot::from_i32(self.machine.xfunction);
        let number = self.think_next_frame(think);
        let defs = self.machine.edicts.layout().system_defs();
        let frame = defs
            .field_slot(cycled)
            .and_then(|slot| self.machine.edicts.field(number, slot))
            .unwrap_or(Slot::ZERO)
            .as_f32();

        let (least, most, step) = if first > last {
            (last, first, -1.0)
        } else {
            (first, last, 1.0)
        };
        let outside = |frame: f32| frame < least || frame > most;
        let next = frame + step;
        // A frame that was never in the range is of another animation, and has not wrapped.
        let wrapped = !outside(frame) && outside(next);
        let next = if outside(frame) || wrapped {
            first
        } else {
            next
        };
        if let Some(slot) = self.machine.fte.as_ref().and_then(|fte| fte.cycle_wrapped) {
            self.set_slot(GlobalSlot::new(slot), bool_slot(wrapped))?;
        }
        self.set_system_field(number, cycled, Slot::from_f32(next));
        Ok(())
    }

    /// `ThinkTimeOp`, `OP_THINKTIME` (FTEVM-16.4): entity a thinks b seconds from now. An entity
    /// that cannot be is the world, with no message.
    pub(super) fn think_time(&mut self, st: &FteStatement) -> Result<(), RunError> {
        let most = self.machine.edicts.capacity().get();
        let number = EdictNumber::from_i32(self.read(st.a)?)
            .filter(|number| number.index() < most)
            .unwrap_or(EdictNumber::WORLD);
        let nextthink = self.system_global(SysGlobal::Time).as_f32() + self.read::<f32>(st.b)?;
        self.set_system_field(number, SysField::Nextthink, Slot::from_f32(nextthink));
        Ok(())
    }

    /// `rand ()&0x7fff` as a float (FTEVM-16.5).
    fn draw(&mut self) -> Result<f32, RunError> {
        let Some(value) = self.builtins.rand() else {
            return Err(self.divergence(Divergence::NoRand));
        };
        Ok(int_to_float((value & RAND_BITS).cast_signed()))
    }

    /// `OP_RAND0`, `OP_RAND1` and `OP_RAND2` (FTEVM-16.5): `scale` makes the result of a number
    /// from 0 up to but not 1.
    pub(super) fn random(
        &mut self,
        to: GlobalSlot,
        scale: impl Fn(&Self, f32) -> Result<f32, RunError>,
    ) -> Result<(), RunError> {
        let value = self.draw()? / RAND_SCALE;
        let value = scale(self, value)?;
        self.write(to, value)
    }

    /// `OP_RANDV0`, `OP_RANDV1` and `OP_RANDV2` (FTEVM-16.6): `scale` makes component `i` of a
    /// number from 0 to 1, a new one for each.
    pub(super) fn random_vector(
        &mut self,
        to: GlobalSlot,
        scale: impl Fn(&Self, i32, f32) -> Result<f32, RunError>,
    ) -> Result<(), RunError> {
        for i in super::operand::COMPONENTS {
            let value = self.draw()? / RAND_VECTOR_SCALE;
            let value = scale(self, i, value)?;
            self.write(to.past(i), value)?;
        }
        Ok(())
    }
}
