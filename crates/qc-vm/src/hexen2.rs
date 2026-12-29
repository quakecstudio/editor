// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_exec.c, PR_ExecuteProgram

//! Executing what Hexen II's VM does that id's does not (H2-3): its opcodes past id's, and its
//! `STATE` and `CALL` (H2-3.3, H2-3.4).
//!
//! Each function is one case of uHexen2's `PR_ExecuteProgram` switch. Operands are read and
//! written in the order the C reads and writes them, so an operand that overlaps another sees
//! what the C would.

use qc_edict::EdictNumber;
use qc_edict::system::{Hexen2Global, SysField, SysGlobal};
use qc_progs::hexen2_opcode::Hexen2Opcode;
use qc_progs::opcode::Opcode;
use qc_progs::{Game, Progs, Statement};
use qc_types::{
    EntityRef, PROGS_OFS_PARM0, PROGS_OFS_RETURN, PROGS_PARM_SLOTS, PROGS_VECTOR_SLOTS, Slot,
};

use crate::convert::{double_to_float, float_to_int, int_to_float};
use crate::error::{Divergence, ErrorKind, FieldFault, RunError};
use crate::exec::{Builtins, ServerState};
use crate::machine::Machine;
use crate::ops::{Control, NEXT, ONE, add_operand, read_slot, write_slot};

/// The largest value the engine's `rand()` returns, `RAND_MAX` of the C library Raven built
/// Hexen II with, as the mock engine's draw has (H2-3.7, DIFF-6.2).
///
/// `H2_RAND_MAX` in H2-3 (`docs/spec/hexen2.md`).
pub const H2_RAND_MAX: u32 = 0x7fff;

/// The think interval of Hexen II's frame opcodes, `HX_FRAME_TIME` in uHexen2's
/// `engine/hexen2/quakedef.h`, a double (H2-3.4, H2-3.5).
///
/// `H2_FRAME_TIME` in H2-3 (`docs/spec/hexen2.md`).
const H2_FRAME_TIME: f64 = 0.05;

/// What a statement's opcode number runs as: one of id's opcodes, or for Hexen II one of its
/// own (VM-3.4, H2-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Instruction {
    /// One of id's 66 opcodes.
    Id(Opcode),
    /// One of Hexen II's opcodes past id's.
    Hexen2(Hexen2Opcode),
}

impl Instruction {
    /// The instruction `number` is in `game`'s VM, or `None` for a bad opcode: one above 65
    /// in Quake's and QuakeWorld's (VM-3.4), above 104 in Hexen II's (H2-3.1).
    pub(crate) const fn decode(number: u32, game: Game) -> Option<Self> {
        if let Some(opcode) = Opcode::from_number(number) {
            return Some(Self::Id(opcode));
        }
        match game {
            Game::Quake | Game::QuakeWorld => None,
            Game::Hexen2 => match Hexen2Opcode::from_number(number) {
                Some(opcode) => Some(Self::Hexen2(opcode)),
                None => None,
            },
        }
    }

    /// The number the statement stores.
    pub(crate) const fn number(self) -> u16 {
        match self {
            Self::Id(opcode) => opcode.number(),
            Self::Hexen2(opcode) => opcode.number(),
        }
    }

    /// The operand that holds a jump, read as a signed short: `GOTO`'s a, `IF`'s, `IFNOT`'s,
    /// `OP_SWITCH_F`'s and `OP_CASE`'s b, `OP_CASERANGE`'s c (H2-3.11).
    const fn jump_operand(self) -> Option<Operand> {
        match self {
            Self::Id(Opcode::Goto) => Some(Operand::A),
            Self::Id(Opcode::If | Opcode::IfNot)
            | Self::Hexen2(Hexen2Opcode::SwitchF | Hexen2Opcode::Case) => Some(Operand::B),
            Self::Hexen2(Hexen2Opcode::Caserange) => Some(Operand::C),
            _ => None,
        }
    }

