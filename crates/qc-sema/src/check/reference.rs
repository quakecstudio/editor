// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseRefArrayPointer, QCC_RefToDef, QCC_PR_GenerateAddressOf, QCC_LoadFromArray, QCC_LoadFromPointer, QCC_StoreToArray, QCC_StoreSRefToRef

//! References as FTEQCC builds, reads and stores them (FTEF-31): an index into an array, a
//! vector, a pointer or a string; the read that loads what a reference names; the address of a
//! reference; and the stores to an array's element and a string's character.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_syntax::SyntaxKind;
use qc_syntax::ast::{self, AstNode as _, BinaryOp, UnaryOp};
use qc_types::c_int;

use crate::cast::ConstType;
use crate::{VECTOR_WORDS, VECTOR_WORDS_FLOAT};
use qc_syntax::c_scalar::CScalar;

use crate::check::Constness;
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::member::WORD_ALIGNMENT;
use crate::check::pointer::WORD_BYTES;
use crate::check::pointer::{IndexUnits, Pointee, int};
use crate::check::{
    Bitfield, ElementRef, FieldRef, Fold, MemberArray, MemberStart, RefStore, Reference, Sym, Value,
};
use crate::ir;
use crate::ty::{SimpleType, Type};

/// What an array index reads: an element, or a vector's component (whose getter takes the
/// element's index, its words' divided by 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ElementKind {
    /// An element of the array.
    Element,
    /// A component of a vector element.
    VectorComponent,
}

