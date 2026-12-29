// SPDX-License-Identifier: GPL-3.0-or-later

//! Where each of Quake's variables is in another game, worked out while the crate is built.

use super::SysVar;

/// Whether two names are the same bytes, in const evaluation.
const fn same_name(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a, b) {
            ([], []) => return true,
            ([x, rest_a @ ..], [y, rest_b @ ..]) if *x == *y => {
                a = rest_a;
                b = rest_b;
            }
            _ => return false,
        }
    }
}

/// The slot of the variable named `name` in `table`, if it has one.
pub(super) const fn slot_named(table: &[SysVar], name: &str) -> Option<usize> {
    let mut rest = table;
    while let [var, tail @ ..] = rest {
        if same_name(var.name, name) {
            return Some(var.slot);
        }
        rest = tail;
    }
    None
}

/// For each variable of `quake`, indexed by its slot there, the slot of the same name in
/// `game`: how id's compiler lays out each game's own `progdefs.h` struct, by member name.
#[expect(
    clippy::indexing_slicing,
    reason = "const evaluation only: a Quake slot past N fails the build, never a run"
)]
pub(super) const fn slots_by_name<const N: usize>(
    quake: &[SysVar],
    game: &[SysVar],
) -> [Option<usize>; N] {
    let mut slots = [None; N];
    let mut rest = quake;
    while let [var, tail @ ..] = rest {
        slots[var.slot] = slot_named(game, var.name);
        rest = tail;
    }
    slots
}
