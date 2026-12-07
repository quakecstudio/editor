// SPDX-License-Identifier: GPL-3.0-or-later

//! Checking function bodies: the type of every expression and the diagnostics of expressions
//! and statements, as FTEQCC's `QCC_PR_Expression` and `QCC_PR_ParseStatement` and `qcc`'s
//! `PR_Expression` and `PR_ParseStatement` check them (`docs/design/semantic-model.md`).
//!
//! The resolver runs the check of each body where it resolves the body, so the definitions and
//! types the check sees are those declared before the body in compilation order, as in the
//! one-pass compilers. It reads them through [`Env`], which the resolver implements; the check
//! knows nothing else of resolution.

mod accessor;
pub(crate) mod assign;
pub(crate) use assign::joined_string;
pub(crate) mod call;
mod compare;
pub(crate) mod constant;
pub(crate) mod convert;
pub(crate) mod emulate;
pub(crate) mod etype;
mod expr;
mod flow;
pub(crate) mod fold;
mod format;
mod global_pointer;
mod member;
pub(crate) mod opcodes;
mod place;
mod pointer;
pub(crate) mod reference;
mod state;
mod statement;
mod term;
mod truth;
mod vanilla;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::rc::Rc;

use qc_diag::{Code, Span};
use qc_lexer::LexFlags;
use qc_progs::OpcodeTarget;
use qc_syntax::CompilerFlags;
use qc_syntax::ast::{self, AstNode as _};

use crate::cast::{ConstType, Literal, Source};
use crate::file_lists::Naming;
use crate::lower::LiteralValue;
use crate::resolve::{AccessorFacts, FieldExpansion, Layout};
use crate::symbol::{DefId, Definition};
use crate::tree;
use crate::ty::{FunctionType, Passing, Type};
use constant::{Constant, unquoted};

use crate::ir;
use etype::Etype;

