// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_ImportProgs, QCC_MergeGlobalDefs16, QCC_MergeFindFieldType, QCC_MergeUnstrip, QCC_MergeValidateString
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GetDef

//! FTEQCC's `#merge` (FTEF-14.93, FTEF-14.95): the definitions of the progs it reads are
//! known by name but hidden, their types only assumed, until a global declaration of the name
//! claims one, taking its storage and its value with the declaration's type.

use crate::resolve::resolver::Resolver;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use qc_diag::Code;
use qc_progs::{PROGS_DEF_SAVEGLOBAL, ProgsFile};
use qc_types::{DefType, Etype};

use crate::expand::MergeMark;
use crate::lower::{Binum, LiteralValue};
use crate::resolve::FileId;
use crate::resolve::crc;
use crate::resolve::global::DeclFacts;
use crate::symbol::{DefId, DefKind, Definition, Location};
use crate::ty::{SimpleType, Type};

/// The `#merge`s and forced CRCs run so far.
#[derive(Debug, Default)]
pub(in crate::resolve) struct Merges {
    /// The `#merge`s run, by their compiled file and their place among its `#merge`s, so a
    /// second pass runs none again.
    pub(in crate::resolve) run: HashSet<(FileId, usize)>,
    /// The `#forcecrc`s and `CodeSys`s set, by file and position among the file's.
    pub(in crate::resolve) crcs_run: HashSet<(FileId, crc::CrcSource, usize)>,
    /// Each merged definition no declaration has claimed yet, by its name: its place in
    /// [`ModuleIndex::merged_rc`](crate::ModuleIndex::merged_rc)'s definitions (FTEF-14.95).
    pub(in crate::resolve) assumed: HashMap<String, usize>,
    /// Where the `#merge` the merged definitions came from stands.
    pub(in crate::resolve) location: Option<Location>,
    /// Whether a function has been made, by a body or a builtin, which a `#merge` after it
    /// refuses (FTEF-14.93).
    pub(in crate::resolve) functions_made: bool,
}

/// FTEQCC's `ev_integer`.
const EV_INTEGER: u16 = 8;
/// FTEQCC's `ev_variant`, the type `QCC_MergeGlobalDefs16` gives any other.
const EV_VARIANT: u16 = 13;
/// The components a vector's definition is followed by, which `QCC_MergeGlobalDefs16` passes
/// over.
const COMPONENTS: u32 = 3;
/// The suffixes of a vector's components' names, `QCC_PR_DummyDef`'s `"%s_x"` and so on.
const COMPONENT_NAMES: [&str; 3] = ["_x", "_y", "_z"];

/// The progs a `#merge` read, which the code generator starts from (FTEF-14.93).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedProgs {
    /// Its tables.
    pub progs: ProgsFile,
    /// Its definitions as FTEQCC makes them, in order (FTEF-14.95).
    pub defs: Vec<MergedDef>,
}

/// A definition of a merged progs (FTEF-14.95).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedDef {
    /// Its name.
    pub name: String,
    /// The type FTEQCC assumes for it.
    pub ty: MergedType,
    /// Where it is.
    pub place: MergedPlace,
    /// Whether the progs saves it, `DEF_SAVEGLOBAL`.
    pub saved: bool,
    /// Whether it is a definition of the progs or a merged vector's component.
    pub part: MergedPart,
}

/// What a merged definition stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergedPart {
    /// A definition the progs records.
    Whole,
    /// A component of a merged vector, which `QCC_PR_DummyDef` makes with the vector: a global
    /// vector's is written with no record (`GDF_STRIP`), a vector field's with one.
    Component,
}

/// The type `QCC_MergeGlobalDefs16` assumes for a merged definition: `void`, `vector`,
/// `float`, `string`, `entity`, `__int`, a function or `__variant`, or a field of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergedType {
    /// A value of the type.
    Of(DefType),
    /// A field holding a value of the type, constant.
    FieldOf(DefType),
}

/// Where a merged definition is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergedPlace {
    /// At this global offset of the merged progs (`QCC_MergeGlobalDefs16`).
    At(u32),
    /// A function the progs names but gives no definition, which `QCC_MergeUnstrip` makes a
    /// `void()` of: a new global holding the function of this number.
    Function(u32),
}

