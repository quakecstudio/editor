// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_ExecuteProgram

//! Jumps, calls and returns (VM-13, VM-14, VM-16), and the `STATE` instruction (VM-17).

use qc_edict::system::{SysField, SysGlobal};
use qc_progs::{Game, Progs, Statement};
use qc_types::{EntityRef, PROGS_OFS_RETURN, Slot};

use super::operand::{add_operand, read_slot, write_slot};
use super::{Control, NEXT};
use crate::error::{Divergence, ErrorKind, RunError};
use crate::exec;
use crate::exec::{Builtins, Context, Observer, ServerState};
use crate::machine::Machine;

/// `GOTO` (VM-13.1): next statement is the current one plus the signed offset `a`.
pub(super) fn goto(machine: &Machine, st: &Statement) -> Result<Control, RunError> {
    Ok(Control::Jump(machine.xstatement.wrapping_add(st.a)))
}

/// When a conditional jump jumps: `IF` on a non-zero pattern, `IFNOT` on zero (VM-13.2).
#[derive(Clone, Copy, Debug)]
pub(super) enum JumpWhen {
    Nonzero,
    Zero,
}

impl JumpWhen {
    const fn jumps(self, nonzero: bool) -> bool {
        match self {
            Self::Nonzero => nonzero,
            Self::Zero => !nonzero,
        }
    }
}

/// `IF` and `IFNOT` (VM-13.2, VM-13.3): test the 32-bit pattern in `a`, jump by `b`.
pub(super) fn branch(
    machine: &Machine,
    progs: &Progs<'_>,
    st: &Statement,
    when: JumpWhen,
) -> Result<Control, RunError> {
    let value = read_slot(machine, progs, st.a)?;
    // VM-13.3: the test is on the 32-bit pattern, so -0.0 and every NaN are true.
    let nonzero = value.bits() != 0;
    if when.jumps(nonzero) {
        Ok(Control::Jump(machine.xstatement.wrapping_add(st.b)))
    } else {
        Ok(NEXT)
    }
}

impl Machine {
    /// `CALL0` to `CALL8` (VM-14): call the function in `a` with `argc` arguments.
    pub(super) fn call(
        &mut self,
        progs: &Progs<'_>,
        server: ServerState,
        builtins: &mut dyn Builtins,
        observer: &mut dyn Observer,
        st: &Statement,
        argc: usize,
    ) -> Result<Control, RunError> {
        let game = self.edicts.layout().game();
        // H2-3.3: Hexen II's CALL1 to CALL8 first copy b and c to the first two parameters.
        match game {
            Game::Hexen2 => self.hexen2_call_operands(progs, st, argc)?,
            Game::Quake | Game::QuakeWorld => {}
        }
        let index = read_slot(self, progs, st.a)?.as_i32();
        // VM-14.1: set pr_argc to the number in the opcode name.
        self.argc = argc;

        // VM-14.2: a function index of 0 fails with NULL function.
        if index == 0 {
            return Err(self.run_error(progs, ErrorKind::NullCallFunction));
        }
        // VM-14.3: a negative index or one not less than numfunctions fails.
        let Some(function) = exec::function_at(progs, index) else {
            return Err(self.divergence(progs, Divergence::CallOutOfRange { index }));
        };

        match function.builtin_number() {
            Some(number) => {
                // VM-14.7: a builtin; its number is -first_statement, below the table's limit.
                let limit = builtins.limit(game);
                let valid = u32::try_from(number)
                    .ok()
                    .filter(|n| limit.is_none_or(|limit| *n < limit));
                let Some(number) = valid else {
                    // H2-3.2: Hexen II's message prints the number.
                    let kind = match game {
                        Game::Quake | Game::QuakeWorld => ErrorKind::BadBuiltin,
                        Game::Hexen2 => ErrorKind::BadBuiltinNumber { number },
                    };
                    return Err(self.run_error(progs, kind));
                };
                if number == 0 {
                    // LIMIT-5.2: builtin 0 cannot be called; but first_statement 0 is not
                    // negative, so builtin_number never returns 0. Reject defensively.
                    return Err(self.run_error(progs, ErrorKind::BadBuiltin));
                }
                // VM-14.7: call the builtin directly; no frame, no locals, no parameter copy.
                let mut context = Context {
                    machine: self,
                    progs,
                    server,
                    observer,
                };
                builtins.call(number, &mut context)?;
                Ok(Control::Next {
                    builtin: Some(number),
                })
            }
            None => {
                // VM-14.5: a QC function is entered; execution continues at its first_statement.
                exec::enter_function(self, progs, index, &function)?;
                Ok(NEXT)
            }
        }
    }
}