impl Checker<'_> {
    /// The value of `expr`, read (`QCC_PR_Expression`, `QCC_RefToDef`).
    pub(super) fn value(&mut self, expr: Option<ast::Expr>) -> Checked {
        let Some(expr) = expr else {
            return Ok(Value::unknown());
        };
        // `match` rather than `?`, which keeps the frame every nested expression adds small
        // (QC-27.15).
        match self.expr(&expr) {
            Ok(reference) => self.read(reference, expr.syntax().span()),
            Err(fatal) => Err(fatal),
        }
    }

    /// FTEF-31.1: `QCC_RefToDef`, what a reference names, read: an array named bare is its
    /// address (FTEF-31.4); an element at an index that is no constant is loaded as the target
    /// allows (FTEF-31.2); what a pointer points at is loaded by the `OP_LOADP_*` of its type,
    /// a `void` or `variant` "ptr-to-variants must be cast to a different type before being
    /// read" (FTEF-31.3); a string's character by `OP_LOADP_C` or `OP_LOADP_U8`.
    #[expect(
        clippy::too_many_lines,
        reason = "one dispatch over QCC_RefToDef's reference kinds, kept whole as FTEQCC has it"
    )]
    pub(super) fn read(&mut self, value: Value, span: Span) -> Checked {
        if value.ty == Type::Unknown {
            return Ok(value);
        }
        // FTEF-6.15: a bitfield's word is read, then its bits by `OP_BITEXTEND_*`
        // (`QCC_BitfieldToDef`); through a pointer it is loaded by its width.
        if let Some(bitfield) = value.bitfield
            && !matches!(value.reference, Reference::Pointer(_))
        {
            // FTEF-31.46: DarkPlaces' `QCC_LoadFromArray(ref->base, ref->index, ref->cast, ...)`
            // reads the bitfield's own type, which no `OP_GLOAD_*` reads.
            if let Reference::Element(element) = &value.reference
                && element.index.known().is_none()
                && !self.global
                && self.reads_by_global_number(span)
            {
                self.global_load(&value, span)?;
            }
            let word = self.read(
                Value {
                    ty: word_type(&value.ty),
                    bitfield: None,
                    ..value
                },
                span,
            )?;
            let op = if bitfield.signed {
                Op::BitextendI
            } else {
                Op::BitextendU
            };
            // `QCC_MakeUIntConst((bitofs<<8)|bits)`.
            let mask = bitfield
                .offset
                .checked_shl(8)
                .map_or(bitfield.bits, |high| high | bitfield.bits);
            let mask = Value::constant(Constant::uint(mask));
            let extended = self.emit(op, &word, &mask, span)?;
            return Ok(Value {
                ty: word.ty,
                ..extended
            });
        }
        match value.reference.clone() {
            Reference::Global => self.extend_narrow(value, span),
            Reference::Accessor(accessor) => self.accessor_get(&value, &accessor, span),
            // FTEF-9.28: a nonvirtual member read through an object is its function, the
            // constant `CLASS::NAME` (`REF_NONVIRTUAL`), which has no field to load.
            Reference::Field(field)
                if let Some(def) = field.def
                    && self.env.definition(def).is_some_and(|d| {
                        d.member_of.is_some() && d.kind == crate::DefKind::Function
                    }) =>
            {
                Ok(Value {
                    constness: self.env.constness(def),
                    sym: Sym::Def(def, true, 0),
                    readonly: true,
                    reference: Reference::Global,
                    ..Value::of(value.ty)
                })
            }
            Reference::Field(_) => {
                // FTEF-2.12: `QCC_PR_ExpandField` has no load of an 8- or 16-bit integer.
                if narrow_bits(&value.ty).is_some() {
                    let message = format!(
                        "QCC_PR_ExpandField: invalid field type {}",
                        self.env.type_name(&value.ty)
                    );
                    return self.fatal(Code::E0358, span, message);
                }
                // FTEF-6.34: a struct's or a union's is loaded in pieces into a temporary; one
                // that is one piece is the load of its size, as any field's.
                let structured =
                    matches!(self.etype_of(&value.ty), Some(Etype::Struct | Etype::Union));
                let one_load = self.one_field_load(&value.ty, span).filter(|_| structured);
                if structured
                    && one_load.is_none()
                    && !self.global
                    && let Reference::Field(field) = &value.reference
                {
                    let field = field.as_ref().clone();
                    let block = self.load_field_words(&field, &value.ty, span);
                    return Ok(Value {
                        reference: Reference::Global,
                        sym: Sym::Temp,
                        made: Some(block),
                        word: 0,
                        temp: None,
                        returned: false,
                        call: None,
                        ..value
                    });
                }
                // FTEF-34.9: an entity's field is loaded by `OP_LOAD_*` of its type.
                let load = match self.etype_of(&value.ty) {
                    Some(Etype::Vector) => Op::LoadV,
                    Some(Etype::String) => Op::LoadS,
                    Some(Etype::Entity) => Op::LoadEnt,
                    Some(Etype::Field) => Op::LoadFld,
                    Some(Etype::Function) => Op::LoadFnc,
                    Some(Etype::Integer | Etype::Uint) => Op::LoadI,
                    Some(Etype::Pointer) => Op::LoadP,
                    Some(Etype::Int64 | Etype::Uint64 | Etype::Double) => Op::LoadI64,
                    _ => one_load.unwrap_or(Op::LoadF),
                };
                // Emitted, or on a target without it as `QCC_PR_StatementFlags` replaces it:
                // `OP_LOAD_I` and `OP_LOAD_P` as `OP_LOAD_F`, `OP_LOAD_I64` as two plain
                // `OP_LOAD_FLD`s (FTEF-27.9, FTEF-27.11).
                // The value read is the load's temporary (FTEF-27.16).
                let loaded = self.emit(load, &Value::unknown(), &Value::unknown(), span)?;
                // The load reads the entity and the field.
                let entity = match &value.reference {
                    Reference::Field(field) => self.copied(field.entity, field.entity_call),
                    _ => None,
                };
                if let Reference::Field(field) = &value.reference
                    && let Some(statement) = loaded
                        .made
                        .and_then(|made| usize::try_from(made).ok())
                        .and_then(|made| self.generated.get_mut(made))
                {
                    statement.a = entity;
                    statement.b = field.operand();
                }
                // A load of a call's entity reads it out of the return global.
                if entity == Some(ir::Name::Return) {
                    self.live_return = None;
                    self.live_call = None;
                }
                // The loaded value is the load's, which no later read loads again.
                Ok(Value {
                    temp: loaded.temp,
                    made: loaded.made,
                    reference: Reference::Global,
                    ..value
                })
            }
            Reference::ArrayHead(_) => {
                let address = self.address_of(&value, span)?;
                Ok(address)
            }
            Reference::Element(element) => self.read_element(value, &element, span),
            Reference::Pointer(pointer) => {
                // `QCC_SupplyConversion(ref->index, ev_integer, true)`.
                let index = match &pointer.index {
                    Some(index) if self.etype_of(&index.ty) != Some(Etype::Integer) => {
                        let int = Type::Named("__int32".into());
                        Some(self.supplied(index, &int, span)?)
                    }
                    index => index.clone(),
                };
                let named = pointer.named;
                self.load_from_pointer(value, (named, index.as_ref()), span)
            }
            Reference::Character(index) => {
                let float_index = self.etype_of(&index.ty) == Some(Etype::Float);
                // `QCC_SupplyConversion(ref->index, ev_integer, true)` for `OP_LOADP_U8`.
                let index = if float_index {
                    *index
                } else {
                    self.supplied(&index, &Type::Named("__int32".into()), span)?
                };
                let op = if float_index { Op::LoadpC } else { Op::LoadpU8 };
                let string = Value {
                    ty: Type::Simple(SimpleType::String),
                    reference: Reference::Global,
                    ..value.clone()
                };
                // FTEF-31.18: the load's own type, an emulated `OP_LOADP_U8`'s the `__uint32` of
                // its last shift.
                self.emit(op, &string, &index, span)
            }
        }
    }

    /// FTEF-6.34: the one load that reads a struct or a union of `ty`'s words from a field:
    /// `OP_LOAD_V` for three, `OP_LOAD_I64` for two where the target has it, `OP_LOAD_F` for
    /// one; `None` for one read in more pieces.
    fn one_field_load(&self, ty: &Type, span: Span) -> Option<Op> {
        match self.env.layout(ty).map_or(1, |layout| layout.words) {
            VECTOR_WORDS => Some(Op::LoadV),
            2 if self.env.target_at(span.start).valid(Op::LoadI64) => Some(Op::LoadI64),
            1 => Some(Op::LoadF),
            _ => None,
        }
    }

    /// FTEF-6.34: `QCC_PR_ExpandField` of a struct or a union: its words loaded from the
    /// entity into a temporary, three at a time by `OP_LOAD_V`, then two by `OP_LOAD_I64` where
    /// the target has it, then one by `OP_LOAD_F`, each from the field's definition at the
    /// word. The generated statement the temporary is made at.
    fn load_field_words(&mut self, field: &FieldRef, ty: &Type, span: Span) -> u32 {
        let words = self.env.layout(ty).map_or(0, |layout| layout.words);
        let pairs = self.env.target_at(span.start).valid(Op::LoadI64);
        let entity = self.copied(field.entity, field.entity_call);
        // A field an index selected is a value, which has no word after it for a second load.
        if field.selected.is_some() && (words > VECTOR_WORDS || (words == 2 && !pairs)) {
            self.followed = false;
        }
        let block = self.next_made();
        self.effects.push((block, ir::Effect::Block(words)));
        let mut at: u32 = 0;
        while at < words {
            let left = words.saturating_sub(at);
            let (op, size) = if left >= VECTOR_WORDS {
                (Op::LoadV, VECTOR_WORDS)
            } else if left >= 2 && pairs {
                (Op::LoadI64, 2)
            } else {
                (Op::LoadF, 1)
            };
            self.generated.push(ir::BodyStatement {
                op,
                a: entity,
                b: field.operand().and_then(|name| name.word(at)),
                c: Some(ir::Name::MadeWord(block, at)),
            });
            at = at.saturating_add(size);
        }
        if entity == Some(ir::Name::Return) {
            self.live_return = None;
            self.live_call = None;
        }
        self.last_temp = None;
        block
    }

    /// FTEF-2.12: a definition of an 8- or 16-bit integer, `ev_bitfld`, read as a bitfield at bit
    /// 0 is ([`Self::extend_bits`]).
    fn extend_narrow(&mut self, value: Value, span: Span) -> Checked {
        match narrow_bits(&value.ty) {
            Some(bits) if value.sym.def().is_some() => self.extend_bits(&value, 0, bits, span),
            Some(_) | None => Ok(value),
        }
    }

    /// FTEF-2.12: an element of an array of 8- or 16-bit integers: at a constant index the
    /// bitfield `index * bits` bits in, its word's offset `& 31` (`ret.ofs += bitofs>>5`); at
    /// another, read through its address (`QCC_PR_GenerateAddressOf`) by the narrow load.
    fn narrow_element(&mut self, value: Value, index: &Value, bits: u32, span: Span) -> Checked {
        if let Some(constant) = index.known() {
            let at = if constant.ty == ConstType::Float {
                f32_index(constant.f())
            } else {
                constant.i()
            };
            let (word, offset) = narrow_position(at, bits);
            // The element's word of the array (`ret.ofs += bitofs>>5`), read at its bit.
            // A narrow member of a struct that is an element is at its own word already.
            let packed = if self.narrow_array(&value) {
                Value {
                    reference: Reference::Global,
                    sym: value.sym.at(word),
                    ..value
                }
            } else {
                value
            };
            return self.extend_bits(&packed, offset, bits, span);
        }
        let address = self.address_of(&value, span)?;
        let named = self.name_of(&address);
        let narrow = Value {
            reference: Reference::Global,
            ..value
        };
        self.load_from_pointer(narrow, (named, None), span)
    }

    /// Whether `value` is an element of a definition that is itself an array of 8- or 16-bit
    /// integers, whose index counts those elements (FTEF-2.12).
    fn narrow_array(&self, value: &Value) -> bool {
        value.bitfield.is_none()
            && value.sym.def().is_some_and(|def| {
                self.env.is_array(def)
                    && self
                        .env
                        .definition(def)
                        .is_some_and(|definition| narrow_bits(&definition.ty).is_some())
            })
    }

    /// FTEF-2.12: an element at a constant index of an array of 8- or 16-bit integers, or a
    /// field of one, as a store packs it (`QCC_StoreSRefToRef`, `dest->cast->type ==
    /// ev_bitfld`): a bitfield `index * bits` bits into its word, which is read as its
    /// `parentclass`; a field's index is "Unable to evaluate to numeric constant", and 0.
    pub(super) fn narrow_bitfield(&mut self, lhs: &Value, span: Span) -> Option<Value> {
        // A struct's member is at its own bit of its word already (FTEF-6.15).
        if lhs.bitfield.is_some() {
            return None;
        }
        let bits = narrow_bits(&lhs.ty)?;
        let at = match &lhs.reference {
            Reference::Element(element) => {
                let constant = element.index.known()?;
                if constant.ty == ConstType::Float {
                    f32_index(constant.f())
                } else {
                    constant.i()
                }
            }
            // `QCC_Eval_Int` of the field, which is no number.
            Reference::Field(_) => {
                let message = "Unable to evaluate to numeric constant".to_owned();
                self.env.report(Code::E0359, span, message);
                0
            }
            _ => return None,
        };
        let signed = matches!(lhs.ty.fteqcc_scalar(), Some(CScalar::Int8 | CScalar::Int16));
        let parent = if signed { "__int32" } else { "__uint32" };
        let (word, offset) = narrow_position(at, bits);
        let packed = Value {
            ty: Type::Named(parent.into()),
            bitfield: Some(Bitfield {
                bits,
                offset,
                word: 0,
                byte: 0,
                signed,
            }),
            ..lhs.clone()
        };
        // An element is the word of its array it is packed in (`ret.ofs += bitofs>>5`).
        // A narrow member of a struct that is an element, and a narrow member array's element,
        // whose index counts words, are not followed.
        Some(match &lhs.reference {
            Reference::Element(_) if self.narrow_array(lhs) => Value {
                reference: Reference::Global,
                sym: lhs.sym.at(word),
                ..packed
            },
            Reference::Element(_) => {
                if !self.global {
                    self.followed = false;
                }
                packed
            }
            _ => packed,
        })
    }

    /// FTEF-2.12: a local of the 8- or 16-bit integer type `ty` as its initialiser packs it, a
    /// bitfield `offset` bits into a word of its `parentclass`.
    pub(super) fn narrow_local(&self, ty: &Type, offset: u32) -> Option<Value> {
        let bits = narrow_bits(ty)?;
        let signed = matches!(ty.fteqcc_scalar(), Some(CScalar::Int8 | CScalar::Int16));
        let parent = if signed { "__int32" } else { "__uint32" };
        Some(Value {
            bitfield: Some(Bitfield {
                bits,
                offset: offset & 31,
                word: 0,
                byte: 0,
                signed,
            }),
            ..Value::of(Type::Named(parent.into()))
        })
    }

    /// `QCC_BitfieldToDef`: a value of an 8- or 16-bit integer type `offset` bits into its word,
    /// extended by `OP_BITEXTEND_I`, or `OP_BITEXTEND_U` for an unsigned one, with
    /// `(offset<<8)|bits`, to its `parentclass`, `int` or `uint`.
    fn extend_bits(&mut self, value: &Value, offset: u32, bits: u32, span: Span) -> Checked {
        let signed = matches!(
            value.ty.fteqcc_scalar(),
            Some(CScalar::Int8 | CScalar::Int16)
        );
        let (op, parent) = if signed {
            (Op::BitextendI, "__int32")
        } else {
            (Op::BitextendU, "__uint32")
        };
        let mask = offset.checked_shl(8).map_or(bits, |high| high | bits);
        let extended = self.emit(op, value, &Value::constant(Constant::uint(mask)), span)?;
        Ok(Value {
            ty: Type::Named(parent.into()),
            sym: Sym::Temp,
            ..extended
        })
    }

    /// An entity's `.vector` field `base` indexed by `at`, `e.(fv[i])`: an index past the
    /// vector "(.vector) array index out of bounds", a constant one the component's field, any
    /// other the element at the index.
    fn field_vector_index(
        &mut self,
        base: &Value,
        label: String,
        at: Value,
        constant: Option<i32>,
        span: Span,
    ) -> Checked {
        if constant.is_some_and(|i| u32::from_le_bytes(i.to_le_bytes()) >= VECTOR_WORDS) {
            let message = "(.vector) array index out of bounds".to_owned();
            return self.fatal(Code::E0333, span, message);
        }
        // At a constant index it is the component's field, read by `LOAD_F`.
        if let (Reference::Field(field), Some(i)) = (&base.reference, constant)
            && field.selected.is_none()
            && let Some(component) = field
                .def
                .and_then(|def| self.env.component(def, u32::from_le_bytes(i.to_le_bytes())))
        {
            return Ok(Value {
                reference: Reference::Field(Box::new(FieldRef {
                    def: Some(component),
                    ..field.as_ref().clone()
                })),
                readonly: base.readonly,
                ..Value::of(Type::Simple(SimpleType::Float))
            });
        }
        // FTEF-31.26: at an index that is no constant the component's field is loaded from the
        // vector field's own, as an array of fields' is (FTEF-31.19).
        if let Reference::Field(field) = &base.reference
            && field.selected.is_none()
            && constant.is_none()
            && self.env.target_at(span.start).valid(Op::LoadaFld)
            && let Some(def) = field.def
        {
            let components = Value {
                sym: Sym::Def(def, false, 0),
                ..Value::of(Type::Field(Type::Simple(SimpleType::Float).into()))
            };
            let read = self.load_from_array(&components, &at, ElementKind::Element, span)?;
            if let ArrayRead::Loaded(loaded) = read {
                let selected = self.name_of(&loaded);
                return Ok(Value {
                    reference: Reference::Field(Box::new(FieldRef {
                        selected,
                        ..field.as_ref().clone()
                    })),
                    readonly: base.readonly,
                    ..Value::of(Type::Simple(SimpleType::Float))
                });
            }
        }
        Ok(Value {
            reference: Reference::element(label, at, false),
            readonly: base.readonly,
            ..Value::of(Type::Simple(SimpleType::Float))
        })
    }

    /// FTEF-31.2: `QCC_LoadFromArray`'s index: as an integer by `OP_LOADA_*` when the target has
    /// them, or `OP_GLOAD_*`; as a float by `OP_FETCH_GBL_*` for a global array with its length
    /// before it; else by the `ArrayGet` function, a float, a vector's component index divided
    /// by 3.
    fn load_from_array(
        &mut self,
        element: &Value,
        index: &Value,
        kind: ElementKind,
        span: Span,
    ) -> Result<ArrayRead, Fatal> {
        let vector = kind == ElementKind::VectorComponent;
        let target = self.env.target_at(span.start);
        let index_etype = self.etype_of(&index.ty);
        // `def->arraylengthprefix = !rootsymbol && !def->localscope && ...` reads `localscope`
        // before `QCC_PR_GetDef` sets it, so a local array has the prefix too (FTEF-31.15); a
        // class's member field is a `QCC_PR_DummyDef` with a root symbol, so it has none.
        let length_prefix = !vector
            && element.sym.def().is_some_and(|def| {
                self.env.is_array(def)
                    && self
                        .env
                        .definition(def)
                        .is_none_or(|d| d.member_of.is_none())
            })
            && target.valid(Op::FetchGblF);
        let as_integer = target.valid(Op::LoadaF) || target.valid(Op::GloadF);
        if as_integer {
            let index = if index_etype == Some(Etype::Integer) {
                index.clone()
            } else {
                self.converted(index, Etype::Integer, span)?
            };
            // FTEF-31.46: without `OP_LOADA_*`, DarkPlaces' `OP_GLOAD_*` of the global's
            // number (`accel = QCC_OPCodeValid(&pr_opcodes[OP_GLOAD_F])&&!base.sym->temp?3:1`);
            // a temporary's element is not followed.
            if self.reads_by_global_number(span) {
                if self.global {
                    return Ok(ArrayRead::Indexed);
                }
                return self.load_from_global_number(element, &index, span);
            }
            // FTEF-31.19: FTE's `OP_LOADA_*` of the array and the integer index, by the element's
            // type (`QCC_LoadFromArray`, `accel == 2`).
            let load = match self.etype_of(&element.ty) {
                Some(Etype::Float) => Some(Op::LoadaF),
                Some(Etype::Vector) => Some(Op::LoadaV),
                Some(Etype::String) => Some(Op::LoadaS),
                Some(Etype::Entity) => Some(Op::LoadaEnt),
                Some(Etype::Field) => Some(Op::LoadaFld),
                Some(Etype::Function) => Some(Op::LoadaFnc),
                Some(Etype::Integer | Etype::Pointer) => Some(Op::LoadaI),
                _ => None,
            }
            .filter(|_| target.valid(Op::LoadaF));
            // FTEF-31.19: a struct or a union is read word by word into a block.
            let structured = matches!(
                self.etype_of(&element.ty),
                Some(Etype::Struct | Etype::Union)
            );
            if structured && target.valid(Op::LoadaF) && !self.global {
                let words = self
                    .env
                    .layout(&element.ty)
                    .map_or(0, |layout| layout.words);
                if let (Some(array), Some(at)) = (self.name_of(element), self.name_of(&index)) {
                    let block = self.load_words(Words::OfArray(array), Some(at), words, span);
                    return Ok(ArrayRead::Block(block));
                }
            }
            match load {
                Some(op) if !self.global => {
                    let loaded = self.emit(op, element, &index, span)?;
                    return Ok(ArrayRead::Loaded(Box::new(loaded)));
                }
                Some(_) => {}
                None => self.followed = false,
            }
            return Ok(ArrayRead::Indexed);
        }
        if length_prefix {
            if index_etype != Some(Etype::Float) {
                // FTEF-31.15: the conversion's result is not kept, so `OP_FETCH_GBL_*` takes
                // the index as it is and frees it a second time.
                self.converted(index, Etype::Float, span)?;
                if index.sym.def().is_some()
                    && let Some(name) = &index.name
                {
                    let message = format!("INTERNAL: over-freed refcount to {name}");
                    self.env.report(Code::W0319, span, message);
                }
            }
            if self.global {
                return Ok(ArrayRead::Indexed);
            }
            return self.fetch_global(element, index, span);
        }
        let float = self.converted(index, Etype::Float, span)?;
        if vector {
            let three = Value::constant(Constant::float(VECTOR_WORDS_FLOAT));
            self.emit(Op::DivF, &float, &three, span)?;
            return Ok(ArrayRead::Indexed);
        }
        // A vector array's getter takes the element's index, its words' divided by 3: the
        // array's own type decides (`if (base.sym->type->type == ev_vector)`), so a vector
        // member of an array of structs is read as any value of more words than one.
        let divided = self.array_of_vectors(element) && !self.global;
        let float = if divided {
            let three = Value::constant(Constant::float(VECTOR_WORDS_FLOAT));
            self.emit(Op::DivF, &float, &three, span)?
        } else {
            float
        };
        // FTEF-6.49: a struct's member array is read by the struct's `ArrayGet`, which returns
        // the struct: one of more than three words is returned through storage `OP_PUSH`
        // makes.
        let big_struct = element
            .sym
            .def()
            .filter(|&def| !self.env.is_array(def))
            .and_then(|def| self.env.definition(def).map(|d| d.ty.clone()))
            .and_then(|ty| self.env.layout(&ty))
            .is_some_and(|layout| layout.words > 3);
        if big_struct {
            self.simple_statement(Op::Push, span)?;
        }
        // A struct element of more than one word is read a word at a time into a block taken
        // first: the index stored to the parameter, read again for the next words and so not
        // folded, each word's index `ADD_F` of the word into the parameter, and each `CALL1`'s
        // value stored to its word (FTE-13.12).
        let size = self.env.layout(&element.ty).map_or(1, |l| l.words);
        if !self.global && size > 1 && !divided && !big_struct {
            let block = self.struct_element(element, &float, size, span);
            return Ok(ArrayRead::Block(block));
        }
        // FTEF-19.78: the read is `ArrayGet*`'s call: the index stored to its parameter unless
        // it folds, `CALL1`, the value the call's in the return global.
        if !self.global {
            let getter = element.sym.def().map(ir::Name::ArrayGet);
            // FTEF-32.19: with `OP_CALL1H` the index is the call's own operand.
            let by_operands = target.valid(Op::Call1h);
            // A held index is not folded into, but the quotient of a vector array's is new.
            let folds = !by_operands
                && float.temp.is_some()
                && float.temp == self.last_temp
                && (!self.index_held || divided);
            if folds {
                self.fold_into(&float, Some(ir::Name::Parameter(0)));
            } else {
                if !by_operands {
                    self.generated.push(ir::BodyStatement {
                        a: self.name_of(&float),
                        b: Some(ir::Name::Parameter(0)),
                        ..ir::BodyStatement::bare(Op::StoreF)
                    });
                }
                // The store, or the call, reads a call's value, which the getter's call need
                // not copy.
                if float.returned {
                    self.live_return = None;
                    self.live_call = None;
                }
            }
            self.clobber_return();
            self.generated.push(if by_operands {
                ir::BodyStatement {
                    a: getter,
                    b: self.name_of(&float),
                    ..ir::BodyStatement::bare(Op::Call1h)
                }
            } else {
                ir::BodyStatement {
                    a: getter,
                    ..ir::BodyStatement::bare(Op::Call1)
                }
            });
            self.last_temp = None;
            self.live_return = Some(self.env.layout(&element.ty).map_or(1, |l| l.words));
            self.live_call = self.last_made();
        }
        Ok(ArrayRead::Called)
    }

    /// Whether the array `element` is read from is one of vectors, `base.sym->type->type ==
    /// ev_vector`: the definition's own type, whatever the type read from it.
    pub(super) fn array_of_vectors(&self, element: &Value) -> bool {
        let own = element
            .sym
            .def()
            .and_then(|def| self.env.definition(def).map(|d| d.ty.clone()));
        self.etype_of(own.as_ref().unwrap_or(&element.ty)) == Some(Etype::Vector)
    }

    /// FTEF-31.2: `QCC_LoadFromArray`'s `accel == 1`, Hexen II's `OP_FETCH_GBL_*` of the array
    /// and the index, by the element's type: a vector's with the index divided by 3 ("hexen2
    /// uses element indicies. we internally use words."), a struct's or a union's a word at a
    /// time by `OP_FETCH_GBL_F` into a block, each word after the first at the index plus the
    /// word (`OP_ADD_F`).
    fn fetch_global(
        &mut self,
        element: &Value,
        index: &Value,
        span: Span,
    ) -> Result<ArrayRead, Fatal> {
        let fetch = match self.etype_of(&element.ty) {
            Some(Etype::Float | Etype::Integer | Etype::Pointer | Etype::Field) => Op::FetchGblF,
            Some(Etype::Vector) => {
                let three = Value::constant(Constant::float(VECTOR_WORDS_FLOAT));
                let divided = self.emit(Op::DivF, index, &three, span)?;
                let loaded = self.emit(Op::FetchGblV, element, &divided, span)?;
                return Ok(ArrayRead::Loaded(Box::new(loaded)));
            }
            Some(Etype::String) => Op::FetchGblS,
            Some(Etype::Entity) => Op::FetchGblE,
            Some(Etype::Function) => Op::FetchGblFnc,
            _ => {
                let words = self
                    .env
                    .layout(&element.ty)
                    .map_or(0, |layout| layout.words);
                let (Some(array), Some(at)) = (self.name_of(element), self.name_of(index)) else {
                    self.followed = false;
                    return Ok(ArrayRead::Indexed);
                };
                let block = self.next_made();
                self.effects.push((block, ir::Effect::Block(words)));
                for word in 0..words {
                    let at = if word == 0 {
                        Some(at)
                    } else {
                        let by = Value::constant(Constant::float(f32::from(
                            u16::try_from(word).unwrap_or(u16::MAX),
                        )));
                        let next = self.emit(Op::AddF, index, &by, span)?;
                        self.name_of(&next)
                    };
                    self.generated.push(ir::BodyStatement {
                        a: Some(array),
                        b: at,
                        c: Some(ir::Name::MadeWord(block, word)),
                        ..ir::BodyStatement::bare(Op::FetchGblF)
                    });
                }
                self.last_temp = None;
                return Ok(ArrayRead::Block(block));
            }
        };
        let loaded = self.emit(fetch, element, index, span)?;
        Ok(ArrayRead::Loaded(Box::new(loaded)))
    }

    /// An element read: a narrow one by its bits, one at a constant index the array's own
    /// definition at that word, any other loaded (FTEF-31.2).
    fn read_element(&mut self, value: Value, element: &ElementRef, span: Span) -> Checked {
        if let Some(bits) = narrow_bits(&value.ty) {
            return self.narrow_element(value, &element.index, bits, span);
        }
        let kind = if element.vector {
            ElementKind::VectorComponent
        } else {
            ElementKind::Element
        };
        let read = if element.index.known().is_none() {
            self.load_from_array(&value, &element.index, kind, span)?
        } else {
            ArrayRead::Indexed
        };
        let called = match read {
            ArrayRead::Indexed => false,
            ArrayRead::Called => true,
            // FTEF-31.19: an element `OP_LOADA_*` loaded is the value it made.
            ArrayRead::Loaded(loaded) => {
                return Ok(Value {
                    reference: Reference::Global,
                    ty: value.ty,
                    ..*loaded
                });
            }
            // A struct read word by word is the block its words were stored to.
            ArrayRead::Block(block) => {
                return Ok(Value {
                    reference: Reference::Global,
                    sym: Sym::Temp,
                    made: Some(block),
                    word: 0,
                    temp: None,
                    returned: false,
                    call: None,
                    ..value
                });
            }
        };
        // A constant index is the array's own definition at that word; any other is
        // loaded into a temporary, and by the `ArrayGet` function into its return.
        // A constant vector's component at a constant index is still the immediate it
        // folded to (FTEF-31.9), a constant as `sym->constant` of the vector says.
        let sym = if element.vector && value.known().is_some() {
            value.sym
        } else {
            let place = value.definition_place();
            place.and_then(|place| place.sym()).unwrap_or(Sym::Temp)
        };
        let name = if called {
            Some("return".to_owned())
        } else {
            value.name.clone()
        };
        Ok(Value {
            reference: Reference::Global,
            sym,
            name,
            returned: called,
            call: if called { self.live_call } else { value.call },
            ..value
        })
    }

    /// The element at `at`, scaled to words, of the array of fields `def` that `base`, an
    /// entity's field, reads: loaded from the array as the index is read, the field it selects.
    fn field_array_element(
        &mut self,
        base: Value,
        def: crate::DefId,
        at: &Value,
        span: Span,
    ) -> Checked {
        // FTEF-31.33: at a constant index the element is the array's definition at the
        // element's word, a field as any other.
        if let Some(constant) = at.known() {
            let element = eval_int(constant).and_then(|at| u32::try_from(at).ok());
            return Ok(match &base.reference {
                Reference::Field(field) => Value {
                    reference: Reference::Field(Box::new(FieldRef {
                        element,
                        ..field.as_ref().clone()
                    })),
                    ..base
                },
                _ => base,
            });
        }
        self.field_array_load(base, def, at, span)
    }

    /// FTEF-6.39: an element of the member array `array` of the struct field `field`, whose
    /// definition is `def`, of an entity, `e.fs.b[i]`, the index `at` (`constant` when known)
    /// read after the statements before `after_base`: the field the index selects from the
    /// array's word, after its bound is checked and the index scaled and added to the word
    /// (`OP_ADD_I`), the field loaded from the field's definition.
    fn struct_field_element(
        &mut self,
        base: &Value,
        (field, array, def): (FieldRef, MemberArray, crate::DefId),
        (at, constant): (Value, Option<i32>),
        (after_base, span): (usize, Span),
    ) -> Checked {
        self.bounds(constant, array.length, span);
        let at = self.bound_checked(at, constant, array.length, span)?;
        let at = self.scaled_index(&base.ty, at, span)?;
        let element_of = |entity, element| Value {
            reference: Reference::Field(Box::new(FieldRef {
                entity,
                element,
                array: None,
                ..field.clone()
            })),
            ..base.clone()
        };
        if let Some(index) = at.known().and_then(eval_int) {
            let MemberStart::Word(start) = array.start else {
                self.followed = false;
                return Ok(element_of(field.entity, field.element));
            };
            let element = u32::try_from(index).ok().map(|i| start.saturating_add(i));
            return Ok(element_of(field.entity, element));
        }
        // FTEF-31.34: the entity is read once the whole index, the array's word added, is.
        let at = self.member_array_index(&array, &at, &base.ty, span)?;
        let (entity, at) = self.read_pointer_last(field.entity, at, after_base);
        self.field_array_load(element_of(entity, field.element), def, &at, span)
    }

    /// The field at the index `at`, no constant and scaled, of the array of fields `def`, which
    /// `base`, an entity's field, is then read or stored at.
    fn field_array_load(
        &mut self,
        base: Value,
        def: crate::DefId,
        at: &Value,
        span: Span,
    ) -> Checked {
        // The array is of fields, whatever they hold: its element is loaded by
        // `OP_LOADA_FLD`, after the index's bound is checked.
        let array = Value {
            sym: Sym::Def(def, false, 0),
            ..Value::of(Type::Field(base.ty.clone().into()))
        };
        match self.load_from_array(&array, at, ElementKind::Element, span)? {
            // FTEF-31.19: the field `OP_LOADA_*` loaded is the one the entity's is read or
            // stored at.
            ArrayRead::Loaded(loaded) => {
                if let Reference::Field(field) = &base.reference {
                    let selected = self.name_of(&loaded);
                    return Ok(Value {
                        reference: Reference::Field(Box::new(FieldRef {
                            selected,
                            ..field.as_ref().clone()
                        })),
                        ..base
                    });
                }
            }
            ArrayRead::Indexed => {}
            // A field the getter returns is not followed to the read or store of it.
            ArrayRead::Called | ArrayRead::Block(_) => self.followed = false,
        }
        Ok(base)
    }

    /// FTEF-31.33: the float field at the word `at`, no constant, of the array of vector fields
    /// `def` that `base` reads: loaded from the array by `OP_LOADA_FLD`, the field `component`
    /// is then read or stored at.
    pub(super) fn field_component(
        &mut self,
        base: &Value,
        def: crate::DefId,
        at: &Value,
        component: Value,
        span: Span,
    ) -> Checked {
        let float = Type::Simple(SimpleType::Float);
        let array = Value {
            sym: Sym::Def(def, false, 0),
            ..Value::of(Type::Field(float.into()))
        };
        let (Reference::Field(field), ArrayRead::Loaded(loaded)) = (
            &base.reference,
            self.load_from_array(&array, at, ElementKind::Element, span)?,
        ) else {
            self.followed = false;
            return Ok(component);
        };
        Ok(Value {
            reference: Reference::Field(Box::new(FieldRef {
                selected: self.name_of(&loaded),
                ..field.as_ref().clone()
            })),
            readonly: base.readonly,
            ..component
        })
    }

    /// FTE-13.12: the struct element of `size` words at the float index `index`, read by the
    /// array's getter a word at a time into a block: the generated statement the block is made
    /// at, which the read's value is.
    fn struct_element(&mut self, element: &Value, index: &Value, size: u32, span: Span) -> u32 {
        let by_operands = self.env.target_at(span.start).valid(Op::Call1h);
        let first = self.next_made();
        self.effects.push((first, ir::Effect::Block(size)));
        let getter = element.sym.def().map(ir::Name::ArrayGet);
        let index_name = self.name_of(index);
        if index.returned {
            self.live_return = None;
            self.live_call = None;
        }
        for word in 0..size {
            let offset = Constant::float(f32::from(u16::try_from(word).unwrap_or(u16::MAX)));
            let offset = offset.immediate().map(ir::Name::Immediate);
            // FTEF-32.19: with `OP_CALL1H` each word's index is the call's own operand.
            let call = match (by_operands, word) {
                (true, 0) => ir::BodyStatement {
                    a: getter,
                    b: index_name,
                    ..ir::BodyStatement::bare(Op::Call1h)
                },
                (true, _) => ir::BodyStatement {
                    a: getter,
                    b: self
                        .push_made(Op::AddF, index_name, offset)
                        .map(ir::Name::Made),
                    ..ir::BodyStatement::bare(Op::Call1h)
                },
                (false, _) => {
                    self.generated.push(if word == 0 {
                        ir::BodyStatement {
                            a: index_name,
                            b: Some(ir::Name::Parameter(0)),
                            ..ir::BodyStatement::bare(Op::StoreF)
                        }
                    } else {
                        ir::BodyStatement {
                            op: Op::AddF,
                            a: index_name,
                            b: offset,
                            c: Some(ir::Name::Parameter(0)),
                        }
                    });
                    ir::BodyStatement {
                        a: getter,
                        ..ir::BodyStatement::bare(Op::Call1)
                    }
                }
            };
            self.generated.push(call);
            self.generated.push(ir::BodyStatement {
                a: Some(ir::Name::Return),
                b: Some(ir::Name::MadeWord(first, word)),
                ..ir::BodyStatement::bare(Op::StoreF)
            });
        }
        self.last_temp = None;
        first
    }

    /// FTEF-31.3: `QCC_LoadFromPointer`: the index made an integer, then the load of the
    /// pointee's type; a struct or union word by word (FTEF-6.14).
    fn load_from_pointer(
        &mut self,
        value: Value,
        (named, index): (Option<ir::Name>, Option<&Value>),
        span: Span,
    ) -> Checked {
        // FTEF-6.15, FTEF-27.10: a bitfield and an 8- or 16-bit integer by `OP_LOADP_I8`,
        // `OP_LOADP_U8` and the 16-bit loads, the index 0 when there is none.
        let narrow = match value.bitfield {
            Some(bitfield) => Some((bitfield.bits, bitfield.signed)),
            None => match value.ty.fteqcc_scalar() {
                Some(CScalar::Int8) => Some((8, true)),
                Some(CScalar::Uint8) => Some((8, false)),
                Some(CScalar::Int16) => Some((16, true)),
                Some(CScalar::Uint16) => Some((16, false)),
                _ => None,
            },
        };
        if let Some(narrow) = narrow {
            let op = match narrow {
                (8, true) => Op::LoadpI8,
                (8, false) => Op::LoadpU8,
                (16, true) => Op::LoadpI16,
                (16, false) => Op::LoadpU16,
                _ => {
                    let message = "ptr-to-bitfld has unsupported bit depth".to_owned();
                    return self.fatal(Code::E0353, span, message);
                }
            };
            let pointer = Value::pointer_operand(value.ty.clone(), named);
            let zero = Value::constant(Constant::uint(0));
            let loaded = self.emit(op, &pointer, index.unwrap_or(&zero), span)?;
            if named.is_none() && !self.global {
                self.followed = false;
            }
            // The narrow loads give an `int` or a `uint` (`type_c`), a bitfield its own type.
            let ty = match (value.bitfield, narrow.1) {
                (Some(_), _) => word_type(&value.ty),
                (None, true) => Type::Named("__int32".into()),
                (None, false) => Type::Named("__uint32".into()),
            };
            return Ok(Value {
                ty,
                bitfield: None,
                ..loaded
            });
        }
        let Some(etype) = self.etype_of(&value.ty) else {
            return Ok(value);
        };
        if matches!(etype, Etype::Struct | Etype::Union) {
            // FTEF-6.14: read word by word into a block, when the body can name the pointer
            // and the index.
            let at = index.and_then(|index| self.name_of(index));
            if let Some(pointer) =
                named.filter(|_| !self.global && (index.is_none() || at.is_some()))
            {
                let words = self.env.layout(&value.ty).map_or(0, |layout| layout.words);
                if words >= VECTOR_WORDS {
                    self.simple_statement(Op::LoadpV, span)?;
                }
                if words.checked_rem(VECTOR_WORDS).unwrap_or(0) != 0 {
                    self.simple_statement(Op::LoadpI, span)?;
                }
                let block = self.load_words(Words::Through(pointer), at, words, span);
                return Ok(Value {
                    reference: Reference::Global,
                    sym: Sym::Temp,
                    made: Some(block),
                    word: 0,
                    temp: None,
                    returned: false,
                    call: None,
                    ..value
                });
            }
            self.load_words_from_pointer(&value.ty, index, span)?;
            return Ok(Value {
                reference: Reference::Global,
                sym: Sym::Temp,
                ..value
            });
        }
        let op = match etype {
            Etype::Int64 | Etype::Uint64 => Op::LoadpI64,
            Etype::Float => Op::LoadpF,
            Etype::String => Op::LoadpS,
            Etype::Vector => Op::LoadpV,
            Etype::Entity => Op::LoadpEnt,
            Etype::Field => Op::LoadpFld,
            Etype::Function => Op::LoadpFnc,
            Etype::Integer | Etype::Uint => Op::LoadpI,
            Etype::Pointer if self.env.target_at(span.start).valid(Op::LoadpP) => Op::LoadpP,
            Etype::Pointer => Op::LoadpI,
            Etype::Void | Etype::Variant => {
                let message = "ptr-to-variants must be cast to a different type before being read";
                return self.fatal(Code::E0336, span, message.to_owned());
            }
            // A double is loaded word by word with no check of the target.
            Etype::Struct | Etype::Union | Etype::Double | Etype::Enum | Etype::Boolean => {
                return Ok(Value {
                    reference: Reference::Global,
                    sym: Sym::Temp,
                    ..value
                });
            }
        };
        // `QCC_PR_StatementFlags(&pr_opcodes[op], source, idx, NULL, ...)`: the pointer and the
        // integer index, none when there is no index.
        let pointer = Value::pointer_operand(value.ty.clone(), named);
        let at = index.cloned().unwrap_or_else(Value::unknown);
        let loaded = self.emit(op, &pointer, &at, span)?;
        Ok(Value {
            ty: value.ty,
            ..loaded
        })
    }

    /// A struct's or a union's `words` words read into a block, the generated statement the
    /// block is made at. Of an array at an integer index (FTEF-31.19, `QCC_LoadFromArray`):
    /// `OP_LOADA_V` for each three words, `OP_LOADA_I64` for two left where the target has
    /// it, else `OP_LOADA_I` of each, the array's offset moved on by the words read
    /// (`base.ofs += 3;`). Through a pointer (FTEF-6.14, `QCC_LoadFromPointer`): `OP_LOADP_V`
    /// for each three words and `OP_LOADP_I` for each after them, at the word's index, the
    /// word itself with no index and else `OP_ADD_I` of the index and the word.
    fn load_words(&mut self, from: Words, index: Option<ir::Name>, words: u32, span: Span) -> u32 {
        let first = self.next_made();
        self.effects.push((first, ir::Effect::Block(words)));
        let pairs = self.env.target_at(span.start).valid(Op::LoadaI64);
        let mut at: u32 = 0;
        while at < words {
            let left = words.saturating_sub(at);
            let word = ir::Name::Immediate(ir::Immediate {
                kind: ir::ImmediateKind::Integer,
                words: [at, 0, 0],
            });
            let (op, size, a, b) = match from {
                Words::OfArray(array) => {
                    let (op, size) = if left >= VECTOR_WORDS {
                        (Op::LoadaV, VECTOR_WORDS)
                    } else if left >= 2 && pairs {
                        (Op::LoadaI64, 2)
                    } else {
                        (Op::LoadaI, 1)
                    };
                    (op, size, array.word(at), index)
                }
                Words::Through(pointer) => {
                    let (op, size) = if left >= VECTOR_WORDS {
                        (Op::LoadpV, VECTOR_WORDS)
                    } else {
                        (Op::LoadpI, 1)
                    };
                    let place = match index {
                        None => Some(word),
                        Some(index) if at == 0 => Some(index),
                        // `OP_ADD_I` of a constant index and the word folds to their sum.
                        Some(ir::Name::Immediate(ir::Immediate {
                            kind: ir::ImmediateKind::Integer,
                            words: [first_word, _, _],
                        })) => Some(ir::Name::Immediate(ir::Immediate {
                            kind: ir::ImmediateKind::Integer,
                            words: [first_word.wrapping_add(at), 0, 0],
                        })),
                        Some(index) => self
                            .push_made(Op::AddI, Some(index), Some(word))
                            .map(ir::Name::Made),
                    };
                    (op, size, Some(pointer), place)
                }
            };
            self.generated.push(ir::BodyStatement {
                op,
                a,
                b,
                c: Some(ir::Name::MadeWord(first, at)),
            });
            at = at.saturating_add(size);
        }
        self.last_temp = None;
        first
    }

    /// FTEF-6.14: a struct or union of `ty` read through a pointer, `OP_LOADP_V` for each
    /// three words and `OP_LOADP_I` for each word after them (`QCC_PR_SimpleStatement`, whose
    /// opcode the target must have, a fatal error), each word's offset added to the index by
    /// `OP_ADD_I` when there is one.
    fn load_words_from_pointer(
        &mut self,
        ty: &Type,
        index: Option<&Value>,
        span: Span,
    ) -> Result<(), Fatal> {
        let Some(words) = self.env.layout(ty).map(|layout| layout.words) else {
            return Ok(());
        };
        let mut at: u32 = 0;
        while at < words {
            let vector = at.checked_add(2).is_some_and(|last| last < words);
            if let Some(index) = index {
                let offset = Value::constant(Constant::int(i32::try_from(at).unwrap_or(i32::MAX)));
                self.emit(Op::AddI, index, &offset, span)?;
            }
            let (op, step) = if vector {
                (Op::LoadpV, VECTOR_WORDS)
            } else {
                (Op::LoadpI, 1)
            };
            self.simple_statement(op, span)?;
            at = at.saturating_add(step);
        }
        Ok(())
    }

    /// FTEF-31.2: `base[index]` (`QCC_PR_ParseRefArrayPointer`): an array's element, with the
    /// warning "(constant) array index out of bounds (0 <= I < N)" for a constant index past
    /// its end and the index scaled by an element of more than one word; what a pointer points
    /// at; a string's character, or under `qccx` the string offset; a vector's or a `.vector`
    /// field's component, a constant index past 2 the fatal error "(vector) array index out of
    /// bounds" or "(.vector) ..."; anything else is no array, and FTEQCC's parser stops at the
    /// `[`, "expected ;, found [".
    #[expect(
        clippy::too_many_lines,
        reason = "one dispatch over every kind of value an index reads, in FTEQCC's order"
    )]
    pub(super) fn index(&mut self, index: &ast::IndexExpr) -> Checked {
        let span = index.syntax().span();
        let base = self.expr_of(index.base())?;
        let base = self.array_type_member(base, span)?;
        // FTEF-24.18: under `qccx` an entity's `[` or `^[` selects a field.
        let bracket = index
            .caret()
            .or_else(|| index.syntax().token_of(qc_syntax::SyntaxKind::LBracket))
            .map_or(span, |token| token.span());
        if let Some(field) = self.qccx_field(&base, index, bracket)? {
            return Ok(field);
        }
        // `e^[x]` of a value that is no entity is `^` of it and the vector `[x]`.
        if index.caret().is_some() {
            let lhs = self.read(base, span)?;
            let rhs = self.value(index.index())?;
            let value = self.operator_at(BinaryOp::BitXor, bracket, &lhs, &rhs)?;
            return Ok(value.unwrap_or_else(Value::unknown));
        }
        let after_base = self.generated.len();
        let at = self.value(index.index())?;
        self.end_of_construct()?;
        if base.ty == Type::Unknown || at.ty == Type::Unknown {
            return Ok(Value::unknown());
        }
        let constant = match at.known() {
            Some(c) => Some(match eval_int(c) {
                Some(i) => i,
                None => {
                    // `QCC_Eval_Int`'s default, once for the bounds and once as the element is
                    // read, for an array's, a vector's and a `.vector` field's index (FTEF-31.8).
                    let evaluated = base.is_array_head()
                        || matches!(self.etype_of(&base.ty), Some(Etype::Vector))
                        || matches!(&base.ty, Type::Field(held) if self.etype_of(held) == Some(Etype::Vector));
                    if evaluated {
                        for _ in 0..2 {
                            let message = "Unable to evaluate to numeric constant".to_owned();
                            self.env.report(Code::E0360, span, message);
                        }
                    }
                    0
                }
            }),
            None => None,
        };
        let label = base.label();
        // FTEF-10.7: an accessor member's index, or an accessor's indexer, `get T[index]`.
        if let Some(element) = self.accessor_index(&base, &at, index.syntax().span())? {
            return Ok(element);
        }
        if let Reference::Field(field) = &base.reference
            && let Some(array) = field.array.clone()
            && let Some(def) = field.def
        {
            let field = (field.as_ref().clone(), array, def);
            return self.struct_field_element(&base, field, (at, constant), (after_base, span));
        }
        // An array of fields, `this.arr[i]`: the field the index selects, an entity's field to
        // read or store.
        if let Reference::Field(field) = &base.reference
            && let Some(def) = field.def
            && self.env.is_array(def)
        {
            let length = self.env.array_length(def);
            self.bounds(constant, length, span);
            let at = self.bound_checked(at, constant, length, span)?;
            // The index counts elements of the field's type, a vector's three words each.
            let at = self.scaled_index(&base.ty, at, span)?;
            // FTEF-31.34: the entity the array's fields are read through is loaded after the
            // index is read, checked and scaled.
            let (entity, at) = self.read_pointer_last(field.entity, at, after_base);
            let base = Value {
                reference: Reference::Field(Box::new(FieldRef {
                    entity,
                    ..field.as_ref().clone()
                })),
                ..base.clone()
            };
            return self.field_array_element(base, def, &at, span);
        }
        if base.is_array_head() {
            let length = self.head_length(&base);
            self.bounds(constant, length, span);
            let at = self.bound_checked(at, constant, length, span)?;
            let at = match &base.reference {
                Reference::ArrayHead(Some(member)) if member.through.is_some() => {
                    let at = self.pointer_index(&base.ty, at, span)?;
                    self.member_array_index(member, &at, &base.ty, span)?
                }
                Reference::ArrayHead(Some(member)) => {
                    let at = self.scaled_index(&base.ty, at, span)?;
                    self.member_array_index(member, &at, &base.ty, span)?
                }
                _ => self.scaled_index(&base.ty, at, span)?,
            };
            if let Reference::ArrayHead(Some(MemberArray {
                through: Some(named),
                ..
            })) = base.reference
            {
                let named = Some(named);
                return Ok(Value {
                    readonly: false,
                    reference: Reference::pointer(label, Some(at), named),
                    ..Value::of(base.ty)
                });
            }
            return Ok(Value {
                reference: Reference::element(label, at, false),
                ..base
            });
        }
        match (self.etype_of(&base.ty), &base.ty) {
            (Some(Etype::Pointer), Type::Pointer(pointee)) => {
                let at = self.pointer_index(pointee, at, span)?;
                let pointer = self.read(base.clone(), span)?;
                let named = self.name_of(&pointer);
                Ok(Value {
                    readonly: false,
                    reference: Reference::pointer(label, Some(at), named),
                    ..Value::of(pointee.as_ref().clone())
                })
            }
            (Some(Etype::String), _) => {
                let string = self.read(base, span)?;
                self.string_index(string, at, span)
            }
            // An entity's `.vector` field indexed is the field's component, `e.(fv[i])`.
            (Some(Etype::Vector), _) if matches!(base.reference, Reference::Field(_)) => {
                let at = self.bound_checked(at, constant, Some(VECTOR_WORDS), span)?;
                self.field_vector_index(&base, label, at, constant, span)
            }
            (Some(Etype::Vector), _) => {
                // A vector in parentheses is read before it is indexed (FTEF-31.27).
                let element = matches!(&base.reference, Reference::Element(e) if !e.vector);
                let base = if element && matches!(index.base(), Some(ast::Expr::Paren(_))) {
                    self.read(base, span)?
                } else {
                    base
                };
                self.vector_index(base, label, at, constant, span)
            }
            (Some(Etype::Field), Type::Field(held))
                if self.etype_of(held) == Some(Etype::Vector) =>
            {
                if constant.is_some_and(|i| u32::from_le_bytes(i.to_le_bytes()) >= VECTOR_WORDS) {
                    let message = "(.vector) array index out of bounds".to_owned();
                    return self.fatal(Code::E0333, span, message);
                }
                let at = self.bound_checked(at, constant, Some(VECTOR_WORDS), span)?;
                Ok(Value {
                    reference: Reference::element(label, at, false),
                    ..Value {
                        name: base.name,
                        sym: base.sym,
                        readonly: base.readonly,
                        ..Value::of(Type::Field(Type::Simple(SimpleType::Float).into()))
                    }
                })
            }
            _ => {
                // FTEF-18.38: in a definition's value the value ends before the `[`.
                if expected_after(index.syntax()) == ";" && in_definition(index.syntax()) {
                    if self.stray.is_none() {
                        self.stray = Some((span, "[".to_owned()));
                    }
                    return Ok(base);
                }
                self.statement_before(index.syntax(), index.base());
                let expected = expected_after(index.syntax());
                let message = format!("expected {expected}, found [");
                self.fatal(Code::E0204, span, message)
            }
        }
    }

    /// FTEF-31.27: the vector `base` that is a call's value or a statement's result, at the
    /// constant index `constant`: that word of the return global or of the temporary; `None`
    /// for any other vector or index.
    fn value_component(&self, base: &Value, constant: Option<i32>) -> Option<Value> {
        let word = constant.and_then(|i| u32::try_from(i).ok())?;
        let value = base.reference == Reference::Global
            && !self.global
            && (base.returned || base.made.is_some());
        value.then(|| Value {
            returned: base.returned,
            call: base.call,
            made: base.made,
            word,
            // No temporary of its own: a store of it is a statement of its own, never folded
            // into the one that made the vector, whose result is three words (DIFF-14.11).
            temp: None,
            readonly: base.readonly,
            // A message names it by the vector's type, as the vector is named.
            name: Some(base.label()),
            ..Value::of(Type::Simple(SimpleType::Float))
        })
    }

    /// FTEF-31.25: component `word` of the vector `base` reads through a pointer: the float at
    /// the vector's word plus `word`, through the same pointer.
    pub(super) fn pointer_component(&mut self, base: Value, word: u32, span: Span) -> Checked {
        let Reference::Pointer(pointer) = &base.reference else {
            return Ok(base);
        };
        let component = Some((word, WORD_ALIGNMENT));
        let before = self.generated.len();
        let index = self.member_index(pointer.index.as_ref(), component, WORD_ALIGNMENT, span)?;
        let (named, index) = self.read_pointer_last(pointer.named, index, before);
        Ok(Value {
            readonly: base.readonly,
            reference: Reference::pointer(pointer.base.clone(), Some(index), named),
            name: base.name,
            ..Value::of(Type::Simple(SimpleType::Float))
        })
    }

    /// The length of the array `head` names bare: a member array's as its struct declares it,
    /// else its definition's.
    pub(super) fn head_length(&self, head: &Value) -> Option<u32> {
        match &head.reference {
            Reference::ArrayHead(Some(member)) => member.length,
            _ => head.sym.def().and_then(|def| self.env.array_length(def)),
        }
    }

    /// FTEF-31.24: an index that is no constant, on a target with `OP_BOUNDCHECK` and with the
    /// `boundchecks` flag on, as it is by default, is made an integer and checked against `length`
    /// by `OP_BOUNDCHECK` of the index and the length written as the operand itself; the
    /// integer is the index from then on.
    fn bound_checked(
        &mut self,
        at: Value,
        constant: Option<i32>,
        length: Option<u32>,
        span: Span,
    ) -> Checked {
        let Some(length) = length else {
            return Ok(at);
        };
        if constant.is_some()
            || self.global
            || !self.env.target_at(span.start).valid(Op::Boundcheck)
            || !self.env.flags_at(span.start).has(FteFlag::Boundchecks)
        {
            return Ok(at);
        }
        let at = self.converted(&at, Etype::Integer, span)?;
        self.generated.push(ir::BodyStatement {
            a: self.name_of(&at),
            b: Some(ir::Name::Count(length)),
            ..ir::BodyStatement::bare(Op::Boundcheck)
        });
        Ok(at)
    }

    /// "(constant) array index out of bounds (0 <= I < N)" for a constant index past an array's
    /// end.
    pub(super) fn bounds(&mut self, constant: Option<i32>, length: Option<u32>, span: Span) {
        if let (Some(i), Some(length)) = (constant, length)
            && u32::from_le_bytes(i.to_le_bytes()) >= length
        {
            let message = format!("(constant) array index out of bounds (0 <= {i} < {length})");
            self.env.report(Code::W0249, span, message);
        }
    }

    /// FTEF-6.49: a member array's index added to the member's word, `idx` an `int` on a target
    /// with `OP_ADD_I` and else a float: `OP_ADD_F` of two floats, else `OP_ADD_I` of both made
    /// integers. Through a pointer the word is counted in the units of `element`, the array's
    /// element type, `ofs*=(32/p->type->align)` (FTEF-6.53).
    fn member_array_index(
        &mut self,
        member: &MemberArray,
        at: &Value,
        element: &Type,
        span: Span,
    ) -> Checked {
        let int_target = self.env.target_at(span.start).valid(Op::AddI);
        let word = match &member.start {
            // The struct an element at an index that is no constant: that index plus this, both
            // integers when either is one and the target adds them, else as floats.
            MemberStart::Index(outer)
                if int_target
                    && [&outer.ty, &at.ty]
                        .into_iter()
                        .any(|ty| self.etype_of(ty) == Some(Etype::Integer)) =>
            {
                let outer = self.converted(outer, Etype::Integer, span)?;
                let at = self.converted(at, Etype::Integer, span)?;
                return self.emit(Op::AddI, &outer, &at, span);
            }
            MemberStart::Index(outer) => return self.joined_index(outer, at, span),
            MemberStart::Word(word) => {
                let units = if member.through.is_some() {
                    WORD_ALIGNMENT
                        .checked_div(self.align_of(element))
                        .unwrap_or(1)
                } else {
                    1
                };
                i32::try_from(word.saturating_mul(units)).unwrap_or(i32::MAX)
            }
        };
        let offset = if int_target {
            Value::constant(Constant::int(word))
        } else {
            Value::constant(Constant::float(int_f32(word)))
        };
        if !int_target && self.etype_of(&at.ty) == Some(Etype::Float) {
            return self.emit(Op::AddF, &offset, at, span);
        }
        let offset = self.converted(&offset, Etype::Integer, span)?;
        let at = self.converted(at, Etype::Integer, span)?;
        self.emit(Op::AddI, &offset, &at, span)
    }

    /// An index `by` further on than `index` (`/*calc the new index*/`): `OP_ADD_F` when both
    /// are floats, else `OP_ADD_I` of both made integers, `index` first.
    pub(super) fn joined_index(&mut self, index: &Value, by: &Value, span: Span) -> Checked {
        let float = Some(Etype::Float);
        if self.etype_of(&index.ty) == float && self.etype_of(&by.ty) == float {
            return self.emit(Op::AddF, index, by, span);
        }
        let index = self.converted(index, Etype::Integer, span)?;
        let by = self.converted(by, Etype::Integer, span)?;
        self.emit(Op::AddI, &index, &by, span)
    }

    /// FTEF-31.7: an array's or a pointer's index scaled to words by the size of what it
    /// selects (`t->size`) when that is more than one word, `OP_MUL_F` for a float index, else
    /// the index made an integer and `OP_MUL_I`; an index of a narrow type (`t->bits`) is made an
    /// integer and multiplied by one, which emits nothing.
    fn scaled_index(&mut self, element: &Type, at: Value, span: Span) -> Checked {
        let words = match self.pointee(&Type::Pointer(element.clone().into())) {
            Pointee::Bits(_) => return self.converted(&at, Etype::Integer, span),
            Pointee::Words(Some(words)) if words > 1 => words,
            Pointee::Void | Pointee::Words(_) => return Ok(at),
        };
        if self.etype_of(&at.ty) == Some(Etype::Float) {
            let size = Value::constant(Constant::float(int_f32(words)));
            return self.emit(Op::MulF, &at, &size, span);
        }
        let at = self.converted(&at, Etype::Integer, span)?;
        self.emit(Op::MulI, &at, &Value::constant(Constant::int(words)), span)
    }

    /// FTEF-6.53: the index of an element reached through a pointer: of a type with bits of
    /// its own (`t->bits`), a struct or union of 8- and 16-bit members, made an integer and
    /// counted in its alignment's units, `OP_MUL_I` by `t->bits/t->align`, which for one unit
    /// emits nothing; else [`Self::scaled_index`]. A definition's array keeps a word for each
    /// such element, as FTEF-6.54 has it.
    fn pointer_index(&mut self, element: &Type, at: Value, span: Span) -> Checked {
        let Some(layout) = self.env.layout(element).filter(|l| l.bits != 0) else {
            return self.scaled_index(element, at, span);
        };
        let at = self.converted(&at, Etype::Integer, span)?;
        let units = layout.bits.checked_div(layout.align).unwrap_or(1);
        if units == 1 {
            return Ok(at);
        }
        let units = Value::constant(Constant::int(i32::try_from(units).unwrap_or(i32::MAX)));
        self.emit(Op::MulI, &at, &units, span)
    }

    /// FTEF-31.2: a string's index: under `qccx` the string offset, a float index the warning
    /// "string offsetting emulation: denormals are unsafe" and `OP_ADD_F`, else `OP_ADD_I`; else
    /// its character, a float for a float index and an integer otherwise.
    fn string_index(&mut self, string: Value, at: Value, span: Span) -> Checked {
        let float_index = self.etype_of(&at.ty) == Some(Etype::Float);
        if self.env.flags_at(span.start).has(FteFlag::Qccx) {
            let offset = if float_index {
                let message = "string offsetting emulation: denormals are unsafe".to_owned();
                self.env.report(Code::W0237, span, message);
                self.emit(Op::AddF, &string, &at, span)?
            } else {
                let at = self.converted(&at, Etype::Integer, span)?;
                self.emit(Op::AddI, &string, &at, span)?
            };
            return Ok(Value {
                ty: Type::Simple(SimpleType::String),
                ..offset
            });
        }
        let ty = if float_index {
            Type::Simple(SimpleType::Float)
        } else {
            Type::Named("__int32".into())
        };
        // The character keeps what names the string, which its load reads (FTEF-31.18).
        let plain = Value::of(ty.clone());
        Ok(Value {
            ty,
            constness: plain.constness,
            reference: Reference::Character(Box::new(at)),
            ..string
        })
    }

    /// FTEF-6.49: the pointer `name` itself as the address `&p[0]` or `&ps->arr` at no words,
    /// a pointer to `pointee`; the body is not followed when it cannot name it
    /// ([`Value::named_pointer`]). The result of the last statement keeps its temporary, which
    /// a store folds into as into the pointer's own (`opt_assignments`).
    fn pointer_itself(&mut self, pointee: &Type, name: Option<ir::Name>) -> Value {
        let mut pointer = Value::named_pointer(pointee.clone(), name);
        if pointer.name().is_none() && !self.global {
            self.followed = false;
        }
        let last = pointer
            .made
            .and_then(|made| usize::try_from(made).ok())
            .and_then(|made| made.checked_add(1))
            .is_some_and(|end| end == self.generated.len());
        if last {
            pointer.temp = self.last_temp;
        }
        pointer
    }

    /// FTEF-31.4: `QCC_PR_GenerateAddressOf`: a field's address by `OP_ADDRESS`; a
    /// definition's, an element's or an array's by `OP_GLOBALADDRESS`, which a target without it
    /// refuses, the fatal error "Address-of operator is not supported in this form without
    /// extensions", with the warning for a local not `static` "Address-of operator on local TYPE
    /// NAME is unsafe if recursing" once per definition; a pointer's element by `OP_ADD_PIW`.
    pub(super) fn address_of(&mut self, value: &Value, span: Span) -> Checked {
        let pointer_to = |ty: &Type| Value::of(Type::Pointer(ty.clone().into()));
        match value.reference.clone() {
            // `OP_ADDRESS` of the entity and the field, into a temporary a store may fold.
            Reference::Field(field) if !self.global => {
                let made = self.next_made();
                self.generated.push(ir::BodyStatement {
                    a: self.copied(field.entity, field.entity_call),
                    b: field.operand(),
                    c: Some(ir::Name::Made(made)),
                    ..ir::BodyStatement::bare(Op::Address)
                });
                let temp = Some(self.env.temps().take(1));
                self.last_temp = temp;
                Ok(Value {
                    temp,
                    made: Some(made),
                    ..pointer_to(&value.ty)
                })
            }
            Reference::Field(_) | Reference::Accessor(_) => Ok(pointer_to(&value.ty)),
            // FTEF-6.49: a member array through a pointer is `&(p[words])`, the pointer plus
            // the words to the member by `OP_ADD_PIW`; at no words, the pointer itself.
            Reference::ArrayHead(Some(MemberArray {
                through: Some(through),
                start,
                ..
            })) => {
                let address = Value {
                    operand: Some(through),
                    ..pointer_to(&value.ty)
                };
                let words = match start {
                    MemberStart::Word(word) => int(i32::try_from(word).unwrap_or(i32::MAX)),
                    MemberStart::Index(index) => self.converted(&index, Etype::Integer, span)?,
                };
                if words.known().is_some_and(|c| c.i() == 0) {
                    return Ok(self.pointer_itself(&value.ty, Some(through)));
                }
                let sum = self.emit(Op::AddPiw, &address, &words, span)?;
                Ok(Value {
                    ty: address.ty,
                    ..sum
                })
            }
            Reference::Global | Reference::ArrayHead(_) | Reference::Element(_) => {
                self.definition_address(value, span)
            }
            Reference::Pointer(pointer) => {
                // FTEF-31.12: `&p[i]` of a pointee not word-aligned, an 8- or 16-bit integer or
                // a struct of them (FTEF-6.53), is `p + i` in bytes, by `OP_ADD_I`: the index
                // made an integer times its alignment's bytes, a constant's folded, as
                // `QCC_Eval_Int` of a constant index gives it.
                if let Some(index) = &pointer.index
                    && index.known().is_none_or(|c| c.i() != 0)
                    && let Some(bits) =
                        Some(self.align_of(&value.ty)).filter(|&a| a != WORD_ALIGNMENT)
                {
                    let address = Value {
                        operand: pointer.named,
                        ..pointer_to(&value.ty)
                    };
                    let index = self.converted(index, Etype::Integer, span)?;
                    let offset = self.emit(Op::MulI, &element_bytes(bits), &index, span)?;
                    let sum = self.emit(Op::AddI, &address, &offset, span)?;
                    return Ok(Value {
                        ty: address.ty,
                        ..sum
                    });
                }
                // `&p[i]` is `p + i`, by `OP_ADD_PIW`.
                if let Some(index) = &pointer.index
                    && index.known().is_none_or(|c| c.i() != 0)
                {
                    let index = self.converted(index, Etype::Integer, span)?;
                    let address = Value {
                        operand: pointer.named,
                        ..pointer_to(&value.ty)
                    };
                    let sum = self.emit(Op::AddPiw, &address, &index, span)?;
                    return Ok(Value {
                        ty: address.ty,
                        ..sum
                    });
                }
                // `&p[0]` and `&*p` are the pointer itself, `QCC_PR_GenerateAddressOf` giving
                // back the pointer's own reference (FTEF-6.49).
                Ok(self.pointer_itself(&value.ty, pointer.named))
            }
            Reference::Character(_) => {
                let message =
                    "Cannot use addressof operator ('&') on a global. Please use the FTE target.";
                self.fatal(Code::E0361, span, message.to_owned())
            }
        }
    }

    /// A vector that is no entity's field at the index `at`, `constant` when it is one: its
    /// component, a float (FTEF-31.9, FTEF-31.25, FTEF-31.27, FTEF-31.47).
    fn vector_index(
        &mut self,
        base: Value,
        label: String,
        at: Value,
        constant: Option<i32>,
        span: Span,
    ) -> Checked {
        if constant.is_some_and(|i| u32::from_le_bytes(i.to_le_bytes()) >= VECTOR_WORDS) {
            let message = "(vector) array index out of bounds".to_owned();
            return self.fatal(Code::E0333, span, message);
        }
        // FTEF-31.47: a vector that is an array's element is indexed from the element.
        if let Some(component) = self.element_component(&base, &label, &at, constant, span)? {
            return Ok(component);
        }
        let base = base.placed();
        // FTEF-31.25: through a pointer, the float at the vector's word plus the index.
        if let (Reference::Pointer(_), Some(word)) = (
            &base.reference,
            constant.and_then(|i| u32::try_from(i).ok()),
        ) {
            return self.pointer_component(base, word, span);
        }
        // FTEF-31.27: a call's vector, or one a statement made, is that word of it.
        if let Some(component) = self.value_component(&base, constant) {
            return Ok(component);
        }
        // FTEF-31.9: a constant vector's component at a constant index is a constant,
        // read through the vector at the index (`REF_ARRAY`), which a call does not fold
        // (FTEF-32.17).
        let component = base.known().zip(constant).and_then(|(vector, i)| {
            usize::try_from(i)
                .ok()
                .filter(|&i| vector.v().get(i).is_some())
                .map(|i| (vector, i))
        });
        if let Some((vector, word)) = component {
            let reference = Reference::element(label, at, true);
            return Ok(self.constant_component(&base, vector, word, reference));
        }
        let at = self.bound_checked(at, constant, Some(VECTOR_WORDS), span)?;
        // FTEF-31.47: a vector at a word of its definition past the first, a struct's member,
        // indexed at an index that is no constant is the definition whole at that word plus the
        // index (`idx = QCC_PR_Statement(&pr_opcodes[OP_ADD_I], idx, tmp, NULL)`), where the
        // target indexes an array's words.
        if let Sym::Def(def, constant_def, word) = base.sym
            && word != 0
            && constant.is_none()
            && !self.global
            && self.indexes_words(span)
        {
            let word = Value::constant(Constant::int(i32::try_from(word).unwrap_or(i32::MAX)));
            let index = self.joined_index(&word, &at, span)?;
            return Ok(Value {
                reference: Reference::element(label, index, false),
                name: base.name,
                sym: Sym::Def(def, constant_def, 0),
                readonly: base.readonly,
                ..Value::of(Type::Simple(SimpleType::Float))
            });
        }
        Ok(Value {
            reference: Reference::element(label, at, true),
            ..Value {
                name: base.name,
                sym: base.sym,
                readonly: base.readonly,
                ..Value::of(Type::Simple(SimpleType::Float))
            }
        })
    }

    /// Whether the target at `span` reads and stores an array's words at an index: by
    /// `OP_LOADA_*` and through `OP_GLOBALADDRESS` (FTEF-31.19, FTEF-31.20), or by
    /// DarkPlaces' `OP_GLOAD_*` and `OP_GSTOREP_*` of the global's number (FTEF-31.45,
    /// FTEF-31.46). Any other reads and stores whole elements by the array's functions, which a
    /// component's index is not for.
    pub(super) fn indexes_words(&self, span: Span) -> bool {
        let target = self.env.target_at(span.start);
        let addressed = target.valid(Op::LoadaF)
            && target.valid(Op::Globaladdress)
            && target.stores_at_offset();
        let numbered = !target.valid(Op::LoadaF)
            && !target.valid(Op::Globaladdress)
            && target.valid(Op::GloadF)
            && target.valid(Op::GstorepF);
        addressed || numbered
    }

    /// FTEF-31.47: the component at `at` of the vector `base` that is an array's element at an
    /// index that is no constant: the float at that index plus this one. `None` for any other
    /// vector.
    fn element_component(
        &mut self,
        base: &Value,
        label: &str,
        at: &Value,
        constant: Option<i32>,
        span: Span,
    ) -> Result<Option<Value>, Fatal> {
        let index = match &base.reference {
            Reference::Element(element) if !element.vector && element.index.known().is_none() => {
                &element.index
            }
            _ => return Ok(None),
        };
        if self.global {
            return Ok(None);
        }
        // A target that reads elements by the array's functions divides the index by the
        // element's words for them (`OP_DIV_F`), which is not followed.
        if !self.indexes_words(span) {
            self.followed = false;
            return Ok(None);
        }
        let at = self.bound_checked(at.clone(), constant, Some(VECTOR_WORDS), span)?;
        let index = self.joined_index(index, &at, span)?;
        Ok(Some(Value {
            reference: Reference::element(label.to_owned(), index, false),
            name: base.name.clone(),
            sym: base.sym,
            readonly: base.readonly,
            ..Value::of(Type::Simple(SimpleType::Float))
        }))
    }

    /// FTEF-31.48: the address of a definition, an array, an element or a member, by
    /// `OP_GLOBALADDRESS`, which a target without it refuses.
    fn definition_address(&mut self, value: &Value, span: Span) -> Checked {
        let pointer_to = |ty: &Type| Value::of(Type::Pointer(ty.clone().into()));
        if !self.env.target_at(span.start).valid(Op::Globaladdress) {
            let suggestion = if value.is_array_head() {
                "either '#pragma target fte' or '#pragma flag enable brokenarray'"
            } else {
                ": #pragma target fte"
            };
            let message = format!(
                "Address-of operator is not supported in this form without extensions. \
                 Consider the use of{}{suggestion}",
                if value.is_array_head() { " " } else { "" }
            );
            return self.fatal(Code::E0331, span, message);
        }
        if let Some(def) = value.sym.def()
            && self.env.is_local(def)
            && self.addressed.insert(def)
        {
            let message = format!(
                "Address-of operator on local {} {} is unsafe if recursing (and still \
                 bloated when not). Consider use of 'static' or 'auto'.",
                self.env.type_name(&value.ty),
                value.label()
            );
            self.env.report(Code::W0250, span, message);
        }
        // FTEF-31.48: the index is the reference's own, in words from the definition's
        // start. A constant one is the definition named whole and the words; one that is no
        // constant is of the definition at the words known. A definition named alone, a
        // parameter and a temporary are named as they are.
        let place = value.definition_place();
        let member = matches!(self.name_of(value), Some(ir::Name::Def(_, at)) if at != 0);
        let (base, index) = match (&value.reference, place) {
            (Reference::ArrayHead(None), _) => (self.name_of(value), None),
            (Reference::Global, _) if !member => (self.name_of(value), None),
            (_, Some(place)) => match place.index() {
                Some(index) => (
                    Some(place.start()),
                    Some(self.converted(index, Etype::Integer, span)?),
                ),
                None => (
                    Some(place.whole()),
                    Some(int(i32::from_le_bytes(place.words().to_le_bytes()))),
                ),
            },
            // A constant vector's component folded to its immediate has no word of the
            // vector to address, and a member array through a pointer is not a definition's.
            (_, None) => (None, None),
        };
        let word = match value.sym {
            Sym::Def(_, _, word) => Some(word),
            Sym::Temp | Sym::Immediate(_) | Sym::Address(..) | Sym::GlobalNumber(_) => None,
        };
        // FTEF-21.36: under `pointerrelocs` an address at global scope, and in a function one
        // at a constant index, is the immediate `QCC_MakeGAddress` makes, relocated as the
        // definition is laid out; at global scope without it no statement is generated.
        let relocs = self.env.flags_at(span.start).has(FteFlag::Pointerrelocs);
        let indexed = matches!(
            value.reference,
            Reference::Element(_) | Reference::ArrayHead(Some(_))
        );
        if relocs
            && (self.global || indexed)
            && let Some(place) = value.definition_place().filter(|p| p.index().is_none())
        {
            let bytes = match narrow_bits(&value.ty).filter(|_| indexed) {
                Some(bits) => place
                    .words()
                    .wrapping_mul(bits.checked_div(BYTE_BITS).unwrap_or_default()),
                None => place.words().wrapping_mul(WORD_BYTES.unsigned_abs()),
            };
            return Ok(Value {
                constness: Constness::Opaque,
                sym: Sym::Address(place.def(), bytes),
                ..pointer_to(&value.ty)
            });
        }
        if self.global {
            let message = format!(
                "Unable to generate statements at global scope ({}).",
                Op::Globaladdress.name()
            );
            self.env.report(Code::E0345, span, message);
            return Ok(pointer_to(&value.ty));
        }
        let Some(base) = base else {
            self.followed = false;
            return Ok(pointer_to(&value.ty));
        };
        // FTEF-31.40: an element of 8 or 16 bits is addressed in bytes, which
        // `OP_GLOBALADDRESS`'s index of words does not count: the array's address,
        // then `OP_ADD_I` of the index times the element's bytes.
        if let Some(bits) = narrow_bits(&value.ty) {
            // FTEF-6.47: a narrow member of a struct is the address of the definition whole
            // and the bytes to the member, its words' and its own (`if (operand->bitofs) ptr =
            // QCC_PR_Statement(&pr_opcodes[OP_ADD_I], ptr, QCC_MakeIntConst(operand->bitofs/8),
            // NULL)`).
            if let (Some(member), Some(place)) = (value.bitfield, value.definition_place())
                && place.index().is_none()
            {
                let bytes = place
                    .words()
                    .wrapping_mul(WORD_BYTES.unsigned_abs())
                    .wrapping_add(member.byte);
                let address = self.global_address(place.whole(), None, &value.ty);
                let bytes = int(i32::from_le_bytes(bytes.to_le_bytes()));
                let address = self.emit(Op::AddI, &address, &bytes, span)?;
                return Ok(Value {
                    ty: Type::Pointer(value.ty.clone().into()),
                    ..address
                });
            }
            // A narrow member array's index is in words: not followed.
            let own = matches!(&value.reference, Reference::Element(element) if !element.vector)
                && value.bitfield.is_none()
                && word == Some(0);
            let whole = matches!(value.reference, Reference::Global);
            let Some(index) = index.as_ref().filter(|_| own) else {
                if !whole || value.bitfield.is_some() || word != Some(0) {
                    self.followed = false;
                }
                return Ok(self.global_address(base, None, &value.ty));
            };
            let array = self.global_address(base, None, &value.ty);
            let offset = self.emit(Op::MulI, index, &element_bytes(bits), span)?;
            let address = self.emit(Op::AddI, &array, &offset, span)?;
            return Ok(Value {
                ty: Type::Pointer(value.ty.clone().into()),
                ..address
            });
        }
        // `OP_GLOBALADDRESS` of the definition and the index
        // (`QCC_PR_Statement(&pr_opcodes[OP_GLOBALADDRESS], operand->base,
        // operand->index.cast?QCC_SupplyConversion(operand->index, ev_integer,
        // true):nullsref, NULL)`).
        let index = index.as_ref().and_then(|index| self.name_of(index));
        Ok(self.global_address(base, index, &value.ty))
    }

    /// `OP_GLOBALADDRESS` of `base` and `index` into a temporary: a pointer to a `pointee`.
    fn global_address(&mut self, base: ir::Name, index: Option<ir::Name>, pointee: &Type) -> Value {
        let made = self.next_made();
        self.generated.push(ir::BodyStatement {
            a: Some(base),
            b: index,
            c: Some(ir::Name::Made(made)),
            ..ir::BodyStatement::bare(Op::Globaladdress)
        });
        let temp = Some(self.env.temps().take(1));
        self.last_temp = temp;
        Value {
            temp,
            made: Some(made),
            ..Value::of(Type::Pointer(pointee.clone().into()))
        }
    }

    /// `&e` (`QCC_PR_RefTerm`): under `qccx` a float is a pointer to a float, and a string,
    /// field, entity or function a float; a temporary not reached through a pointer is the
    /// error "Address-of temp on line FILE:LINE" and stays the value it is; anything else is
    /// its address (FTEF-31.4).
    pub(super) fn address_term(&mut self, operand: Value, span: Span) -> Checked {
        if self.env.flags_at(span.start).has(FteFlag::Qccx) {
            match self.etype_of(&operand.ty) {
                // FTEF-31.13: "casts it to a (pre-dereferenced) pointer", a float read through
                // the value as an address.
                Some(Etype::Float) => {
                    return Ok(Value {
                        readonly: false,
                        reference: Reference::pointer(operand.label(), None, None),
                        ..Value::of(Type::Simple(SimpleType::Float))
                    });
                }
                // FTEF-31.17: the cast keeps the symbol, so the first field, at offset 0, is a
                // null constant (`QCC_SRef_IsNull`), which casts to any type with no warning.
                Some(Etype::Field)
                    if operand.reference == Reference::Global
                        && operand
                            .sym
                            .def()
                            .is_some_and(|def| self.env.first_field(def)) =>
                {
                    return Ok(Value {
                        ty: Type::Simple(SimpleType::Float),
                        ..Value::constant(Constant::float(0.0))
                    });
                }
                Some(Etype::String | Etype::Field | Etype::Entity | Etype::Function) => {
                    return Ok(Value::of(Type::Simple(SimpleType::Float)));
                }
                _ => {}
            }
        }
        let temporary = operand.sym == Sym::Temp
            && operand.name.is_none()
            && operand.reference == Reference::Global;
        if temporary {
            let message = format!("Address-of temp on line {}", self.env.file_line(span));
            self.env.report(Code::E0335, span, message);
            return Ok(operand);
        }
        self.address_of(&operand, span)
    }

    /// `QCC_StoreToRef`: the store of `stored` to `lhs`, of type `target`, by the kind of its
    /// reference, `how` saying what is written to a definition or an element at a constant
    /// index.
    ///
    /// A definition's store is an update's ([`Checker::definition_store`]), an assignment
    /// writing its own; an element at a constant index is its definition's word
    /// ([`Checker::element_store`]); neither is written when the value is packed into its word
    /// (FTEF-6.48). An entity's field is stored through its address
    /// ([`Checker::field_store`]), an 8- or 16-bit one by a small store (FTEF-2.12). A pointer's
    /// index is made an integer ([`Checker::store_target`]) and the value stored through it
    /// ([`Self::store_to_pointer`]).
    ///
    /// FTEF-31.5: an element at an index that is no constant (`QCC_StoreToArray`) is stored by
    /// its address when the target has `OP_GLOBALADDRESS` or `OP_GSTOREP_F`, the index made an
    /// integer; else by the `ArraySet` function ([`Checker::array_set`]), a value of another
    /// type than the element's the fatal error "Type mismatch on indexed assignment of NAME: A
    /// VALUE, needed B.", a vector's component index divided by 3, the index made a float. A
    /// string's character is stored by `OP_STOREP_C` or `OP_STOREP_I8`, emulated as a word's
    /// load, mask and or.
    pub(super) fn store_to_ref(
        &mut self,
        lhs: &Value,
        stored: &Value,
        (target, how): (&Type, RefStore),
        span: Span,
    ) -> Result<(), Fatal> {
        // FTEF-6.15, FTEF-6.51: a bitfield whose store does not pack it, through a pointer or
        // at an index that is no constant, stores no bit offset (`else if (dest->bitofs)`).
        let unpacked = match &lhs.reference {
            Reference::Pointer(pointer) => Some(&pointer.base),
            Reference::Element(element) if element.index.known().is_none() => Some(&element.base),
            _ => None,
        };
        if let Some(base) = unpacked
            && lhs.bit_offset() != 0
        {
            let message = format!("left operand ({base}) has a bit offset");
            self.env.report(Code::E0357, span, message);
        }
        match &lhs.reference {
            Reference::Global => match how {
                RefStore::Assigned(_) | RefStore::Packed => Ok(()),
                RefStore::Updated(_) => self.definition_store(lhs, stored, target, span),
            },
            Reference::Element(element) if element.index.known().is_some() => {
                let fold = match how {
                    RefStore::Packed => return Ok(()),
                    RefStore::Assigned(fold) | RefStore::Updated(Some(fold)) => fold,
                    RefStore::Updated(None)
                        if stored.temp.is_some() && stored.temp == self.last_temp =>
                    {
                        Fold::Folded
                    }
                    RefStore::Updated(None) => Fold::Stored,
                };
                self.element_store(lhs, stored, (target, span), fold);
                Ok(())
            }
            Reference::Element(element) => {
                self.array_set(lhs, stored, target, span)?;
                let ElementRef {
                    base,
                    index,
                    vector,
                } = element.as_ref();
                let target = self.env.target_at(span.start);
                // FTEF-31.45: with no `OP_GLOBALADDRESS`, DarkPlaces' store through the
                // global's number.
                if !target.valid(Op::Globaladdress) && target.valid(Op::GstorepF) {
                    let index = self.converted(index, Etype::Integer, span)?;
                    if self.global {
                        return Ok(());
                    }
                    return self.store_to_global_number(lhs, &index, stored, span);
                }
                if target.valid(Op::Globaladdress) {
                    // FTEF-31.20: on FTE's target, whose stores take an offset, the array's
                    // address, then the index made an integer, then the store of the value
                    // through the address at the index; on one whose stores take none, the
                    // address of the element, `OP_GLOBALADDRESS` of the array and the index,
                    // then the store through it (FTEF-31.39).
                    let through = target.valid(Op::Globaladdress) && !self.global;
                    let array = self.name_of(lhs).filter(|_| through);
                    if through && array.is_none() {
                        self.followed = false;
                    }
                    let integer = |checker: &mut Self| {
                        if checker.etype_of(&index.ty) == Some(Etype::Integer) {
                            Ok(index.clone())
                        } else {
                            checker.converted(index, Etype::Integer, span)
                        }
                    };
                    let (address, index) = match array {
                        Some(array) if target.stores_at_offset() => {
                            let address = self.global_address(array, None, &lhs.ty).made;
                            (address, Some(integer(self)?))
                        }
                        Some(array) => {
                            let index = integer(self)?;
                            let at = self.name_of(&index);
                            if at.is_none() {
                                self.followed = false;
                            }
                            (self.global_address(array, at, &lhs.ty).made, None)
                        }
                        None => (None, Some(integer(self)?)),
                    };
                    let Some(made) = address else {
                        return Ok(());
                    };
                    let pointer = Some(ir::Name::Made(made));
                    // FTEF-6.44, FTEF-6.45, FTEF-31.20: the element is stored through the
                    // address as through a pointer, a value of no word type word by word
                    // (`QCC_StoreToPointer`).
                    return self.store_to_pointer(
                        lhs,
                        (index.as_ref(), IndexUnits::Words),
                        stored,
                        pointer,
                        span,
                    );
                }
                let null = stored.known().is_some_and(Constant::null);
                if !null && self.etype_of(&stored.ty) != self.etype_of(&lhs.ty) {
                    let message = format!(
                        "Type mismatch on indexed assignment of {base}: {} {}, needed {}.",
                        self.env.type_name(&stored.ty),
                        stored.label(),
                        self.env.type_name(&lhs.ty)
                    );
                    return self.fatal(Code::E0337, span, message).map(|_| ());
                }
                let float = self.converted(index, Etype::Float, span)?;
                if *vector {
                    let three = Value::constant(Constant::float(VECTOR_WORDS_FLOAT));
                    self.emit(Op::DivF, &float, &three, span)?;
                }
                Ok(())
            }
            Reference::Character(index) => self.store_character(lhs, index, stored, span),
            Reference::Accessor(accessor) => self.accessor_set(lhs, accessor, stored, span),
            Reference::Field(_) => {
                self.field_store(lhs, stored, target, span);
                // FTEF-2.12: a field of an 8- or 16-bit integer is stored through its address.
                match narrow_bits(&lhs.ty) {
                    Some(16) => self.small_store(Op::StorepI16, stored, None, None, span),
                    Some(_) => self.small_store(Op::StorepI8, stored, None, None, span),
                    None => Ok(()),
                }
            }
            Reference::ArrayHead(_) => Ok(()),
            Reference::Pointer(_) => {
                let lhs = self.store_target(lhs, span)?;
                let Reference::Pointer(pointer) = &lhs.reference else {
                    return Ok(());
                };
                let index = pointer.index.clone();
                self.store_to_pointer(
                    &lhs,
                    (index.as_ref(), IndexUnits::Aligned),
                    stored,
                    pointer.named,
                    span,
                )
            }
        }
    }

    /// A string's character at `index` stored (`QCC_StoreSRefToRef`, `case REF_STRING:`):
    /// `OP_STOREP_C` for a float when the target has it, else `OP_STOREP_I8` when it has that,
    /// else `OP_STOREP_C` or `OP_STOREP_I8`; the value made a float or an integer for it, and the
    /// index an integer, added to the string by `OP_ADD_I` on a target whose stores take no
    /// offset; then [`Self::small_store`].
    fn store_character(
        &mut self,
        lhs: &Value,
        index: &Value,
        stored: &Value,
        span: Span,
    ) -> Result<(), Fatal> {
        let target = self.env.target_at(span.start);
        let float = self.etype_of(&stored.ty) == Some(Etype::Float);
        let op = if (float && target.valid(Op::StorepC))
            || (!target.valid(Op::StorepI8) && target.valid(Op::StorepC))
        {
            Op::StorepC
        } else {
            Op::StorepI8
        };
        // `QCC_SupplyConversion(source, ...)`, then the index's, each refusing a type that does
        // not convert.
        let int = Type::Named("__int32".into());
        let to = if op == Op::StorepC {
            Type::Simple(SimpleType::Float)
        } else {
            int.clone()
        };
        let value = self.supplied(stored, &to, span)?;
        let index = self.supplied(index, &int, span)?;
        let string = Value {
            ty: Type::Simple(SimpleType::String),
            reference: Reference::Global,
            ..lhs.clone()
        };
        let (address, index) = if target.stores_at_offset() {
            (string, Some(index))
        } else {
            (self.emit(Op::AddI, &string, &index, span)?, None)
        };
        if target.valid(op) {
            let (a, b) = (self.name_of(&value), self.name_of(&address));
            let c = index.as_ref().and_then(|index| self.name_of(index));
            if a.is_none() || b.is_none() || c.is_none() != index.is_none() {
                self.followed = false;
            }
            self.generated.push(ir::BodyStatement {
                a,
                b,
                c,
                ..ir::BodyStatement::bare(op)
            });
        }
        self.small_store(op, &value, index.as_ref(), None, span)
    }

    /// FTEF-18.37: where FTEQCC's expression ends at the `[` or `.` after `base`, its statement
    /// is `base` alone when `base` starts it, which "does not do anything" unless it calls or
    /// stores. The parser, which reads the whole statement, warns of it only when the whole does
    /// nothing; here it is warned of when the whole does something.
    pub(super) fn statement_before(
        &mut self,
        node: &qc_syntax::SyntaxNode,
        base: Option<ast::Expr>,
    ) {
        let Some(base) = base else {
            return;
        };
        let Some(statement) = node.ancestors().find(|n| n.kind() == SyntaxKind::ExprStmt) else {
            return;
        };
        let start = |n: &qc_syntax::SyntaxNode| first_token_start(n);
        if start(&statement) != start(base.syntax()) || does_something(base.syntax()) {
            return;
        }
        if does_something(&statement) {
            let message = "Statement does not do anything".to_owned();
            self.env.report(Code::W0313, base.syntax().span(), message);
        }
    }
}