impl MergedType {
    /// `def->type->type`: the basic type FTEQCC compares with a declaration's.
    pub(crate) fn basic(self) -> u16 {
        match self {
            Self::Of(ty) => ty.number(),
            Self::FieldOf(_) => Etype::Field.number(),
        }
    }
}

impl MergedProgs {
    /// `QCC_MergeGlobalDefs16` and `QCC_MergeUnstrip` of `progs`.
    pub(crate) fn of(progs: ProgsFile) -> Self {
        let mut defs: Vec<MergedDef> = Vec::new();
        let mut records = progs.global_defs.iter().peekable();
        while let Some(record) = records.next() {
            let name = merged_string(&progs, record.s_name);
            let saved = record.type_bits & PROGS_DEF_SAVEGLOBAL != 0;
            let number = record.type_bits & !PROGS_DEF_SAVEGLOBAL;
            let field = number == u32::from(Etype::Field.number());
            let held = if field {
                progs.field_type(progs.word(record.ofs), &name)
            } else {
                u16::try_from(number).unwrap_or(EV_VARIANT)
            };
            let assumed = assumed(held);
            let of = |ty: DefType| {
                if field {
                    MergedType::FieldOf(ty)
                } else {
                    MergedType::Of(ty)
                }
            };
            // `QCC_PR_DummyDef(type, name, ...)`: a vector's definition makes its components',
            // `NAME_x`, `NAME_y` and `NAME_z` at its offsets in turn, floats or float fields.
            let vector = assumed == Etype::Vector.number();
            let parts = if vector { COMPONENT_NAMES.len() } else { 0 };
            defs.push(MergedDef {
                name: name.clone(),
                ty: of(DefType::from_number(assumed)),
                place: MergedPlace::At(record.ofs),
                saved,
                part: MergedPart::Whole,
            });
            for (word, suffix) in (0..).zip(COMPONENT_NAMES.iter().take(parts)) {
                defs.push(MergedDef {
                    name: format!("{name}{suffix}"),
                    ty: of(DefType::Known(Etype::Float)),
                    place: MergedPlace::At(record.ofs.wrapping_add(word)),
                    saved: false,
                    part: MergedPart::Component,
                });
            }
            // `if (evt == ev_vector)`: the components after it, at its offsets in turn and of
            // a float or a float field's type, are passed over.
            if vector {
                for word in 0..COMPONENTS {
                    let component = records.next_if(|next| {
                        let at = next.ofs == record.ofs.wrapping_add(word);
                        let kind = next.type_bits & !PROGS_DEF_SAVEGLOBAL;
                        let float = u32::from(Etype::Float.number());
                        let is_float = if field {
                            kind == u32::from(Etype::Field.number())
                                && progs.field_type(
                                    progs.word(next.ofs),
                                    &merged_string(&progs, next.s_name),
                                ) == Etype::Float.number()
                        } else {
                            kind == float
                        };
                        at && is_float
                    });
                    if component.is_none() {
                        break;
                    }
                }
            }
        }
        // `QCC_MergeUnstrip`: a function whose name no definition has gets a `void()` holding it.
        let mut unstripped = Vec::new();
        for (number, function) in (0_u32..).zip(&progs.functions) {
            if function.s_name == 0 {
                continue;
            }
            let name = merged_string(&progs, function.s_name);
            if defs
                .iter()
                .chain(&unstripped)
                .any(|d: &MergedDef| d.name == name)
            {
                continue;
            }
            unstripped.push(MergedDef {
                name,
                ty: MergedType::Of(DefType::Known(Etype::Function)),
                place: MergedPlace::Function(number),
                saved: false,
                part: MergedPart::Whole,
            });
        }
        defs.append(&mut unstripped);
        Self { progs, defs }
    }

    /// The word a merged definition holds: the global at its offset, or the function
    /// `QCC_MergeUnstrip` gives it.
    pub(crate) fn value(&self, def: &MergedDef) -> u32 {
        match def.place {
            MergedPlace::At(ofs) => self.progs.word(ofs),
            MergedPlace::Function(number) => number,
        }
    }

