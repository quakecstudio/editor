// SPDX-License-Identifier: GPL-3.0-or-later

//! The entity classes a QuakeC module defines, read from its spawn functions (P5-03, MAP-1),
//! and their export as an FGD file for other map editors.
//!
//! The engine spawns a map's entity by calling the function its `classname` names, with `self`
//! the entity, after setting each key that names a field (EDICT-8.2, EDICT-8.5, EDICT-8.6). So a
//! class is a `void()` function with a body, and its keys are the fields its code reads from
//! `self`. A function is taken as a class when a `/*QUAKED name ...*/` comment documents it,
//! the convention id's code and the editors after it use, or when nothing in the module names
//! it and its code reads or writes a field of `self`: only the engine calls it then, by name.
//! The engine's other entry points (EDICT-9.1) are left out.
//!
//! What each class reads comes from each body as `qc-codegen` lowers it (`qc_codegen::Code`),
//! so it is the code as the compiler generates it, through its own body, the functions it calls
//! and the functions it stores in a field of `self` (its `use`, `touch` or `think`):
//!
//! - a key is a field loaded from `self`, with the field's type;
//! - a key's default is a constant the class's own body stores into the field after loading it,
//!   `if (!self.wait) self.wait = 1;`;
//! - a spawnflag is a constant `self.spawnflags` is masked with, named by the constant's
//!   definition or else by the comment's flag at that bit;
//! - the model is the string the class passes to `setmodel`, and the size the vectors it passes
//!   to `setsize`; a class that passes `self.model` to `setmodel` is a brush entity;
//! - the shift is the constant vector the class's own body adds to `self.origin`;
//! - a class is static when its own body calls `makestatic`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use qc_codegen::ir::{BodyStatement, ImmediateKind, Name};
use qc_codegen::{Body, Code};
use qc_progs::Op;
use qc_sema::{
    Db, DefId, DefKind, Definition, ModuleAnalysis, ModuleIndex, ModuleInput, SimpleType, Type,
};

/// The functions the engine calls by name that are not spawn functions (EDICT-9.1).
const ENTRY_POINTS: [&str; 9] = [
    "StartFrame",
    "PlayerPreThink",
    "PlayerPostThink",
    "SetNewParms",
    "ClientConnect",
    "PutClientInServer",
    "ClientKill",
    "SetChangeParms",
    "ClientDisconnect",
];

/// The global the engine sets to the entity it spawns (EDICT-8.6).
const SELF: &str = "self";
/// The field a map's flags are in (EDICT-8.4).
const SPAWNFLAGS: &str = "spawnflags";
/// The field the engine reads the class from (EDICT-8.5), which every entity has.
const CLASSNAME: &str = "classname";
/// The field a brush entity's model is in.
const MODEL: &str = "model";
/// The builtin that sets a model.
const SETMODEL: &str = "setmodel";
/// The field an entity's place is in.
const ORIGIN: &str = "origin";
/// The builtin that sets a size.
const SETSIZE: &str = "setsize";
/// The builtin that sends an entity to the clients once and frees it (BUILTIN-12.8).
const MAKESTATIC: &str = "makestatic";

/// One entity class: a spawn function and what it reads.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityClass {
    /// The classname, the spawn function's name (EDICT-8.5).
    pub name: String,
    /// The spawn function.
    pub function: DefId,
    /// Why the function is taken as a spawn function.
    pub found: Found,
    /// Whether it is a point or a brush entity.
    pub shape: Shape,
    /// The colour its comment gives, each component 0 to 1.
    pub color: Option<[f32; 3]>,
    /// The box its comment gives, or else the one it passes to `setsize`.
    pub size: Option<[[f32; 3]; 2]>,
    /// The model it passes to `setmodel`.
    pub model: Option<String>,
    /// How far its spawn function moves its origin from where the map puts it, when it adds a
    /// constant vector to `self.origin`, as id's `info_teleport_destination` raises itself
    /// with `self.origin = self.origin + '0 0 27'`.
    pub shift: Option<[f32; 3]>,
    /// Whether its entity stays in the world or its spawn function makes it static.
    pub placement: Placement,
    /// Its comment's text after the first line, each line trimmed.
    pub doc: Vec<String>,
    /// The keys it reads, by name; `spawnflags` is [`Self::spawnflags`].
    pub keys: Vec<Key>,
    /// The keys that the functions it names, and those they name, fire entities by, sorted
    /// (MAP-8.8).
    pub fires: Vec<String>,
    /// The spawnflags it tests or its comment names, by value.
    pub spawnflags: Vec<SpawnFlag>,
}

/// Why a function is taken as a spawn function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// A `/*QUAKED*/` comment documents it.
    Documented,
    /// Nothing in the module names it, and it reads or writes a field of `self`.
    Unreferenced,
}

