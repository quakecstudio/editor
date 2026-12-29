// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_LoadFromArray

//! Reading an array's element: by the opcodes of the target, by the array's getter, or from a
//! field's array.

use qc_diag::{Code, Span};
use qc_progs::Op;

use super::narrow::narrow_bits;
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::{
    ElementRef, FieldRef, MemberArray, MemberStart, Omission, Reference, Sym, Value,
};
use crate::ty::{SimpleType, Type};
use crate::{VECTOR_WORDS, VECTOR_WORDS_FLOAT};

/// What an array index reads: an element, or a vector's component (whose getter takes the
/// element's index, its words' divided by 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ElementKind {
    /// An element of the array.
    Element,
    /// A component of a vector element.
    VectorComponent,
}

/// How `QCC_LoadFromArray` read an element at an index that is no constant (FTEF-31.2).
pub(in crate::check) enum ArrayRead {
    /// As an index into the array's own words, or not modelled: the element is the array's.
    Indexed,
    /// By the array's getter, whose value is in the return global (FTEF-19.78).
    Called,
    /// FTEF-31.19: by `OP_LOADA_*`, the value it made.
    Loaded(Box<Value>),
    /// FTE-13.12: a struct's words into a block.
    Block,
}

impl Checker<'_> {
    /// An entity's `.vector` field `base` indexed by `at`, `e.(fv[i])`: an index past the
    /// vector "(.vector) array index out of bounds", a constant one the component's field, any
    /// other the element at the index.
    pub(super) fn field_vector_index(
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
                return Ok(Value {
                    reference: Reference::Field(Box::new(FieldRef {
                        selected: Some(loaded),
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
            // a temporary's element is not modelled.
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
                // Its words loaded into a block, `OP_LOADA_*` of each, which no store folds into.
                self.wrote();
                self.emission.last_temp = None;
                return Ok(ArrayRead::Block);
            }
            match load {
                Some(op) if !self.global => {
                    let loaded = self.emit(op, element, &index, span)?;
                    return Ok(ArrayRead::Loaded(Box::new(loaded)));
                }
                Some(_) => {}
                None => {}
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
            self.struct_element(&float);
            return Ok(ArrayRead::Block);
        }
        // FTEF-19.78: the read is `ArrayGet*`'s call: the index stored to its parameter unless
        // it folds, `CALL1`, the value the call's in the return global.
        if !self.global {
            // The store, or the call, reads a call's value, which the getter's call need not
            // copy.
            if float.returned {
                self.emission.live_return = false;
            }
            self.clobber_return();
            self.wrote();
            self.emission.last_temp = None;
            self.emission.live_return = true;
        }
        Ok(ArrayRead::Called)
    }

    /// Whether the array `element` is read from is one of vectors, `base.sym->type->type ==
    /// ev_vector`: the definition's own type, whatever the type read from it.
    pub(in crate::check) fn array_of_vectors(&self, element: &Value) -> bool {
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
                for word in 1..words {
                    let by = Value::constant(Constant::float(f32::from(
                        u16::try_from(word).unwrap_or(u16::MAX),
                    )));
                    self.emit(Op::AddF, index, &by, span)?;
                }
                self.wrote();
                self.emission.last_temp = None;
                return Ok(ArrayRead::Block);
            }
        };
        let loaded = self.emit(fetch, element, index, span)?;
        Ok(ArrayRead::Loaded(Box::new(loaded)))
    }

    /// An element read: a narrow one by its bits, one at a constant index the array's own
    /// definition at that word, any other loaded (FTEF-31.2).
    pub(super) fn read_element(
        &mut self,
        value: Value,
        element: &ElementRef,
        span: Span,
    ) -> Checked {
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
            ArrayRead::Block => {
                return Ok(Value {
                    reference: Reference::Global,
                    sym: Sym::Temp,
                    temp: None,
                    returned: false,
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
            ..value
        })
    }

    /// The element at `at`, scaled to words, of the array of fields `def` that `base`, an
    /// entity's field, reads: loaded from the array as the index is read, the field it selects.
    pub(super) fn field_array_element(
        &mut self,
        base: Value,
        def: crate::DefId,
        at: &Value,
        span: Span,
    ) -> Checked {
        // FTEF-31.33: at a constant index the element is the array's definition at the
        // element's word, a field as any other.
        if let Some(constant) = at.known() {
            let element = constant.eval_int().and_then(|at| u32::try_from(at).ok());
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
    /// definition is `def`, of an entity, `e.fs.b[i]`, the index `at` (`constant` when known):
    /// the field the index selects from the
    /// array's word, after its bound is checked and the index scaled and added to the word
    /// (`OP_ADD_I`), the field loaded from the field's definition.
    pub(super) fn struct_field_element(
        &mut self,
        base: &Value,
        (field, array, def): (FieldRef, MemberArray, crate::DefId),
        (at, constant): (Value, Option<i32>),
        span: Span,
    ) -> Checked {
        self.bounds(constant, array.length, span);
        let at = self.bound_checked(at, constant, array.length, span)?;
        let at = self.scaled_index(&base.ty, at, span)?;
        let element_of = |element| Value {
            reference: Reference::Field(Box::new(FieldRef {
                element,
                array: None,
                ..field.clone()
            })),
            ..base.clone()
        };
        if let Some(index) = at.known().and_then(Constant::eval_int) {
            let MemberStart::Word(start) = array.start else {
                self.record.omit(Omission::MemberArrayElement);
                return Ok(element_of(field.element));
            };
            let element = u32::try_from(index).ok().map(|i| start.saturating_add(i));
            return Ok(element_of(element));
        }
        // FTEF-31.34: the entity is read once the whole index, the array's word added, is.
        let at = self.member_array_index(&array, &at, &base.ty, span)?;
        self.field_array_load(element_of(field.element), def, &at, span)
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
                    return Ok(Value {
                        reference: Reference::Field(Box::new(FieldRef {
                            selected: Some(loaded),
                            ..field.as_ref().clone()
                        })),
                        ..base
                    });
                }
            }
            ArrayRead::Indexed => {}
            // A field the getter returns is not modelled as far as the read or store of it.
            ArrayRead::Called | ArrayRead::Block => {}
        }
        Ok(base)
    }

    /// FTEF-31.33: the float field at the word `at`, no constant, of the array of vector fields
    /// `def` that `base` reads: loaded from the array by `OP_LOADA_FLD`, the field `component`
    /// is then read or stored at.
    pub(in crate::check) fn field_component(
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
            return Ok(component);
        };
        Ok(Value {
            reference: Reference::Field(Box::new(FieldRef {
                selected: Some(loaded),
                ..field.as_ref().clone()
            })),
            readonly: base.readonly,
            ..component
        })
    }

    /// FTE-13.12: the struct element at the float index `index`, read by the array's getter a
    /// word at a time into a block, each word's index stored to the parameter and each call's
    /// value to its word: statements that read a call's value and make no temporary a store
    /// folds into.
    fn struct_element(&mut self, index: &Value) {
        if index.returned {
            self.emission.live_return = false;
        }
        self.wrote();
        self.emission.last_temp = None;
    }
}