    /// `statement`'s operands as Hexen II's VM reads a version 6 program's,
    /// `PR_ConvertV6Stmts`: each 16-bit operand zero-extended, so a global past slot 32767 is
    /// reached, but for the jump, which `(signed short)` sign-extends back (H2-3.11).
    pub(crate) fn hexen2_v6_operands(self, statement: Statement) -> Statement {
        let jump = self.jump_operand();
        let widen = |operand: Operand, value: i32| {
            if jump == Some(operand) {
                return value;
            }
            i16::try_from(value).map_or(value, |short| i32::from(short.cast_unsigned()))
        };
        Statement {
            a: widen(Operand::A, statement.a),
            b: widen(Operand::B, statement.b),
            c: widen(Operand::C, statement.c),
            ..statement
        }
    }
}

/// A statement's operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operand {
    A,
    B,
    C,
}

/// The run's switch, uHexen2's `case_type` and `switch_float`, locals of one
/// `PR_ExecuteProgram` call: unset when the run starts, set by `OP_SWITCH_F`, read by
/// `OP_CASE` and `OP_CASERANGE` (H2-3.10).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Switch {
    /// `case_type = -1`: no `OP_SWITCH_F` has run in this run.
    #[default]
    Unset,
    /// `case_type = SWITCH_F`, `switch_float` the value switched on.
    Float(f32),
}

/// A vector's three components, x first, as operand offsets.
const COMPONENTS: [i32; PROGS_VECTOR_SLOTS] = [0, 1, 2];

/// The element of a vector array `FETCH_GBL_V` reads is this many slots on (H2-3.9).
const VECTOR_STRIDE: i32 = 3;

/// `(float)((double)time + HX_FRAME_TIME)` (H2-3.4, H2-3.5).
fn frame_think_time(time: f32) -> f32 {
    double_to_float(f64::from(time) + H2_FRAME_TIME)
}

/// `a + draw * (b - a)` when `a < b`, else `b + draw * (a - b)`, the difference a float and the
/// rest doubles (H2-3.7).
fn between(unit: f64, a: f32, b: f32) -> f32 {
    let value = if a < b {
        f64::from(a) + unit * f64::from(b - a)
    } else {
        f64::from(b) + unit * f64::from(a - b)
    };
    double_to_float(value)
}

/// Which bit store: `BITSET` ors a's bits in, `BITCLR` clears them (H2-3.8).
#[derive(Clone, Copy, Debug)]
enum Bits {
    Set,
    Clear,
}

impl Bits {
    /// `(int)value | (int)a` or `(int)value & ~((int)a)`, back to a float.
    fn apply(self, value: f32, a: f32) -> f32 {
        let (value, a) = (float_to_int(value), float_to_int(a));
        int_to_float(match self {
            Self::Set => value | a,
            Self::Clear => value & !a,
        })
    }
}

/// The width of a `FETCH_GBL` element: one slot, or a vector's three (H2-3.9).
#[derive(Clone, Copy, Debug)]
enum Element {
    Scalar,
    Vector,
}