/// What the check stage reads of the module around the body it checks.
pub(crate) trait Env {
    /// The module's temporaries (FTEF-27.16).
    fn temps(&mut self) -> &mut Temps;
    /// The definition the name written at offset `at` of the body's text resolved to.
    fn reference(&self, at: usize) -> Option<DefId>;
    /// The fields made of the `.union { ... };` or `.struct { ... };` whose type is at `span`
    /// of the body's text (FTEF-6.40).
    fn field_expansion(&self, span: Span) -> Option<&FieldExpansion>;
    /// The text of a string constant definition, its quotes removed (FTEF-33.1).
    fn string_text(&self, def: DefId) -> Option<String>;
    /// The accessor member `member` (empty for the indexer) of the accessor or class `ty`
    /// names, through a class's parents (FTEF-10.3).
    fn accessor(&self, ty: &Type, member: &str) -> Option<AccessorFacts>;
    /// Whether the type `ty` names declares accessor members, `t->accessors`, through a class's
    /// parents.
    fn has_accessors(&self, ty: &Type) -> bool;
    /// Whether `ty` is an accessor type (`ev_accessor`, FTEF-10.8), which opcodes never take.
    fn is_accessor(&self, ty: &Type) -> bool;
    /// `ty` as `QCC_TypeForName` gives it: the type a typedef's name stands for (`if (t &&
    /// t->type == ev_typedef) return t->aux_type;`, FTEF-7.2), which is the type a definition
    /// of it has.
    fn typedef_free(&self, ty: &Type) -> Type;
    /// The type of the local whose name starts at offset `at`, through typedefs.
    fn local_type(&self, at: usize) -> Option<Type>;
    /// FTEF-17.17: the global `autocvar_name` of type `ty`, which an `autocvar` call makes and
    /// gives the default `value`: whether a value it was given before differs, which ends the
    /// call.
    fn autocvar(&mut self, name: &str, ty: &Type, value: CvarValue, span: Span) -> bool;
    /// FTEF-17.19: `path` named for the program's `list` of sounds, models, textures or files,
    /// which warns of a backslash the first time the list has it.
    fn record_path(&mut self, list: PathList, path: &str, naming: Naming, span: Span);
    /// FTEF-21.41: `desc` describes the autocvar global `def` unless it has a description.
    fn describe(&mut self, def: DefId, desc: Vec<u8>);
    /// Whether the local whose name starts at offset `at` is `static` (FTEF-21.14).
    fn local_static(&self, at: usize) -> bool;
    /// Whether the local whose name starts at offset `at` is written `static`, not made so
    /// by `#pragma defaultstatic` alone.
    fn local_written_static(&self, at: usize) -> bool;
    /// FTEF-19.62: the local whose name starts at offset `at` is an array of `size` elements.
    fn size_local(&mut self, at: usize, size: u32);
    /// The type a cast or `sizeof` writes starting at offset `at`, through typedefs.
    fn written_type(&self, at: usize) -> Option<Type>;
    /// A definition of the module.
    fn definition(&self, def: DefId) -> Option<&Definition>;
    /// Whether a definition is an array (`def->arraysize`, FTEF-19.8).
    fn is_array(&self, def: DefId) -> bool;
    /// FTEF-9.29: the function `CLASS::NAME` a body of the virtual member `member` defines.
    fn virtual_function(&self, member: DefId) -> Option<DefId>;
    /// `ty` through its typedefs: a typedef of a function type is that function type
    /// (FTEF-7.6).
    fn unaliased(&self, ty: &Type) -> Type;
    /// GMQ-22.3: whether an element of an array of fields inside `e.( )` is the field the index
    /// names, as GMQCC's array accessor gives it.
    fn field_array_accessors(&self) -> bool;
    /// Whether `ty` is a strict enum, `enum class`, whose values no cast takes (FTEF-19.10).
    fn strict_enum(&self, ty: &Type) -> bool;
    /// Whether the field `def` is the module's first, at offset 0 (FTEF-31.17).
    fn first_field(&self, def: DefId) -> bool;
    /// Whether a definition is a constant, and its value (`QCC_SRef_EvalConst`, FTEF-26.13).
    fn constness(&self, def: DefId) -> Constness;
    /// `FILE:LINE` of offset `span.start`, as `s_filen` and `pr_source_line` print it.
    fn file_line(&self, span: Span) -> String;
    /// The parameters of a function definition as a call reads them (FTEF-32), `None` for a
    /// definition with none recorded.
    fn params(&self, def: DefId) -> Option<Vec<ParamFacts>>;
    /// The local that the parameter `name` of the function whose body is checked is.
    fn parameter(&self, name: &str) -> Option<DefId>;
    /// The length of an array definition, when the model reads it (`def->arraysize`).
    fn array_length(&self, def: DefId) -> Option<u32>;
    /// Whether a definition is a function's local or parameter (`sym->scope`).
    fn is_local(&self, def: DefId) -> bool;
    /// Whether FTEQCC made a definition constant (`def->constant`, FTEF-19.3), which makes it
    /// read-only to an assignment (FTEF-29.1) whether or not its value is known.
    fn constant(&self, def: DefId) -> bool;
    /// What `ty` is at bottom, through typedefs, enums, accessors and truth values; `None` for
    /// a type the model does not follow, on which nothing is checked.
    fn shape(&self, ty: &Type) -> Option<Shape>;
    /// The compiler flags in force at offset `at` (FTEF-21.1).
    fn flags_at(&self, at: usize) -> CompilerFlags;
    /// The lexer's flags in force at offset `at` (FTEF-12.12).
    fn lex_flags_at(&self, at: usize) -> LexFlags;
    /// The output target and the opcodes it has at offset `at` (FTEF-25).
    fn target_at(&self, at: usize) -> OpcodeTarget;
    /// What the source sets in force where the body is: its flags, targets and frame rates.
    fn context(&self) -> tree::Context;
    /// `qcc_framerate` at offset `at`, which the state header there is generated with
    /// (FTEF-14.88).
    fn frame_rate_at(&self, at: usize) -> qc_preproc::FrameRate;
    /// The definition named `name` visible where the body is, as
    /// `QCC_PR_GetSRef(NULL, name, pr_scope, false, ...)` finds an emulation's helper.
    fn helper(&self, name: &str) -> Option<DefId>;
    /// The component `word` of the vector definition `def`, its `_x`, `_y` or `_z` (QC-11.7).
    fn component(&self, def: DefId, word: u32) -> Option<DefId>;
    /// Whether `def` is a `.vector` field's component of `qcc`'s `type_floatfield`, no type
    /// written in the source (QC-11.12).
    fn field_component(&self, def: DefId) -> bool;
    /// Whether [`Env::helper`] finds a definition named `name`.
    fn defines(&self, name: &str) -> bool {
        self.helper(name).is_some()
    }
    /// Whether the body is a member function's (`pr_classtype`).
    fn in_class(&self) -> bool;
    /// The class of `this` in a member function's body, `pr_classtype` (FTEF-17.14).
    fn this_type(&self) -> Option<Type>;
    /// Whether the module follows FTEQCC (PRJ-2.17).
    fn fteqcc(&self) -> bool;
    /// Reports a diagnostic at `span` of the body's text, under the warning settings in force
    /// there.
    fn report(&mut self, code: Code, span: Span, message: String);
    /// The member `name` of the class `ty` names, found in it or its parents (`CLASS::NAME`,
    /// FTEF-24.6), as the body sees it at offset `at` (FTEF-17.16); `None` when `ty` is no
    /// class or none has the member.
    fn class_member(&self, ty: &Type, name: &str, at: usize) -> Option<DefId>;
    /// The name of the class `ty` names, its typedefs followed (`QCC_TypeForName`); `None`
    /// when it names none.
    fn class_name(&self, ty: &Type) -> Option<String>;
    /// Whether `ty` names a class declared but never defined, which has no parent class
    /// (FTEF-24.15).
    fn class_undefined(&self, ty: &Type) -> bool;
    /// The type the definition `def` names, when it stands for a type's name (FTEF-17.1).
    fn type_named(&self, def: DefId) -> Option<Type>;
    /// Whether `ty` is a struct or union of size 0, named with no body yet or laid out to no
    /// word (FTEF-6.28).
    fn struct_of_no_size(&self, ty: &Type) -> bool;
    /// Whether `a` and `b` are one type by FTEQCC's `typecmp_lax`, comparing what fields,
    /// pointers and functions hold (FTEF-30.3).
    fn typecmp_lax(&self, a: &Type, b: &Type) -> bool;
    /// Whether `a` and `b` are one type by FTEQCC's `typecmp` of values' types (FTEF-30.3).
    fn typecmp(&self, a: &Type, b: &Type) -> bool;
    /// `ty` as FTEQCC's messages print it, `TypeName` (FTEF-24.7).
    fn type_name(&self, ty: &Type) -> String;
    /// The member `name` of the struct or union `ty`, through its parents
    /// (`QCC_PR_FindStructMember`, FTEF-6.42).
    fn struct_member(&self, ty: &Type, name: &str) -> Option<StructMemberFacts>;
    /// FTEQCC's implicit cast of `source` to `to` at `span` (`QCC_EvaluateCast(src, to, true)`,
    /// FTEF-19.31), reported there; whether it is refused, "Cannot cast", a fatal error.
    fn cast(&mut self, source: Source<'_>, to: &Type, span: Span) -> bool;
    /// A cast the program writes, `QCC_EvaluateCast(src, to, false)` (FTEF-30.6), reported at
    /// `span`; whether it is refused, "Cannot cast", a fatal error.
    fn explicit_cast(&mut self, source: Source<'_>, to: &Type, span: Span) -> bool;
    /// `QCC_SupplyConversion(value, wanted, true)` of a value of type `ty` (FTEF-22.3),
    /// reported at `span`; whether it is refused, a fatal error.
    fn supply(&mut self, ty: &Type, wanted: &Type, span: Span) -> bool;
    /// The function whose body is checked (`pr_scope`).
    fn function(&self) -> FunctionFacts;
    /// The line of offset `span.start`, counted from 1, as `pr_source_line` holds it.
    fn line(&self, span: Span) -> u32;
    /// The items of the strict enum `ty`, in the order they were declared, each with its value
    /// when the model knows it; empty for any other type.
    fn enum_items(&self, ty: &Type) -> Vec<(String, Option<Constant>)>;
    /// The size of `ty` as FTEQCC lays it out (FTEF-6.13), `None` when the model does not follow
    /// it.
    fn layout(&self, ty: &Type) -> Option<Layout>;
    /// The members of the struct or union `ty` as its braces walk them, each starting at a
    /// word, `None` when one does not or the model does not lay the type out.
    fn members(&self, ty: &Type) -> Option<Vec<crate::MemberShape>>;
    /// Whether an error, which ends FTEQCC's parse of the function (`QCC_PR_ParseError`), was
    /// reported in the body; a warning made an error is none.
    fn failed(&self) -> bool;
}

/// What the checks of a body read of its function (`pr_scope`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FunctionFacts {
    /// Its name, `pr_scope->name`.
    pub(crate) name: String,
    /// The type it returns, `pr_scope->type->aux_type`.
    pub(crate) ret: Type,
    /// Whether `accumulate` marks it, so that its parts are one function.
    pub(crate) accumulate: bool,
    /// Whether it takes `...`, so it has a `__va_list`.
    pub(crate) variadic: bool,
    /// The parameters it names before any `...`.
    pub(crate) params: usize,
    /// Its type, which a `__wrap` body's `prior` has (FTEF-15.11).
    pub(crate) own: Option<FunctionType>,
    /// Its definition, `pr_scope->def`, which a frame cycle's state names (FTEF-18.43).
    pub(crate) def: Option<DefId>,
}

/// What a type is at bottom, as FTEQCC's checker reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    /// The basic type, an accessor or truth value taken for its `parentclass`.
    pub(crate) etype: Etype,
    /// For a field or a pointer, the basic type it holds or points at.
    pub(crate) holds: Option<Etype>,
}