    /// What a redeclaration's initialiser is compared with (FTEF-14.95): a float's, a vector's
    /// or a string's value, or a builtin's number; `None` for a function with a body and every
    /// other type, which are initialised with no value to compare.
    pub(crate) fn literal(&self, def: &MergedDef) -> Option<LiteralValue> {
        let word = self.value(def);
        let MergedType::Of(DefType::Known(etype)) = def.ty else {
            return None;
        };
        match etype {
            Etype::Float => Some(LiteralValue::Float(word)),
            Etype::Vector => {
                let MergedPlace::At(ofs) = def.place else {
                    return None;
                };
                let at = |n: u32| self.progs.word(ofs.wrapping_add(n));
                Some(LiteralValue::Vector([at(0), at(1), at(2)]))
            }
            Etype::String => {
                let text = merged_string(&self.progs, i32::from_ne_bytes(word.to_ne_bytes()));
                Some(LiteralValue::String(format!("\"{text}\"")))
            }
            Etype::Function => {
                let function = self.progs.functions.get(usize::try_from(word).ok()?)?;
                // `if (in->first_statement <= 0) { functions[numfunctions].builtin = -in->first_statement;`
                (function.first_statement <= 0).then(|| LiteralValue::Builtin {
                    number: Binum::new(function.first_statement.wrapping_neg()),
                    name: None,
                })
            }
            Etype::Void | Etype::Entity | Etype::Field | Etype::Pointer => None,
        }
    }
}

/// The basic type `QCC_MergeGlobalDefs16`'s `switch(evt)` assumes for the type number `held`.
fn assumed(held: u16) -> u16 {
    match DefType::from_number(held) {
        DefType::Known(
            Etype::Void | Etype::Vector | Etype::Float | Etype::String | Etype::Entity,
        )
        | DefType::Known(Etype::Function) => held,
        DefType::Unknown(EV_INTEGER) => EV_INTEGER,
        DefType::Known(Etype::Field | Etype::Pointer) | DefType::Unknown(_) => EV_VARIANT,
    }
}

/// `strings+QCC_MergeValidateString(str)`: the string at `ofs`, the empty one outside the
/// table.
fn merged_string(progs: &ProgsFile, ofs: i32) -> String {
    let tail = usize::try_from(ofs)
        .ok()
        .and_then(|at| progs.strings.get(at..))
        .unwrap_or_default();
    let text = tail.split(|&b| b == 0).next().unwrap_or_default();
    String::from_utf8_lossy(text).into_owned()
}

/// What a merged progs's tables are read for.
trait MergedTables {
    /// The word at global offset `ofs`, 0 past the end.
    fn word(&self, ofs: u32) -> u32;
    /// `QCC_MergeFindFieldType(ofs, name, ...)`: the type of the field definition at entity
    /// offset `ofs` named `name`, else of the first at `ofs`, else `void`.
    fn field_type(&self, ofs: u32, name: &str) -> u16;
}

impl MergedTables for ProgsFile {
    fn word(&self, ofs: u32) -> u32 {
        usize::try_from(ofs)
            .ok()
            .and_then(|at| self.globals.get(at))
            .map_or(0, |slot| slot.bits())
    }

    fn field_type(&self, ofs: u32, name: &str) -> u16 {
        let mut best = None;
        for field in &self.field_defs {
            if field.ofs != ofs {
                continue;
            }
            let number = u16::try_from(field.type_bits).unwrap_or(EV_VARIANT);
            if merged_string(self, field.s_name) == name {
                return number;
            }
            if best.is_none_or(|b| b == Etype::Void.number()) {
                best = Some(number);
            }
        }
        best.unwrap_or(Etype::Void.number())
    }
}

/// Why a `#merge` stops the compile (FTEF-14.93).
const TOO_LATE: &str = "#merge used too late. It must be used before any other definitions.";