impl Machine {
    /// Executes one of Hexen II's own opcodes (H2-3.5 to H2-3.10).
    pub(crate) fn execute_hexen2(
        &mut self,
        progs: &Progs<'_>,
        server: ServerState,
        builtins: &mut dyn Builtins,
        opcode: Hexen2Opcode,
        st: &Statement,
        switch: &mut Switch,
    ) -> Result<Control, RunError> {
        match opcode {
            // H2-3.8: the arithmetic stores.
            Hexen2Opcode::MulstoreF => self.store_float(progs, st, |b, a| b * a),
            Hexen2Opcode::DivstoreF => self.store_float(progs, st, |b, a| b / a),
            Hexen2Opcode::AddstoreF => self.store_float(progs, st, |b, a| b + a),
            Hexen2Opcode::SubstoreF => self.store_float(progs, st, |b, a| b - a),
            Hexen2Opcode::MulstoreV => self.mulstore_v(progs, st),
            Hexen2Opcode::AddstoreV => self.store_vector(progs, st, |b, a| b + a),
            Hexen2Opcode::SubstoreV => self.store_vector(progs, st, |b, a| b - a),
            Hexen2Opcode::MulstorepF => self.storep_float(progs, st, |p, a| p * a),
            Hexen2Opcode::DivstorepF => self.storep_float(progs, st, |p, a| p / a),
            Hexen2Opcode::AddstorepF => self.storep_float(progs, st, |p, a| p + a),
            Hexen2Opcode::SubstorepF => self.storep_float(progs, st, |p, a| p - a),
            Hexen2Opcode::MulstorepV => self.mulstorep_v(progs, st),
            Hexen2Opcode::AddstorepV => self.storep_vector(progs, st, |p, a| p + a),
            Hexen2Opcode::SubstorepV => self.storep_vector(progs, st, |p, a| p - a),

            // H2-3.9: reading an element of a global array.
            Hexen2Opcode::FetchGblF
            | Hexen2Opcode::FetchGblS
            | Hexen2Opcode::FetchGblE
            | Hexen2Opcode::FetchGblFnc => self.fetch_global(progs, st, Element::Scalar),
            Hexen2Opcode::FetchGblV => self.fetch_global(progs, st, Element::Vector),

            // H2-3.5, H2-3.6: frames and thinking.
            Hexen2Opcode::Cstate => self.cycle(progs, st, SysField::Frame),
            Hexen2Opcode::Cwstate => self.cycle(progs, st, SysField::Weaponframe),
            Hexen2Opcode::Thinktime => self.thinktime(progs, server, st),

            // H2-3.8: the bit stores.
            Hexen2Opcode::Bitset => self.bit_store(progs, st, Bits::Set),
            Hexen2Opcode::Bitclr => self.bit_store(progs, st, Bits::Clear),
            Hexen2Opcode::Bitsetp => self.bit_storep(progs, st, Bits::Set),
            Hexen2Opcode::Bitclrp => self.bit_storep(progs, st, Bits::Clear),

            // H2-3.7: random numbers.
            Hexen2Opcode::Rand0 => {
                let unit = self.draw(progs, builtins)?;
                self.write_return(progs, 0, double_to_float(unit))?;
                Ok(NEXT)
            }
            Hexen2Opcode::Rand1 => {
                let unit = self.draw(progs, builtins)?;
                let a = self.float(progs, st.a)?;
                self.write_return(progs, 0, double_to_float(unit * f64::from(a)))?;
                Ok(NEXT)
            }
            Hexen2Opcode::Rand2 => {
                let unit = self.draw(progs, builtins)?;
                let (a, b) = (self.float(progs, st.a)?, self.float(progs, st.b)?);
                self.write_return(progs, 0, between(unit, a, b))?;
                Ok(NEXT)
            }
            Hexen2Opcode::Randv0 => {
                for i in COMPONENTS {
                    let unit = self.draw(progs, builtins)?;
                    self.write_return(progs, i, double_to_float(unit))?;
                }
                Ok(NEXT)
            }
            Hexen2Opcode::Randv1 => {
                for i in COMPONENTS {
                    let unit = self.draw(progs, builtins)?;
                    let a = self.component(progs, st.a, i)?;
                    self.write_return(progs, i, double_to_float(unit * f64::from(a)))?;
                }
                Ok(NEXT)
            }
            Hexen2Opcode::Randv2 => {
                for i in COMPONENTS {
                    let a = self.component(progs, st.a, i)?;
                    let b = self.component(progs, st.b, i)?;
                    let unit = self.draw(progs, builtins)?;
                    self.write_return(progs, i, between(unit, a, b))?;
                }
                Ok(NEXT)
            }

            // H2-3.10: switch and case.
            Hexen2Opcode::SwitchF => {
                *switch = Switch::Float(self.float(progs, st.a)?);
                Ok(Control::Jump(self.xstatement.wrapping_add(st.b)))
            }
            Hexen2Opcode::SwitchV
            | Hexen2Opcode::SwitchS
            | Hexen2Opcode::SwitchE
            | Hexen2Opcode::SwitchFnc => {
                Err(self.run_error(progs, ErrorKind::SwitchNotDone { opcode }))
            }
            Hexen2Opcode::Case => self.case(progs, st, *switch),
            Hexen2Opcode::Caserange => self.case_range(progs, st, *switch),
        }
    }

    // -----------------------------------------------------------------------
    // Operands
    // -----------------------------------------------------------------------

