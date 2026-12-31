// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_ExecuteProgram

//! Arithmetic on floats and vectors (VM-4, VM-5), and the bitwise operators (VM-9).

use qc_progs::{Progs, Statement};

use super::logic::Connective;
use super::operand::{add_operand, read_float, read_vec, write_float};
use super::{Control, NEXT};
use crate::convert::{float_to_int, int_to_float};
use crate::error::RunError;
use crate::machine::Machine;

/// `c = f(a, b)` for the float binary opcodes (VM-4.1, VM-4.4): both operands read before `c`
/// is written.
#[inline(always)]
pub(super) fn float_binop(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
    f: impl Fn(f32, f32) -> f32,
) -> Result<Control, RunError> {
    let a = read_float(machine, progs, st.a)?;
    let b = read_float(machine, progs, st.b)?;
    // VM-4.1: IEEE 754 single precision; +, -, * and / on two f32 round once to f32.
    let c = f(a, b);
    write_float(machine, progs, st.c, c)?;
    Ok(NEXT)
}

/// `ADD_V` and `SUB_V`: `c[i] = f(a[i], b[i])` for i = 0, 1, 2 in order, each component read
/// after the previous one's result is written (VM-5.1).
#[inline(always)]
pub(super) fn vector_binop(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
    f: impl Fn(f32, f32) -> f32,
) -> Result<Control, RunError> {
    for i in 0..3_i32 {
        let a = read_float(machine, progs, add_operand(machine, progs, st.a, i)?)?;
        let b = read_float(machine, progs, add_operand(machine, progs, st.b, i)?)?;
        // VM-5.1: each component is one f32 add or subtract (VM-4.1).
        let c = f(a, b);
        write_float(machine, progs, add_operand(machine, progs, st.c, i)?, c)?;
    }
    Ok(NEXT)
}

/// `MUL_V`: the dot product, all six inputs read before the one result is written (VM-5.2).
pub(super) fn mul_v(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let a = read_vec(machine, progs, st.a)?;
    let b = read_vec(machine, progs, st.b)?;
    // VM-5.2: (a0*b0 + a1*b1) + a2*b2, each product and sum rounded to f32, left to right,
    // no fused multiply-add.
    let c = (a[0] * b[0] + a[1] * b[1]) + a[2] * b[2];
    write_float(machine, progs, st.c, c)?;
    Ok(NEXT)
}

/// `MUL_FV`: `c[i] = a * b[i]`, rereading the scalar `a` for each component (VM-5.3).
pub(super) fn mul_fv(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    for i in 0..3_i32 {
        let a = read_float(machine, progs, st.a)?;
        let b = read_float(machine, progs, add_operand(machine, progs, st.b, i)?)?;
        // VM-5.3: id's C f32 multiply, the scalar reread each component.
        let c = a * b;
        write_float(machine, progs, add_operand(machine, progs, st.c, i)?, c)?;
    }
    Ok(NEXT)
}

/// `MUL_VF`: `c[i] = b * a[i]`, rereading the scalar `b` for each component (VM-5.4).
pub(super) fn mul_vf(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    for i in 0..3_i32 {
        let a = read_float(machine, progs, add_operand(machine, progs, st.a, i)?)?;
        let b = read_float(machine, progs, st.b)?;
        // VM-5.4: id's C f32 multiply, the scalar reread each component.
        let c = b * a;
        write_float(machine, progs, add_operand(machine, progs, st.c, i)?, c)?;
    }
    Ok(NEXT)
}

/// `BITAND` and `BITOR` (VM-9): convert each float to an i32 by truncation, AND or OR, convert
/// back to float.
pub(super) fn bitwise(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
    connective: Connective,
) -> Result<Control, RunError> {
    let a = float_to_int(read_float(machine, progs, st.a)?);
    let b = float_to_int(read_float(machine, progs, st.b)?);
    let result = match connective {
        Connective::And => a & b,
        Connective::Or => a | b,
    };
    // VM-9.1: the integer result is converted back to float, rounded to nearest even.
    write_float(machine, progs, st.c, int_to_float(result))?;
    Ok(NEXT)
}
