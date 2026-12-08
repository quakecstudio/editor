// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! The statements a body is lowered to, by function: the order of its opcodes, the names its
//! operands are, and what it makes between them.

use std::ops::Deref;

use qc_sema::{Db, DefId, DefKind, FileId, ModuleIndex};
use qc_syntax::Dialect;

use crate::ir::{Effect, Name};
use crate::lower::{Body, Code};

/// A module of one file and the code each of its bodies is lowered to.
pub(in crate::tests) struct Module {
    pub(in crate::tests) index: ModuleIndex,
    pub(in crate::tests) code: Code,
}

impl Module {
    /// `source` as one file under `dialect`, unexpanded, so that offsets are the source's.
    pub(in crate::tests) fn of(source: &str, dialect: Dialect) -> Self {
        let mut db = Db::new();
        db.set_dialect(dialect);
        db.set_file_text(FileId::new(0), source.as_bytes().to_vec());
        let index = ModuleIndex::clone(&db.module_index(&[FileId::new(0)]));
        let code = Code::of(&index, dialect);
        Self { index, code }
    }

    /// `source` under id's `qcc`.
    pub(in crate::tests) fn vanilla(source: &str) -> Self {
        Self::of(source, Dialect::Vanilla)
    }

    /// `source` under FTEQCC.
    pub(in crate::tests) fn fteqcc(source: &str) -> Self {
        Self::of(source, Dialect::Fteqcc)
    }

    /// The first definition named `name`.
    pub(in crate::tests) fn id(&self, name: &str) -> DefId {
        self.index
            .definitions()
            .find(|(_, def)| def.name == name)
            .map(|(id, _)| id)
            .unwrap()
    }

    /// The lowered body of `function`.
    pub(in crate::tests) fn code(&self, function: DefId) -> &Body {
        self.code.body(function).unwrap()
    }

    /// Each local `body` declares, in order, with the index of the statement it is declared
    /// before.
    pub(in crate::tests) fn locals(&self, body: &Body) -> Vec<(u32, DefId)> {
        body.effects()
            .iter()
            .filter_map(|&(at, effect)| match effect {
                Effect::Make(Name::Def(id, 0))
                    if self.index.def(id).is_some_and(|d| d.kind == DefKind::Local) =>
                {
                    Some((at, id))
                }
                _ => None,
            })
            .collect()
    }
}

impl Deref for Module {
    type Target = ModuleIndex;

    fn deref(&self) -> &ModuleIndex {
        &self.index
    }
}