    /// The float in operand `operand` (VM-1.3, VM-1.4).
    fn float(&self, progs: &Progs<'_>, operand: i32) -> Result<f32, RunError> {
        Ok(read_slot(self, progs, operand)?.as_f32())
    }

    /// Component `i` of the vector in operand `operand`.
    fn component(&self, progs: &Progs<'_>, operand: i32, i: i32) -> Result<f32, RunError> {
        self.float(progs, add_operand(self, progs, operand, i)?)
    }

    /// Writes a float to operand `operand` (VM-1.4).
    fn set_float(&mut self, progs: &Progs<'_>, operand: i32, value: f32) -> Result<(), RunError> {
        write_slot(self, progs, operand, Slot::from_f32(value))
    }

    /// Writes `value` to `OFS_RETURN + i`.
    fn write_return(&mut self, progs: &Progs<'_>, i: i32, value: f32) -> Result<(), RunError> {
        let slot = add_operand(self, progs, i32::from(PROGS_OFS_RETURN), i)?;
        self.set_float(progs, slot, value)
    }

    /// `VectorCopy(from, to)`: each of the three slots read and written in turn.
    fn copy_vector(&mut self, progs: &Progs<'_>, from: i32, to: i32) -> Result<(), RunError> {
        for i in COMPONENTS {
            let value = read_slot(self, progs, add_operand(self, progs, from, i)?)?;
            write_slot(self, progs, add_operand(self, progs, to, i)?, value)?;
        }
        Ok(())
    }

    /// Writes field `field` of edict `number`, dropping the write for a progs without it.
    fn set_edict_field(&mut self, number: EdictNumber, field: Option<usize>, value: Slot) {
        if let Some(slot) = field {
            let _written = self.edicts.set_field(number, slot, value);
        }
    }

    /// The float in field `field` of edict `number`, 0 for a slot the edict lacks.
    fn field_float(&self, number: EdictNumber, field: usize) -> f32 {
        self.edicts
            .field(number, field)
            .unwrap_or(Slot::ZERO)
            .as_f32()
    }

    /// The edict `self` names and the time, for the opcodes that act on `self` (H2-3.4,
    /// H2-3.5); `fault` when `self` names none.
    fn self_edict(
        &self,
        progs: &Progs<'_>,
        fault: Divergence,
    ) -> Result<(EdictNumber, f32), RunError> {
        let defs = self.edicts.layout().system_defs();
        let global = |var: SysGlobal| {
            defs.global_slot(var)
                .and_then(|slot| i32::try_from(slot).ok())
        };
        let (Some(self_slot), Some(time_slot)) =
            (global(SysGlobal::SelfEntity), global(SysGlobal::Time))
        else {
            return Err(self.divergence(progs, fault));
        };
        let self_value = read_slot(self, progs, self_slot)?.as_i32();
        let number = self
            .edicts
            .num_for_edict(EntityRef::from_bits(self_value))
            .map_err(|_| self.divergence(progs, fault))?;
        Ok((number, self.float(progs, time_slot)?))
    }

    // -----------------------------------------------------------------------
    // H2-3.3 CALL, H2-3.4 STATE
    // -----------------------------------------------------------------------

    /// What `CALL1` to `CALL8` copy before anything else in Hexen II (H2-3.3): `CALL2` and
    /// above copy c's three slots to `OFS_PARM1`, then each copies b's to `OFS_PARM0`; `CALL0`
    /// copies nothing.
    pub(crate) fn hexen2_call_operands(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
        argc: usize,
    ) -> Result<(), RunError> {
        let parm0 = i32::from(PROGS_OFS_PARM0);
        if argc >= 2 {
            let parm1 = add_operand(self, progs, parm0, i32::from(PROGS_PARM_SLOTS))?;
            self.copy_vector(progs, st.c, parm1)?;
        }
        if argc >= 1 {
            self.copy_vector(progs, st.b, parm0)?;
        }
        Ok(())
    }

