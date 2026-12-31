// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_ExecuteProgram

//! Comparisons (VM-6, VM-7).

use qc_progs::{Progs, Statement};

use super::operand::{bool_slot, read_float, read_slot, read_vec, write_float, write_slot};
use super::{Control, NEXT};
use crate::convert::int_to_float;
use crate::error::{Divergence, RunError};
use crate::exec::Builtins;
use crate::machine::Machine;

/// One of the six float comparisons (VM-6.1).
#[derive(Clone, Copy, Debug)]
pub(super) enum Cmp {
    Eq,
    Ne,
    Le,
    Ge,
    Lt,
    Gt,
}

/// `EQ_F`, `NE_F`, `LE`, `GE`, `LT`, `GT`: write `1.0` or `0.0` by the float comparison
/// (VM-6.1, VM-6.2). All inputs read before `c` is written (VM-6.4).
#[inline(always)]
pub(super) fn float_cmp(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
    cmp: Cmp,
) -> Result<Control, RunError> {
    let a = read_float(machine, progs, st.a)?;
    let b = read_float(machine, progs, st.b)?;
    let result = match cmp {
        // VM-6.1, VM-6.2: EQ_F and NE_F are IEEE 754 == and !=; NaN is unordered, so
        // == is false and != true when either operand is a NaN, and -0 equals +0.
        Cmp::Eq => {
            #[expect(
                clippy::float_cmp,
                reason = "spec VM-6.1, VM-6.2: exact IEEE 754 equality, NaN unordered, as id's C =="
            )]
            let eq = a == b;
            eq
        }
        Cmp::Ne => {
            #[expect(
                clippy::float_cmp,
                reason = "spec VM-6.1, VM-6.2: exact IEEE 754 inequality, NaN unordered, as id's C !="
            )]
            let ne = a != b;
            ne
        }
        // VM-6.1, VM-6.2: the ordered comparisons; a NaN operand makes them false.
        Cmp::Le => a <= b,
        Cmp::Ge => a >= b,
        Cmp::Lt => a < b,
        Cmp::Gt => a > b,
    };
    write_slot(machine, progs, st.c, bool_slot(result))?;
    Ok(NEXT)
}

/// Whether a comparison opcode is the `EQ_` or the `NE_` of its pair (VM-6.3, VM-7).
#[derive(Clone, Copy, Debug)]
pub(super) enum Equality {
    Eq,
    Ne,
}

impl Equality {
    /// The opcode's answer when the operands are, or are not, the same.
    const fn holds(self, same: bool) -> bool {
        match self {
            Self::Eq => same,
            Self::Ne => !same,
        }
    }
}

/// `EQ_V` and `NE_V` (VM-6.3): all three components compared as VM-6.2; `c` may overlap
/// (VM-6.4).
pub(super) fn vector_cmp(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
    equality: Equality,
) -> Result<Control, RunError> {
    let a = read_vec(machine, progs, st.a)?;
    let b = read_vec(machine, progs, st.b)?;
    // VM-6.3: EQ_V is 1.0 when every component is equal as VM-6.2, NE_V is 1.0 when any
    // is unequal; a NaN component makes EQ_V 0.0 and NE_V 1.0.
    #[expect(
        clippy::float_cmp,
        reason = "spec VM-6.3: per-component IEEE 754 equality, NaN unordered, as id's C"
    )]
    let all_equal = a[0] == b[0] && a[1] == b[1] && a[2] == b[2];
    let result = equality.holds(all_equal);
    write_slot(machine, progs, st.c, bool_slot(result))?;
    Ok(NEXT)
}