/// Whether `node` is in the value of a definition, local or global, with no statement between.
pub(super) fn in_definition(node: &qc_syntax::SyntaxNode) -> bool {
    node.ancestors()
        .map(|ancestor| ancestor.kind())
        .find(|&k| {
            matches!(k, SyntaxKind::LocalDecl | SyntaxKind::Declaration) || ast::Stmt::can_cast(k)
        })
        .is_some_and(|k| matches!(k, SyntaxKind::LocalDecl | SyntaxKind::Declaration))
}

/// Where the first token of `node` that is no trivia starts.
fn first_token_start(node: &qc_syntax::SyntaxNode) -> Option<usize> {
    node.descendants_with_tokens().find_map(|e| match e {
        qc_syntax::SyntaxElement::Token(t) if !t.kind().is_trivia() => Some(t.span().start),
        qc_syntax::SyntaxElement::Token(_) | qc_syntax::SyntaxElement::Node(_) => None,
    })
}

/// Whether `node` calls a function or stores, which makes a statement of it do something
/// (`qcc_usefulstatement`).
fn does_something(node: &qc_syntax::SyntaxNode) -> bool {
    node.descendants().any(|n| match n.kind() {
        SyntaxKind::CallExpr | SyntaxKind::PostfixExpr => true,
        SyntaxKind::BinaryExpr => ast::BinaryExpr::cast(n)
            .and_then(|b| b.op())
            .is_some_and(|op| {
                matches!(
                    op,
                    BinaryOp::Assign
                        | BinaryOp::AddAssign
                        | BinaryOp::SubAssign
                        | BinaryOp::MulAssign
                        | BinaryOp::DivAssign
                        | BinaryOp::BitAndAssign
                        | BinaryOp::BitOrAssign
                        | BinaryOp::BitClearAssign
                        | BinaryOp::BitXorAssign
                        | BinaryOp::ShlAssign
                        | BinaryOp::ShrAssign
                )
            }),
        SyntaxKind::UnaryExpr => ast::UnaryExpr::cast(n)
            .and_then(|u| u.op())
            .is_some_and(|op| matches!(op, UnaryOp::PreIncrement | UnaryOp::PreDecrement)),
        _ => false,
    })
}

