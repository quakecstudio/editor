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
//!   to `setsize`; a class that passes `self.model` to `setmodel` is a brush
//!   entity, unless its comment gives a box;
//! - the shift is the constant vector the class's own body adds to `self.origin`;
//! - a class is static when its own body calls `makestatic`, and a point when it gives itself
//!   Hexen II's point hull.

mod call;
mod class;
mod comment;
mod fgd;
mod key;

use class::{Classes, literal_after};
use comment::quaked_comments;
pub use fgd::Fgd;
pub use key::FileUse;

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use qc_codegen::Code;
use qc_sema::{Db, DefId, DefKind, ModuleAnalysis, ModuleIndex, ModuleInput, SimpleType, Type};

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
    /// What of its entity is in the world once spawned.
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

/// What of a class's entity is in the world once spawned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// It stays, and is moved, touched and collided with.
    #[default]
    Live,
    /// Its own spawn function passes it to `makestatic`, which sends it to the clients and frees
    /// it (BUILTIN-12.8), as id's torches are: nothing in the world is left to be stuck.
    Static,
    /// A function that runs while it spawns gives it the point hull, as Hexen II's items have: only
    /// its origin can be in solid.
    Point,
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

#[cfg(test)]
mod tests;