/// Resolves a string value to its bytes up to NUL, id's `pr_strings + value` (PROGS-11.1).
///
/// VM-7.3: a string value is a string-table offset or a string the engine allocated
/// (PROGS-11.6, EDICT-13.1). A value from 0 to `numstrings - 1` is a table offset; any other
/// value is resolved against the engine-allocated strings the [`Builtins`] dispatch owns
/// (EDICT-13.3), id's `PR_GetString` reading `pr_strings + value` for both. Only a value that
/// is neither a table offset nor an engine string names memory outside both, which is
/// undefined in C; this spec fails it with the VM-19.7 runtime error.
pub(super) fn resolve_string<'a>(
    progs: &'a Progs<'_>,
    builtins: &'a dyn Builtins,
    value: i32,
) -> Result<&'a [u8], ()> {
    // A value from 0 to numstrings - 1 is a table offset (PROGS-11.6). offset 0 is the empty
    // string. The loader terminates every referenced string, but an arbitrary offset into the
    // table must still reach a NUL; progs.string returns None otherwise.
    let numstrings = progs.strings().len();
    match usize::try_from(value) {
        Ok(offset) if offset < numstrings => progs.string(value).ok_or(()),
        // Outside the table: an engine-allocated string (EDICT-13.1, EDICT-13.3), resolved
        // through the dispatch that owns it. id's PR_GetString reads it the same way.
        _ => builtins.engine_string(value).ok_or(()),
    }
}

/// `EQ_S` and `NE_S` (VM-7.1, VM-7.2): compare by content with `strcmp`.
///
/// A string value outside the table is an engine-allocated string resolved through `builtins`
/// (VM-7.3, PROGS-11.6, EDICT-13.1).
pub(super) fn string_cmp(
    machine: &mut Machine,
    progs: &Progs<'_>,
    builtins: &dyn Builtins,
    st: &Statement,
    equality: Equality,
) -> Result<Control, RunError> {
    let a_value = read_slot(machine, progs, st.a)?.as_i32();
    let b_value = read_slot(machine, progs, st.b)?.as_i32();
    let a = resolve_string(progs, builtins, a_value)
        .map_err(|()| machine.divergence(progs, Divergence::BadString { value: a_value }))?;
    let b = resolve_string(progs, builtins, b_value)
        .map_err(|()| machine.divergence(progs, Divergence::BadString { value: b_value }))?;
    match equality {
        // VM-7.1: EQ_S writes 1.0 when the strings are equal.
        Equality::Eq => write_slot(machine, progs, st.c, bool_slot(a == b))?,
        // VM-7.2: NE_S writes strcmp's result as a float: 0.0 when equal, else the first
        // differing byte of a minus that of b as unsigned bytes, the NUL counting as 0.
        Equality::Ne => write_float(machine, progs, st.c, int_to_float(strcmp(a, b)))?,
    }
    Ok(NEXT)
}

/// id's `strcmp` reduced to the byte difference VM-7.2 fixes: 0 when equal, else the first
/// differing byte of `a` minus that of `b` as unsigned bytes, the shorter string's NUL as 0.
pub(crate) fn strcmp(a: &[u8], b: &[u8]) -> i32 {
    let mut i = 0_usize;
    loop {
        let ca = a.get(i).copied();
        let cb = b.get(i).copied();
        match (ca, cb) {
            (None, None) => return 0,
            _ => {
                let va = i32::from(ca.unwrap_or(0));
                let vb = i32::from(cb.unwrap_or(0));
                if va != vb {
                    return va.wrapping_sub(vb);
                }
                if ca.is_none() && cb.is_none() {
                    return 0;
                }
                i = i.wrapping_add(1);
            }
        }
    }
}

/// `EQ_E`, `NE_E`, `EQ_FNC`, `NE_FNC` (VM-7.4): compare the 32-bit patterns, not floats.
pub(super) fn bits_cmp(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
    equality: Equality,
) -> Result<Control, RunError> {
    let a = read_slot(machine, progs, st.a)?;
    let b = read_slot(machine, progs, st.b)?;
    // VM-7.4: EQ_E compares bits; a NaN pattern equals itself, -0 and +0 differ.
    let same = a.bits() == b.bits();
    let result = equality.holds(same);
    write_slot(machine, progs, st.c, bool_slot(result))?;
    Ok(NEXT)
}