    /// Hexen II's `STATE` (H2-3.4): `nextthink` = `(float)((double)time + 0.05)`, then
    /// `frame` = a, whatever frame holds, then `think` = b.
    pub(crate) fn hexen2_state(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
    ) -> Result<Control, RunError> {
        let (number, time) = self.self_edict(progs, Divergence::StateSelf)?;
        let defs = self.edicts.layout().system_defs();
        let [frame, think, nextthink] =
            [SysField::Frame, SysField::Think, SysField::Nextthink].map(|var| defs.field_slot(var));
        self.set_edict_field(number, nextthink, Slot::from_f32(frame_think_time(time)));
        let a = read_slot(self, progs, st.a)?;
        self.set_edict_field(number, frame, a);
        let b = read_slot(self, progs, st.b)?;
        self.set_edict_field(number, think, b);
        Ok(NEXT)
    }

    // -----------------------------------------------------------------------
    // H2-3.5 CSTATE and CWSTATE, H2-3.6 THINKTIME
    // -----------------------------------------------------------------------

    /// `OP_CSTATE` on `frame`, `OP_CWSTATE` on `weaponframe` (H2-3.5): think again in 0.05 s
    /// in the current function, and step the frame one towards b from a, wrapping back to a.
    fn cycle(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
        cycled: SysField,
    ) -> Result<Control, RunError> {
        let (number, time) = self.self_edict(progs, Divergence::CycleSelf)?;
        let defs = self.edicts.layout().system_defs();
        let [frame_field, think, nextthink] =
            [cycled, SysField::Think, SysField::Nextthink].map(|var| defs.field_slot(var));
        let wrapped = defs
            .hexen2_global_slot(Hexen2Global::CycleWrapped)
            .and_then(|slot| i32::try_from(slot).ok());

        self.set_edict_field(number, nextthink, Slot::from_f32(frame_think_time(time)));
        // H2-3.5: think = pr_xfunction - pr_functions, the function running the opcode.
        self.set_edict_field(number, think, Slot::from_i32(self.xfunction));
        if let Some(slot) = wrapped {
            write_slot(self, progs, slot, Slot::ZERO)?;
        }
        let start = float_to_int(self.float(progs, st.a)?);
        let end = float_to_int(self.float(progs, st.b)?);
        let frame = frame_field.map_or(0.0, |slot| self.field_float(number, slot));
        let (first, last) = (int_to_float(start), int_to_float(end));
        let (next, wraps) = if start <= end {
            if frame < first || frame > last {
                (first, false)
            } else {
                let next = frame + 1.0;
                if next > last {
                    (first, true)
                } else {
                    (next, false)
                }
            }
        } else if frame > first || frame < last {
            (first, false)
        } else {
            let next = frame - 1.0;
            if next < last {
                (first, true)
            } else {
                (next, false)
            }
        };
        if let (true, Some(slot)) = (wraps, wrapped) {
            write_slot(self, progs, slot, ONE)?;
        }
        self.set_edict_field(number, frame_field, Slot::from_f32(next));
        Ok(NEXT)
    }

    /// `OP_THINKTIME` (H2-3.6): entity a's `nextthink` = `time + b`, failing on the world while
    /// the server is active.
    fn thinktime(
        &mut self,
        progs: &Progs<'_>,
        server: ServerState,
        st: &Statement,
    ) -> Result<Control, RunError> {
        let entity = read_slot(self, progs, st.a)?.as_i32();
        if entity == 0 && server == ServerState::Active {
            return Err(self.run_error(progs, ErrorKind::AssignmentToWorld));
        }
        let number = self
            .edicts
            .num_for_edict(EntityRef::from_bits(entity))
            .map_err(|_| self.divergence(progs, Divergence::ThinktimeEntity))?;
        let defs = self.edicts.layout().system_defs();
        let time = defs
            .global_slot(SysGlobal::Time)
            .and_then(|slot| i32::try_from(slot).ok())
            .ok_or_else(|| self.divergence(progs, Divergence::ThinktimeEntity))?;
        let time = self.float(progs, time)?;
        let b = self.float(progs, st.b)?;
        let nextthink = defs.field_slot(SysField::Nextthink);
        self.set_edict_field(number, nextthink, Slot::from_f32(time + b));
        Ok(NEXT)
    }