/// The type of a checked expression and what the checker knows of its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Value {
    /// Its type; [`Type::Unknown`] after an error, on which no further error is reported.
    pub(crate) ty: Type,
    /// Whether it is a constant, and its value (`QCC_SRef_EvalConst`, FTEF-26).
    pub(crate) constness: Constness,
    /// The name of the definition it is, which FTEQCC's messages print (`sym->name`).
    pub(crate) name: Option<String>,
    /// The symbol that holds it, which the comparison warnings read (FTEF-28).
    pub(crate) sym: Sym,
    /// Whether an assignment to it is to a constant (`ref->readonly`, FTEF-29.1).
    pub(crate) readonly: bool,
    /// What it refers to, which a store names and a compound assignment may update in place.
    pub(crate) reference: Reference,
    /// Whether it is the operand of a postfix `++` or `--` (`ref->postinc`).
    pub(crate) postinc: bool,
    /// A string constant's text, its quotes and adjacent parts' quotes removed, which a format
    /// string's check reads (FTEF-33.1).
    pub(crate) text: Option<Rc<str>>,
    /// The bitfield it is, read and stored by its bits (FTEF-6.15).
    pub(crate) bitfield: Option<Bitfield>,
    /// The word offset of the temporary that holds it, `temp_N` (FTEF-27.16).
    pub(crate) temp: Option<u32>,
    /// Whether it is a call's return value, an alias of `OFS_RETURN` that a statement which
    /// clobbers the aliases copies to a temporary first (`QCC_ClobberDef`, FTEF-30.13).
    pub(crate) returned: bool,
    /// The index of the statement of the generated body that made the value, if one did.
    pub(crate) made: Option<u32>,
    /// The index of a string literal's bytes among the body's strings.
    pub(crate) string: Option<u32>,
    /// The index of the generated `CALL` whose value in the return global this is.
    pub(crate) call: Option<u32>,
    /// The word of the value [`Value::made`] names that this is, a vector's component.
    pub(crate) word: u32,
    /// A number literal's constant and the immediate the code generator places it in, the
    /// lexer's float of its text: the value's name while it is still that constant.
    pub(crate) literal: Option<Box<(Constant, ir::Name)>>,
    /// The parameter slot that holds it: an out argument's value after its call (FTEF-32.24).
    pub(crate) parameter: Option<u8>,
    /// Which symbol of FTEQCC's an entity it names is.
    pub(crate) object: Object,
    /// The operand it is, given where it is made: a pointer read from a reference
    /// (`QCC_ref_t::base`), which a statement through it names as it is emitted, a store's
    /// destination, or the `dotranslate_N` global a `_("...")` is (FTEF-32.22).
    pub(crate) operand: Option<ir::Name>,
}

/// Which of FTEQCC's symbols names an entity. In a class's function a member named bare, and
/// `self`, are read through a definition of their own, `this`, that shares `self`'s storage
/// (`QCC_PR_DummyDef(pr_classtype, "this", pr_scope, 0, ..."self"..., GDF_CONST|GDF_STRIP|
/// GDF_ALIAS)`), where the keyword `this` is `self` itself as the class (`d =
/// QCC_PR_GetSRef(type_entity, "self", NULL, true, 0, false); d.cast = pr_classtype;`). A
/// method's call compares symbols, so only the first keeps and sets `self` (FTEF-9.26).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Object {
    /// The definition its name is.
    #[default]
    Named,
    /// `this`, the alias of `self` a class's function reads its members through.
    ThisAlias,
}

/// FTEQCC's temporaries (`tempsinfo`), kept across the module's functions: each one's word
/// offset, size and references. `opt_overlaptemps` gives a statement's result the first free
/// one of its size, else a new one after the last (`QCC_GetTemp`), and a statement frees its
/// operands first (`QCC_FreeTemp`) (FTEF-27.16).
#[derive(Debug, Default)]
pub(crate) struct Temps {
    slots: Vec<TempSlot>,
}

/// One temporary: its word offset, its size in words and its references.
#[derive(Debug)]
struct TempSlot {
    offset: u32,
    size: u32,
    refs: u32,
}

impl Temps {
    /// A temporary of `size` words for a statement's result.
    pub(crate) fn take(&mut self, size: u32) -> u32 {
        if let Some(slot) = self
            .slots
            .iter_mut()
            .find(|slot| slot.refs == 0 && slot.size == size)
        {
            slot.refs = 1;
            return slot.offset;
        }
        let offset = self
            .slots
            .last()
            .map_or(0, |last| last.offset.saturating_add(last.size));
        self.slots.push(TempSlot {
            offset,
            size,
            refs: 1,
        });
        offset
    }

    /// Frees a reference to the temporary at `offset`.
    pub(crate) fn free(&mut self, offset: u32) {
        if let Some(slot) = self.slots.iter_mut().find(|slot| slot.offset == offset) {
            slot.refs = slot.refs.saturating_sub(1);
        }
    }

    /// Frees every temporary, as a statement's end leaves none referenced.
    pub(crate) fn release_all(&mut self) {
        for slot in &mut self.slots {
            slot.refs = 0;
        }
    }
}

/// What holds a value, `QCC_sref_t`'s `sym` as the comparison warnings read it (FTEF-28.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sym {
    /// A temporary the compiler made.
    Temp,
    /// A definition, whether it is constant (`sym->constant`), and the word in it the value is
    /// at (`ofs`), which the comparison warnings compare too.
    Def(DefId, bool, u32),
    /// An immediate constant, which FTEQCC shares among equal values.
    Immediate(Constant),
    /// The pointer immediate of the address of a definition and the bytes after its start,
    /// relocated as the definition is laid out (`QCC_MakeGAddress`, FTEF-21.36).
    Address(DefId, u32),
    /// The integer immediate of the number of a definition's first global, relocated as the
    /// definition is laid out (`QCC_MakeGAddress` of `type_integer`, FTEF-31.44).
    GlobalNumber(DefId),
}

impl Sym {
    /// The definition it is, if any.
    pub(crate) const fn def(self) -> Option<DefId> {
        match self {
            Self::Def(def, _, _) => Some(def),
            Self::Temp | Self::Immediate(_) | Self::Address(..) | Self::GlobalNumber(_) => None,
        }
    }

    /// The definition from its first word, and the word the value was at.
    pub(crate) const fn whole(self) -> Option<(Self, u32)> {
        match self {
            Self::Def(def, constant, ofs) => Some((Self::Def(def, constant, 0), ofs)),
            Self::Temp | Self::Immediate(_) | Self::Address(..) | Self::GlobalNumber(_) => None,
        }
    }

