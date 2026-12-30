// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the classes of a module, and what each one's code reads and writes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use qc_codegen::ir::{BodyStatement, ImmediateKind, Name};
use qc_codegen::{Body, Code};
use qc_progs::Op;
use qc_sema::{DefId, DefKind, Definition, ModuleIndex, SimpleType, Type};

use super::call::{Call, is_call};
use super::comment::Quaked;
use super::{EntityClass, Found, Key, KeyType, Placement, Shape, SpawnFlag};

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

/// Hexen II's field for the hull an entity moves with, whatever its box (H2-11.2).
const HULL: &str = "hull";

/// The value of [`HULL`] that makes the entity a point, `HULL_POINT` in Hexen II's `constant.hc`.
const HULL_POINT: f32 = 1.0;

/// The builtin that sets a size.
const SETSIZE: &str = "setsize";

/// The builtin that sends an entity to the clients once and frees it (BUILTIN-12.8).
const MAKESTATIC: &str = "makestatic";

/// The parameter of `setmodel` that is the model.
const SETMODEL_MODEL: usize = 1;

/// What reading the classes needs.
pub(super) struct Classes<'a> {
    pub(super) index: &'a ModuleIndex,
    /// Each function's code as the compiler generates it.
    pub(super) code: &'a Code,
    /// Each name's literal initialiser, the first declared.
    pub(super) constants: &'a HashMap<String, Arg>,
    /// The names of the vector fields.
    pub(super) vectors: HashSet<String>,
}