impl Resolver<'_> {
    /// Runs each `#merge` of compiled file `file` that stands before offset `before`: the first
    /// of the module, before any function is made, brings its progs's definitions in; any other
    /// is "#merge used too late" (FTEF-14.93).
    pub(in crate::resolve) fn run_merges(&mut self, file: FileId, before: usize) {
        let Some(source) = self.source(file) else {
            return;
        };
        // Two `#merge`s with no token between them stand at one place: each is run by its
        // position among the file's.
        for (nth, (at, mark)) in source.merges.iter().enumerate() {
            if *at > before || self.merges.run.contains(&(file, nth)) {
                continue;
            }
            self.merges.run.insert((file, nth));
            self.run_merge(mark);
        }
    }

    /// One `#merge`.
    fn run_merge(&mut self, mark: &MergeMark) {
        // `if (numstatements != 1)` and `if (numfunctions != 1)`: a function made, or a progs
        // merged, before.
        if self.merges.functions_made || self.index.merged.is_some() {
            self.report(Code::E0121, mark.location, TOO_LATE.to_owned());
            return;
        }
        let Ok(progs) = mark.file.merged_progs() else {
            return;
        };
        let merged = MergedProgs::of(progs.to_file());
        for (at, def) in merged.defs.iter().enumerate() {
            // A name's first definition is the one `QCC_PR_GetDef` finds.
            self.merges.assumed.entry(def.name.clone()).or_insert(at);
        }
        self.merges.location = Some(mark.location);
        // `QCC_PR_DummyDef` of a vector makes its components as definitions a name finds, with
        // no declaration to claim them, floats or float fields.
        let components: Vec<(String, Type, DefKind)> = merged
            .defs
            .iter()
            .filter(|def| def.part == MergedPart::Component)
            .map(|def| {
                let float = Type::Simple(SimpleType::Float);
                match def.ty {
                    MergedType::FieldOf(_) => (
                        def.name.clone(),
                        Type::Field(Rc::new(float)),
                        DefKind::Field,
                    ),
                    MergedType::Of(_) => (def.name.clone(), float, DefKind::Global),
                }
            })
            .collect();
        self.index.merged = Some(Rc::new(merged));
        for (name, ty, kind) in components {
            if self.lookup_global(&name).is_none() {
                let facts = DeclFacts::default();
                self.claim_merged(&name, &ty, kind, mark.location, &facts);
            }
        }
    }

    /// `QCC_PR_GetDef` of a global declaration of `name` with type `ty` that no visible
    /// definition has, when a merged definition of the name is assumed (FTEF-14.95): a basic
    /// type that differs is "Type mismatch on redeclaration of NAME. Basic types are
    /// different.", and the definition takes the declaration's type and its constness, is no
    /// longer assumed, and is initialised with its merged value, which a redeclaration's
    /// initialiser is compared with. Returns the definition, defined at the `#merge`, which the
    /// declaration then declares again; `None` when no merged definition has the name.
    pub(in crate::resolve) fn claim_merged(
        &mut self,
        name: &str,
        ty: &Type,
        kind: DefKind,
        location: Location,
        decl: &DeclFacts<'_>,
    ) -> Option<DefId> {
        let at = *self.merges.assumed.get(name)?;
        let merged = Rc::clone(self.index.merged.as_ref()?);
        let def = merged.defs.get(at)?;
        self.merges.assumed.remove(name);
        if Some(def.ty.basic()) != self.basic_type(ty) {
            self.report(
                Code::E0205,
                location,
                format!("Type mismatch on redeclaration of {name}. Basic types are different."),
            );
        }
        let id = self.push_def(Definition {
            name: name.to_owned(),
            ty: ty.clone(),
            kind,
            location: self.merges.location.unwrap_or(location),
            owner: None,
            initialized: true,
            member_of: None,
            generated: false,
        });
        let literal = merged.literal(def);
        let saved = def.saved;
        // `if (flags & GDF_CONST) def->constant = true;`: a merged field, made constant, stays so.
        let constant = decl.constant || matches!(def.ty, MergedType::FieldOf(_));
        if let Some(facts) = self.fact_mut(id) {
            facts.constant = constant;
            facts.saved = saved;
            facts.builtin = matches!(literal, Some(LiteralValue::Builtin { .. }));
        }
        if let Some(literal) = literal {
            self.note_builtin_function(id, name, &literal);
            self.defs.literals.insert(id, literal);
        }
        self.index.merge_claims.insert(id, at);
        Some(id)
    }

    /// `type->type` of `ty`: its basic type's number, a named type's record's.
    fn basic_type(&self, ty: &Type) -> Option<u16> {
        match ty {
            Type::Simple(simple) => Some(
                match simple {
                    SimpleType::Void => Etype::Void,
                    SimpleType::Float => Etype::Float,
                    SimpleType::Vector => Etype::Vector,
                    SimpleType::String => Etype::String,
                    SimpleType::Entity => Etype::Entity,
                }
                .number(),
            ),
            Type::Field(_) => Some(Etype::Field.number()),
            Type::Function(_) => Some(Etype::Function.number()),
            Type::Pointer(_) => Some(Etype::Pointer.number()),
            Type::Named(_) => self.record_of(ty).map(|record| record.number),
            Type::Unknown => None,
        }
    }
}
