// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! FTEQCC's state functions: `[frame, next]` headers, frame cycles and `#pragma framerate`
//! (FTEF-14.88, FTEF-18.41 to FTEF-18.43). Each expected body is the pinned FTEQCC's (`fteqcc
//! -Tid`) for the same source, statement for statement and jump for jump; only the numbers of
//! the temporaries differ, and the tests read those from the statements that make them.

use qc_progs::ProgsFile;

use crate::tests::fte_progs;

/// The globals and fields a state function reads.
pub(in crate::tests) const ENTITY: &str = "entity self; float time; .float frame, nextthink, weaponframe;\n\
                      .void() think; float f;\nvoid() a = {};\n";

pub(in crate::tests) fn states(source: &str) -> ProgsFile {
    fte_progs(&format!("{ENTITY}{source}"))
}