/// Whether a class is placed at a point or made of the brushes it is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A point entity.
    Point,
    /// A brush entity: its comment has `?` for a size, or it sets its model from `self.model`.
    Brush,
}

/// Whether a class's entity stays in the world once spawned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// It stays, and is moved, touched and collided with.
    #[default]
    Live,
    /// Its own spawn function passes it to `makestatic`, which sends it to the clients and frees
    /// it (BUILTIN-12.8), as id's torches are: nothing in the world is left to be stuck.
    Static,
}

/// A key a class reads: a field of `self`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The field's name.
    pub name: String,
    /// The field's type.
    pub ty: KeyType,
    /// The value the class gives it when the map does not, as a map writes it.
    pub default: Option<String>,
    /// What the class's `/*QUAKED*/` comment says of it: the text after the key's quoted name
    /// on its line, or when that is empty the lines under it up to the next quoted name.
    pub comment: Option<String>,
    /// The values the comment numbers for it, in its order (`"sounds"`, then `1) stone`).
    pub choices: Vec<Choice>,
}

/// A value a class's comment numbers for a key, and what it says the value is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The value, as the map writes it: `1`.
    pub value: String,
    /// What the comment calls it: `stone`.
    pub name: String,
}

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

/// The type of a key, the field's (EDICT-8.2 converts the value by it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyType {
    /// A float.
    Float,
    /// A vector.
    Vector,
    /// A string.
    String,
    /// An entity, by its number.
    Entity,
    /// A function, by its name.
    Function,
    /// Any other type.
    Other,
}

/// A spawnflag a class tests or its comment names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnFlag {
    /// The flag's value, a power of two.
    pub value: u32,
    /// Its name: the constant the class masks with, or else its comment's word for it.
    pub name: Option<String>,
}

/// A `/*QUAKED*/` comment.
#[derive(Clone, Debug, Default, PartialEq)]
struct Quaked {
    color: Option<[f32; 3]>,
    size: Option<[[f32; 3]; 2]>,
    brush: bool,
    flags: Vec<String>,
    doc: Vec<String>,
}

impl Quaked {
    /// What the comment's text says of the key `name`, written as id's comments write it: the
    /// key quoted at the start of a line, then its meaning (`"wait" wait before returning`);
    /// when nothing follows the name, the lines under it, joined by `; `, up to the next line
    /// that starts with a quoted name or a blank line (`"sounds"`, then `1) stone`, ...).
    fn key_comment(&self, name: &str) -> Option<String> {
        let quoted = format!("\"{name}\"");
        let mut lines = self.doc.iter();
        let first = lines.find_map(|line| line.strip_prefix(quoted.as_str()))?;
        let first = first.trim();
        if !first.is_empty() {
            return Some(first.to_owned());
        }
        let under: Vec<&str> = lines
            .map(String::as_str)
            .take_while(|line| !line.is_empty() && !line.starts_with('"'))
            .collect();
        (!under.is_empty()).then(|| under.join("; "))
    }

    /// The values the comment numbers for the key `name`: the lines `n) what` straight under
    /// the first line that quotes the name, as id's comments write them under `"sounds"` or
    /// `Set "sounds" to one of the following:`, up to the first line that is not one.
    fn key_choices(&self, name: &str) -> Vec<Choice> {
        let quoted = format!("\"{name}\"");
        for (at, line) in self.doc.iter().enumerate() {
            if !line.contains(quoted.as_str()) {
                continue;
            }
            let choices: Vec<Choice> = self
                .doc
                .iter()
                .skip(at.saturating_add(1))
                .map_while(|line| Choice::of_line(line))
                .collect();
            if !choices.is_empty() {
                return choices;
            }
        }
        Vec::new()
    }
}

impl Choice {
    /// The choice a comment's line `n) what` gives: a whole number, `)`, and a name.
    fn of_line(line: &str) -> Option<Self> {
        let (value, name) = line.trim().split_once(')')?;
        let value = value.trim();
        let name = name.trim();
        (value.parse::<i32>().is_ok() && !name.is_empty()).then(|| Self {
            value: value.to_owned(),
            name: name.to_owned(),
        })
    }
}

/// A module resolved and each of its functions lowered once, for every reader of its entities
/// to share.
pub struct ModuleCode<'db> {
    db: &'db Db,
    input: &'db ModuleInput,
    analysis: Rc<ModuleAnalysis>,
    code: Code,
}

impl<'db> ModuleCode<'db> {
    /// The module `input` names in `db`, resolved and lowered.
    pub fn of(db: &'db mut Db, input: &'db ModuleInput) -> Self {
        let dialect = db.dialect();
        let analysis = db.analyze_module(input);
        let code = Code::of(&analysis.index, dialect);
        Self {
            db,
            input,
            analysis,
            code,
        }
    }

    /// The resolved module.
    #[must_use]
    pub fn index(&self) -> &ModuleIndex {
        &self.analysis.index
    }
}