    /// The same definition `words` further on (`ofs + words`); a temporary or an immediate at
    /// another word is none the comparison warnings know.
    pub(crate) const fn at(self, words: u32) -> Self {
        match self {
            Self::Def(def, constant, ofs) => Self::Def(def, constant, ofs.saturating_add(words)),
            Self::Temp | Self::Immediate(_) | Self::Address(..) | Self::GlobalNumber(_) => {
                Self::Temp
            }
        }
    }

    /// Whether it is constant and no temporary (`sym->constant && !sym->temp`).
    pub(crate) const fn constant(self) -> bool {
        match self {
            Self::Temp => false,
            Self::Def(_, constant, _) => constant,
            Self::Immediate(_) | Self::Address(..) | Self::GlobalNumber(_) => true,
        }
    }
}

impl Value {
    /// A value of `ty` that is no literal.
    pub(crate) const fn of(ty: Type) -> Self {
        Self {
            ty,
            constness: Constness::Variable,
            name: None,
            sym: Sym::Temp,
            readonly: true,
            reference: Reference::Global,
            postinc: false,
            text: None,
            bitfield: None,
            temp: None,
            returned: false,
            made: None,
            string: None,
            call: None,
            word: 0,
            literal: None,
            parameter: None,
            object: Object::Named,
            operand: None,
        }
    }

    /// The operand `name` of a statement, of no type this layer knows: a store's destination.
    pub(crate) fn operand(name: Option<ir::Name>) -> Self {
        Self {
            operand: name,
            ..Self::unknown()
        }
    }

    /// A pointer to `pointee` that is the operand `name`, as a reference holds it: only an
    /// operand of the statements emitted through it, unlike [`Self::named_pointer`], whose value
    /// is the definition, statement or return value it names and is read as that one.
    pub(crate) fn pointer_operand(pointee: Type, name: Option<ir::Name>) -> Self {
        Self {
            operand: name,
            ..Self::of(Type::Pointer(pointee.into()))
        }
    }

    /// The constant `constant`, of its own type.
    pub(crate) fn constant(constant: Constant) -> Self {
        Self {
            constness: Constness::Known(constant),
            sym: Sym::Immediate(constant),
            ..Self::of(constant.ty.value_type())
        }
    }

    /// What the value names as an operand of a generated body's statement: the statement that
    /// made it, the return global for a call's value, a definition's word, or an immediate.
    pub(crate) fn name(&self) -> Option<ir::Name> {
        if let Some(slot) = self.parameter {
            return Some(ir::Name::Parameter(slot));
        }
        if let Some(made) = self.made {
            return Some(match self.word {
                0 => ir::Name::Made(made),
                word => ir::Name::MadeWord(made, word),
            });
        }
        if self.returned {
            return Some(match self.word {
                0 => ir::Name::Return,
                word => ir::Name::ReturnWord(word),
            });
        }
        // A value made or returned anew is named so, whatever operand it was spread from.
        if self.operand.is_some() {
            return self.operand;
        }
        if let Some(string) = self.string {
            return Some(ir::Name::String(ir::StringIndex::new(string)));
        }
        if let Some(&(constant, name)) = self.literal.as_deref()
            && self.known() == Some(constant)
        {
            return Some(name);
        }
        match self.sym {
            Sym::Def(def, _, word) => Some(ir::Name::Def(def, word)),
            Sym::Immediate(constant) => constant.immediate().map(ir::Name::Immediate),
            Sym::Address(def, bytes) => Some(ir::Name::Address(def, bytes)),
            Sym::GlobalNumber(def) => Some(ir::Name::GlobalNumber(def)),
            Sym::Temp => None,
        }
    }

    /// The bit its bitfield starts at as FTEQCC's reference carries it, `ref->bitofs`: an 8- or
    /// 16-bit integer member's is 0, its byte carried in the index instead (`ofs+=(mbitofs>>3);
    /// mbitofs &= 7;`, FTEF-6.48); 0 for a value that is no bitfield.
    pub(crate) fn bit_offset(&self) -> u32 {
        match self.bitfield {
            Some(_) if reference::narrow_bits(&self.ty).is_some() => 0,
            Some(bitfield) => bitfield.offset,
            None => 0,
        }
    }

    /// A pointer to `pointee` whose value is the operand `name`, `QCC_PR_GenerateAddressOf`
    /// giving back the pointer's own reference for `&p[0]` and `&*p` (FTEF-6.49): a
    /// definition's word, a statement's result or the return value; a pointer
    /// the body does not name for any other `name`, which [`Self::name`] then does not give
    /// back.
    pub(crate) fn named_pointer(pointee: Type, name: Option<ir::Name>) -> Self {
        let pointer = Self::of(Type::Pointer(pointee.into()));
        match name {
            Some(ir::Name::Def(def, word)) => Self {
                sym: Sym::Def(def, false, word),
                ..pointer
            },
            Some(ir::Name::Made(made)) => Self {
                made: Some(made),
                ..pointer
            },
            Some(ir::Name::Return) => Self {
                returned: true,
                ..pointer
            },
            _ => pointer,
        }
    }

    /// An array's element at a constant index as the word of its definition it is; any other
    /// value as it is.
    pub(crate) fn placed(self) -> Self {
        let element = matches!(&self.reference, Reference::Element(element) if !element.vector);
        match self.definition_place().and_then(|place| place.sym()) {
            Some(sym) if element => Self {
                reference: Reference::Global,
                sym,
                ..self
            },
            _ => self,
        }
    }

    /// Its value, when it is a constant the model knows the value of.
    pub(crate) const fn known(&self) -> Option<Constant> {
        match self.constness {
            Constness::Known(constant) => Some(constant),
            Constness::Variable | Constness::Opaque => None,
        }
    }

    /// Whether it is a constant 0 of an integer, float or pointer type (`QCC_SRef_IsNull`).
    pub(crate) fn null(&self) -> bool {
        self.known().is_some_and(Constant::null)
    }

