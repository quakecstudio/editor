// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Resolution of the full FTEQCC dialect (`docs/spec/dialect-fteqcc.md`, FTEF-17): classes and
//! their members, type names, intrinsics, and the redeclaration and undefined-function rules
//! FTEQCC applies.

use crate::resolve::ModuleIndex;
use crate::symbol::DefId;

/// The definitions named `name`, in order.
pub(in crate::tests) fn defs_named(index: &ModuleIndex, name: &str) -> Vec<DefId> {
    index
        .defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.name == name)
        .map(|(i, _)| DefId::new(i))
        .collect()
}

/// The definition each use of `name` in `source` resolves to, in order of the uses.
pub(in crate::tests) fn targets(index: &ModuleIndex, source: &str, name: &str) -> Vec<DefId> {
    let mut out = Vec::new();
    for (offset, _) in source.match_indices(name) {
        let boundary = |b: Option<u8>| b.is_none_or(|b| !(b.is_ascii_alphanumeric() || b == b'_'));
        let before = offset
            .checked_sub(1)
            .and_then(|i| source.as_bytes().get(i).copied());
        let after = offset
            .checked_add(name.len())
            .and_then(|i| source.as_bytes().get(i).copied());
        if !boundary(before) || !boundary(after) {
            continue;
        }
        if let Some(r) = index.refs.iter().find(|r| r.location.span.start == offset) {
            out.push(r.def);
        }
    }
    out
}

pub(in crate::tests) const CLASSES: &str = "\
entity self;
.float health;
.void() think;
float time;
entity() spawn = #14;
class Base
{
\tfloat m_flBase;
\tvirtual void Spawned(void);
\tnonvirtual void Helper(void);
};
class Thing : Base
{
\tvoid Thing(void);
\tfloat m_flTime;
\tvirtual void Spawned(void);
\tstatic Thing Make(void);
};
void Base::Spawned(void) { this.m_flBase = 1; };
void Base::Helper(void) { };
void Thing::Thing(void) { this.m_flTime = time; this.m_flBase = 2; };
void Thing::Spawned(void) { super::Spawned(); Helper(); think = Base::Helper; };
Thing Thing::Make(void) { Thing t = spawn(Thing); t.m_flTime = 3; t.health = 1; return t; };
void() user = { Thing t = Thing::Make(); t.Spawned(); ((Thing)self).m_flTime = 4; };
";