impl EntityClass {
    /// The entity classes of `module`, by classname.
    pub fn of_module(module: &ModuleCode<'_>) -> Vec<Self> {
        let ModuleCode {
            db,
            input,
            analysis,
            code,
        } = module;
        let mut comments = BTreeMap::new();
        let mut constants = HashMap::new();
        for &file in &input.compiled {
            for (name, comment) in quaked_comments(db.file_text(file)) {
                comments.entry(name).or_insert(comment);
            }
        }
        for def in analysis.index.defs() {
            if def.kind != DefKind::Global || !def.initialized {
                continue;
            }
            let text = db.file_text(def.location.file);
            if let Some(value) = text.get(def.location.span.end..).and_then(literal_after) {
                constants.entry(def.name.clone()).or_insert(value);
            }
        }
        let vectors = analysis
            .index
            .defs()
            .iter()
            .filter(|def| KeyType::of(&def.ty) == KeyType::Vector)
            .map(|def| def.name.clone())
            .collect();
        Classes {
            index: &analysis.index,
            code,
            constants: &constants,
            vectors,
        }
        .find(&comments)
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
    fn targeting_in<'a>(index: &'a ModuleIndex, code: &[BodyStatement]) -> BTreeSet<&'a str> {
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
                    (Some(Name::Def(global, 0)), _) if is_store(statement.op) => {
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
/// The parameter of `setmodel` that is the model.
const SETMODEL_MODEL: usize = 1;

/// A call a body makes, with what each parameter slot holds when it is made (QC-18.3).
struct Call {
    /// The function called.
    callee: Option<Name>,
    /// What each slot holds, by its number; none for a slot nothing was put in since the
    /// call before.
    arguments: Vec<Option<Name>>,
}

impl Call {
    /// Every call of `code`, in order. A slot is filled in one of three ways: a store into
    /// it, a statement that makes its value straight in it, which is then
    /// [`Name::Made`] of that statement, as FTEQCC's `LOAD_S self, target, parm2` is, or the
    /// call's own operands, the first two arguments of `CALL1H` to `CALL8H` (FTEF-32.19).
    fn all(code: &[BodyStatement]) -> Vec<Self> {
        let mut slots: Vec<Option<Name>> = Vec::new();
        let put = |slots: &mut Vec<Option<Name>>, slot: usize, name: Option<Name>| {
            if slots.len() <= slot {
                slots.resize(slot.saturating_add(1), None);
            }
            if let Some(held) = slots.get_mut(slot) {
                *held = name;
            }
        };
        let mut calls = Vec::new();
        for (at, statement) in code.iter().enumerate() {
            if is_call(statement.op) {
                for (slot, name) in statement.operand_arguments() {
                    put(&mut slots, slot, name);
                }
                calls.push(Self {
                    callee: statement.a,
                    arguments: std::mem::take(&mut slots),
                });
            } else if let Some(Name::Parameter(slot)) = statement.b
                && is_store(statement.op)
            {
                put(&mut slots, usize::from(slot), statement.a);
            } else if let Some(Name::Parameter(slot)) = statement.c {
                let made = u32::try_from(at).ok().map(Name::Made);
                put(&mut slots, usize::from(slot), made);
            }
        }
        calls
    }

    /// What the slot `slot` holds.
    fn argument(&self, slot: usize) -> Option<Name> {
        self.arguments.get(slot).copied().flatten()
    }
}

/// What reading the classes needs.
struct Classes<'a> {
    index: &'a ModuleIndex,
    /// Each function's code as the compiler generates it.
    code: &'a Code,
    /// Each name's literal initialiser, the first declared.
    constants: &'a HashMap<String, Arg>,
    /// The names of the vector fields.
    vectors: HashSet<String>,
}

impl Classes<'_> {
    /// Every class, by classname.
    fn find(&self, comments: &BTreeMap<String, Quaked>) -> Vec<EntityClass> {
        let named: HashSet<DefId> = self.index.refs().iter().map(|r| r.def).collect();
        let mut classes = Vec::new();
        let mut seen = HashSet::new();
        for (id, def) in self.index.definitions() {
            if def.kind != DefKind::Function || !is_spawn(&def.ty) || !seen.insert(&def.name) {
                continue;
            }
            let Some(body) = self.code.body(id) else {
                continue;
            };
            let found = if comments.contains_key(&def.name) {
                Found::Documented
            } else if !named.contains(&id)
                && !ENTRY_POINTS.contains(&def.name.as_str())
                && self.touches_self(body)
            {
                Found::Unreferenced
            } else {
                continue;
            };
            let comment = comments.get(&def.name).cloned().unwrap_or_default();
            classes.push(self.class(id, &def.name, found, body, comment));
        }
        classes.sort_by(|a, b| a.name.cmp(&b.name));
        classes
    }