/// The token FTEQCC's parser expects where a `[` stands after what is no array: `)` inside
/// parentheses or a call's arguments, `]` inside an index, `;` otherwise.
pub(super) fn expected_after(node: &qc_syntax::SyntaxNode) -> &'static str {
    for node in node.ancestors() {
        match node.kind() {
            SyntaxKind::ParenExpr | SyntaxKind::ArgList => return ")",
            SyntaxKind::IndexExpr => return "]",
            k if ast::Stmt::can_cast(k) => return ";",
            _ => {}
        }
    }
    ";"
}

/// FTEF-31.8: `QCC_Eval_Int` of a constant: C's `(int)` of a float or double, an integer as it
/// is, a 64-bit one's low word; `None` for a vector or a string, "Unable to evaluate to numeric
/// constant".
pub(super) fn eval_int(c: Constant) -> Option<i32> {
    match c.ty {
        ConstType::Float => Some(f32_index(c.f())),
        ConstType::Double => Some(f64_index(c.d())),
        ConstType::Integer | ConstType::Uint => Some(c.i()),
        ConstType::Int64 | ConstType::Uint64 => Some(c_int(c.i64())),
        ConstType::Vector | ConstType::String => None,
    }
}

/// The type a bitfield's word is read as: an 8- or 16-bit integer's `parentclass`, `int` or
/// `uint` (FTEF-2.12), else the bitfield's own type.
pub(crate) fn word_type(ty: &Type) -> Type {
    match ty.fteqcc_scalar() {
        Some(CScalar::Int8 | CScalar::Int16) => Type::Named("__int32".into()),
        Some(CScalar::Uint8 | CScalar::Uint16) => Type::Named("__uint32".into()),
        _ => ty.clone(),
    }
}