    /// What a cast reads of it: a constant of its own type, or a null constant of any type
    /// (`QCC_SRef_IsNull`), as a literal, whose nullness the cast reads (FTEF-19.31), anything
    /// else by its type.
    pub(crate) fn source(&self) -> Source<'_> {
        match self.known() {
            Some(constant) if constant.ty.value_type() == self.ty || constant.null() => {
                Source::Literal(Literal {
                    ty: constant.ty,
                    null: constant.null(),
                })
            }
            Some(_) | None => Source::Typed(&self.ty),
        }
    }

    /// The name FTEQCC prints for it (`QCC_GetSRefName`, FTEF-27.27): `IMMEDIATE` for an
    /// immediate, its definition's name, or for a temporary the name of its type.
    pub(crate) fn label(&self) -> String {
        match (self.sym, self.name.as_deref()) {
            (Sym::Immediate(_), _) => "IMMEDIATE".to_owned(),
            (_, Some(name)) => name.to_owned(),
            // `cast->name`: a function type parsed is named `__function` (FTEF-32.11).
            (_, None) if self.ty.is_function() => "__function".to_owned(),
            (_, None) => self.ty.fteqcc_name(),
        }
    }

    /// The name `QCC_VarAtOffset` prints for it, the emulation warnings' and the refcount's:
    /// `temp_N` for a temporary a statement made (FTEF-27.16), else [`Value::label`].
    pub(crate) fn at_offset(&self) -> String {
        match (self.name.as_deref(), self.temp) {
            (None, Some(offset)) if !matches!(self.sym, Sym::Immediate(_)) => {
                format!("temp_{offset}")
            }
            _ => self.label(),
        }
    }

    /// The value of an expression the checker does not follow, on which nothing is reported.
    pub(crate) const fn unknown() -> Self {
        Self::of(Type::Unknown)
    }

    /// `QCC_GetRefName`: `base.field` for a field, `base[index]` for an element or a string's
    /// character, `base->index` through a pointer (`TEMP` for no index), else its label, an
    /// accessor's member included (FTEF-29.8).
    pub(crate) fn ref_name(&self) -> String {
        let index_name =
            |index: Option<&Value>| index.map_or_else(|| "TEMP".to_owned(), Value::label);
        match &self.reference {
            Reference::Field(field) => format!("{}.{}", field.base, field.field),
            Reference::Element(element) => format!("{}[{}]", element.base, element.index.label()),
            Reference::Character(index) => format!("{}[{}]", self.label(), index.label()),
            Reference::Pointer(pointer) => {
                format!("{}->{}", pointer.base, index_name(pointer.index.as_ref()))
            }
            // The accessor branch writes its name and then `break`s, so the base's is returned.
            Reference::Accessor(_) | Reference::Global | Reference::ArrayHead(_) => self.label(),
        }
    }

    /// How FTEQCC's store names its target (`QCC_StoreSRefToRef`): `base.field` for a field,
    /// `base[index]` for an element at an index that is no immediate, else its label.
    pub(crate) fn place(&self) -> String {
        match &self.reference {
            Reference::Field(field) => format!("{}.{}", field.base, field.field),
            // `base[index]`, but for an immediate index, which names no symbol.
            Reference::Element(element) if !matches!(element.index.sym, Sym::Immediate(_)) => {
                format!("{}[{}]", element.base, element.index.label())
            }
            Reference::Element(element) => element.base.clone(),
            Reference::Global
            | Reference::ArrayHead(_)
            | Reference::Pointer(_)
            | Reference::Character(_)
            | Reference::Accessor(_) => self.label(),
        }
    }

    /// Whether it is an array named bare (`REF_ARRAYHEAD`).
    pub(crate) const fn is_array_head(&self) -> bool {
        matches!(self.reference, Reference::ArrayHead(_))
    }

    /// The field `field` of the entity `base`, holding a `ty`, which may be assigned to; `def`
    /// the field's definition.
    pub(crate) fn field_of(base: &Self, field: String, ty: Type, def: Option<DefId>) -> Self {
        Self {
            readonly: false,
            reference: Reference::Field(Box::new(FieldRef {
                base: base.label(),
                field,
                def,
                dot: None,
                entity: base.name(),
                entity_call: base.call,
                object: base.object,
                element: None,
                selected: None,
                array: None,
            })),
            ..Self::of(ty)
        }
    }
}

/// What a call reads of a parameter of the function it calls (`QCC_typeparam_s`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ParamFacts {
    /// Its name, `paramname`.
    pub(crate) name: Option<String>,
    /// Whether it has a default value, `defltvalue`.
    pub(crate) has_default: bool,
    /// Whether the code generator passes the default: under autoprototyping one naming any
    /// definition but a field is none (FTE-18.8).
    pub(crate) kept_default: bool,
    /// The default's constant when the parameter is a function type's, called through a
    /// value and not by the function's name (FTEF-32.30).
    pub(crate) default_value: Option<ir::Immediate>,
    /// Whether `optional` marks it.
    pub(crate) optional: bool,
    /// Which way its value passes: an out parameter's is stored back after the call.
    pub(crate) passing: Passing,
}

impl ParamFacts {
    /// What a call names for the default of this parameter, the function's `at`th: the
    /// type's own constant, or the default the code generator reads at the function's
    /// declaration (FTE-18.7).
    pub(crate) fn default_name(&self, at: usize) -> Option<ir::Name> {
        self.default_value
            .map(ir::Name::Immediate)
            .or_else(|| u8::try_from(at).ok().map(ir::Name::Default))
    }
}

/// A struct or union member as the checks read it (FTEF-6.42, FTEF-6.15).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StructMemberFacts {
    /// Its type, a bitfield's being its base integer type.
    pub(crate) ty: Type,
    /// Whether it is an array.
    pub(crate) array: bool,
    /// An array's first size, when it is an integer literal (FTEF-6.49).
    pub(crate) length: Option<u32>,
    /// A bitfield's width in bits, when the model knows it.
    pub(crate) bits: Option<u32>,
    /// The bit it starts at from the struct's start, when the model lays the struct out.
    pub(crate) position: Option<u32>,
}

/// An array a struct's member is (FTEF-6.49): its first size, when the model knows it, and
/// where it starts, which its index is added to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemberArray {
    /// Its first size.
    pub(crate) length: Option<u32>,
    /// Where it starts, which its index is added to.
    pub(crate) start: MemberStart,
    /// The pointer the struct is reached through, when it is, whose elements are read and
    /// stored through it (FTEF-31.21).
    pub(crate) through: Option<ir::Name>,
}

/// Where a struct's member array starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MemberStart {
    /// At a word: of the struct through a pointer, else of the definition the struct is in,
    /// the words of what the struct is a member or an element of before the member's.
    Word(u32),
    /// At an index that is no constant, the struct an element at one: that index with the
    /// member's word added, in words from the definition's start.
    Index(Box<Value>),
}

/// A bitfield a value is (`ev_bitfld`, FTEF-6.15): its width and whether its base is signed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bitfield {
    /// The width in bits.
    pub bits: u32,
    /// The bit it starts at within its word, `bitofs`.
    pub offset: u32,
    /// The word it is in, from the struct's start.
    pub word: u32,
    /// The byte of its word it starts at, which its address points to (`bitofs / 8`): a
    /// narrow integer member is read and stored at bit `offset`, 0, but addressed there.
    pub byte: u32,
    /// Whether its base is `int`, read by `OP_BITEXTEND_I`; `uint` is `OP_BITEXTEND_U`.
    pub signed: bool,
}

impl Bitfield {
    /// Its bits at bit 0, `(1u<<bits)-1u` (`QCC_PR_Statement_BitCopy`, FTEF-6.15).
    #[must_use]
    pub fn width_mask(self) -> u32 {
        1_u32
            .checked_shl(self.bits)
            .map_or(u32::MAX, |bit| bit.wrapping_sub(1))
    }