    /// The class of the spawn function `id`.
    fn class(
        &self,
        id: DefId,
        name: &str,
        found: Found,
        body: &Body,
        comment: Quaked,
    ) -> EntityClass {
        let mut flags: BTreeMap<u32, Option<String>> = BTreeMap::new();
        for (bit, word) in comment.flags.iter().enumerate() {
            let value = u32::try_from(bit)
                .ok()
                .and_then(|bit| 1_u32.checked_shl(bit));
            if let Some(value) = value
                && is_flag_name(word)
            {
                flags.insert(value, Some(word.clone()));
            }
        }
        let mut brush = comment.brush;
        let spawning: HashSet<DefId> = self.reachable(id, Follow::Calls).into_iter().collect();
        // Each field read while spawning or later, and written while spawning or at all.
        let mut read_spawning: BTreeMap<String, KeyType> = BTreeMap::new();
        let mut read_later: BTreeMap<String, KeyType> = BTreeMap::new();
        let mut written_spawning: HashSet<String> = HashSet::new();
        let mut written: HashSet<String> = HashSet::new();
        let mut fires: BTreeSet<&str> = BTreeSet::new();
        for function in self.reachable(id, Follow::Named) {
            let code = self.code.body(function);
            fires.extend(
                code.into_iter()
                    .flat_map(|code| Key::targeting_in(self.index, code.statements())),
            );
        }
        for function in self.reachable(id, Follow::CallsAndStored) {
            let Some(code) = self.code.body(function) else {
                continue;
            };
            let at_spawn = spawning.contains(&function);
            for statement in code.statements() {
                let builtin = self
                    .builtin_writes(statement)
                    .iter()
                    .map(|f| (*f).to_owned());
                if at_spawn {
                    written_spawning.extend(builtin.clone());
                }
                written.extend(builtin);
                let Some(field) = self.self_field(statement) else {
                    continue;
                };
                let (name, ty) = self.key_of(field);
                if is_load(statement.op) {
                    let reads = if at_spawn {
                        &mut read_spawning
                    } else {
                        &mut read_later
                    };
                    reads.entry(name).or_insert(ty);
                } else if statement.op == Op::Address {
                    if at_spawn {
                        written_spawning.insert(name.clone());
                    }
                    written.insert(name);
                }
            }
            for (value, constant) in self.masks(code.statements()) {
                let entry = flags.entry(value).or_insert(None);
                if constant.is_some() {
                    *entry = constant;
                }
            }
            brush |= self.sets_model_from_self(code.statements());
        }
        let mut defaults: HashMap<String, String> = HashMap::new();
        for (field, value) in self.defaults(body) {
            defaults.entry(field).or_insert(value);
        }
        // A key is a field the map's value reaches: read while spawning and not written then,
        // unless the class gives it a default, or read later and never written by the class.
        let mut keys: BTreeMap<String, KeyType> = BTreeMap::new();
        for (name, ty) in read_spawning {
            if !written_spawning.contains(&name) || defaults.contains_key(&name) {
                keys.insert(name, ty);
            }
        }
        for (name, ty) in read_later {
            if !written.contains(&name) {
                keys.entry(name).or_insert(ty);
            }
        }
        let keys: Vec<Key> = keys
            .into_iter()
            .filter(|(name, ty)| {
                name != CLASSNAME
                    && name != SPAWNFLAGS
                    && !matches!(ty, KeyType::Function | KeyType::Entity)
            })
            .map(|(name, ty)| Key {
                default: defaults.get(&name).cloned(),
                comment: comment.key_comment(&name),
                choices: comment.key_choices(&name),
                name,
                ty,
            })
            .collect();
        let calls = self.calls(body);
        let model = calls
            .iter()
            .find(|(callee, _)| callee == SETMODEL)
            .and_then(|(_, args)| args.get(1).cloned().flatten())
            .and_then(|arg| match arg {
                Arg::String(text) => Some(text),
                Arg::Float(_) | Arg::Vector(_) => None,
            });
        let size = comment.size.or_else(|| {
            calls
                .iter()
                .find(|(callee, _)| callee == SETSIZE)
                .and_then(|(_, args)| match (args.get(1), args.get(2)) {
                    (Some(Some(Arg::Vector(min))), Some(Some(Arg::Vector(max)))) => {
                        Some([*min, *max])
                    }
                    _ => None,
                })
        });
        EntityClass {
            name: name.to_owned(),
            function: id,
            found,
            shape: if brush { Shape::Brush } else { Shape::Point },
            color: comment.color,
            size: if brush { None } else { size },
            model,
            shift: self.shift(body),
            placement: if self.always_calls(body, MAKESTATIC) {
                Placement::Static
            } else {
                Placement::Live
            },
            doc: comment.doc,
            keys,
            fires: fires.into_iter().map(str::to_owned).collect(),
            spawnflags: flags
                .into_iter()
                .map(|(value, name)| SpawnFlag { value, name })
                .collect(),
        }
    }

