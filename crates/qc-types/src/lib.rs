// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_comp.h, etype_t
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, type_size
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/progs.h, eval_t, EDICT_TO_PROG, PROG_TO_EDICT

//! The eight QuakeC types, the slots their values occupy, and the reserved global slots.
//!
//! A progs.dat stores every global and every entity field as 4-byte slots. This crate names
//! the types a definition can carry (`docs/spec/progs.md`, PROGS-16), says how each type's
//! value sits in its slots (PROGS-17), and gives the fixed slots at the start of the globals
//! that hold a call's return value and parameters (PROGS-18). It does not read files; the
//! progs.dat loader and the VM build on it.

mod etype;
mod number;
mod reference;
mod slot;
mod value;

pub use etype::{DefType, Etype, PROGS_TYPE_COUNT};
pub use number::{Number, NumberType, ValueType};
pub use reference::{EntityRef, FieldRef, FunctionRef, PointerRef, StringRef};
pub use slot::Slot;
pub use value::{TooFewSlots, Value};

#[cfg(test)]
mod tests;

/// Slots a vector occupies: x, y and z.
///
/// `PROGS_VECTOR_SLOTS` in PROGS-16, from `type_size[ev_vector]` in `WinQuake/pr_edict.c`.
pub const PROGS_VECTOR_SLOTS: usize = 3;

/// A 64-bit integer stored in C's `int`: its low 32 bits, as x86-64 truncates a `long` or a
/// `long long`, which the compiler's constant folding and the printf builtins share.
#[must_use]
pub const fn c_int(value: i64) -> i32 {
    let [a, b, c, d, ..] = value.to_le_bytes();
    i32::from_le_bytes([a, b, c, d])
}

/// Global slot 0, which nothing defines.
///
/// `PROGS_OFS_NULL` in PROGS-18, from `OFS_NULL` in `WinQuake/pr_comp.h`.
pub const PROGS_OFS_NULL: u16 = 0;

/// First of the three global slots that hold a function's return value.
///
/// `PROGS_OFS_RETURN` in PROGS-18, from `OFS_RETURN` in `WinQuake/pr_comp.h`.
pub const PROGS_OFS_RETURN: u16 = 1;

/// First global slot of call parameter 0.
///
/// `PROGS_OFS_PARM0` in PROGS-18, from `OFS_PARM0` in `WinQuake/pr_comp.h`.
pub const PROGS_OFS_PARM0: u16 = 4;

/// Global slots set aside for each call parameter, so a vector fits.
///
/// `PROGS_PARM_SLOTS` in PROGS-18, from the comment on `OFS_PARM0` in `WinQuake/pr_comp.h`.
pub const PROGS_PARM_SLOTS: u16 = 3;

/// First global slot after the return value and parameters; the system globals start here.
///
/// `PROGS_RESERVED_OFS` in PROGS-18, from `RESERVED_OFS` in `WinQuake/pr_comp.h`.
pub const PROGS_RESERVED_OFS: u16 = 28;

/// Most parameters a QC function can take.
///
/// `LIMIT_MAX_PARMS` in LIMIT-1, from `MAX_PARMS` in `WinQuake/pr_comp.h`.
pub const LIMIT_MAX_PARMS: u16 = 8;

/// First global slot of call parameter `n`, id's `OFS_PARM0` to `OFS_PARM7`.
///
/// Implements PROGS-18.1: parameter `n` starts at `4 + 3n`. Returns `None` for `n` of
/// [`LIMIT_MAX_PARMS`] or more, since a call has no such parameter (LIMIT-1.4).
#[must_use]
pub const fn ofs_parm(n: u16) -> Option<u16> {
    if n >= LIMIT_MAX_PARMS {
        return None;
    }
    match n.checked_mul(PROGS_PARM_SLOTS) {
        Some(offset) => offset.checked_add(PROGS_OFS_PARM0),
        None => None,
    }
}
