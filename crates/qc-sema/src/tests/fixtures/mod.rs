// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.

pub(in crate::tests) mod aggregates;
pub(in crate::tests) mod calls;
pub(in crate::tests) mod casts;
pub(in crate::tests) mod classes;
pub(in crate::tests) mod definitions;
pub(in crate::tests) mod dialect;
pub(in crate::tests) mod dialect_builtins;
pub(in crate::tests) mod dialect_full;
pub(in crate::tests) mod dialect_resolution;
pub(in crate::tests) mod dialect_statements;
pub(in crate::tests) mod emulation;
pub(in crate::tests) mod expansion;
pub(in crate::tests) mod initialiser_uses;
pub(in crate::tests) mod keywords;
pub(in crate::tests) mod members;
pub(in crate::tests) mod operators;
pub(in crate::tests) mod passes;
pub(in crate::tests) mod pointers;
pub(in crate::tests) mod properties;
pub(in crate::tests) mod resolution;
pub(in crate::tests) mod reviewer;
pub(in crate::tests) mod shapes;
pub(in crate::tests) mod statements;
pub(in crate::tests) mod terms;
pub(in crate::tests) mod tree;
pub(in crate::tests) mod type_declarations;
pub(in crate::tests) mod vanilla_checks;