    /// The functions a spawn function runs: itself and what [`Follow`] follows from it, and so on
    /// from those, each once, in the order found.
    fn reachable(&self, start: DefId, follow: Follow) -> Vec<DefId> {
        let mut found = vec![start];
        let mut seen: HashSet<DefId> = found.iter().copied().collect();
        let mut next = 0;
        while let Some(&function) = found.get(next) {
            next = next.saturating_add(1);
            let Some(body) = self.code.body(function) else {
                continue;
            };
            for statement in body.statements() {
                let BodyStatement { op, a, b, c } = *statement;
                let named = match follow {
                    Follow::Named => [a, b, c],
                    Follow::CallsAndStored if op == Op::StorepFnc => [a, None, None],
                    Follow::Calls | Follow::CallsAndStored if is_call(op) => [a, None, None],
                    Follow::Calls | Follow::CallsAndStored => [None, None, None],
                };
                for name in named.into_iter().flatten() {
                    if let Name::Def(id, 0) = name
                        && self
                            .index
                            .def(id)
                            .is_some_and(|def| def.kind == DefKind::Function)
                        && seen.insert(id)
                    {
                        found.push(id);
                    }
                }
            }
        }
        found
    }

    /// Whether a body reads or writes a field of `self`.
    fn touches_self(&self, body: &Body) -> bool {
        body.statements().iter().any(|statement| {
            (is_load(statement.op) || statement.op == Op::Address)
                && self.self_field(statement).is_some()
        })
    }

    /// The field of `self` the statement names as `b`, when its `a` is `self`.
    fn self_field(&self, statement: &BodyStatement) -> Option<&Definition> {
        let (Some(Name::Def(entity, 0)), Some(Name::Def(field, 0))) = (statement.a, statement.b)
        else {
            return None;
        };
        let def = self.index.def(field)?;
        let is_self = self.index.def(entity).is_some_and(|e| e.name == SELF);
        (is_self && def.kind == DefKind::Field).then_some(def)
    }

    /// The name of the field of `self` the statement at `index` loads or addresses.
    fn field_at(&self, code: &[BodyStatement], index: u32) -> Option<String> {
        let statement = code.get(usize::try_from(index).ok()?)?;
        let applies = is_load(statement.op) || statement.op == Op::Address;
        applies
            .then(|| self.self_field(statement))
            .flatten()
            .map(|def| def.name.clone())
    }