    /// The bits of its word it is not, `~(((1u<<bits)-1u)<<bitofs)`, which a store keeps.
    #[must_use]
    pub fn kept_mask(self) -> u32 {
        !self.width_mask().checked_shl(self.offset).unwrap_or(0)
    }

    /// The operand `OP_BITEXTEND_*` reads it by, `QCC_MakeUIntConst((bitofs<<8)|bits)`.
    #[must_use]
    pub fn extend_operand(self) -> u32 {
        // The offset is the operand's second byte, the width its first.
        const OFFSET_SHIFT: u32 = 8;
        self.offset
            .checked_shl(OFFSET_SHIFT)
            .map_or(self.bits, |high| high | self.bits)
    }

    /// `OP_BITEXTEND_I` of a signed base, `OP_BITEXTEND_U` of an unsigned one.
    #[must_use]
    pub const fn extend_op(self) -> qc_progs::Op {
        if self.signed {
            qc_progs::Op::BitextendI
        } else {
            qc_progs::Op::BitextendU
        }
    }
}

/// What a value refers to, as FTEQCC's references are of kinds (`QCC_ref_t::type`). The kinds
/// that carry names are boxed, so that a value stays small on the checker's stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reference {
    /// A definition, temporary or immediate, read directly (`REF_GLOBAL`).
    Global,
    /// An entity's field (`REF_FIELD`).
    Field(Box<FieldRef>),
    /// An array named bare, whose type is its elements' (`REF_ARRAYHEAD`): reading it takes its
    /// address (FTEF-31.4). A struct's member array carries its length and its word in the
    /// struct, which no definition holds (FTEF-6.49).
    ArrayHead(Option<MemberArray>),
    /// A word of a definition at an index (`REF_ARRAY`, `REF_GLOBAL` with an index).
    Element(Box<ElementRef>),
    /// What a pointer points at (`REF_POINTER`), at an index or not (FTEF-31.3).
    Pointer(Box<PointerRef>),
    /// A string's character (`REF_STRING`) at its index, a float or an integer (FTEF-31.2).
    Character(Box<Value>),
    /// An accessor's member, read and stored through its functions (`REF_ACCESSOR`, FTEF-10.7).
    Accessor(Box<AccessorRef>),
}

/// An accessor's member: what it is, its name and its index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AccessorRef {
    /// The member, as its accessor declares it.
    pub(crate) facts: AccessorFacts,
    /// Its name, empty for the indexer.
    pub(crate) name: String,
    /// Its index, when it takes one and one was given.
    pub(crate) index: Option<Value>,
    /// The accessor's value, `ref->base`, the first argument of its functions.
    pub(crate) base: Value,
}

/// An entity's field: the labels of the entity and of the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldRef {
    /// The entity's label.
    pub(crate) base: String,
    /// The field's label.
    pub(crate) field: String,
    /// The field's definition, when it is one; an array of fields is indexed (FTEF-31.2).
    pub(crate) def: Option<DefId>,
    /// The span of the `.` of the `e.f` it was read from, by which its load is kept as a
    /// fragment of the intermediate layer.
    pub(crate) dot: Option<Span>,
    /// What the entity names as an operand of a generated body's statement.
    pub(crate) entity: Option<ir::Name>,
    /// The generated `CALL` whose value the entity is, when it is one.
    pub(crate) entity_call: Option<u32>,
    /// Which symbol the entity is ([`Object`]).
    pub(crate) object: Object,
    /// FTEF-31.33: the word, within an array of fields, of the field a constant index (and a
    /// vector's component after it) selected; `None` for the array named whole and for a
    /// field that is no array's.
    pub(crate) element: Option<u32>,
    /// FTEF-31.19: the field an array of fields' index that is no constant selected, the value
    /// of the statement that loaded it; the field is then that, not the definition.
    pub(crate) selected: Option<ir::Name>,
    /// FTEF-6.39: the member array, of a struct field's struct, the field is the head of, which
    /// an index selects an element of, from the array's word in the field's definition.
    pub(crate) array: Option<MemberArray>,
}

impl FieldRef {
    /// The field as an operand of a generated statement: the one an index selected, else the
    /// definition's.
    pub(crate) fn operand(&self) -> Option<ir::Name> {
        self.selected.or_else(|| {
            self.def
                .map(|def| ir::Name::Def(def, self.element.unwrap_or(0)))
        })
    }
}

/// An array's element or a vector's component; the index is the model's to read only when it is
/// no constant (FTEF-31.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ElementRef {
    /// The definition's label.
    pub(crate) base: String,
    /// The index.
    pub(crate) index: Value,
    /// Whether the definition is a vector, indexed by component.
    pub(crate) vector: bool,
}

/// What a pointer points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PointerRef {
    /// The pointer's label.
    pub(crate) base: String,
    /// The index, an element's.
    pub(crate) index: Option<Value>,
    /// What the pointer names as an operand of a generated body's statement, `*p`'s `p`.
    pub(crate) named: Option<ir::Name>,
}

impl Reference {
    /// The element at `index` of the definition labelled `base`, a vector's component when
    /// `vector`.
    pub(crate) fn element(base: String, index: Value, vector: bool) -> Self {
        Self::Element(Box::new(ElementRef {
            base,
            index,
            vector,
        }))
    }

    /// The accessor member `name`, described by `facts`, at `index`.
    pub(crate) fn accessor(
        facts: AccessorFacts,
        name: String,
        index: Option<Value>,
        base: Value,
    ) -> Self {
        Self::Accessor(Box::new(AccessorRef {
            facts,
            name,
            index,
            base,
        }))
    }

    /// What the pointer labelled `base` points at, at `index`.
    pub(crate) fn pointer(base: String, index: Option<Value>, named: Option<ir::Name>) -> Self {
        Self::Pointer(Box::new(PointerRef { base, index, named }))
    }

    /// `*p` of the pointer labelled `base` that names `named` as an operand.
    pub(crate) fn dereferenced(base: String, named: Option<ir::Name>) -> Self {
        Self::Pointer(Box::new(PointerRef {
            base,
            index: None,
            named,
        }))
    }
}

/// Whether an expression's value is read or thrown away (`QCC_PR_DiscardExpression`,
/// `QCC_PR_DiscardRef` against `QCC_RefToDef`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueUse {
    /// The value is read.
    Read,
    /// The value is discarded: a statement's expression, a `for` clause, a comma's left side.
    Discarded,
}

/// Whether a stored value folds into the statement that made it or is stored as a
/// definition is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fold {
    /// It folds into the statement that made it.
    Folded,
    /// It is stored.
    Stored,
}

/// What a store writes to a definition or to an element at a constant index
/// ([`Checker::store_to_ref`](crate::check::expr::Checker)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RefStore {
    /// An `=`, which writes a definition's store itself; an element's folds as given.
    Assigned(Fold),
    /// A compound assignment, a step or a call's value given back to an argument: a
    /// definition's store is written, folded where it can be; an element's folds as given, or
    /// with none given, when the value is the last temporary.
    Updated(Option<Fold>),
    /// A value packed into its word, which is its only store (FTEF-6.48).
    Packed,
}

