// SPDX-License-Identifier: GPL-3.0-or-later

//! The full FTEQCC dialect's declarations, types and terms (`docs/spec/dialect-fteqcc.md`).
//!
//! FTEQCC's `QCC_PR_ParseType` knows every type name when it parses, so it can tell a type
//! from a value; this parser runs before names are known, so it decides by shape. At file level
//! every declaration starts with qualifiers and a type, and any name that is not a statement
//! word may be a type (FTEF-15.1). In a body a statement is a declaration when it starts with a
//! qualifier, a type word, or a name followed by a name, `*` and a name, or a parameter list and
//! a name (FTEF-16.1). Each rule is the parse-time shape of what FTEQCC decides by type, so no
//! program FTEQCC accepts is read another way.

mod accessor;
mod class;
mod lookahead;
mod operand;
mod param;
mod qualifier;
mod state;
mod statement;
mod type_name;