    /// The fields a call to a builtin writes: `setsize` sets `mins`, `maxs` and `size`
    /// (BUILTIN-9.2), and `setmodel` sets `model` and the size as `setsize` does (BUILTIN-9.4).
    fn builtin_writes(&self, statement: &BodyStatement) -> &'static [&'static str] {
        let Some(Name::Def(id, 0)) = statement.a.filter(|_| is_call(statement.op)) else {
            return &[];
        };
        match self.index.def(id).map(|def| def.name.as_str()) {
            Some(SETSIZE) => &["mins", "maxs", "size"],
            Some(SETMODEL) => &["model", "mins", "maxs", "size"],
            _ => &[],
        }
    }

    /// The key a field is: a vector's component is the vector (QC-11.7).
    fn key_of(&self, field: &Definition) -> (String, KeyType) {
        let parent = ["_x", "_y", "_z"]
            .iter()
            .find_map(|suffix| field.name.strip_suffix(suffix))
            .filter(|parent| self.vectors.contains(*parent));
        match parent {
            Some(parent) => (parent.to_owned(), KeyType::Vector),
            None => (field.name.clone(), KeyType::of(&field.ty)),
        }
    }

    /// The values `self.spawnflags` is masked with, each with the constant it is named by.
    fn masks(&self, code: &[BodyStatement]) -> Vec<(u32, Option<String>)> {
        let mut found = Vec::new();
        for statement in code {
            if statement.op != Op::BitandF {
                continue;
            }
            for (left, right) in [(statement.a, statement.b), (statement.b, statement.a)] {
                let Some(Name::Made(index)) = left else {
                    continue;
                };
                if self.field_at(code, index).as_deref() != Some(SPAWNFLAGS) {
                    continue;
                }
                let flag = match right {
                    Some(Name::Immediate(value)) if value.kind == ImmediateKind::Float => {
                        flag_value(f32::from_bits(value.words[0])).map(|v| (v, None))
                    }
                    Some(Name::Def(id, 0)) => {
                        self.index
                            .def(id)
                            .and_then(|def| match self.constants.get(&def.name) {
                                Some(Arg::Float(value)) => {
                                    flag_value(*value).map(|v| (v, Some(def.name.clone())))
                                }
                                _ => None,
                            })
                    }
                    _ => None,
                };
                found.extend(flag);
            }
        }
        found
    }

    /// The constants a body stores into a field of `self` after it loads that field: the
    /// values it gives a key the map leaves out, each field's first.
    fn defaults(&self, body: &Body) -> Vec<(String, String)> {
        let code = body.statements();
        let mut loaded = HashSet::new();
        let mut found = Vec::new();
        for statement in code {
            if is_load(statement.op) {
                if let Some(field) = self.self_field(statement) {
                    loaded.insert(field.name.clone());
                }
                continue;
            }
            if !is_store_pointer(statement.op) {
                continue;
            }
            let Some(Name::Made(target)) = statement.b else {
                continue;
            };
            let Some(field) = self.field_at(code, target) else {
                continue;
            };
            if !loaded.contains(&field) {
                continue;
            }
            if let Some(value) = self.value(statement.a, body) {
                found.push((field, value.text()));
            }
        }
        found
    }

    /// How far `body` moves `self.origin` by storing into it its own value plus, or minus, a
    /// constant vector; the sum of each such move.
    fn shift(&self, body: &Body) -> Option<[f32; 3]> {
        let code = body.statements();
        let made = |name: Option<Name>| match name {
            Some(Name::Made(at)) => code.get(usize::try_from(at).ok()?),
            _ => None,
        };
        let is_origin = |name: Option<Name>| match name {
            Some(Name::Made(at)) => self.field_at(code, at).is_some_and(|f| f == ORIGIN),
            _ => false,
        };
        let mut moved: Option<[f32; 3]> = None;
        for statement in code {
            if statement.op != Op::StorepV || !is_origin(statement.b) {
                continue;
            }
            let Some(sum) = made(statement.a) else {
                continue;
            };
            let sign = match sum.op {
                Op::AddV => 1.0,
                Op::SubV => -1.0,
                _ => continue,
            };
            let loads_origin = made(sum.a).is_some_and(|load| {
                load.op == Op::LoadV && self.self_field(load).is_some_and(|f| f.name == ORIGIN)
            });
            let Some(Arg::Vector(by)) = self.value(sum.b, body).filter(|_| loads_origin) else {
                continue;
            };
            let [x, y, z] = moved.unwrap_or_default();
            let [dx, dy, dz] = by;
            moved = Some([x + sign * dx, y + sign * dy, z + sign * dz]);
        }
        moved
    }

    /// The constant an operand of `body` names.
    fn value(&self, name: Option<Name>, body: &Body) -> Option<Arg> {
        match name? {
            Name::Immediate(value) => match value.kind {
                ImmediateKind::Float => Some(Arg::Float(f32::from_bits(value.words[0]))),
                ImmediateKind::Vector => Some(Arg::Vector(value.words.map(f32::from_bits))),
                ImmediateKind::Integer
                | ImmediateKind::Uint
                | ImmediateKind::Int64
                | ImmediateKind::Uint64
                | ImmediateKind::Double => None,
            },
            Name::String(index) => body
                .string(index)
                .map(|bytes| Arg::String(String::from_utf8_lossy(bytes).into_owned())),
            Name::Def(id, 0) => self.constants.get(&self.index.def(id)?.name).cloned(),
            _ => None,
        }
    }

    /// Whether a body calls the function `name` before any jump or return: on every run, so
    /// that a call a condition guards, as `if (self.spawnflags & 1) makestatic (self);`, is
    /// not one. A loop or a branch before the call leaves it uncertain, so it is not one either.
    fn always_calls(&self, body: &Body, name: &str) -> bool {
        for statement in body.statements() {
            let jumps = [statement.a, statement.b, statement.c]
                .iter()
                .any(|operand| matches!(operand, Some(Name::Jump(_))));
            if jumps || matches!(statement.op, Op::Return | Op::Done) {
                return false;
            }
            if is_call(statement.op)
                && let Some(Name::Def(id, 0)) = statement.a
                && self.index.def(id).is_some_and(|def| def.name == name)
            {
                return true;
            }
        }
        false
    }

    /// Each call a body makes to a function by name, with the constants it passes.
    fn calls(&self, body: &Body) -> Vec<(String, Vec<Option<Arg>>)> {
        let mut found = Vec::new();
        for call in Call::all(body.statements()) {
            if let Some(Name::Def(id, 0)) = call.callee
                && let Some(def) = self.index.def(id)
            {
                let constants = call
                    .arguments
                    .iter()
                    .map(|name| self.value(*name, body))
                    .collect();
                found.push((def.name.clone(), constants));
            }
        }
        found
    }

    /// Whether a body passes `self.model` to `setmodel`: a brush entity's model.
    fn sets_model_from_self(&self, code: &[BodyStatement]) -> bool {
        Call::all(code).iter().any(|call| {
            let callee = match call.callee {
                Some(Name::Def(id, 0)) => self.index.def(id).map(|d| d.name.as_str()),
                _ => None,
            };
            callee == Some(SETMODEL)
                && matches!(call.argument(SETMODEL_MODEL), Some(Name::Made(index))
                    if self.field_at(code, index).as_deref() == Some(MODEL))
        })
    }
}