/// Whether a value is a constant (`QCC_SRef_EvalConst`, FTEF-26.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Constness {
    /// Not a constant: no folding reads it.
    Variable,
    /// A constant the model knows the value of.
    Known(Constant),
    /// A constant whose value the model does not follow; nothing that its value decides, folding
    /// or emulation, is checked.
    Opaque,
}

/// The lists of files FTEQCC keeps as it reads the program's calls (FTEF-17.19).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PathList {
    /// `precache_sound`, `sound`, `localsound` and `used_sound`.
    Sound,
    /// `precache_model`, `setmodel` and `used_model`.
    Model,
    /// `precache_texture`.
    Texture,
    /// `precache_file`.
    File,
}

/// The default an `autocvar` call gives its cvar, as the call compares it with the cvar's
/// earlier value (FTEF-17.17).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CvarValue {
    /// A number or vector constant.
    Number(Constant),
    /// A string immediate's text.
    Text(String),
    /// A value the model keeps no words of.
    Unknown,
}

impl CvarValue {
    /// The value a global's initialiser `literal` gives it.
    pub(crate) fn of_literal(literal: &LiteralValue) -> Self {
        match literal {
            LiteralValue::Float(bits) => Self::Number(Constant::float(f32::from_bits(*bits))),
            LiteralValue::Vector(bits) => Self::Number(Constant::vector(bits.map(f32::from_bits))),
            LiteralValue::String(text) => Self::Text(unquoted(text)),
            LiteralValue::Builtin { .. } | LiteralValue::Text(_) => Self::Unknown,
        }
    }

    /// The initialiser that gives a global this value, which a later definition of it is
    /// compared with; `None` for one of a type the model keeps no literal of.
    pub(crate) fn literal(&self) -> Option<LiteralValue> {
        match self {
            Self::Number(c) if c.ty == ConstType::Float => Some(LiteralValue::Float(c.u())),
            Self::Number(c) if c.ty == ConstType::Vector => {
                Some(LiteralValue::Vector(c.v().map(f32::to_bits)))
            }
            Self::Text(text) => Some(LiteralValue::String(format!("\"{text}\""))),
            Self::Number(_) | Self::Unknown => None,
        }
    }
}

/// A checked function body: the type of each expression, by where it starts and ends in the
/// body's text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypedBody {
    opcodes: HashMap<(usize, usize), qc_progs::Op>,
    generated: Vec<ir::BodyStatement>,
    strings: Vec<Vec<u8>>,
    translated_at: Vec<(u32, usize)>,
    origins: Vec<(u32, usize)>,
    locals: Vec<(u32, DefId)>,
    start: usize,
    followed: bool,
    effects: Vec<(u32, ir::Effect)>,
    tree: tree::Tree,
}

impl TypedBody {
    /// A body the model writes itself, with no text of its own: its statements and the strings
    /// they name (FTEF-9.27).
    pub(crate) fn written(generated: Vec<ir::BodyStatement>, strings: Vec<Vec<u8>>) -> Self {
        Self {
            generated,
            strings,
            followed: true,
            ..Self::default()
        }
    }

    /// The typed tree of the body: each statement and expression the check read (ADR-0032).
    #[must_use]
    pub const fn tree(&self) -> &tree::Tree {
        &self.tree
    }

    /// The type of the expression at `span`, if the check typed one there: its node's in the
    /// tree.
    #[must_use]
    pub fn type_at(&self, span: Span) -> Option<&Type> {
        self.tree.type_at(span)
    }

    /// The opcode `QCC_PR_ChooseOpcode` chose for the binary operator whose token is at
    /// `span`, if the check chose one (FTEF-23.4).
    #[must_use]
    pub fn opcode_at(&self, span: Span) -> Option<qc_progs::Op> {
        self.opcodes.get(&(span.start, span.end)).copied()
    }

    /// The opcodes of the statements the check generated for the body, in order: the model of
    /// the whole body the intermediate layer is being built from (`docs/design/back-end.md`).
    #[must_use]
    pub fn generated(&self) -> &[ir::BodyStatement] {
        &self.generated
    }

    /// Whether [`TypedBody::generated`] holds every statement the body generates: false when the
    /// checker read a construct whose statements it does not follow, which the code generator
    /// then writes from the syntax tree.
    #[must_use]
    pub const fn followed(&self) -> bool {
        self.followed
    }

    /// What the body makes without a statement that reads it, in order, each with the index of
    /// the generated statement it is made before: each local it declares, the immediate a fold
    /// makes (FTEF-26.2), and each definition, immediate, array function and temporary a
    /// statement FTEQCC generates and takes out again named or took (FTE-3.6, FTEF-34.16).
    #[must_use]
    pub fn effects(&self) -> &[(u32, ir::Effect)] {
        &self.effects
    }

    /// Where each source statement starts, a byte offset, with the index of the first generated
    /// statement recorded at it, in order: what [`TypedBody::origin`] reads.
    #[must_use]
    pub fn origins(&self) -> &[(u32, usize)] {
        &self.origins
    }

    /// The bytes of each string literal the statements name, by [`ir::StringIndex`].
    #[must_use]
    pub fn strings(&self) -> &[Vec<u8>] {
        &self.strings
    }

    /// Each translated string, by its [`ir::StringIndex`], with where its literal starts: what
    /// [`TypedBody::translated_at`] reads.
    #[must_use]
    pub fn translated(&self) -> &[(u32, usize)] {
        &self.translated_at
    }

    /// Where the body starts in its file, a byte offset: which of a definition's bodies it is.
    #[must_use]
    pub const fn start(&self) -> usize {
        self.start
    }

    /// Each local the body declares, in order, with the index of the generated statement it is
    /// declared before.
    #[must_use]
    pub fn locals(&self) -> &[(u32, DefId)] {
        &self.locals
    }

    /// Where the source statement the generated statement `at` was recorded at starts, a
    /// byte offset; `None` before the body's first statement, which the function's name is.
    #[must_use]
    pub fn origin(&self, at: ir::StatementIndex) -> Option<usize> {
        let index = at.get();
        let at = self.origins.partition_point(|&(first, _)| first <= index);
        self.origins
            .get(at.checked_sub(1)?)
            .map(|&(_, origin)| origin)
    }

    /// The bytes of the string literal [`ir::Name::String`] `index` names, as FTEQCC's lexer
    /// reads them.
    #[must_use]
    pub fn string(&self, index: ir::StringIndex) -> Option<&[u8]> {
        self.strings
            .get(usize::try_from(index.get()).ok()?)
            .map(Vec::as_slice)
    }