    // -----------------------------------------------------------------------
    // H2-3.7 random numbers
    // -----------------------------------------------------------------------

    /// `rand() * (1.0 / RAND_MAX)`, a double from 0 to 1 (H2-3.7).
    fn draw(&self, progs: &Progs<'_>, builtins: &mut dyn Builtins) -> Result<f64, RunError> {
        let value = builtins
            .rand()
            .ok_or_else(|| self.divergence(progs, Divergence::NoRand))?;
        Ok(f64::from(value) * (1.0 / f64::from(H2_RAND_MAX)))
    }

    // -----------------------------------------------------------------------
    // H2-3.8 stores
    // -----------------------------------------------------------------------

    /// `b = f(b, a)` on floats: `MULSTORE_F`, `DIVSTORE_F`, `ADDSTORE_F`, `SUBSTORE_F`.
    fn store_float(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<Control, RunError> {
        let b = self.float(progs, st.b)?;
        let a = self.float(progs, st.a)?;
        self.set_float(progs, st.b, f(b, a))?;
        Ok(NEXT)
    }

    /// `b[i] = f(b[i], a[i])` for each component in turn: `ADDSTORE_V`, `SUBSTORE_V`.
    fn store_vector(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<Control, RunError> {
        for i in COMPONENTS {
            let b_slot = add_operand(self, progs, st.b, i)?;
            let b = self.float(progs, b_slot)?;
            let a = self.component(progs, st.a, i)?;
            self.set_float(progs, b_slot, f(b, a))?;
        }
        Ok(NEXT)
    }

    /// `MULSTORE_V`: `b[i] *= a` for each component in turn, a read again each time.
    fn mulstore_v(&mut self, progs: &Progs<'_>, st: &Statement) -> Result<Control, RunError> {
        for i in COMPONENTS {
            let b_slot = add_operand(self, progs, st.b, i)?;
            let b = self.float(progs, b_slot)?;
            let a = self.float(progs, st.a)?;
            self.set_float(progs, b_slot, b * a)?;
        }
        Ok(NEXT)
    }

    /// The pointer in b resolved for a vector, its three field slots of the one edict
    /// (VM-12.5).
    fn vector_target(
        &self,
        progs: &Progs<'_>,
        st: &Statement,
    ) -> Result<(EdictNumber, usize), RunError> {
        let (number, field) = self.pointer_field(progs, st.b)?;
        let last = field
            .checked_add(PROGS_VECTOR_SLOTS.saturating_sub(1))
            .filter(|f| *f < self.edicts.layout().entityfields());
        if last.is_none() {
            return Err(self.divergence(
                progs,
                Divergence::Pointer(FieldFault::VectorPointerOutOfRange),
            ));
        }
        Ok((number, field))
    }

    /// `c = (*b = f(*b, a))` on floats through the pointer in b: `MULSTOREP_F`,
    /// `DIVSTOREP_F`, `ADDSTOREP_F`, `SUBSTOREP_F`.
    fn storep_float(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<Control, RunError> {
        let (number, field) = self.pointer_field(progs, st.b)?;
        let a = self.float(progs, st.a)?;
        let value = f(self.field_float(number, field), a);
        self.set_edict_field(number, Some(field), Slot::from_f32(value));
        self.set_float(progs, st.c, value)?;
        Ok(NEXT)
    }

    /// `c[i] = (b[i] = f(b[i], a[i]))` through the pointer in b, for each component in turn:
    /// `ADDSTOREP_V`, `SUBSTOREP_V`.
    fn storep_vector(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<Control, RunError> {
        let (number, field) = self.vector_target(progs, st)?;
        for (i, slot) in COMPONENTS.into_iter().zip(field..) {
            let a = self.component(progs, st.a, i)?;
            let value = f(self.field_float(number, slot), a);
            self.set_edict_field(number, Some(slot), Slot::from_f32(value));
            self.set_float(progs, add_operand(self, progs, st.c, i)?, value)?;
        }
        Ok(NEXT)
    }

    /// `MULSTOREP_V`: `b[i] *= a` through the pointer in b for each component in turn, each
    /// result written to `c[0]`, as uHexen2's `c->vector[0] = (ptr->vector[0] *= a->_float)`
    /// and its like for 1 and 2 do: c's y and z are left as they were.
    fn mulstorep_v(&mut self, progs: &Progs<'_>, st: &Statement) -> Result<Control, RunError> {
        let (number, field) = self.vector_target(progs, st)?;
        for slot in (field..).take(PROGS_VECTOR_SLOTS) {
            let a = self.float(progs, st.a)?;
            let value = self.field_float(number, slot) * a;
            self.set_edict_field(number, Some(slot), Slot::from_f32(value));
            self.set_float(progs, st.c, value)?;
        }
        Ok(NEXT)
    }

    /// `BITSET` and `BITCLR`: b's bits with a's set or cleared.
    fn bit_store(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
        bits: Bits,
    ) -> Result<Control, RunError> {
        let b = self.float(progs, st.b)?;
        let a = self.float(progs, st.a)?;
        self.set_float(progs, st.b, bits.apply(b, a))?;
        Ok(NEXT)
    }

    /// `BITSETP` and `BITCLRP`: the bits of the field the pointer in b names, with a's set or
    /// cleared.
    fn bit_storep(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
        bits: Bits,
    ) -> Result<Control, RunError> {
        let (number, field) = self.pointer_field(progs, st.b)?;
        let a = self.float(progs, st.a)?;
        let value = bits.apply(self.field_float(number, field), a);
        self.set_edict_field(number, Some(field), Slot::from_f32(value));
        Ok(NEXT)
    }

    // -----------------------------------------------------------------------
    // H2-3.9 global arrays
    // -----------------------------------------------------------------------

    /// `FETCH_GBL_*` (H2-3.9): element `(int)b` of the global array at a, whose last index is
    /// the int in the slot before it, copied to c.
    fn fetch_global(
        &mut self,
        progs: &Progs<'_>,
        st: &Statement,
        element: Element,
    ) -> Result<Control, RunError> {
        let index = float_to_int(self.float(progs, st.b)?);
        let last = read_slot(self, progs, add_operand(self, progs, st.a, -1)?)?.as_i32();
        if index < 0 || index > last {
            return Err(self.run_error(progs, ErrorKind::ArrayIndexOutOfBounds { index }));
        }
        match element {
            Element::Scalar => {
                let value = read_slot(self, progs, add_operand(self, progs, st.a, index)?)?;
                write_slot(self, progs, st.c, value)?;
            }
            Element::Vector => {
                let offset = index.saturating_mul(VECTOR_STRIDE);
                let base = add_operand(self, progs, st.a, offset)?;
                self.copy_vector(progs, base, st.c)?;
            }
        }
        Ok(NEXT)
    }

    // -----------------------------------------------------------------------
    // H2-3.10 switch and case
    // -----------------------------------------------------------------------

    /// `OP_CASE` (H2-3.10): jump by b when the switched float equals a.
    fn case(&self, progs: &Progs<'_>, st: &Statement, switch: Switch) -> Result<Control, RunError> {
        let Switch::Float(value) = switch else {
            return Err(self.run_error(progs, ErrorKind::CaseWithoutSwitch));
        };
        #[expect(
            clippy::float_cmp,
            reason = "spec H2-3.10: uHexen2's switch_float == a->_float, an exact IEEE comparison"
        )]
        let equal = value == self.float(progs, st.a)?;
        Ok(if equal {
            Control::Jump(self.xstatement.wrapping_add(st.b))
        } else {
            NEXT
        })
    }

    /// `OP_CASERANGE` (H2-3.10): jump by c when the switched float is from a to b.
    fn case_range(
        &self,
        progs: &Progs<'_>,
        st: &Statement,
        switch: Switch,
    ) -> Result<Control, RunError> {
        let Switch::Float(value) = switch else {
            return Err(self.run_error(progs, ErrorKind::CaseRangeWithoutSwitch));
        };
        let a = self.float(progs, st.a)?;
        let b = self.float(progs, st.b)?;
        Ok(if value >= a && value <= b {
            Control::Jump(self.xstatement.wrapping_add(st.c))
        } else {
            NEXT
        })
    }
}