/// Which functions [`Classes::reachable`] follows from a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    /// The functions it calls: what runs while the entity spawns.
    Calls,
    /// Those, and the functions it stores in a field, its `think`, `use` or `touch`.
    CallsAndStored,
    /// Every function it names, one it passes to another included, as `SUB_CalcMove` is passed
    /// what to run at the end of the move: all that may run for the entity.
    Named,
}

/// A constant passed to a function or stored.
#[derive(Clone, Debug, PartialEq)]
enum Arg {
    /// A float.
    Float(f32),
    /// A vector.
    Vector([f32; 3]),
    /// A string.
    String(String),
}

impl Arg {
    /// The value as a map writes it.
    fn text(&self) -> String {
        match self {
            Self::Float(x) => format!("{x}"),
            Self::Vector([x, y, z]) => format!("{x} {y} {z}"),
            Self::String(text) => text.clone(),
        }
    }
}

/// The bytes after a global's name searched for its initialiser.
const LITERAL_SCAN: usize = 256;

/// The literal a global's initialiser is, read from the source text after its name: `= 32`,
/// `= '0 0 1'` or `= "text"`. Vanilla lowering keeps no literal (QCD-3.6), and a spawnflag's or
/// a size's constant is one of these.
fn literal_after(text: &[u8]) -> Option<Arg> {
    let text = String::from_utf8_lossy(text.get(..text.len().min(LITERAL_SCAN))?);
    let value = text.trim_start().strip_prefix('=')?.trim_start();
    let end = value.find([';', ',']).unwrap_or(value.len());
    let value = value.get(..end)?.trim();
    if let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        let numbers: Vec<f32> = inner
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let [x, y, z] = numbers.as_slice() else {
            return None;
        };
        return Some(Arg::Vector([*x, *y, *z]));
    }
    if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        return Some(Arg::String(inner.to_owned()));
    }
    value.parse().ok().map(Arg::Float)
}

/// Whether `ty` is `void()`, the type the engine calls a spawn function as (EDICT-8.6).
fn is_spawn(ty: &Type) -> bool {
    matches!(ty, Type::Function(f)
        if f.params.is_empty() && !f.variadic && f.ret == Type::Simple(SimpleType::Void))
}

impl KeyType {
    /// The key type of a field of type `ty`.
    fn of(ty: &Type) -> Self {
        let Type::Field(inner) = ty else {
            return Self::Other;
        };
        match &**inner {
            Type::Simple(SimpleType::Float) => Self::Float,
            Type::Simple(SimpleType::Vector) => Self::Vector,
            Type::Simple(SimpleType::String) => Self::String,
            Type::Simple(SimpleType::Entity) => Self::Entity,
            Type::Function(_) => Self::Function,
            _ => Self::Other,
        }
    }
}

/// Whether `op` loads a field.
const fn is_load(op: Op) -> bool {
    matches!(
        op,
        Op::LoadF | Op::LoadV | Op::LoadS | Op::LoadEnt | Op::LoadFld | Op::LoadFnc
    )
}

/// Whether `op` stores through a field's address.
const fn is_store_pointer(op: Op) -> bool {
    matches!(
        op,
        Op::StorepF | Op::StorepV | Op::StorepS | Op::StorepEnt | Op::StorepFld | Op::StorepFnc
    )
}

/// Whether `op` stores into a global or a parameter.
const fn is_store(op: Op) -> bool {
    matches!(
        op,
        Op::StoreF | Op::StoreV | Op::StoreS | Op::StoreEnt | Op::StoreFld | Op::StoreFnc
    )
}

/// Whether `op` calls a function.
fn is_call(op: Op) -> bool {
    op.call().is_some()
}

/// The flag a float holds, when it is one power of two.
fn flag_value(value: f32) -> Option<u32> {
    (0..u32::BITS)
        .filter_map(|bit| 1_u32.checked_shl(bit))
        .find(|flag| {
            #[expect(
                clippy::float_cmp,
                reason = "a spawnflag is a float holding exactly a power of two"
            )]
            let same = f64::from(value) == f64::from(*flag);
            same
        })
}

/// Whether a comment's flag word names a flag rather than holding its place.
fn is_flag_name(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_alphabetic()) && !word.eq_ignore_ascii_case("x")
}

/// Every `/*QUAKED name (r g b) (min) (max) FLAG...` comment in `text`, by name; space may
/// come between `/*` and `QUAKED`, as the rerelease writes it.
fn quaked_comments(text: &[u8]) -> Vec<(String, Quaked)> {
    let text = String::from_utf8_lossy(text);
    let mut found = Vec::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find("/*") {
        let after = rest.get(start.saturating_add(2)..).unwrap_or("");
        let end = after.find("*/").unwrap_or(after.len());
        let comment = after.get(..end).unwrap_or("");
        if let Some(parsed) = comment
            .trim_start()
            .strip_prefix("QUAKED")
            .and_then(parse_quaked)
        {
            found.push(parsed);
        }
        rest = after.get(end..).unwrap_or("");
    }
    found
}

