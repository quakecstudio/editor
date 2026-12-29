// SPDX-License-Identifier: GPL-3.0-or-later

//! What a key's value is for: naming other entities to set off, or a file.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use qc_codegen::Body;
use qc_codegen::ir::{BodyStatement, Name};
use qc_progs::Op;
use qc_sema::{DefId, DefKind, ModuleIndex};

use super::call::Call;
use super::class::is_load;
use super::{Key, ModuleCode};

/// The builtin a key's value is passed to, which names a file (MAP-8.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileUse {
    /// `changelevel`, which takes a level's name.
    Changelevel,
    /// `precache_model` or `precache_model2`, which take a model's path.
    PrecacheModel,
    /// `precache_sound` or `precache_sound2`, which take a sound's path under `sound/`.
    PrecacheSound,
}

impl FileUse {
    /// The use of the builtin named `name`, when it is one that names a file.
    fn of_builtin(name: &str) -> Option<Self> {
        match name {
            "changelevel" => Some(Self::Changelevel),
            "precache_model" | "precache_model2" => Some(Self::PrecacheModel),
            "precache_sound" | "precache_sound2" => Some(Self::PrecacheSound),
            _ => None,
        }
    }
}

impl Key {
    /// The names of the keys whose value names entities to fire, read from the code of
    /// `module` (MAP-8.8): a field passed to `find` as the value to match
    /// against `targetname`, as `find (world, targetname, self.target)` is, or compared with
    /// `targetname` by `==` or `!=`. Sorted, each once.
    pub fn targeting(module: &ModuleCode<'_>) -> Vec<String> {
        let code = &module.code;
        let index = &module.analysis.index;
        let mut keys = BTreeSet::new();
        for (id, def) in index.definitions() {
            if def.kind != DefKind::Function {
                continue;
            }
            let Some(body) = code.body(id) else {
                continue;
            };
            keys.extend(Self::targeting_in(index, body.statements()));
        }
        keys.into_iter().map(str::to_owned).collect()
    }

    /// The keys that the code `code` of one function names entities to fire by (MAP-8.8).
    pub(super) fn targeting_in<'a>(
        index: &'a ModuleIndex,
        code: &[BodyStatement],
    ) -> BTreeSet<&'a str> {
        let mut keys = BTreeSet::new();
        let field = |name: Option<Name>| loaded_field(index, code, name);
        for call in Call::all(code) {
            let named = |name: Option<Name>| match name {
                Some(Name::Def(id, 0)) => index.def(id).map(|d| d.name.as_str()),
                _ => None,
            };
            if named(call.callee) == Some(FIND)
                && named(call.argument(FIND_FIELD)) == Some(TARGETNAME)
                && let Some(key) = field(call.argument(FIND_MATCH))
            {
                keys.insert(key);
            }
        }
        for statement in code {
            if matches!(statement.op, Op::EqS | Op::NeS) {
                match (field(statement.a), field(statement.b)) {
                    (Some(TARGETNAME), Some(other)) | (Some(other), Some(TARGETNAME))
                        if other != TARGETNAME =>
                    {
                        keys.insert(other);
                    }
                    _ => {}
                }
            }
        }
        keys
    }

    /// The keys whose value names a file, read from the code of `module` (MAP-8.11): a field passed to `changelevel`, `precache_model` or `precache_sound`
    /// (or their `2` forms), as `precache_sound (self.noise1)` is, or stored in a global that
    /// is passed to one, as id's `changelevel_touch` stores `nextmap = self.map` for
    /// `changelevel (nextmap)`. Sorted by key, each with the first use by its order.
    pub fn files(module: &ModuleCode<'_>) -> Vec<(String, FileUse)> {
        let code = &module.code;
        let index = &module.analysis.index;
        let mut keys: BTreeMap<String, FileUse> = BTreeMap::new();
        let mut globals: HashMap<DefId, FileUse> = HashMap::new();
        let add = |keys: &mut BTreeMap<String, FileUse>, key: &str, used: FileUse| {
            let held = keys.entry(key.to_owned()).or_insert(used);
            *held = (*held).min(used);
        };
        let bodies: Vec<&[BodyStatement]> = index
            .definitions()
            .filter(|(_, def)| def.kind == DefKind::Function)
            .filter_map(|(id, _)| code.body(id))
            .map(Body::statements)
            .collect();
        for code in &bodies {
            for call in Call::all(code) {
                let callee = match call.callee {
                    Some(Name::Def(id, 0)) => index.def(id).map(|d| d.name.as_str()),
                    _ => None,
                };
                let Some(used) = callee.and_then(FileUse::of_builtin) else {
                    continue;
                };
                let argument = call.argument(0);
                if let Some(key) = loaded_field(index, code, argument) {
                    add(&mut keys, key, used);
                } else if let Some(Name::Def(global, 0)) = argument
                    && index
                        .def(global)
                        .is_some_and(|def| def.kind == DefKind::Global)
                {
                    let held = globals.entry(global).or_insert(used);
                    *held = (*held).min(used);
                }
            }
        }
        // The global is given the field's value by a store of its load, or, as FTEQCC writes
        // `nextmap = self.map`, by the load itself made straight in it.
        for code in &bodies {
            for (at, statement) in code.iter().enumerate() {
                let (global, made) = match (statement.b, statement.c) {
                    (Some(Name::Def(global, 0)), _) if statement.op.is_vanilla_store() => {
                        (global, statement.a)
                    }
                    (_, Some(Name::Def(global, 0))) => {
                        (global, u32::try_from(at).ok().map(Name::Made))
                    }
                    _ => continue,
                };
                if let Some(&used) = globals.get(&global)
                    && let Some(key) = loaded_field(index, code, made)
                {
                    add(&mut keys, key, used);
                }
            }
        }
        keys.into_iter().collect()
    }
}

/// The field whose load from an entity made the value `name` in `code`, as `self.target` is
/// made; `None` for a value made any other way.
fn loaded_field<'a>(
    index: &'a ModuleIndex,
    code: &[BodyStatement],
    name: Option<Name>,
) -> Option<&'a str> {
    let Name::Made(made) = name? else {
        return None;
    };
    let statement = code.get(usize::try_from(made).ok()?)?;
    if !is_load(statement.op) {
        return None;
    }
    let Some(Name::Def(field, 0)) = statement.b else {
        return None;
    };
    index
        .def(field)
        .filter(|def| def.kind == DefKind::Field)
        .map(|def| def.name.as_str())
}

/// The builtin that finds an entity by a field's value, `find (start, field, match)`.
const FIND: &str = "find";

/// The field a targeting key's value is matched against.
const TARGETNAME: &str = "targetname";

/// The parameter of `find` that is the field to look in, and the one that is the value to
/// match.
const FIND_FIELD: usize = 1;

const FIND_MATCH: usize = 2;
