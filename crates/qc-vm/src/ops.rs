// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_ExecuteProgram

//! Executing one statement: the vanilla opcodes of VM-4 to VM-17.
//!
//! Each function here is one case of id's `PR_ExecuteProgram` switch. Every operand is used
//! only as its section names (VM-1.3), every global slot is bounds-checked (VM-1.4), and the
//! arithmetic that id's C does with `+`, `-`, string compares and float-to-int conversions is
//! written out with the wrap, truncation or exact comparison the spec fixes.

mod arithmetic;
mod compare;
mod flow;
mod logic;
mod memory;
mod operand;

use arithmetic::{bitwise, float_binop, mul_fv, mul_v, mul_vf, vector_binop};
pub(crate) use compare::strcmp;
use compare::{Cmp, Equality, bits_cmp, float_cmp, string_cmp, vector_cmp};
use flow::{JumpWhen, branch, done, goto, state};
use logic::{Connective, logical, not_bits, not_float, not_string, not_vector};
use memory::{
    address, load_scalar, load_vector, store_scalar, store_vector, storep_scalar, storep_vector,
};
pub(crate) use operand::{ONE, add_operand, bool_slot, read_slot, write_slot};

use qc_progs::opcode::Opcode;
use qc_progs::{Game, Progs, Statement};

use crate::error::RunError;
use crate::exec::{Builtins, Observer, ServerState};
use crate::machine::Machine;

/// What a statement decided about the next statement (VM-3, VM-13, VM-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    /// Advance to the next statement. `builtin` is set when the statement was a `CALL` that
    /// called a builtin (TRACE-4.3).
    Next {
        /// The builtin number a `CALL` called, if any.
        builtin: Option<u32>,
    },
    /// Jump: the next statement is this absolute index (VM-13).
    Jump(i32),
    /// Return from the current function (VM-16).
    Return,
}

/// `Control::Next` with no builtin.
pub(crate) const NEXT: Control = Control::Next { builtin: None };

/// Executes one statement, id's `PR_ExecuteProgram` switch (VM-4 to VM-17).
#[inline(always)]
pub(crate) fn execute_statement(
    machine: &mut Machine,
    progs: &Progs<'_>,
    server: ServerState,
    builtins: &mut dyn Builtins,
    observer: &mut dyn Observer,
    opcode: Opcode,
    st: &Statement,
) -> Result<Control, RunError> {
    match opcode {
        // VM-4: float arithmetic.
        Opcode::AddF => float_binop(machine, progs, st, |a, b| a + b),
        Opcode::SubF => float_binop(machine, progs, st, |a, b| a - b),
        Opcode::MulF => float_binop(machine, progs, st, |a, b| a * b),
        Opcode::DivF => float_binop(machine, progs, st, |a, b| a / b),

        // VM-5: vector arithmetic.
        Opcode::AddV => vector_binop(machine, progs, st, |a, b| a + b),
        Opcode::SubV => vector_binop(machine, progs, st, |a, b| a - b),
        Opcode::MulV => mul_v(machine, progs, st),
        Opcode::MulFv => mul_fv(machine, progs, st),
        Opcode::MulVf => mul_vf(machine, progs, st),

        // VM-6: float and vector comparisons.
        Opcode::EqF => float_cmp(machine, progs, st, Cmp::Eq),
        Opcode::NeF => float_cmp(machine, progs, st, Cmp::Ne),
        Opcode::Le => float_cmp(machine, progs, st, Cmp::Le),
        Opcode::Ge => float_cmp(machine, progs, st, Cmp::Ge),
        Opcode::Lt => float_cmp(machine, progs, st, Cmp::Lt),
        Opcode::Gt => float_cmp(machine, progs, st, Cmp::Gt),
        Opcode::EqV => vector_cmp(machine, progs, st, Equality::Eq),
        Opcode::NeV => vector_cmp(machine, progs, st, Equality::Ne),

        // VM-7: string, entity and function comparisons.
        Opcode::EqS => string_cmp(machine, progs, &*builtins, st, Equality::Eq),
        Opcode::NeS => string_cmp(machine, progs, &*builtins, st, Equality::Ne),
        Opcode::EqE | Opcode::EqFnc => bits_cmp(machine, progs, st, Equality::Eq),
        Opcode::NeE | Opcode::NeFnc => bits_cmp(machine, progs, st, Equality::Ne),

        // VM-8: logical operators.
        Opcode::NotF => not_float(machine, progs, st),
        Opcode::NotV => not_vector(machine, progs, st),
        Opcode::NotS => not_string(machine, progs, &*builtins, st),
        Opcode::NotEnt => not_bits(machine, progs, st),
        Opcode::NotFnc => not_bits(machine, progs, st),
        Opcode::And => logical(machine, progs, st, Connective::And),
        Opcode::Or => logical(machine, progs, st, Connective::Or),

        // VM-9: bitwise operators.
        Opcode::BitAnd => bitwise(machine, progs, st, Connective::And),
        Opcode::BitOr => bitwise(machine, progs, st, Connective::Or),

        // VM-10: global stores.
        Opcode::StoreF
        | Opcode::StoreS
        | Opcode::StoreEnt
        | Opcode::StoreFld
        | Opcode::StoreFnc => store_scalar(machine, progs, st),
        Opcode::StoreV => store_vector(machine, progs, st),

        // VM-11: entity field loads.
        Opcode::LoadF | Opcode::LoadS | Opcode::LoadEnt | Opcode::LoadFld | Opcode::LoadFnc => {
            load_scalar(machine, progs, st)
        }
        Opcode::LoadV => load_vector(machine, progs, st),

        // VM-12: field addresses and pointer stores.
        Opcode::Address => address(machine, progs, server, st),
        Opcode::StorepF
        | Opcode::StorepS
        | Opcode::StorepEnt
        | Opcode::StorepFld
        | Opcode::StorepFnc => storep_scalar(machine, progs, st),
        Opcode::StorepV => storep_vector(machine, progs, st),

        // VM-13: jumps.
        Opcode::Goto => goto(machine, st),
        Opcode::If => branch(machine, progs, st, JumpWhen::Nonzero),
        Opcode::IfNot => branch(machine, progs, st, JumpWhen::Zero),

        // VM-14: calls.
        Opcode::Call0 => machine.call(progs, server, builtins, observer, st, 0),
        Opcode::Call1 => machine.call(progs, server, builtins, observer, st, 1),
        Opcode::Call2 => machine.call(progs, server, builtins, observer, st, 2),
        Opcode::Call3 => machine.call(progs, server, builtins, observer, st, 3),
        Opcode::Call4 => machine.call(progs, server, builtins, observer, st, 4),
        Opcode::Call5 => machine.call(progs, server, builtins, observer, st, 5),
        Opcode::Call6 => machine.call(progs, server, builtins, observer, st, 6),
        Opcode::Call7 => machine.call(progs, server, builtins, observer, st, 7),
        Opcode::Call8 => machine.call(progs, server, builtins, observer, st, 8),

        // VM-16: returning.
        Opcode::Done | Opcode::Return => done(machine, progs, st),

        // VM-17: STATE; Hexen II's is its own (H2-3.4).
        Opcode::State => match machine.edicts.layout().game() {
            Game::Quake | Game::QuakeWorld => state(machine, progs, st),
            Game::Hexen2 => machine.hexen2_state(progs, st),
        },
    }
}
