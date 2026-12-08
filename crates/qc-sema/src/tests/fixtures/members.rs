// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! The members of FTEQCC classes (`docs/spec/dialect-fteqcc.md`, FTEF-9, FTEF-10, FTEF-16.4,
//! FTEF-17): how a class body's labels, constructors, inline bodies and accessor members are
//! read, and which class a member access is resolved in when two classes have a member of the
//! same name.

use crate::resolve::ModuleIndex;
use crate::symbol::DefId;

/// The definition named `name` that is a member of the class named `class`.
pub(in crate::tests) fn member(index: &ModuleIndex, class: &str, name: &str) -> DefId {
    let class = index
        .defs
        .iter()
        .position(|d| d.name == class && d.member_of.is_none())
        .map(DefId::new)
        .expect("the class");
    index
        .defs
        .iter()
        .position(|d| d.name == name && d.member_of == Some(class))
        .map(DefId::new)
        .expect("the member")
}

/// The definition that the reference covering the last byte of the `n`-th occurrence of
/// `needle` in `source` resolves to.
pub(in crate::tests) fn target_of(
    index: &ModuleIndex,
    source: &str,
    needle: &str,
    n: usize,
) -> Option<DefId> {
    let start = last_byte(source, needle, n);
    index
        .refs
        .iter()
        .find(|r| r.location.span.start <= start && start < r.location.span.end)
        .map(|r| r.def)
}

/// The offset of the last byte of the `n`-th occurrence of `needle` in `source`.
pub(in crate::tests) fn last_byte(source: &str, needle: &str, n: usize) -> usize {
    let (at, _) = source.match_indices(needle).nth(n).expect("the needle");
    at.checked_add(needle.len())
        .and_then(|end| end.checked_sub(1))
        .expect("a non-empty needle")
}