    /// Where the literal of the translated string `index` starts in the body's file, a byte
    /// offset, the place of the `dotranslate_N` global it makes (FTEF-21.41).
    #[must_use]
    pub fn translated_at(&self, index: ir::StringIndex) -> Option<usize> {
        self.translated_at
            .iter()
            .find(|(at, _)| *at == index.get())
            .map(|&(_, start)| start)
    }
}

impl Type {
    /// FTEF-34.9: checks the initialiser `expr` of the global `name` of this type at global scope:
    /// read, cast to this type, and "initializer for 'NAME' is not constant" when it is no
    /// constant. FTEF-34.9: checks a global's initialiser `expr` at global scope, and returns what
    /// it folds to.
    pub(crate) fn check_initialiser(
        &self,
        env: &mut dyn Env,
        expr: &ast::Expr,
        name: &str,
    ) -> Option<crate::InitialValue> {
        let mut checker = expr::Checker::new(env);
        checker.global = true;
        checker.initialiser(expr, self, name)
    }
}

/// Whether a value of basic type `from` stored to `to` is converted by opcodes (FTEF-22).
pub(crate) fn converts(from: etype::Etype, to: etype::Etype) -> bool {
    !emulate::conversion_opcodes(from, to).is_empty()
}

/// Which of FTEQCC's readers takes an array's size, which decides what it refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizeReader {
    /// A definition's, `QCC_PR_ParseDefArray`: `QCC_Eval_Int` of any constant number, else
    /// "Array length is not a constant" (FTEF-19.62).
    DefArray,
    /// A struct's or class's member's and a later dimension's, `QCC_PR_IntConstExpr`: an
    /// integer, or a float or double with no fraction, else "Value is not an integer constant"
    /// (FTEF-6.36).
    IntConstExpr,
}

impl SizeReader {
    /// The size the constant `c` gives, or the error this reader refuses it with: a vector or
    /// string `QCC_Eval_Int` cannot read is "Unable to evaluate to numeric constant" (QCD-4.82).
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEF-6.36: QCC_PR_IntConstExpr's exact (float)i == ev->_float"
    )]
    fn size(self, c: Constant) -> Result<i32, (Code, &'static str)> {
        let size = match self {
            Self::DefArray => {
                return c
                    .eval_int()
                    .ok_or((Code::E0360, "Unable to evaluate to numeric constant"));
            }
            Self::IntConstExpr => match c.ty {
                ConstType::Integer | ConstType::Uint => Some(c.i()),
                ConstType::Int64 | ConstType::Uint64 => i32::try_from(c.i64()).ok(),
                ConstType::Float => c.eval_int().filter(|&i| f64::from(i) == f64::from(c.f())),
                ConstType::Double => c.eval_int().filter(|&i| f64::from(i) == c.d()),
                ConstType::Vector | ConstType::String => None,
            },
        };
        size.ok_or_else(|| self.refusal())
    }

    /// The error a size this reader refuses is when it is no constant.
    fn refusal(self) -> (Code, &'static str) {
        match self {
            Self::DefArray => (Code::E0366, "Array length is not a constant"),
            Self::IntConstExpr => (Code::E0262, "Value is not an integer constant"),
        }
    }
}

/// FTEF-19.62, FTEF-6.36: the size `expr` of a global array or a member's, read at global
/// scope by `reader` and folded. The size, when it is one.
pub(crate) fn array_length(env: &mut dyn Env, expr: &ast::Expr, reader: SizeReader) -> Option<u32> {
    let mut checker = expr::Checker::new(env);
    checker.global = true;
    checker.array_length(expr, reader).ok().flatten()
}

/// Checks `body`, reporting through `env`, and returns its types.
pub(crate) fn check_body(env: &mut dyn Env, body: &ast::FunctionBody) -> TypedBody {
    if !env.fteqcc() {
        return vanilla::check_body(env, body);
    }
    let mut checker = expr::Checker::new(env);
    checker.nested = body
        .syntax()
        .ancestors()
        .skip(1)
        .any(|node| node.kind() == qc_syntax::SyntaxKind::FunctionBody);
    // FTEF-32.26: the parameters past the eighth slot are copied from their `$parmN` globals.
    checker.extra_parameters(body.syntax().span());
    // FTE-18.6: a variadic function first stores, before its `STATE`, each parameter slot after its
    // named ones to
    // its `__va_list`.
    if checker.function.variadic {
        checker.variadic_prologue();
    }
    // QC-13.6: `[frame, think]` is the body's first statement, `STATE`; FTEF-18.3,
    // FTEF-18.43: its frame and think any expressions, or a frame cycle.
    // A fatal error in it is reported, and the body checked on (FTEF-23.6).
    if let Some(state) = body.state() {
        let open = checker.tree.open();
        let header = checker.state_header(&state);
        let span = state.syntax().span();
        // The header's node has the opcode it was emitted as, when it is one statement.
        let typed = tree::Typed {
            opcode: checker.opcodes.get(&(span.start, span.end)).copied(),
            ..tree::Typed::default()
        };
        checker
            .tree
            .close(open, tree::Kind::Stmt(tree::Stmt::State), span, typed);
        if header.is_err() {
            checker.followed = false;
        }
    }
    if let Some(block) = body.block()
        && checker.start_function(block.syntax().span())
    {
        checker.block(&block);
        checker.name_jumps();
        let end = block
            .syntax()
            .token_of(qc_syntax::SyntaxKind::RBrace)
            .map_or_else(|| block.syntax().span(), |brace| brace.span());
        checker.finish_function(end);
    }
    // FTEF-32.24: `QCC_PR_FinaliseFunction` writes the out parameters back before the `ret*`
    // local's `RETURN`, or else before the `DONE` of a body whose last statement is neither a
    // `RETURN` nor a `DONE` (`needsdone`).
    let ended = checker
        .generated
        .last()
        .is_some_and(|last| matches!(last.op, qc_progs::Op::Return | qc_progs::Op::Done));
    if checker.ret_local || !ended {
        checker.return_outs(body.syntax().span());
    }
    // FTE-18.10: a body that made the `ret*` local returns it once more before its `DONE`.
    if checker.ret_local {
        checker.generated.push(ir::BodyStatement {
            a: Some(ir::Name::RetLocal),
            ..ir::BodyStatement::bare(qc_progs::Op::Return)
        });
    }
    // QC-13.7: the body ends with `DONE`.
    checker
        .generated
        .push(ir::BodyStatement::bare(qc_progs::Op::Done));
    TypedBody {
        start: body.syntax().span().start,
        ..checker.finish()
    }
}

/// What `__FUNC__` is outside every function, `pr_scope?pr_scope->name:"<NO FUNCTION>"`.
pub const NO_FUNCTION: &str = "<NO FUNCTION>";

/// Whether `name` is FTEQCC's built-in constant for the function it is written in, `__FUNC__`
/// or `__func__` (FTEF-14.82).
#[must_use]
pub fn is_function_name(name: &str) -> bool {
    matches!(name, "__FUNC__" | "__func__")
}