/// `(unsigned)QCC_Eval_Int` of a double index, as [`f32_index`] (FTEF-31.8).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec FTEF-31.8: QCC_Eval_Int of a double is C's double to 64-bit conversion"
)]
const fn f64_index(value: f64) -> i32 {
    c_int(value as i64)
}

/// `(unsigned)QCC_Eval_Int` of a float index: C's `(pint64_t)` of it, saturating on the arm64
/// build the differential is recorded on, then its low word (FTEF-31.8).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec FTEF-31.8: QCC_Eval_Int of a float is C's float to 64-bit conversion"
)]
const fn f32_index(value: f32) -> i32 {
    c_int(value as i64)
}

/// C's `(float)` of a small `int`.
#[expect(
    clippy::cast_precision_loss,
    reason = "spec FTEF-31.2: an element's size in words is exact as a float"
)]
const fn int_f32(value: i32) -> f32 {
    value as f32
}

/// The bits of a word, which an 8- or 16-bit element is packed into.
const WORD_BITS: u32 = 32;

/// The word of its array the narrow element at index `at` is in, and the bit of that word it
/// starts at: `bitofs>>5` and `bitofs&31` of `bitofs = at * bits` (FTEF-2.12).
fn narrow_position(at: i32, bits: u32) -> (u32, u32) {
    let bit = u32::from_le_bytes(at.to_le_bytes()).wrapping_mul(bits);
    (
        bit.checked_div(WORD_BITS).unwrap_or_default(),
        bit.checked_rem(WORD_BITS).unwrap_or_default(),
    )
}

