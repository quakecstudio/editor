// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! What the index records of arrays, structs, named types and enum values for a compiler.

use crate::resolve::ModuleIndex;
use crate::symbol::DefId;
use crate::ty::Type;

/// The definition named `name`.
pub(in crate::tests) fn def(index: &ModuleIndex, name: &str) -> DefId {
    let at = index.defs.iter().position(|d| d.name == name).unwrap();
    DefId::new(at)
}

pub(in crate::tests) fn named(name: &str) -> Type {
    Type::Named(name.into())
}