/// One comment's text after `/*QUAKED`.
fn parse_quaked(comment: &str) -> Option<(String, Quaked)> {
    let mut lines = comment.lines();
    let first = lines.next()?;
    let mut words = Words(first);
    let name = words.word()?.to_owned();
    let mut quaked = Quaked {
        color: words.triple(),
        ..Quaked::default()
    };
    if words.peek_is('?') {
        words.word();
        quaked.brush = true;
    } else if let (Some(min), Some(max)) = (words.triple(), words.triple()) {
        quaked.size = Some([min, max]);
    }
    while let Some(word) = words.word() {
        quaked.flags.push(word.to_owned());
    }
    quaked.doc = lines
        .map(str::trim)
        .skip_while(|line| line.is_empty())
        .map(str::to_owned)
        .collect();
    while quaked.doc.last().is_some_and(String::is_empty) {
        quaked.doc.pop();
    }
    Some((name, quaked))
}

/// The words of a comment's first line.
struct Words<'a>(&'a str);

impl<'a> Words<'a> {
    /// The next word, a run of characters that are not space.
    fn word(&mut self) -> Option<&'a str> {
        let text = self.0.trim_start();
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        let (word, rest) = text.split_at_checked(end)?;
        self.0 = rest;
        (!word.is_empty()).then_some(word)
    }

    /// Whether the next word starts with `c`.
    fn peek_is(&self, c: char) -> bool {
        self.0.trim_start().starts_with(c)
    }

    /// The next `(a b c)`, when it is one.
    fn triple(&mut self) -> Option<[f32; 3]> {
        let text = self.0.trim_start();
        let inner = text.strip_prefix('(')?;
        let close = inner.find(')')?;
        let numbers: Vec<f32> = inner
            .get(..close)?
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let [a, b, c] = numbers.as_slice() else {
            return None;
        };
        self.0 = inner.get(close.saturating_add(1)..)?;
        Some([*a, *b, *c])
    }
}

/// The classes as an FGD file, the format Worldcraft, Hammer, TrenchBroom and J.A.C.K. read
/// entity definitions from: write it with `to_string` or `{}`.
#[derive(Clone, Copy, Debug)]
pub struct Fgd<'a>(pub &'a [EntityClass]);

impl fmt::Display for Fgd<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, class) in self.0.iter().enumerate() {
            if n > 0 {
                out.write_str("\n")?;
            }
            out.write_str(match class.shape {
                Shape::Point => "@PointClass",
                Shape::Brush => "@SolidClass",
            })?;
            if let Some([r, g, b]) = class.color {
                write!(out, " color({} {} {})", byte(r), byte(g), byte(b))?;
            }
            if let Some([[a, b, c], [d, e, f]]) = class.size {
                write!(out, " size({a} {b} {c}, {d} {e} {f})")?;
            }
            if let Some(model) = &class.model {
                write!(out, " model({{ \"path\": \"{}\" }})", quote(model))?;
            }
            let doc = class.doc.join(" ");
            writeln!(out, " = {} : \"{}\"", class.name, quote(doc.trim()))?;
            out.write_str("[\n")?;
            if !class.spawnflags.is_empty() {
                out.write_str("\tspawnflags(flags) =\n\t[\n")?;
                for flag in &class.spawnflags {
                    match &flag.name {
                        Some(name) => {
                            writeln!(out, "\t\t{} : \"{}\" : 0", flag.value, quote(name))?
                        }
                        None => writeln!(out, "\t\t{} : \"Flag {}\" : 0", flag.value, flag.value)?,
                    }
                }
                out.write_str("\t]\n")?;
            }
            for key in &class.keys {
                let ty = match (key.name.as_str(), key.ty) {
                    ("targetname", _) => "target_source",
                    ("target" | "killtarget", _) => "target_destination",
                    (_, KeyType::Float) => "float",
                    _ => "string",
                };
                write!(out, "\t{}({ty}) : \"{}\"", key.name, key.name)?;
                if let Some(default) = &key.default {
                    write!(out, " : \"{}\"", quote(default))?;
                }
                out.write_str("\n")?;
            }
            out.write_str("]\n")?;
        }
        Ok(())
    }
}

/// A colour component from 0 to 1 as a byte.
fn byte(component: f32) -> u8 {
    let scaled = (component.clamp(0.0, 1.0) * f32::from(u8::MAX)).round();
    (0..=u8::MAX)
        .find(|b| f32::from(*b) >= scaled)
        .unwrap_or(u8::MAX)
}

/// Text for an FGD string on one line: a double quote cannot be written in one, and each run of
/// space is one space.
fn quote(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('"', "'")
}

#[cfg(test)]
mod tests;