/// The bits of a byte, which the address of an 8- or 16-bit element counts in.
const BYTE_BITS: u32 = 8;

/// The bytes of an element `bits` wide, as an integer constant (`QCC_MakeIntConst(align/8)`).
fn element_bytes(bits: u32) -> Value {
    let bytes = bits
        .checked_div(BYTE_BITS)
        .and_then(|b| i32::try_from(b).ok());
    int(bytes.unwrap_or(1))
}

/// The bits of an 8- or 16-bit integer type, `ev_bitfld`'s `bits` (FTEF-2.12).
pub(super) fn narrow_bits(ty: &Type) -> Option<u32> {
    match ty.fteqcc_scalar() {
        Some(CScalar::Int8 | CScalar::Uint8) => Some(8),
        Some(CScalar::Int16 | CScalar::Uint16) => Some(16),
        _ => None,
    }
}

/// How `QCC_LoadFromArray` read an element at an index that is no constant (FTEF-31.2).
pub(super) enum ArrayRead {
    /// As an index into the array's own words, or not followed: the element is the array's.
    Indexed,
    /// By the array's getter, whose value is in the return global (FTEF-19.78).
    Called,
    /// FTEF-31.19: by `OP_LOADA_*`, the value it made.
    Loaded(Box<Value>),
    /// FTE-13.12: a struct's words by the getter into a block, made at this statement.
    Block(u32),
}

/// Where [`Checker::load_words`] reads a struct's words from.
#[derive(Clone, Copy)]
enum Words {
    /// An array's definition at the element's first word.
    OfArray(ir::Name),
    /// What a pointer points at.
    Through(ir::Name),
}
