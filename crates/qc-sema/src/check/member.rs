// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseField, QCC_PR_ParseRefArrayPointer

//! Member access, `a.b` and `a->b`, as FTEQCC types it (FTEF-24): an entity's field, a
//! vector's component, a vector field's component field, a string's length and a struct's or
//! union's member.

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _};
use qc_syntax::c_scalar::CScalar;

use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::pointer;
use crate::check::reference::{expected_after, narrow_bits};
use crate::check::statement::Moved;
use crate::check::{
    Bitfield, Constness, ElementRef, FieldRef, MemberArray, MemberStart, Reference, Sym, Value,
};
use crate::ir;
use crate::ty::{SimpleType, Type};
use crate::{DefId, tree};

/// The alignment of a member that takes whole words, in bits.
pub(super) const WORD_ALIGNMENT: u32 = 32;

/// A word's 32 bits as a shift: a member's offset in bits, `>> 5`, is its word.
const WORD_BITS_SHIFT: u32 = 5;
/// The bits of a word below its start, `& 31`.
const WORD_MASK: u32 = 31;
/// A byte's 8 bits as a shift: a bit offset `>> 3` is its byte.
const BYTE_SHIFT: u32 = 3;
/// The bits of an 8-bit integer (FTEF-2.12).
const BYTE_BITS: u32 = 8;
/// The bits of a 16-bit integer (FTEF-2.12).
const SHORT_BITS: u32 = 16;

/// How a vector component's base is written: `e.fv.y` or `(e.fv).y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BaseForm {
    /// Named bare.
    Bare,
    /// In parentheses.
    Parenthesized,
}

/// The opcodes that load a value an index reads through, a pointer or an entity: an entity's
/// field, an array's element, or what another pointer points at.
const POINTER_LOADS: [Op; 11] = [
    Op::LoadEnt,
    Op::LoadaEnt,
    Op::LoadpEnt,
    Op::LoadI,
    Op::LoadP,
    Op::LoadF,
    Op::LoadaI,
    Op::LoadaF,
    Op::LoadpI,
    Op::LoadpP,
    Op::LoadpF,
];