/// `DONE` and `RETURN` (VM-16.1, VM-16.2, VM-16.5): copy a, a+1, a+2 to OFS_RETURN, one slot
/// at a time in order, bit-exact.
pub(super) fn done(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let ret = i32::from(PROGS_OFS_RETURN);
    for i in 0..3_i32 {
        let value = read_slot(machine, progs, add_operand(machine, progs, st.a, i)?)?;
        write_slot(machine, progs, add_operand(machine, progs, ret, i)?, value)?;
    }
    Ok(Control::Return)
}

/// `STATE` (VM-17): set the entity in `self`'s nextthink, frame and think fields.
pub(super) fn state(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    // VM-17.4, QW-1.5: self, time, frame, think and nextthink at the slots of the progs' game,
    // progdefs.q1's for Quake.
    let defs = machine.edicts.layout().system_defs();
    let global = |var: SysGlobal| {
        defs.global_slot(var)
            .and_then(|slot| i32::try_from(slot).ok())
    };
    let [field_frame, field_think, field_nextthink] =
        [SysField::Frame, SysField::Think, SysField::Nextthink].map(|var| defs.field_slot(var));
    let (Some(self_slot), Some(time_slot)) =
        (global(SysGlobal::SelfEntity), global(SysGlobal::Time))
    else {
        return Err(machine.divergence(progs, Divergence::StateSelf));
    };
    // VM-17.1: STATE acts on the entity in the global self (slot 28).
    let self_value = read_slot(machine, progs, self_slot)?.as_i32();
    let number = machine
        .edicts
        .num_for_edict(EntityRef::from_bits(self_value))
        .map_err(|_| machine.divergence(progs, Divergence::StateSelf))?;

    // VM-17.1: nextthink = (float)((double)time + 0.1), 0.1 the double.
    let time = read_slot(machine, progs, time_slot)?.as_f32();
    let next_think = state_think_time(time);
    // A progs with fewer fields than nextthink, frame or think has nowhere to write them; the
    // write is dropped.
    if let Some(slot) = field_nextthink {
        let _written = machine
            .edicts
            .set_field(number, slot, Slot::from_f32(next_think));
    }

    // VM-17.2: frame = a's float only when a != frame as VM-6.2 compares.
    let a = read_slot(machine, progs, st.a)?;
    let frame_now = field_frame
        .and_then(|slot| machine.edicts.field(number, slot))
        .unwrap_or(Slot::ZERO);
    // VM-17.2: set frame only when the new float is not equal to the current frame; -0
    // equals +0, a NaN new value is not equal to anything so it is written.
    #[expect(
        clippy::float_cmp,
        reason = "spec VM-17.2: id's C if (ed->v.frame != a->_float), an exact IEEE comparison"
    )]
    let differs = a.as_f32() != frame_now.as_f32();
    if let (true, Some(slot)) = (differs, field_frame) {
        let _written = machine.edicts.set_field(number, slot, a);
    }

    // VM-17.3: think = the 32-bit pattern in b, a function index, not checked.
    let b = read_slot(machine, progs, st.b)?;
    if let Some(slot) = field_think {
        let _written = machine.edicts.set_field(number, slot, b);
    }
    Ok(NEXT)
}

/// `(float)((double)time + 0.1)`, 0.1 the double nearest to 0.1 (VM-17.1): the next think's
/// time `OP_STATE` stores, named so the `#[expect]` for its rounding to `f32` stands on this one
/// conversion rather than on the whole of the opcode.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec VM-17.1: id's C (float)((double)time + 0.1); the double sum is rounded to f32 as the field stores a float"
)]
fn state_think_time(time: f32) -> f32 {
    (f64::from(time) + VM_STATE_THINK_INTERVAL) as f32
}

/// The think interval VM-17.1 fixes, `0.1` as a double.
///
/// `VM_STATE_THINK_INTERVAL` in VM-17 (`docs/spec/vm.md`).
const VM_STATE_THINK_INTERVAL: f64 = 0.1;