impl Classes<'_> {
    /// Every class, by classname.
    pub(super) fn find(&self, comments: &BTreeMap<String, Quaked>) -> Vec<EntityClass> {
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
        let mut flags = comment.named_flags();
        let mut brush = comment.brush;
        let mut fields = FieldUse::default();
        let spawning: HashSet<DefId> = self.reachable(id, Follow::Calls).into_iter().collect();
        for function in self.reachable(id, Follow::CallsAndStored) {
            let Some(code) = self.code.body(function) else {
                continue;
            };
            let when = if spawning.contains(&function) {
                When::Spawning
            } else {
                When::Later
            };
            self.note_fields(&mut fields, code, when);
            for (value, constant) in self.masks(code.statements()) {
                let entry = flags.entry(value).or_insert(None);
                if constant.is_some() {
                    *entry = constant;
                }
            }
            // A comment that gives a box says that the class is a point, whatever its code does with
            // `self.model`: Hexen II's monsters set it again when they turn from stone.
            brush |= comment.size.is_none() && self.sets_model_from_self(code.statements());
        }
        let mut defaults: HashMap<String, String> = HashMap::new();
        for (field, value) in self.defaults(body) {
            defaults.entry(field).or_insert(value);
        }
        let keys = fields
            .keys(&defaults)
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
        EntityClass {
            name: name.to_owned(),
            function: id,
            found,
            shape: if brush { Shape::Brush } else { Shape::Point },
            color: comment.color,
            size: if brush {
                None
            } else {
                comment.size.or_else(|| size_set(&calls))
            },
            model: model_set(&calls),
            shift: self.shift(body),
            placement: if self.always_calls(body, MAKESTATIC) {
                Placement::Static
            } else if spawning.iter().any(|&f| {
                self.code
                    .body(f)
                    .is_some_and(|body| self.takes_point_hull(body))
            }) {
                Placement::Point
            } else {
                Placement::Live
            },
            doc: comment.doc,
            keys,
            fires: self.fires(id),
            spawnflags: flags
                .into_iter()
                .map(|(value, name)| SpawnFlag { value, name })
                .collect(),
        }
    }

    /// The keys that the spawn function `id`, or a function it names, fires entities by
    /// (MAP-8.8).
    fn fires(&self, id: DefId) -> Vec<String> {
        let fires: BTreeSet<&str> = self
            .reachable(id, Follow::Named)
            .into_iter()
            .filter_map(|function| self.code.body(function))
            .flat_map(|code| Key::targeting_in(self.index, code.statements()))
            .collect();
        fires.into_iter().map(str::to_owned).collect()
    }

    /// Adds to `fields` the fields of `self` that `code`, which runs at `when`, reads and writes.
    fn note_fields(&self, fields: &mut FieldUse, code: &Body, when: When) {
        for statement in code.statements() {
            for field in self.builtin_writes(statement) {
                fields.write((*field).to_owned(), when);
            }
            let Some(field) = self.self_field(statement) else {
                continue;
            };
            let (name, ty) = self.key_of(field);
            if is_load(statement.op) {
                fields.read(name, ty, when);
            } else if statement.op == Op::Address {
                fields.write(name, when);
            }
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
    pub(super) fn value(&self, name: Option<Name>, body: &Body) -> Option<Arg> {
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

    /// Whether a body stores [`HULL_POINT`] into `self.hull`.
    fn takes_point_hull(&self, body: &Body) -> bool {
        body.statements().iter().any(|statement| {
            statement.op == Op::StorepF
                && matches!(statement.b, Some(Name::Made(at))
                    if self.field_at(body.statements(), at).as_deref() == Some(HULL))
                && self.value(statement.a, body) == Some(Arg::Float(HULL_POINT))
        })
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

/// The model a spawn function passes to `setmodel`, from its calls.
fn model_set(calls: &[(String, Vec<Option<Arg>>)]) -> Option<String> {
    let (_, arguments) = calls.iter().find(|(callee, _)| callee == SETMODEL)?;
    match arguments.get(SETMODEL_MODEL)? {
        Some(Arg::String(text)) => Some(text.clone()),
        _ => None,
    }
}

/// The corners a spawn function passes to `setsize`, from its calls.
fn size_set(calls: &[(String, Vec<Option<Arg>>)]) -> Option<[[f32; 3]; 2]> {
    let (_, arguments) = calls.iter().find(|(callee, _)| callee == SETSIZE)?;
    match (arguments.get(1), arguments.get(2)) {
        (Some(Some(Arg::Vector(min))), Some(Some(Arg::Vector(max)))) => Some([*min, *max]),
        _ => None,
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

/// When a function of a class runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    /// While the entity spawns.
    Spawning,
    /// After it, as a `touch` or `think` does.
    Later,
}

/// The fields of `self` that a class's functions read and write.
#[derive(Debug, Default)]
struct FieldUse {
    read_spawning: BTreeMap<String, KeyType>,
    read_later: BTreeMap<String, KeyType>,
    written_spawning: HashSet<String>,
    /// Written at any time.
    written: HashSet<String>,
}

impl FieldUse {
    fn read(&mut self, name: String, ty: KeyType, when: When) {
        let reads = match when {
            When::Spawning => &mut self.read_spawning,
            When::Later => &mut self.read_later,
        };
        reads.entry(name).or_insert(ty);
    }

    fn write(&mut self, name: String, when: When) {
        if when == When::Spawning {
            self.written_spawning.insert(name.clone());
        }
        self.written.insert(name);
    }

    /// The fields that the map's value reaches, which are the class's keys: one read while
    /// spawning and not written then, unless the class gives it one of `defaults`, or one read
    /// later that the class never writes.
    pub(super) fn keys(self, defaults: &HashMap<String, String>) -> BTreeMap<String, KeyType> {
        let mut keys: BTreeMap<String, KeyType> = self
            .read_spawning
            .into_iter()
            .filter(|(name, _)| {
                !self.written_spawning.contains(name) || defaults.contains_key(name)
            })
            .collect();
        for (name, ty) in self.read_later {
            if !self.written.contains(&name) {
                keys.entry(name).or_insert(ty);
            }
        }
        keys
    }
}

/// A constant passed to a function or stored.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Arg {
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
pub(super) fn literal_after(text: &[u8]) -> Option<Arg> {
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

/// Whether `op` loads a field.
pub(super) const fn is_load(op: Op) -> bool {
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