impl Checker<'_> {
    /// The value of the member access `field` (FTEF-24).
    pub(super) fn member(&mut self, field: &ast::FieldExpr) -> Checked {
        let base = self.expr_of(field.base())?;
        let Some(selector) = field.field() else {
            return Ok(Value::unknown());
        };
        // FTEF-5.2: a value of an array type is its member's array.
        let base = self.array_type_member(base, field.syntax().span())?;
        // FTEF-24.8: an array's only member is `length`, an `int`; the resolver reports any
        // other (FTE-13). FTEF-26.13: a size the model knows is the value, a member array's its
        // own.
        if base.is_array_head() {
            return Ok(match selector_name(&selector) {
                Some((name, _)) if name == "length" => self
                    .head_length(&base)
                    .and_then(|n| i32::try_from(n).ok())
                    .map_or_else(length, pointer::int),
                Some(_) | None => Value::unknown(),
            });
        }
        // FTEF-10.3: an accessor's member, read or stored through its functions.
        if let Some((name, _)) = selector_name(&selector)
            && let Some(accessor) = self.accessor_member(&base, &name, field.syntax().span())?
        {
            // FTEF-10.7: a member that takes an index is followed by its `[`
            // (`QCC_PR_Expect("[")`).
            let indexed = field
                .syntax()
                .parent()
                .and_then(ast::IndexExpr::cast)
                .and_then(|index| index.base())
                .is_some_and(|b| b.syntax() == field.syntax());
            if let Reference::Accessor(member) = &accessor.reference
                && member.facts.indexer.is_some()
                && !indexed
            {
                let found = token_after(field.syntax());
                let message = format!("expected [, found {found}");
                return self.fatal(Code::E0204, field.syntax().span(), message);
            }
            return Ok(accessor);
        }
        // FTEF-10.7: a member an accessor type does not have, but on an entity's, is "NAME is
        // not a member of TYPE", an error that leaves a `void` 0.
        if let Some((name, span)) = selector_name(&selector)
            && self.env.has_accessors(&base.ty)
            && self.etype_of(&base.ty) != Some(Etype::Entity)
        {
            let message = format!("{name} is not a member of {}", base.ty.fteqcc_name());
            self.env.report(Code::E0261, span, message);
            return Ok(Value {
                readonly: false,
                ..Value::of(Type::Simple(SimpleType::Void))
            });
        }
        let Some(shape) = self.env.shape(&base.ty) else {
            self.expr(&selector)?;
            return Ok(Value::unknown());
        };
        let base_ty = base.ty.clone();
        let value = match shape.etype {
            // `QCC_PR_ParseField` reads the entity to select its field.
            Etype::Entity => {
                let entity = self.read(base, field.syntax().span())?;
                let mut value = self.entity_field(&entity, &selector)?;
                if let Reference::Field(slot) = &mut value.reference {
                    slot.dot = field
                        .syntax()
                        .token_of(qc_syntax::SyntaxKind::Dot)
                        .map(|dot| dot.span());
                }
                // GMQ-22.3: an element picked inside `e.( )` is already the field.
                if self.picked_field(&selector).is_some() {
                    return Ok(value);
                }
                value
            }
            Etype::Vector => {
                let base_form = if matches!(field.base(), Some(ast::Expr::Paren(_))) {
                    BaseForm::Parenthesized
                } else {
                    BaseForm::Bare
                };
                self.vector_component(&base, &selector, base_form)?
            }
            Etype::Field if shape.holds == Some(Etype::Vector) => self.swizzle(
                &selector,
                Type::Field(Type::Simple(SimpleType::Float).into()),
            )?,
            Etype::String => self.string_method(&base, &selector)?,
            Etype::Struct | Etype::Union => self.struct_value(&base, field, &selector)?,
            Etype::Field if matches!(shape.holds, Some(Etype::Struct | Etype::Union)) => {
                let Type::Field(held) = &base.ty else {
                    return Ok(Value::unknown());
                };
                let (member, _) = self.struct_member(held, &selector);
                Value::of(Type::Field(member.ty.into()))
            }
            // The pointer is read to select through it, as an entity is.
            Etype::Pointer => {
                let span = field.syntax().span();
                let pointer = self.read(base, span)?;
                self.pointer_member(&pointer, &selector, span)?
            }
            // FTEF-24.10: a value of a type with no members ends the expression before the
            // `.`: the statement goes on with the value, and the `.` is then "expected ;, found
            // ."; inside parentheses, a call's arguments or an index the construct expects its
            // own token at once.
            Etype::Void
            | Etype::Float
            | Etype::Field
            | Etype::Function
            | Etype::Integer
            | Etype::Uint
            | Etype::Int64
            | Etype::Uint64
            | Etype::Double
            | Etype::Enum
            | Etype::Boolean
            | Etype::Variant => {
                self.statement_before(field.syntax(), field.base());
                let expected = expected_after(field.syntax());
                let message = format!("expected {expected}, found .");
                let span = field.syntax().span();
                if self.pending.is_none() {
                    self.pending = Some((message, span));
                }
                return Ok(base);
            }
        };
        match shape.etype {
            Etype::Entity | Etype::Struct | Etype::Union => {
                self.field_array_head(field, &base_ty, value)
            }
            _ => Ok(value),
        }
    }

    /// FTEF-31.38: an array of fields selected with no `[` after it, `e.a` of `.float a[2]`, a
    /// class's `float a[2]` or a struct field's member array, is its head, which
    /// `QCC_PR_ParseField` refuses (`if (field->type != REF_ARRAYHEAD && ...)`): naming it takes
    /// its address (`QCC_GetSRefName(QCC_RefToDef(field, false))`), on the id target the error
    /// of FTEF-31.4, else "NAME is not a field", or "... of class CLASS", NAME the address's
    /// type, the field's type or a class member's name and `*`.
    fn field_array_head(&mut self, field: &ast::FieldExpr, base: &Type, value: Value) -> Checked {
        let Reference::Field(f) = &value.reference else {
            return Ok(value);
        };
        let head = f.array.is_some() || f.def.is_some_and(|def| self.env.is_array(def));
        let parent = field.syntax().parent();
        let indexed = parent
            .clone()
            .and_then(ast::IndexExpr::cast)
            .and_then(|index| index.base())
            .is_some_and(|b| b.syntax() == field.syntax());
        // `e.(a[i])`: the selector is the element the parentheses index.
        let mut selector = field.field();
        while let Some(ast::Expr::Paren(paren)) = &selector {
            selector = paren.expr();
        }
        let element = matches!(selector, Some(ast::Expr::Index(_)));
        if !head || indexed || element {
            return Ok(value);
        }
        let span = field.syntax().span();
        // `e.a.length`: `QCC_PR_ParseRefValue` reads `a.length` as the selector, the array's
        // length, a constant, so no address is taken (FTEF-24.8).
        let length = parent
            .and_then(ast::FieldExpr::cast)
            .and_then(|outer| outer.field())
            .and_then(|outer| selector_name(&outer))
            .is_some_and(|(name, _)| name == "length");
        if length {
            return self.fatal(Code::E0318, span, "IMMEDIATE is not a field".to_owned());
        }
        let address = Value {
            reference: Reference::ArrayHead(None),
            ..value.clone()
        };
        self.address_of(&address, span)?;
        let class = self.etype_of(base) == Some(Etype::Entity);
        let message = match (base, field.field().as_ref().and_then(selector_name)) {
            (Type::Named(class_name), Some((member, _))) if class => {
                format!("{member}* is not a field of class {class_name}")
            }
            _ => format!(".{}* is not a field", value.ty.fteqcc_name()),
        };
        self.fatal(Code::E0318, span, message)
    }

    /// FTEF-24.18: under `qccx` `e[f]` and `e^[f]` of an entity `base` (`QCC_PR_ParseField`):
    /// the field `f`'s value is, `field->cast = type_floatfield`, read before the entity, of a
    /// float or a vector; `None` when the base is no entity or `qccx` is off at `bracket`.
    pub(super) fn qccx_field(
        &mut self,
        base: &Value,
        index: &ast::IndexExpr,
        bracket: Span,
    ) -> Result<Option<Value>, Fatal> {
        if !self
            .env
            .flags_at(bracket.start)
            .has(qc_preproc::FteFlag::Qccx)
            || base.is_array_head()
            || self.etype_of(&base.ty) != Some(Etype::Entity)
        {
            return Ok(None);
        }
        let span = index.syntax().span();
        let (field, held) = match index.index() {
            // `QCC_PR_Expect("["); field = QCC_PR_RefExpression(&fieldbuf, TOP_PRIORITY, 0);`:
            // the elements are one expression, its commas the comma operator's.
            Some(ast::Expr::Vector(vector)) => {
                let mut last: Option<Value> = None;
                for element in vector.elements() {
                    // FTE-18.13: a call's value the comma discards is freed.
                    if let Some(discarded) = last.take()
                        && discarded.returned
                        && self.live_call == discarded.call
                    {
                        self.live_return = None;
                        self.live_call = None;
                    }
                    last = Some(self.value(Some(element))?);
                }
                (last, SimpleType::Vector)
            }
            other => (Some(self.value(other)?), SimpleType::Float),
        };
        let Some(field) = field else {
            return Ok(Some(Value::unknown()));
        };
        if field.ty == Type::Unknown {
            return Ok(Some(Value::unknown()));
        }
        let label = field.label();
        let (def, selected) = match field.sym.def() {
            Some(def) if field.reference == Reference::Global => (Some(def), None),
            _ => (None, self.name_of(&field)),
        };
        if def.is_none() && selected.is_none() {
            self.followed = false;
        }
        let entity = self.read(base.clone(), span)?;
        let mut value = Value::field_of(&entity, label, Type::Simple(held), def);
        if let Reference::Field(slot) = &mut value.reference {
            slot.selected = selected;
        }
        Ok(Some(value))
    }

    /// FTEF-24.16: the member a class's scope names at `at`, as the global `CLASS::name` a call
    /// makes with the entity as `self` (`REF_NONVIRTUAL`).
    fn member_global(&self, base: &Value, at: usize, scope: &str) -> Option<Value> {
        let def = self.env.reference(at)?;
        let member = self.member_global_of(base, def)?;
        let field = format!("{scope}::{}", self.env.definition(def)?.name);
        Some(Value::field_of(base, field, member.ty, Some(def)))
    }

    /// FTEF-24.16: a class's member `def` as the global `CLASS::name`, its class's name
    /// written, called with the entity as `self`.
    fn member_global_of(&self, base: &Value, def: DefId) -> Option<Value> {
        let member = self.env.definition(def)?;
        let class = self.env.definition(member.member_of?)?;
        let field = format!("{}::{}", class.name, member.name);
        let ty = match &member.ty {
            Type::Field(held) => held.as_ref().clone(),
            other => other.clone(),
        };
        Some(Value::field_of(base, field, ty, Some(def)))
    }

    /// FTEF-24.1: an entity's field, `QCC_PR_ParseField`: the selector, or the expression in
    /// parentheses after `.`, must be a field, whose value is what the field holds; anything else
    /// is "NAME is not a field", or "NAME is not a field of class CLASS" on a class's value.
    fn entity_field(&mut self, base: &Value, selector: &ast::Expr) -> Checked {
        let mut selected = None;
        let field = match selector {
            ast::Expr::Name(name_ref) => {
                let Some(token) = name_ref.name() else {
                    return Ok(Value::unknown());
                };
                let name = token.text_lossless();
                let at = token.span().start;
                // FTEF-24.16: `e.CLASS::name` names the member function's global.
                if let Some(scope) = name_ref.scope()
                    && let Some(member) = self.member_global(base, at, &scope.text_lossless())
                {
                    return Ok(member);
                }
                // A class's member is a field of its type (`QCC_PR_ParseEntClass`), looked up
                // as `CLASS::NAME` in the base's class and its parents first (FTEF-24.6).
                if let Some(member) = self.env.class_member(&base.ty, &name, at)
                    && let Some(def) = self.env.definition(member)
                {
                    return Ok(Value::field_of(base, name, def.ty.clone(), Some(member)));
                }
                if let Some(accessor) = self.accessor_member(base, &name, token.span())? {
                    return Ok(accessor);
                }
                let found = self.env.reference(token.span().start).and_then(|id| {
                    self.env
                        .definition(id)
                        .filter(|def| def.member_of.is_none())
                        .map(|def| (id, def.ty.clone()))
                });
                let Some((id, ty)) = found else {
                    // FTEF-24.9: a name FTEQCC declares as it reads it, an intrinsic's or
                    // `nil`, is a value, and no field.
                    if let Some(shown) = intrinsic_value(&name) {
                        let message = format!("{shown} is not a field");
                        return self.fatal(Code::E0318, token.span(), message);
                    }
                    return Ok(self.unknown_field(base, &name, token.span()));
                };
                (ty, name, token.span(), Some(id))
            }
            ast::Expr::Paren(paren) => {
                // GMQ-22.3: an element of an array of fields is the field its index names, which
                // the array's accessor gives; the body is not followed.
                if let Some(picked) = self.picked_field(selector) {
                    // The selector and the element in it are nodes of the tree, each the
                    // field the element is, though the check reads only the index.
                    let paren_node = self.tree.open();
                    let index_node = self.tree.open();
                    let at = self.value(picked.index.index());
                    // A fatal error reading the index leaves both without a type.
                    let element = at.is_ok().then(|| Type::Field(picked.held.clone().into()));
                    for (open, kind, span) in [
                        (index_node, tree::Expr::Index, picked.index.syntax().span()),
                        (paren_node, tree::Expr::Paren, paren.syntax().span()),
                    ] {
                        let typed = tree::Typed {
                            ty: element.clone(),
                            ..tree::Typed::default()
                        };
                        self.tree.close(open, tree::Kind::Expr(kind), span, typed);
                    }
                    let at = at?;
                    // GMQ-22.2: a constant index past the array's end.
                    let constant = at.known().and_then(Constant::eval_int);
                    let length = self.env.array_length(picked.def);
                    self.bounds(constant, length, picked.index.syntax().span());
                    self.followed = false;
                    return Ok(Value::field_of(
                        base,
                        picked.name,
                        picked.held,
                        Some(picked.def),
                    ));
                }
                // `QCC_GetSRefName` of the value: a definition's name, `IMMEDIATE`, or a
                // temporary's type.
                let value = self.expr_of(paren.expr())?;
                // FTEF-24.16: `e.(CLASS::name)` names the member function's global.
                if let Some(def) = value.sym.def()
                    && let Some(member) = self.member_global_of(base, def)
                {
                    return Ok(member);
                }
                let span = selector.syntax().span();
                let label = value.label();
                // FTEF-24.17: a selector that is no definition read directly, `e.(o.fld)`, is
                // read where it is written, and the field is its value (`QCC_RefToDef(field,
                // true)`).
                if value.reference != Reference::Global {
                    let (ty, def) = (value.ty.clone(), value.sym.def());
                    let read = self.read(value, span)?;
                    selected = self.name_of(&read);
                    if selected.is_none() {
                        self.followed = false;
                    }
                    (ty, label, span, def)
                } else {
                    (value.ty, label, span, value.sym.def())
                }
            }
            other => {
                self.expr(other)?;
                return Ok(Value::unknown());
            }
        };
        let (ty, label, span, def) = field;
        let selecting = |mut value: Value| {
            if let (Reference::Field(field), Some(selected)) = (&mut value.reference, selected) {
                field.selected = Some(selected);
            }
            value
        };
        match self.env.shape(&ty).map(|s| s.etype) {
            Some(Etype::Field) => {
                let held = match ty {
                    Type::Field(held) => held.as_ref().clone(),
                    other => other,
                };
                Ok(selecting(Value::field_of(base, label, held, def)))
            }
            Some(Etype::Variant) => Ok(selecting(Value::field_of(
                base,
                label,
                Type::Named("__variant".into()),
                def,
            ))),
            None => Ok(Value::unknown()),
            Some(_) => {
                let message = match &base.ty {
                    Type::Named(class) => format!("{label} is not a field of class {class}"),
                    _ => format!("{label} is not a field"),
                };
                self.fatal(Code::E0318, span, message)
            }
        }
    }

    /// FTEF-24.6: a member no definition has is made a `variant` definition by
    /// `QCC_PR_GetSRef(type_variant, ..., true)` and is the error "Unknown field \"NAME\" in class
    /// \"CLASS\"" (`QCC_PR_ParseWarning(ERR_UNKNOWNVALUE, ...)`), which does not end the
    /// statement; the member is a `variant` field of the entity, which may be assigned to.
    pub(super) fn unknown_field(&mut self, base: &Value, name: &str, span: Span) -> Value {
        let class = match &base.ty {
            Type::Named(class) => self
                .env
                .class_name(&base.ty)
                .unwrap_or_else(|| class.to_string()),
            _ => "entity".to_owned(),
        };
        // FTEF-24.15: `else if (!assumeclass->parentclass && assumeclass != type_entity)`.
        if self.env.class_undefined(&base.ty) {
            let message =
                format!("Class \"{class}\" is not defined, cannot access member \"{name}\"");
            self.env.report(Code::E0371, span, message);
        } else {
            let message = format!("Unknown field \"{name}\" in class \"{class}\"");
            self.env.report(Code::E0319, span, message);
        }
        Value::field_of(base, name.to_owned(), Type::Named("__variant".into()), None)
    }

    /// FTEF-31.33: the component `word` of the element the `OP_LOADA_FLD` `load` just
    /// selected from the array of vector fields `def`: the load is not written, the word is
    /// added to its index, and the float field is loaded there.
    fn indexed_component(
        &mut self,
        base: &Value,
        def: crate::DefId,
        load: ir::BodyStatement,
        word: usize,
        component: Value,
        selector: &ast::Expr,
    ) -> Checked {
        let span = selector.syntax().span();
        // The load of the vector's own field is not written: its index is.
        self.generated.pop();
        if let Some(temp) = self.last_temp.take() {
            self.env.temps().free(temp);
        }
        let integer = pointer::int(0).ty;
        let index = match load.b {
            Some(ir::Name::Made(made)) => Value {
                made: Some(made),
                ..Value::of(integer)
            },
            Some(ir::Name::Def(index, word)) => Value {
                sym: Sym::Def(index, false, word),
                ..Value::of(integer)
            },
            _ => {
                self.followed = false;
                Value::of(integer)
            }
        };
        let word = i32::try_from(word).unwrap_or_default();
        let added = self.generated.len();
        let at = self.emit(
            Op::AddI,
            &index,
            &Value::constant(Constant::int(word)),
            span,
        )?;
        // FTEF-31.34: the entity is read once the whole index, the component's word added, is.
        let Reference::Field(field) = &base.reference else {
            return self.field_component(base, def, &at, component, span);
        };
        let (entity, at) = self.read_pointer_last(field.entity, at, added);
        let base = Value {
            reference: Reference::Field(Box::new(FieldRef {
                entity,
                ..field.as_ref().clone()
            })),
            ..base.clone()
        };
        self.field_component(&base, def, &at, component, span)
    }

    /// FTEF-31.9: the component at `word` of the constant vector `vector` that `base` is, read
    /// by `reference` (`v.y` or `v[1]`): a constant, named as the vector immediate's word while it
    /// still is that constant, so that it is read from the vector's own word as FTEQCC reads it
    /// (`REF_ARRAY` of the vector at the index); a vector that is a definition keeps it, which
    /// its address names (FTEF-31.48). The vector is placed before its word is read.
    pub(super) fn constant_component(
        &mut self,
        base: &Value,
        vector: Constant,
        word: usize,
        reference: Reference,
    ) -> Value {
        let immediate = vector.immediate().filter(|_| !self.global);
        if let Some(immediate) = immediate {
            let at = self.next_made();
            self.effects
                .push((at, ir::Effect::Make(ir::Name::Immediate(immediate))));
        }
        let value = Constant::float(vector.v().get(word).copied().unwrap_or_default());
        let word = u32::try_from(word).unwrap_or_default();
        let name = immediate.map(|immediate| ir::Name::ImmediateWord(immediate, word));
        let (sym, label) = match base.sym {
            Sym::Def(..) if name.is_some() => (base.sym, base.name.clone()),
            _ => (Value::constant(value).sym, None),
        };
        Value {
            sym,
            name: label,
            reference,
            literal: name.map(|name| Box::new((value, name))),
            ..Value::constant(value)
        }
    }

    /// A vector's component, `v.x` (FTEF-24.2): of a constant vector, a constant, its float
    /// (FTEF-26.13; `QCC_SRef_EvalConst` reads the word the reference names), read through the
    /// vector at the component's index (`REF_ARRAY`, FTEF-32.17).
    fn vector_component(
        &mut self,
        base: &Value,
        selector: &ast::Expr,
        base_form: BaseForm,
    ) -> Checked {
        let bare = base_form == BaseForm::Bare;
        let component = self.swizzle(selector, Type::Simple(SimpleType::Float))?;
        let word = selector_name(selector).and_then(|(name, _)| match name.as_str() {
            "x" | "r" => Some(0),
            "y" | "g" => Some(1),
            "z" | "b" => Some(2),
            _ => None,
        });
        Ok(match (base.constness, word) {
            (Constness::Known(constant), Some(word)) if constant.is_vector() => {
                let index = pointer::int(i32::try_from(word).unwrap_or_default());
                let reference = Reference::element(base.label(), index, true);
                self.constant_component(base, constant, word, reference)
            }
            // A field named bare, `e.fv.y`, is its component's field, which a statement of it
            // alone does not load (FTE-13.18).
            (_, Some(word))
                if bare
                    && !self.global
                    && let Reference::Field(field) = &base.reference
                    && field.selected.is_none()
                    && field.element.is_none()
                    && let Some(component_def) = field.def.and_then(|def| {
                        self.env
                            .component(def, u32::try_from(word).unwrap_or(u32::MAX))
                    }) =>
            {
                Value {
                    reference: Reference::Field(Box::new(FieldRef {
                        def: Some(component_def),
                        ..field.as_ref().clone()
                    })),
                    readonly: base.readonly,
                    ..component
                }
            }
            // FTEF-31.33: a component of an element of an array of vector fields is the field
            // at the element's word plus the component's: at a constant index the array's
            // definition there, at any other the field `OP_LOADA_FLD` loads at the index plus
            // the component's word (`OP_ADD_I`), added before the load.
            (_, Some(word))
                if bare
                    && !self.global
                    && let Reference::Field(field) = &base.reference
                    && field.selected.is_none()
                    && let Some(element) = field.element =>
            {
                let word = u32::try_from(word).unwrap_or_default();
                Value {
                    reference: Reference::Field(Box::new(FieldRef {
                        element: Some(element.saturating_add(word)),
                        ..field.as_ref().clone()
                    })),
                    readonly: base.readonly,
                    ..component
                }
            }
            (_, Some(word))
                if bare
                    && !self.global
                    && let Reference::Field(field) = &base.reference
                    && let Some(selected) = field.selected
                    && let Some(def) = field.def
                    && let Some(load) = self
                        .generated
                        .last()
                        .filter(|s| s.op == Op::LoadaFld && s.c == Some(selected))
                        .copied() =>
            {
                self.indexed_component(base, def, load, word, component, selector)?
            }
            // FTEF-31.47: `a[i].y` of an array of vectors at an index no constant is the float
            // at the index plus the component's word, as a struct's member is.
            (_, Some(word))
                if !self.global
                    && bare
                    && self
                        .env
                        .target_at(selector.syntax().span().start)
                        .indexes_words()
                    && let Reference::Element(element) = &base.reference
                    && !element.vector
                    && element.index.known().is_none() =>
            {
                let span = selector.syntax().span();
                let word = u32::try_from(word).unwrap_or_default();
                Value {
                    readonly: base.readonly,
                    ..self.element_member(base, element, component, word, span)?
                }
            }
            // FTEF-31.25: a component of a vector read through a pointer, a struct's member
            // among them, is the float at the vector's word plus the component's.
            (_, Some(word))
                if bare && !self.global && matches!(base.reference, Reference::Pointer(_)) =>
            {
                let word = u32::try_from(word).unwrap_or_default();
                self.pointer_component(base.clone(), word, selector.syntax().span())?
            }
            // Another vector is read, a field's by `LOAD_V`, and the component is its word.
            (_, Some(word)) if !self.global => {
                let span = selector.syntax().span();
                let read = self.read(base.clone(), span)?;
                let word = u32::try_from(word).unwrap_or_default();
                match read.made {
                    // The component is a word of the load's temporary: its first word is the
                    // temporary a later statement may fold into (FTE-18.12).
                    Some(made) => Value {
                        made: Some(made),
                        word,
                        temp: read.temp.map(|temp| temp.saturating_add(word)),
                        ..component
                    },
                    // A call's vector is the return global, whose word the component is.
                    None if read.returned => Value {
                        returned: true,
                        call: read.call,
                        word,
                        ..component
                    },
                    None => Value {
                        sym: read.sym.at(word),
                        ..component
                    },
                }
            }
            _ => component,
        })
    }

    /// FTEF-24.2: a vector's single-channel swizzle, `x`, `y` or `z` (or `r`, `g`, `b`), is a
    /// float, and on a `.vector` field a `.float` field; any other is "unsupported vector swizzle
    /// '.NAME'".
    fn swizzle(&mut self, selector: &ast::Expr, ty: Type) -> Checked {
        let Some((name, span)) = selector_name(selector) else {
            return Ok(Value::unknown());
        };
        if matches!(name.as_str(), "x" | "y" | "z" | "r" | "g" | "b") {
            return Ok(Value {
                readonly: false,
                ..Value::of(ty)
            });
        }
        self.fatal(
            Code::E0314,
            span,
            format!("unsupported vector swizzle '.{name}'"),
        )
    }

    /// FTEF-24.3: a string's `length` is an `int` when the string is a constant, else "not a
    /// constant"; any other name is "unsupported string method NAME".
    fn string_method(&mut self, base: &Value, selector: &ast::Expr) -> Checked {
        let Some((name, span)) = selector_name(selector) else {
            return Ok(Value::unknown());
        };
        if name != "length" {
            return self.fatal(
                Code::E0315,
                span,
                format!("unsupported string method {name}"),
            );
        }
        if base.constness == Constness::Variable {
            return self.fatal(Code::E0316, span, "not a constant".to_owned());
        }
        Ok(length())
    }

    /// FTEF-24.4: a struct's or union's member, found in it or its parents, and its offset in
    /// units of its alignment, with that alignment, when the model lays the struct out
    /// (FTEF-6.19). One it does not have is reported by the resolver (FTEF-6.42), and its value
    /// is not followed.
    fn struct_member(&mut self, ty: &Type, selector: &ast::Expr) -> (Value, Option<(u32, u32)>) {
        let Some((name, _)) = selector_name(selector) else {
            return (Value::unknown(), None);
        };
        self.struct_member_named(ty, &name)
    }

    /// The bits a value of type `ty` is aligned to, `type->align`, as its layout has it: 8 or
    /// 16 for a narrow integer and for a struct of them, else a word's 32 (FTEF-6.53). A class
    /// with no members of its own, whose layout gives no alignment, is word-aligned.
    pub(super) fn align_of(&self, ty: &Type) -> u32 {
        self.env
            .layout(ty)
            .map(|layout| layout.align)
            .filter(|&align| align != 0)
            .unwrap_or(WORD_ALIGNMENT)
    }

    /// [`Checker::struct_member`] of the member named `name`.
    fn struct_member_named(&mut self, ty: &Type, name: &str) -> (Value, Option<(u32, u32)>) {
        let Some(member) = self.env.struct_member(ty, name) else {
            return (Value::unknown(), None);
        };
        // FTEF-6.15: a bitfield of fewer than 32 bits is read and stored by its bits, and so is
        // an 8- or 16-bit integer, `ev_bitfld` (FTEF-2.12).
        let narrow = match member.ty.fteqcc_scalar() {
            Some(CScalar::Int8 | CScalar::Uint8) => Some(BYTE_BITS),
            Some(CScalar::Int16 | CScalar::Uint16) => Some(SHORT_BITS),
            _ => None,
        };
        // An 8- or 16-bit member's place is its byte, carried apart from its bit offset of 0, as
        // FTEQCC's reference carries it in the index (`ofs+=(mbitofs>>3); mbitofs &= 7;`,
        // FTEF-6.48).
        let bitfield = match (member.bits.or(narrow), member.position) {
            (Some(bits), Some(position)) if bits != WORD_ALIGNMENT => Some(Bitfield {
                bits,
                offset: if member.bits.is_some() {
                    position & WORD_MASK
                } else {
                    0
                },
                word: position >> WORD_BITS_SHIFT,
                byte: (position & WORD_MASK) >> BYTE_SHIFT,
                signed: self.etype_of(&member.ty) != Some(Etype::Uint),
            }),
            _ => None,
        };
        // A bitfield's `bitofs / bits` more than its word; a narrow integer's in its own units,
        // `ofs*(32/align) + (mbitofs>>3)`.
        let align = self.align_of(&member.ty);
        let offset = match bitfield.filter(|_| member.bits.is_some()) {
            Some(bitfield) => {
                let element = bitfield.offset.checked_div(bitfield.bits).unwrap_or(0);
                Some((bitfield.word.saturating_add(element), align))
            }
            None => member
                .position
                .and_then(|position| position.checked_div(align))
                .map(|units| (units, align)),
        };
        // An array member is its head, its elements' type (FTEF-6.49).
        let reference = if member.array {
            Reference::ArrayHead(Some(MemberArray {
                length: member.length,
                start: MemberStart::Word(
                    member
                        .position
                        .map_or(0, |position| position >> WORD_BITS_SHIFT),
                ),
                through: None,
            }))
        } else {
            Reference::Global
        };
        let value = Value {
            readonly: false,
            bitfield,
            reference,
            ..Value::of(member.ty)
        };
        (value, offset)
    }

    /// FTEF-6: the member `selector` of the struct or union `base` read by `field`: through a
    /// pointer, the member through it; else the definition's word at the member's offset, of
    /// an element at an index no constant the index plus the word.
    fn struct_value(
        &mut self,
        base: &Value,
        field: &ast::FieldExpr,
        selector: &ast::Expr,
    ) -> Checked {
        if self.env.struct_of_no_size(&base.ty) {
            return self.not_defined_yet(&base.ty, field.syntax().span());
        }
        let (member, offset) = self.struct_member(&base.ty, selector);
        self.member_of(base, member, offset, field.syntax().span())
    }

    /// FTEF-5.2: a value of an array type `QCC_GenArrayType` made, an element of an array of two
    /// or more dimensions, is its one unnamed member's array, the next dimension, which a
    /// subscript then indexes (`QCC_PR_ParseInitializerType`'s and
    /// `QCC_PR_ParseRefArrayPointer`'s array type, a union of one member with no name).
    pub(super) fn array_type_member(&mut self, base: Value, span: Span) -> Checked {
        if base.is_array_head()
            || self.etype_of(&base.ty) != Some(Etype::Union)
            || !self
                .env
                .struct_member(&base.ty, "")
                .is_some_and(|member| member.array)
        {
            return Ok(base);
        }
        let (member, offset) = self.struct_member_named(&base.ty, "");
        self.member_of(&base, member, offset, span)
    }

    /// The member `member` of the struct or union `base`, at `offset` (FTEF-6): through a
    /// pointer, the member through it; else the definition's word at the member's offset, of
    /// an element at an index no constant the index plus the word.
    fn member_of(
        &mut self,
        base: &Value,
        member: Value,
        offset: Option<(u32, u32)>,
        span: Span,
    ) -> Checked {
        let word = member.bitfield.map_or_else(
            || {
                offset.map_or(0, |(units, align)| {
                    units.saturating_mul(align) >> WORD_BITS_SHIFT
                })
            },
            |bitfield| bitfield.word,
        );
        Ok(match &base.reference {
            // `(*p).a` and `p[i].a` are members through the pointer.
            Reference::Pointer(pointer) => {
                let before = self.generated.len();
                let within = self.align_of(&base.ty);
                let index = self.member_index(pointer.index.as_ref(), offset, within, span)?;
                let (named, index) = self.read_pointer_last(pointer.named, index, before);
                // FTEF-6.49: a member array of an element through the pointer is indexed through
                // it from the element's word plus the member's, as `p->a` is from the member's.
                if let Reference::ArrayHead(Some(array)) = member.reference {
                    return Ok(Value {
                        name: base.name.clone(),
                        reference: Reference::ArrayHead(Some(MemberArray {
                            start: MemberStart::Index(Box::new(index)),
                            through: named,
                            ..array
                        })),
                        ..member
                    });
                }
                Value {
                    reference: Reference::pointer(pointer.base.clone(), Some(index), named),
                    ..member
                }
            }
            // FTEF-6.39: a member array of the struct an entity's field holds is an array of
            // fields from the member's word of the field's definition, which an index selects
            // the field of.
            Reference::Field(of) if member.is_array_head() => {
                let start = of.element.unwrap_or(0).saturating_add(word);
                let length = match &member.reference {
                    Reference::ArrayHead(Some(array)) => array.length,
                    _ => None,
                };
                Value {
                    sym: base.sym,
                    name: base.name.clone(),
                    reference: Reference::Field(Box::new(FieldRef {
                        element: Some(start),
                        array: Some(MemberArray {
                            length,
                            start: MemberStart::Word(start),
                            through: None,
                        }),
                        ..of.as_ref().clone()
                    })),
                    ..member
                }
            }
            // FTEF-31.32: a member array of a definition's struct is the definition's own
            // words from the member's, which its index counts from the definition's start.
            _ if member.is_array_head() => self.member_array(base, member, word, span)?,
            // FTEF-6.46: a narrow integer member of an element at an index that is no constant
            // is the element of the array's narrow units at the index counted in them
            // (`idx = OP_MUL_I(idx, t->align/p->type->align)`, then the member's units added),
            // read and stored through the array's address as an element of such an array is.
            Reference::Element(element)
                if element.index.known().is_none()
                    && !self.global
                    && offset.is_some_and(|(_, align)| align != WORD_ALIGNMENT)
                    && member.bitfield.is_some_and(|bitfield| bitfield.offset == 0)
                    && narrow_bits(&member.ty).is_some() =>
            {
                // A definition's array counts its elements in words (FTEF-6.54).
                let index =
                    self.member_index(Some(&element.index), offset, WORD_ALIGNMENT, span)?;
                if let Some(bitfield) = member.bitfield {
                    self.bitfields.insert((span.start, span.end), bitfield);
                }
                Value {
                    sym: base.sym,
                    name: base.name.clone(),
                    reference: Reference::element(element.base.clone(), index, false),
                    bitfield: None,
                    ..member
                }
            }
            // FTEF-6.54: a member of a definition that is a struct with bits of its own and does
            // not start its word has no place for its bits in a reference of words, and is not
            // followed.
            _ if !self.global
                && matches!(
                    self.env.shape(&member.ty).map(|s| s.etype),
                    Some(Etype::Struct | Etype::Union)
                )
                && self.env.layout(&member.ty).is_some_and(|l| l.bits != 0)
                && offset
                    .is_some_and(|(units, align)| units.saturating_mul(align) & WORD_MASK != 0) =>
            {
                self.followed = false;
                member
            }
            // `a[i].f` of an index no constant is the element at the index plus the
            // member's word.
            Reference::Element(element) if element.index.known().is_none() && !self.global => {
                self.element_member(base, element, member, word, span)?
            }
            // FTEF-6.34: a member of a struct that is an entity's field is the field at the
            // member's word (`QCC_PR_ParseRefArrayPointer`'s `REF_FIELD`, whose index is the
            // field's definition at the member's offset); a field an index selected has no
            // definition to offset.
            Reference::Field(of) => {
                if of.selected.is_some() && word != 0 {
                    self.followed = false;
                }
                Value {
                    sym: base.sym,
                    name: base.name.clone(),
                    reference: Reference::Field(Box::new(FieldRef {
                        element: Some(of.element.unwrap_or(0).saturating_add(word)),
                        ..of.as_ref().clone()
                    })),
                    ..member
                }
            }
            // FTEF-6.48: a narrow integer member read directly, or of an element at a constant
            // index, is at its own bit of its word: FTEQCC carries its byte in the index
            // (`ofs+=(mbitofs>>3)`), which the store and the read make bits again (`idx *=
            // dest->cast->align; bitofs += idx&31;`).
            _ => {
                let bitfield = member.bitfield.map(|bitfield| {
                    if narrow_bits(&member.ty).is_some() {
                        Bitfield {
                            offset: bitfield.byte << BYTE_SHIFT,
                            ..bitfield
                        }
                    } else {
                        bitfield
                    }
                });
                Value {
                    sym: base.sym.at(word),
                    name: base.name.clone(),
                    reference: base.reference.clone(),
                    bitfield,
                    ..member
                }
            }
        })
    }

    /// FTEF-31.32: the member array `member`, at `word` of the struct `base`. The struct's
    /// definition is named whole and the array starts at the words before it: the member's,
    /// those of what the struct is a member of, and those of the element it is at a constant
    /// index; at an index that is no constant, that index plus the member's word.
    fn member_array(&mut self, base: &Value, member: Value, word: u32, span: Span) -> Checked {
        let Reference::ArrayHead(Some(array)) = &member.reference else {
            return Ok(member);
        };
        let Some((whole, before)) = base.sym.whole() else {
            return Ok(Value {
                sym: base.sym.at(word),
                name: base.name.clone(),
                ..member
            });
        };
        let start = before.saturating_add(word);
        let start = match &base.reference {
            Reference::Element(element) if !element.vector => {
                match element.index.known().and_then(Constant::eval_int) {
                    Some(index) => MemberStart::Word(
                        start.saturating_add(u32::from_le_bytes(index.to_le_bytes())),
                    ),
                    None if self.global => MemberStart::Word(start),
                    None => {
                        let at = self.element_member(base, element, member.clone(), start, span)?;
                        match at.reference {
                            Reference::Element(at) => MemberStart::Index(Box::new(at.index)),
                            _ => MemberStart::Word(start),
                        }
                    }
                }
            }
            _ => MemberStart::Word(start),
        };
        let reference = Reference::ArrayHead(Some(MemberArray {
            start,
            ..array.clone()
        }));
        Ok(Value {
            sym: whole,
            name: base.name.clone(),
            reference,
            ..member
        })
    }

    /// FTEF-6.19: `a[i].f` of an array at an index no constant: the element at the index plus
    /// the member's `word`, by `OP_ADD_I` of the index made an integer when the target has it,
    /// else `OP_ADD_F` of it made a float; at word 0 the index itself.
    fn element_member(
        &mut self,
        base: &Value,
        element: &ElementRef,
        member: Value,
        word: u32,
        span: Span,
    ) -> Checked {
        if word == 0 {
            return Ok(Value {
                sym: base.sym,
                name: base.name.clone(),
                reference: base.reference.clone(),
                ..member
            });
        }
        let (add, made, by) = if self.env.target_at(span.start).valid(Op::AddI) {
            (
                Op::AddI,
                Etype::Integer,
                Constant::int(i32::try_from(word).unwrap_or_default()),
            )
        } else {
            (
                Op::AddF,
                Etype::Float,
                Constant::float(f32::from(u16::try_from(word).unwrap_or_default())),
            )
        };
        let at = self.converted(&element.index, made, span)?;
        let index = self.emit(add, &at, &Value::constant(by), span)?;
        Ok(Value {
            sym: base.sym,
            name: base.name.clone(),
            reference: Reference::element(element.base.clone(), index, element.vector),
            ..member
        })
    }

    /// FTEF-31.34: the pointer an index reads through is itself read only once its whole
    /// index is computed (`QCC_PR_ParseRefArrayPointer`: `if (dereference) r =
    /// QCC_PR_BuildRef(retbuf, REF_POINTER, QCC_RefToDef(r, true), idx, ...)`, after the loop
    /// that reads each `[i]` and `.member`). The load that made the pointer `named`, when it
    /// is the statement before those the index made since `before`, is moved after them; the
    /// pointer's name and `index` as they then are.
    pub(super) fn read_pointer_last(
        &mut self,
        named: Option<ir::Name>,
        index: Value,
        before: usize,
    ) -> (Option<ir::Name>, Value) {
        let Some(at) = before.checked_sub(1) else {
            return (named, index);
        };
        let made = u32::try_from(at).ok().map(ir::Name::Made);
        let loads = self
            .generated
            .get(at)
            .is_some_and(|load| load.c == made && POINTER_LOADS.contains(&load.op));
        if self.generated.len() <= before || named != made || !loads {
            return (named, index);
        }
        let Some(mut load) = self.remove_made(at, Moved::ToEnd) else {
            return (named, index);
        };
        let last = u32::try_from(self.generated.len()).ok();
        load.c = last.map(ir::Name::Made);
        let named = load.c;
        self.generated.push(load);
        let index = Value {
            made: index.made.map(|n| Self::earlier(n, at)),
            call: index.call.map(|n| Self::earlier(n, at)),
            ..index
        };
        (named, index)
    }

    /// FTEF-6.19: the index of a member through a pointer (`QCC_PR_ParseRefArrayPointer`), its
    /// `offset` in units of its alignment: an index before it, in units of `within`, the
    /// alignment of the struct the member is of, multiplied by `OP_MUL_I` into units of a
    /// narrower member's, `t->align/p->type->align` (FTEF-6.53); with an index and an offset of
    /// 0 that index; else the offset, `OP_ADD_I` of the index made an integer and it when the
    /// target has `OP_ADD_I`, else `OP_ADD_F` of the index made a float and the offset as a
    /// float times `32 / align`. An offset the model does not know is an integer constant no
    /// check reads.
    pub(super) fn member_index(
        &mut self,
        index: Option<&Value>,
        offset: Option<(u32, u32)>,
        within: u32,
        span: Span,
    ) -> Checked {
        let Some((offset, align)) = offset else {
            return Ok(Value {
                constness: Constness::Opaque,
                ..Value::constant(Constant::int(0))
            });
        };
        let Ok(offset) = i32::try_from(offset) else {
            return Ok(Value {
                constness: Constness::Opaque,
                ..Value::constant(Constant::int(0))
            });
        };
        // `idx = OP_MUL_I(idx, t->align/p->type->align)`: an index of the struct's units
        // counted in the member's narrower ones.
        let index = match index {
            Some(index) if align != within => {
                let index = self.converted(index, Etype::Integer, span)?;
                let ratio = within.checked_div(align).unwrap_or(1);
                let ratio = Value::constant(Constant::int(i32::try_from(ratio).unwrap_or(1)));
                Some(self.emit(Op::MulI, &index, &ratio, span)?)
            }
            index => index.cloned(),
        };
        let index = index.as_ref();
        if offset == 0
            && let Some(index) = index
        {
            return Ok(index.clone());
        }
        if self.env.target_at(span.start).valid(Op::AddI) {
            let offset = Value::constant(Constant::int(offset));
            let Some(index) = index else {
                return Ok(offset);
            };
            let index = self.converted(index, Etype::Integer, span)?;
            return self.emit(Op::AddI, &index, &offset, span);
        }
        let per_word = match align {
            8 => 4,
            16 => 2,
            _ => 1,
        };
        let scaled = offset.saturating_mul(per_word);
        #[expect(
            clippy::cast_precision_loss,
            reason = "spec FTEF-6.19: QCC_MakeFloatConst(ofs*(32/align)), C's int to float"
        )]
        let offset = Value::constant(Constant::float(scaled as f32));
        let Some(index) = index else {
            return Ok(offset);
        };
        let index = self.converted(index, Etype::Float, span)?;
        self.emit(Op::AddF, &index, &offset, span)
    }

    /// FTEF-24.5: through a pointer, a member of the struct or union it points at; a pointer to
    /// anything else is "indirection in TYPE - not a struct or union".
    fn pointer_member(&mut self, base: &Value, selector: &ast::Expr, span: Span) -> Checked {
        let Type::Pointer(pointee) = &base.ty else {
            return Ok(Value::unknown());
        };
        match self.env.shape(pointee).map(|s| s.etype) {
            // FTEF-6.14: read through the pointer at the member's offset, a bitfield's after
            // `bitofs / bits` more (FTEF-6.15).
            Some(Etype::Struct | Etype::Union) => {
                if self.env.struct_of_no_size(pointee) {
                    return self.not_defined_yet(pointee, span);
                }
                let (member, offset) = self.struct_member(pointee, selector);
                // A member array through the pointer is indexed through it (FTEF-6.49).
                if let Reference::ArrayHead(Some(array)) = member.reference {
                    // The array keeps what names the pointer, which its elements are read and
                    // stored through (FTEF-31.21); the array itself is no definition.
                    let through = self.name_of(base);
                    if through.is_none() && !self.global {
                        self.followed = false;
                    }
                    return Ok(Value {
                        name: Some(base.label()),
                        reference: Reference::ArrayHead(Some(MemberArray { through, ..array })),
                        ..member
                    });
                }
                let index = self.member_index(None, offset, WORD_ALIGNMENT, span)?;
                Ok(Value {
                    reference: Reference::pointer(base.label(), Some(index), self.name_of(base)),
                    ..member
                })
            }
            None => Ok(Value::unknown()),
            Some(_) => {
                let span = selector.syntax().span();
                let message = format!(
                    "indirection in {} - not a struct or union",
                    self.env.type_name(pointee)
                );
                self.fatal(Code::E0317, span, message)
            }
        }
    }

    /// FTEF-6.28: a member of a struct or union of size 0, "NAME was not defined yet", fatal.
    fn not_defined_yet(&mut self, ty: &Type, span: Span) -> Checked {
        let name = self.env.type_name(ty);
        let name = name
            .strip_prefix("struct ")
            .or_else(|| name.strip_prefix("union "))
            .unwrap_or(&name)
            .to_owned();
        self.fatal(Code::E0362, span, format!("{name} was not defined yet"))
    }

    /// Reports the fatal error `code` (`QCC_PR_ParseError`), which ends the statement's checks
    /// (FTEF-23.6).
    pub(super) fn fatal(&mut self, code: Code, span: Span, message: String) -> Checked {
        self.env.report(code, span, message);
        Err(Fatal)
    }

    /// The element of an array of fields `selector`, the parenthesised selector of `e.( )`,
    /// picks, under a dialect whose arrays of fields give their element's field (GMQ-22.3).
    fn picked_field(&self, selector: &ast::Expr) -> Option<PickedField> {
        let ast::Expr::Paren(paren) = selector else {
            return None;
        };
        if !self.env.field_array_accessors() {
            return None;
        }
        let Some(ast::Expr::Index(index)) = paren.expr() else {
            return None;
        };
        let Some(ast::Expr::Name(array)) = index.base() else {
            return None;
        };
        let token = array.name()?;
        let def = self.env.reference(token.span().start)?;
        if !self.env.is_array(def) {
            return None;
        }
        let Some(Type::Field(held)) = self.env.definition(def).map(|d| d.ty.clone()) else {
            return None;
        };
        Some(PickedField {
            index,
            name: token.text_lossless(),
            def,
            held: held.as_ref().clone(),
        })
    }
}

/// The name a member access selects, and its span.
pub(super) fn selector_name(selector: &ast::Expr) -> Option<(String, Span)> {
    let ast::Expr::Name(name) = selector else {
        return None;
    };
    let token = name.name()?;
    Some((token.text_lossless(), token.span()))
}

/// FTEF-24.8: a `length`, an `int` constant (`QCC_MakeIntConst`) whose value the model does not
/// keep (FTEF-26.13): a string's, or an array's whose size it does not know.
pub(super) fn length() -> Value {
    Value {
        constness: Constness::Opaque,
        ..Value::of(Type::Named("__int32".into()))
    }
}

/// The name a value FTEQCC declares as it reads an unknown name has, as its messages print
/// it (`QCC_PR_ParseRefValue`): `nil` is the integer constant 0, `IMMEDIATE`; the intrinsics
/// are functions of their own names. `None` for any other name.
fn intrinsic_value(name: &str) -> Option<&str> {
    match name {
        "nil" => Some("IMMEDIATE"),
        "randomv" | "alloca" | "entnum" | "autocvar" | "used_model" | "used_sound" | "va_arg"
        | "..." | "_" | "random" => Some(name),
        _ => None,
    }
}

/// The text of the token after `node` in its tree, empty at the end.
fn token_after(node: &qc_syntax::SyntaxNode) -> String {
    next_token(node).map_or_default(|token| token.text_lossless())
}

/// The token after `node` in its tree, the one FTEQCC has read once it has read `node`.
pub(super) fn next_token(node: &qc_syntax::SyntaxNode) -> Option<qc_syntax::SyntaxToken> {
    let end = node.span().end;
    node.ancestors()
        .last()
        .into_iter()
        .flat_map(|root| root.tokens().collect::<Vec<_>>())
        .find(|token| !token.kind().is_trivia() && token.span().start >= end)
}

/// GMQ-22.3: an element of an array of fields picked inside `e.( )`, `e.(arr[i])`.
struct PickedField {
    /// The `arr[i]`.
    index: ast::IndexExpr,
    /// The array's name.
    name: String,
    /// The array's definition.
    def: DefId,
    /// The type each field holds.
    held: Type,
}
