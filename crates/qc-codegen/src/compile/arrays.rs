// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_LoadFromArray, QCC_StoreToArray, QCC_PR_ParseRefArrayPointer, QCC_PR_EmitArrayGetFunction, QCC_PR_ArrayRecurseDivideRegular, QCC_PR_EmitArraySetFunction, QCC_PR_ArraySetRecurseDivide

//! FTEQCC's arrays and structs on the vanilla opcodes (FTE-13, FTE-14).
//!
//! An array is its elements' words in consecutive globals and a struct its layout's. A constant
//! index or a member is a fixed offset; the vanilla opcodes cannot address a global by a value,
//! so a subscript by a value calls a function the compiler generates for the array, which
//! FTEQCC names `ArrayGet*NAME` and emits after every file: a ladder of comparisons that
//! returns the word the index names. A store by a value calls `ArraySet*NAME`, whose ladder
//! stores the word.

use qc_diag::Span;
use qc_preproc::{CompilerFlags, FteFlag};
use qc_progs::opcode::Opcode;
use qc_progs::{CallPassing, Function, Op};
use qc_sema::order::{Aggregate, Element, Value as Written};
use qc_sema::{DefId, FileId, FunctionType, Location, SimpleType, StructShape, Type, VarargCount};
use qc_types::Etype;
use qs_bytes::latin1_encode;

use super::{Abort, At, CScalar, Compiler, Lowered, Value, ValueKind, operand_index};
use crate::Internal;
use crate::ops::{self, Operator};
use crate::program::{Literal, OFS_PARM0, OFS_RETURN, ValueType, operand};

/// The words of a parameter's slot.
const PARM_WORDS: u32 = 3;

/// The slots past which a setter stores through a pointer under `fastarrays` (FTEF-21.35):
/// `numslots > 6`.
const FAST_SLOTS: u32 = 6;

/// The words of a vector, by which a vector array's index is scaled.
const VECTOR_WORDS: u32 = 3;

/// An array definition as a subscript reads it.
#[derive(Clone, Debug)]
pub(super) struct Array {
    /// Its place in the definition list.
    place: usize,
    /// Its first global.
    ofs: u32,
    /// Its elements' type.
    pub(super) elem: ValueType,
    /// Its elements, `arraysize`.
    count: u32,
    /// The words of one element.
    words: u32,
    /// Where it is declared.
    location: Location,
}

/// What a generated array function does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    /// `ArrayGet*NAME`, which returns the word an index names (FTE-13.8).
    Get,
    /// `ArraySet*NAME`, which stores a value to the word an index names (FTE-13.11).
    Set,
}

/// An array's getter or setter, made where a subscript by a value first needs it and emitted
/// after every file in the order they were made, as FTEQCC emits each `ArrayGet*` and
/// `ArraySet*` definition in its list's order (FTE-13.8, FTE-13.11).
#[derive(Debug)]
pub(super) struct ArrayFunction {
    /// The function's definition.
    place: usize,
    /// Whether it reads or stores.
    access: Access,
    /// The array it reads or stores; the function's statements come from where the array is
    /// declared.
    array: Array,
    /// Whether a later subscript finds it by its name: a local array's function made inside a
    /// `for` is forgotten at the statement's end (FTEF-19.78).
    visible: bool,
}

/// The components of a vector field, each a float field of its own.
const VECTOR_COMPONENTS: u32 = 3;

impl Compiler<'_> {
    /// The offset of the float immediate `n`.
    fn float_immediate(&mut self, n: u32, span: Span) -> Lowered<u32> {
        let place = self
            .program
            .immediate(&Literal::Float(f32_of(n).at(span)?))
            .at(span)?;
        Ok(self.program.def(place).at(span)?.ofs)
    }

    /// The getter or setter of the array definition `id`, as `access` says, which a body the
    /// semantic model wrote calls (`ir::Name::ArrayGet`, `ir::Name::ArraySet`).
    pub(super) fn array_accessor(
        &mut self,
        id: DefId,
        access: Access,
        span: Span,
    ) -> Lowered<usize> {
        let place = self.program.get_def(self.index, id).at(span)?;
        let def = self.program.def(place).at(span)?;
        let vector_field = ValueType::Of(Type::Field(Type::Simple(SimpleType::Vector).into()));
        // FTEF-31.26: a vector field is the array of its three components' fields.
        let (elem, count) = match def.count {
            None if def.ty == vector_field => (
                ValueType::Of(Type::Field(Type::Simple(SimpleType::Float).into())),
                VECTOR_COMPONENTS,
            ),
            count => (def.ty.clone(), count.at(span)?),
        };
        let array = Array {
            place,
            ofs: def.ofs,
            words: elem.type_words(self.index),
            elem,
            count,
            location: self.index.def(id).at(span)?.location,
        };
        self.array_function(&array, access, span)
    }

    /// FTEF-32.36: the getter of the variadic function's `__va_list`, `ArrayGet*__va_list`, an
    /// array of vectors, made the first time its `va_arg` needs it.
    pub(super) fn va_list_getter(&mut self, span: Span) -> Lowered<usize> {
        let place = self.va_list.at(span)?;
        let def = self.program.def(place).at(span)?;
        let scope = self.scope.at(span)?;
        let elem = ValueType::simple(Etype::Vector);
        let array = Array {
            place,
            ofs: def.ofs,
            words: elem.type_words(self.index),
            elem,
            count: def.count.at(span)?,
            location: self.index.def(scope).at(span)?.location,
        };
        self.array_function(&array, Access::Get, span)
    }

    /// The getter of `array`, `ArrayGet*NAME` of type `T(float)`, or its setter,
    /// `ArraySet*NAME` of type `void(float, T)`, made the first time a subscript by a value
    /// needs it (FTE-13.8, FTE-13.11).
    fn array_function(&mut self, array: &Array, access: Access, span: Span) -> Lowered<usize> {
        if let Some(made) = self
            .array_functions
            .iter()
            .find(|f| f.visible && f.array.place == array.place && f.access == access)
        {
            return Ok(made.place);
        }
        let def = self.program.def(array.place).at(span)?;
        let ValueType::Of(elem) = &array.elem else {
            return Err(Abort::Internal(Internal::Unsupported, span));
        };
        let float = Type::Simple(SimpleType::Float);
        let (name, ret, params) = match access {
            Access::Get => (format!("ArrayGet*{}", def.name), elem.clone(), vec![float]),
            Access::Set => (
                format!("ArraySet*{}", def.name),
                Type::Simple(SimpleType::Void),
                vec![float, elem.clone()],
            ),
        };
        let ty = ValueType::Of(Type::Function(
            FunctionType {
                ret,
                params,
                variadic: false,
                labels: Default::default(),
                varargs: qc_sema::VarargFloats::Floats,
                count: VarargCount::Uncounted,
            }
            .into(),
        ));
        let place = self.program.generated(&name, ty, 1).at(span)?;
        self.array_functions.push(ArrayFunction {
            place,
            access,
            array: array.clone(),
            visible: true,
        });
        Ok(place)
    }

    /// FTEF-19.78: the array functions made since the first `mark` of them for an array declared
    /// in a function, which are locals that a `for` statement takes out of `localstable` at its
    /// end (FTEF-19.19), so the next subscript makes another.
    pub(super) fn forget_local_array_functions(&mut self, mark: usize) {
        for made in self.array_functions.iter_mut().skip(mark) {
            let local = self
                .program
                .def(made.array.place)
                .is_some_and(|def| def.scope.is_some());
            if local {
                made.visible = false;
            }
        }
    }

    /// `QCC_PR_EmitArrayGetFunction` and `QCC_PR_EmitArraySetFunction` for each array function
    /// made, in the order they were made, after every file (FTE-13.8, FTE-13.11).
    pub(crate) fn emit_array_functions(&mut self) -> Result<(), (Internal, FileId, Span)> {
        for mut made in std::mem::take(&mut self.array_functions) {
            // FTE-21.9: a local array's offset is real only once its block is laid out.
            if let Some(def) = self.program.def(made.array.place) {
                made.array.ofs = def.ofs;
            }
            let file = made.array.location.file;
            let emitted = match made.access {
                Access::Get => self.emit_getter(&made),
                Access::Set => self.emit_setter(&made),
            };
            if let Err(Abort::Internal(internal, at)) = emitted {
                return Err((internal, file, at));
            }
        }
        Ok(())
    }

    /// One getter's function: its parameter `__indexg`; `IF` of `index < 0` to the bounds
    /// error; the ladder that returns the word the index names; then the bounds error,
    /// `error(sprintf(...))`, or `error("bounds check failed\n")` without a `sprintf`; then
    /// the last word returned, and `DONE`.
    fn emit_getter(&mut self, getter: &ArrayFunction) -> Lowered<()> {
        let Location { file, span } = getter.array.location;
        self.file = file;
        self.program.origin = Some((file, span.start));
        let array = &getter.array;
        let vector = array.elem.etype() == Etype::Vector;
        let (slots, stride) = if vector {
            (array.count.max(1), 3)
        } else {
            (array.count.max(1).checked_mul(array.words).at(span)?, 1)
        };
        let parm_start = self.program.next_global().at(span)?;
        let index_place = self
            .program
            .generated("__indexg", ValueType::simple(Etype::Float), 1)
            .at(span)?;
        let index = self.program.def(index_place).at(span)?.ofs;
        let first_statement = operand_index(self.program.statements.len()).at(span)?;
        // FTEF-21.35: `if (flag_boundchecks)`, as the flags stand once every file is read.
        let checks = self.end_flags().has(FteFlag::Boundchecks);
        let bounds = if checks {
            let zero = self.float_immediate(0, span)?;
            let below = self
                .program
                .emit_result(Opcode::Lt, index, zero, Etype::Float)
                .at(span)?;
            Some(self.program.emit(Opcode::If, operand(below).at(span)?, 0))
        } else {
            None
        };
        self.ladder(array.ofs, index, (0, slots), stride, span)?;
        if let Some(bounds) = bounds {
            self.patch_b(bounds, span)?;
            self.bounds_error(index, slots, span)?;
        }
        let last = slots
            .checked_sub(1)
            .and_then(|s| s.checked_mul(stride))
            .and_then(|s| s.checked_add(array.ofs))
            .at(span)?;
        self.program
            .emit(Opcode::Return, operand(last).at(span)?, 0);
        self.program.emit(Opcode::Done, 0, 0);
        let number = operand_index(self.program.functions.len()).at(span)?;
        let ofs = self.program.def(getter.place).at(span)?.ofs;
        self.program
            .set_words(ofs, &[u32::from_ne_bytes(number.to_ne_bytes())])
            .at(span)?;
        let name = self.program.def(getter.place).at(span)?.name.clone();
        let s_name = self.program.copy_string(&latin1_encode(&name)).at(span)?;
        let s_file = self.s_files.get(&file).copied().at(span)?;
        self.program.functions.push(Function {
            first_statement,
            parm_start: operand(parm_start).at(span)?,
            locals: 1,
            profile: 0,
            s_name,
            s_file,
            numparms: 1,
            parm_size: [1, 0, 0, 0, 0, 0, 0, 0],
        });
        Ok(())
    }

    /// One setter's function (FTE-13.11): its parameters `indexs___` and `value___`; `IF` of
    /// `index < 0` and `IF` of `index >= slots` to the bounds error; the ladder that stores the
    /// value to the word the index names and returns; then the bounds error,
    /// `error("bounds check failed\n")`, and `DONE`.
    fn emit_setter(&mut self, setter: &ArrayFunction) -> Lowered<()> {
        let Location { file, span } = setter.array.location;
        self.file = file;
        self.program.origin = Some((file, span.start));
        let array = &setter.array;
        let vector = array.elem.etype() == Etype::Vector;
        let (slots, stride) = if vector {
            (array.count, 3)
        } else {
            (array.count.checked_mul(array.words).at(span)?, 1)
        };
        let value_words = array.elem.type_words(self.index);
        let flags = self.end_flags();
        let checks = flags.has(FteFlag::Boundchecks);
        // FTEF-21.35: `if (flag_fasttrackarrays && numslots > 6) fasttrackpossible =
        // QCC_PR_GetSRef(type_float, "__ext__fasttrackarrays", NULL, true, 0, false);`, made
        // before the function's parameters.
        let fast = if flags.has(FteFlag::Fasttrackarrays) && slots > FAST_SLOTS {
            Some(self.fast_track_global(span)?)
        } else {
            None
        };
        let parm_start = self.program.next_global().at(span)?;
        let index_place = self
            .program
            .generated("indexs___", ValueType::simple(Etype::Float), 1)
            .at(span)?;
        let index = self.program.def(index_place).at(span)?.ofs;
        let value_place = self
            .program
            .generated("value___", array.elem.clone(), value_words)
            .at(span)?;
        let value = self.program.def(value_place).at(span)?.ofs;
        let first_statement = operand_index(self.program.statements.len()).at(span)?;
        if let Some(fast) = fast {
            self.fast_track_store(array, (index, value), (slots, fast), span)?;
        }
        let mut bounds = Vec::new();
        if checks {
            let zero = self.float_immediate(0, span)?;
            let below = self
                .program
                .emit_result(Opcode::Lt, index, zero, Etype::Float)
                .at(span)?;
            bounds.push(self.program.emit(Opcode::If, operand(below).at(span)?, 0));
            let count = self.float_immediate(slots, span)?;
            let above = self
                .program
                .emit_result(Opcode::Ge, index, count, Etype::Float)
                .at(span)?;
            bounds.push(self.program.emit(Opcode::If, operand(above).at(span)?, 0));
        }
        self.set_ladder((array.ofs, index, value), (0, slots), stride, span)?;
        for &bound in &bounds {
            self.patch_b(bound, span)?;
        }
        if checks {
            let message = self.string_immediate(b"bounds check failed\n".to_vec(), span)?;
            self.call_error(message, span)?;
        }
        self.program.emit(Opcode::Done, 0, 0);
        let number = operand_index(self.program.functions.len()).at(span)?;
        let ofs = self.program.def(setter.place).at(span)?.ofs;
        self.program
            .set_words(ofs, &[u32::from_ne_bytes(number.to_ne_bytes())])
            .at(span)?;
        let name = self.program.def(setter.place).at(span)?.name.clone();
        let s_name = self.program.copy_string(&latin1_encode(&name)).at(span)?;
        let s_file = self.s_files.get(&file).copied().at(span)?;
        let value_size =
            u8::try_from(value_words).map_err(|_| Abort::Internal(Internal::TooLarge, span))?;
        self.program.functions.push(Function {
            first_statement,
            parm_start: operand(parm_start).at(span)?,
            locals: operand(1_u32.checked_add(value_words).at(span)?).at(span)?,
            profile: 0,
            s_name,
            s_file,
            numparms: 2,
            parm_size: [1, value_size, 0, 0, 0, 0, 0, 0],
        });
        Ok(())
    }

    /// The flags in force once every file is read, which the array functions FTEQCC emits
    /// after them read.
    pub(crate) fn end_flags(&self) -> CompilerFlags {
        CompilerFlags::at(self.flags, usize::MAX)
    }

    /// The global `__ext__fasttrackarrays`, the program's own or the one the first setter that
    /// needs it made (FTEF-21.35).
    fn fast_track_global(&mut self, span: Span) -> Lowered<u32> {
        const NAME: &str = "__ext__fasttrackarrays";
        if let Some(ofs) = self.defined(NAME) {
            return Ok(ofs);
        }
        if let Some(def) = self
            .program
            .defs()
            .iter()
            .find(|def| def.name == NAME && def.scope.is_none() && def.id.is_none())
        {
            return Ok(def.ofs);
        }
        let place = self
            .program
            .generated(NAME, ValueType::simple(Etype::Float), 1)
            .at(span)?;
        Ok(self.program.def(place).at(span)?.ofs)
    }

    /// FTEF-21.35: a setter's store through a pointer where the engine sets
    /// `__ext__fasttrackarrays`: `IFNOT_I` of it past the rest; `CONV_FTOI` of the index;
    /// `BOUNDCHECK` of it against the slots under `boundchecks`; for a vector array `MUL_I` of
    /// it by 3; `GLOBALADDRESS` of the array's first word plus it; `STOREP_V` or `STOREP_F` of
    /// the value there; `RETURN` of the value.
    fn fast_track_store(
        &mut self,
        array: &Array,
        (index, value): (u32, u32),
        (slots, fast): (u32, u32),
        span: Span,
    ) -> Lowered<()> {
        let number = |op: Op| u32::try_from(op.number()).ok();
        let vector = array.elem.etype() == Etype::Vector;
        let index = operand(index).at(span)?;
        let value = operand(value).at(span)?;
        let skip = self.program.statements.len();
        self.program.emit_number(
            number(Op::IfnotI).at(span)?,
            [operand(fast).at(span)?, 0, 0],
        );
        self.program
            .emit_number(number(Op::ConvFtoi).at(span)?, [index, 0, index]);
        if self.end_flags().has(FteFlag::Boundchecks) {
            let bound = operand(slots).at(span)?;
            self.program
                .emit_number(number(Op::Boundcheck).at(span)?, [index, bound, 0]);
        }
        if vector {
            let integer = ValueType::Of(Type::Named(CScalar::Integer.name().into()));
            let place = self.program.int_immediate(VECTOR_WORDS, integer).at(span)?;
            let three = operand(self.program.def(place).at(span)?.ofs).at(span)?;
            self.program
                .emit_number(number(Op::MulI).at(span)?, [index, three, index]);
        }
        self.program.emit_number(
            number(Op::Globaladdress).at(span)?,
            [operand(array.ofs).at(span)?, index, index],
        );
        let store = if vector { Op::StorepV } else { Op::StorepF };
        self.program
            .emit_number(number(store).at(span)?, [value, index, 0]);
        self.program
            .emit_number(number(Op::Return).at(span)?, [value, 0, 0]);
        self.patch_b(skip, span)
    }

    /// `QCC_PR_ArraySetRecurseDivide` over the slots `min..max`: one slot is `index < min+1`,
    /// `IFNOT` past the store, `STORE_V` of a vector array's value or `STORE_F` of the value's
    /// first word to the slot's word, and `RETURN`; more are halved at `mid`, with a test of
    /// `index < mid+1` that skips the lower half when more than four slots remain.
    fn set_ladder(
        &mut self,
        (array, index, value): (u32, u32, u32),
        (min, max): (u32, u32),
        stride: u32,
        span: Span,
    ) -> Lowered<()> {
        let width = max.checked_sub(min).at(span)?;
        if width <= 1 {
            let bound = self.float_immediate(min.checked_add(1).at(span)?, span)?;
            let below = self
                .program
                .emit_result(Opcode::Lt, index, bound, Etype::Float)
                .at(span)?;
            self.program
                .emit(Opcode::IfNot, operand(below).at(span)?, 3);
            let word = min
                .checked_mul(stride)
                .and_then(|w| w.checked_add(array))
                .at(span)?;
            let store = if stride == 3 {
                Opcode::StoreV
            } else {
                Opcode::StoreF
            };
            self.program
                .emit(store, operand(value).at(span)?, operand(word).at(span)?);
            self.program.emit(Opcode::Return, 0, 0);
            return Ok(());
        }
        let mid = min.checked_add(width.checked_div(2).at(span)?).at(span)?;
        let skip = if width > 4 {
            let bound = self.float_immediate(mid.checked_add(1).at(span)?, span)?;
            let below = self
                .program
                .emit_result(Opcode::Lt, index, bound, Etype::Float)
                .at(span)?;
            Some(
                self.program
                    .emit(Opcode::IfNot, operand(below).at(span)?, 0),
            )
        } else {
            None
        };
        self.set_ladder((array, index, value), (min, mid), stride, span)?;
        if let Some(skip) = skip {
            self.patch_b(skip, span)?;
        }
        self.set_ladder((array, index, value), (mid, max), stride, span)
    }

    /// `QCC_PR_ArrayRecurseDivideRegular` over the slots `min..max`: one slot is `index <
    /// min+1` and `IFNOT` past the `RETURN` of its word; more are halved at `mid`, with a test
    /// of `index < mid+1` that skips the lower half when more than four slots remain.
    fn ladder(
        &mut self,
        array: u32,
        index: u32,
        (min, max): (u32, u32),
        stride: u32,
        span: Span,
    ) -> Lowered<()> {
        let width = max.checked_sub(min).at(span)?;
        if width <= 1 {
            let bound = self.float_immediate(min.checked_add(1).at(span)?, span)?;
            let below = self
                .program
                .emit_result(Opcode::Lt, index, bound, Etype::Float)
                .at(span)?;
            self.program
                .emit(Opcode::IfNot, operand(below).at(span)?, 2);
            let word = min
                .checked_mul(stride)
                .and_then(|w| w.checked_add(array))
                .at(span)?;
            self.program
                .emit(Opcode::Return, operand(word).at(span)?, 0);
            return Ok(());
        }
        let mid = min.checked_add(width.checked_div(2).at(span)?).at(span)?;
        let skip = if width > 4 {
            let bound = self.float_immediate(mid.checked_add(1).at(span)?, span)?;
            let below = self
                .program
                .emit_result(Opcode::Lt, index, bound, Etype::Float)
                .at(span)?;
            Some(
                self.program
                    .emit(Opcode::IfNot, operand(below).at(span)?, 0),
            )
        } else {
            None
        };
        self.ladder(array, index, (min, mid), stride, span)?;
        if let Some(skip) = skip {
            self.patch_b(skip, span)?;
        }
        self.ladder(array, index, (mid, max), stride, span)
    }

    /// The bounds error of a getter: `error` called with `sprintf("bounds check failed (0 <=
    /// %g < %g is false)\n", index, slots)` when the program defines `sprintf`, else with
    /// `"bounds check failed\n"`.
    fn bounds_error(&mut self, index: u32, slots: u32, span: Span) -> Lowered<()> {
        let message = match self.defined("sprintf") {
            Some(sprintf) => {
                let format = b"bounds check failed (0 <= %g < %g is false)\n".to_vec();
                let format = self.string_immediate(format, span)?;
                let count = self.float_immediate(slots, span)?;
                self.call(sprintf, &[format, index, count], span)?;
                OFS_RETURN
            }
            None => self.string_immediate(b"bounds check failed\n".to_vec(), span)?,
        };
        self.call_error(message, span)
    }

    /// `error(message)`, and with no `error` defined the call of the function numbered by an
    /// integer constant of every bit set (`errfnc = QCC_MakeIntConst(~0); errfnc.cast =
    /// type_function;`).
    fn call_error(&mut self, message: u32, span: Span) -> Lowered<()> {
        let error = match self.defined("error") {
            Some(error) => error,
            None => {
                let integer = ValueType::Of(Type::Named(CScalar::Integer.name().into()));
                let place = self.program.int_immediate(u32::MAX, integer).at(span)?;
                self.program.def(place).at(span)?.ofs
            }
        };
        self.call(error, &[message], span)
    }

    /// `QCC_PR_GenerateFunctionCallSref` as the functions FTEQCC writes itself call: every
    /// argument, a word each, stored to its parameter's slot with `OP_STORE_F` whatever its
    /// type, then `OP_CALL1` to `OP_CALL8`; on a target with `OP_CALL1H` the first two are the
    /// call's own operands and only the rest are stored (FTEF-32.19).
    fn call(&mut self, function: u32, arguments: &[u32], span: Span) -> Lowered<()> {
        let by_operands = self.calls.operands();
        for (slot, &argument) in arguments.iter().enumerate().skip(by_operands) {
            let to = u32::try_from(slot)
                .ok()
                .and_then(|slot| slot.checked_mul(PARM_WORDS))
                .and_then(|slot| slot.checked_add(OFS_PARM0))
                .at(span)?;
            self.store_word(argument, to, Etype::Float, span)?;
        }
        let calls = match self.calls {
            CallPassing::Slots => Op::CALLS,
            CallPassing::Operands => Op::CALLS_BY_OPERANDS,
        };
        let call = calls.get(arguments.len()).at(span)?;
        let number = u32::try_from(call.number()).ok().at(span)?;
        let mut operands = [operand(function).at(span)?, 0, 0];
        for (to, &argument) in operands.iter_mut().skip(1).zip(arguments).take(by_operands) {
            *to = operand(argument).at(span)?;
        }
        self.program.emit_number(number, operands);
        Ok(())
    }

    /// The global offset of the global `name` the program has made, as
    /// `QCC_PR_GetSRef(NULL, name, NULL, false, ...)` finds it.
    fn defined(&self, name: &str) -> Option<u32> {
        let id = self.names.global(name)?;
        let place = self.program.place(id)?;
        Some(self.program.def(place)?.ofs)
    }

    /// The offset of the string immediate `text`.
    pub(super) fn string_immediate(&mut self, text: Vec<u8>, span: Span) -> Lowered<u32> {
        let place = self.program.immediate(&Literal::String(text)).at(span)?;
        Ok(self.program.def(place).at(span)?.ofs)
    }

    /// `STORE_*` of the value of basic type `etype` at `from` to `to`.
    pub(super) fn store_word(
        &mut self,
        from: u32,
        to: u32,
        etype: Etype,
        span: Span,
    ) -> Lowered<()> {
        // FTE-18.12: a temporary the statement before made is written to `to` by that
        // statement instead (`opt_assignments`).
        if self.fold_word_into(from, to) {
            return Ok(());
        }

        let row = ops::select(Operator::Assign, etype, etype, None).at(span)?;
        self.program
            .emit(row.opcode, operand(from).at(span)?, operand(to).at(span)?);
        Ok(())
    }

    /// FTE-18.12 for a word `from`: when it is a temporary the statement before wrote, that
    /// statement writes `to` instead; true when it did.
    fn fold_word_into(&mut self, from: u32, to: u32) -> bool {
        if !self.dialect.has_fteqcc_extensions() {
            return false;
        }
        // A definition's word, an immediate's among them, is never a temporary.
        let a_definitions = self.program.defs().iter().any(|def| {
            let words = def
                .ty
                .type_words(self.index)
                .saturating_mul(def.count.unwrap_or(1));
            from >= def.ofs && from < def.ofs.saturating_add(words)
        });
        if a_definitions {
            return false;
        }
        let temp = Value {
            ofs: from,
            kind: ValueKind::Temp(ValueType::simple(Etype::Float)),
        };
        self.fold_into(&temp, to)
    }

    /// FTE-13.10, FTE-14.7: the words of an aggregate initialiser of a value of `ty`, `count`
    /// elements of it for an array: each element at its index times the element's words, each
    /// member of a struct at its word, each value a literal.
    pub(super) fn aggregate_words(
        &mut self,
        ty: &ValueType,
        count: Option<u32>,
        aggregate: &Aggregate,
    ) -> Lowered<Vec<u32>> {
        let span = aggregate.span;
        let size = ty.type_words(self.index);
        let total = size.checked_mul(count.unwrap_or(1)).at(span)?;
        let mut words =
            vec![0; usize::try_from(total).map_err(|_| Abort::Internal(Internal::TooLarge, span))?];
        match count {
            Some(count) => {
                let items = &aggregate.elements;
                if u32::try_from(items.len()).ok().is_none_or(|n| n > count) {
                    return Err(Abort::Internal(Internal::Unsupported, span));
                }
                for (k, item) in (0_u32..).zip(items) {
                    let at = k.checked_mul(size).at(span)?;
                    self.item_words(ty, item, &mut words, at)?;
                }
            }
            None => self.braces_words(ty, aggregate, &mut words, 0)?,
        }
        Ok(words)
    }

    /// Writes the value `item` gives a `ty` into `words` from word `at`.
    fn item_words(
        &mut self,
        ty: &ValueType,
        item: &Element,
        words: &mut [u32],
        at: u32,
    ) -> Lowered<()> {
        let value = match item {
            Element::Braces(aggregate) => return self.braces_words(ty, aggregate, words, at),
            Element::Value(value) => value,
            Element::Other(span) => return Err(Abort::Internal(Internal::Unlowered, *span)),
        };
        let span = value.span;
        // A struct's value is braces.
        if let ValueType::Of(t) = ty
            && self.index.struct_shape(t).is_some()
        {
            return Err(Abort::Internal(Internal::Unlowered, span));
        }
        let named = self.program.named_functions();
        let value = self.value_words(ty, value)?;
        self.program.named_functions_at(named, at);
        let start = usize::try_from(at).map_err(|_| Abort::Internal(Internal::TooLarge, span))?;
        let end = start.checked_add(value.len()).at(span)?;
        words.get_mut(start..end).at(span)?.copy_from_slice(&value);
        Ok(())
    }

    /// Writes the value the braces `aggregate` give a `ty`, a struct, into `words` from word
    /// `at`.
    fn braces_words(
        &mut self,
        ty: &ValueType,
        aggregate: &Aggregate,
        words: &mut [u32],
        at: u32,
    ) -> Lowered<()> {
        let span = aggregate.span;
        let ValueType::Of(t) = ty else {
            return Err(Abort::Internal(Internal::Unlowered, span));
        };
        // FTEF-5.2: an array type's braces are its one member's elements, each at its index
        // times the element's words.
        if let Some(member) = self
            .index
            .struct_shape(t)
            .and_then(StructShape::array_member)
            .cloned()
        {
            let count = member.count();
            let element = ValueType::Of(member.ty);
            let size = element.type_words(self.index);
            let items = &aggregate.elements;
            if u32::try_from(items.len()).ok().is_none_or(|n| n > count) {
                return Err(Abort::Internal(Internal::Unsupported, span));
            }
            for (k, value) in (0_u32..).zip(items) {
                let to = k
                    .checked_mul(size)
                    .and_then(|w| w.checked_add(at))
                    .at(span)?;
                self.item_words(&element, value, words, to)?;
            }
            return Ok(());
        }
        let shape = self.index.struct_shape(t).cloned().at(span)?;
        // FTEF-19.83: designated braces give each member they name its value, where it is in
        // the struct; a member they do not name holds 0.
        let names = &aggregate.designated;
        if !names.is_empty() {
            for (name, value) in names.iter().zip(&aggregate.elements) {
                let member = shape.members.iter().find(|m| m.name == *name).at(span)?;
                if member.elements.is_some() {
                    return Err(Abort::Internal(Internal::Unsupported, span));
                }
                let to = at.checked_add(member.word).at(span)?;
                self.item_words(&ValueType::Of(member.ty.clone()), value, words, to)?;
            }
            return Ok(());
        }
        if aggregate.elements.len() > shape.members.len() {
            return Err(Abort::Internal(Internal::Unsupported, span));
        }
        for (member, value) in shape.members.iter().zip(&aggregate.elements) {
            if member.elements.is_some() {
                return Err(Abort::Internal(Internal::Unsupported, span));
            }
            let to = at.checked_add(member.word).at(span)?;
            self.item_words(&ValueType::Of(member.ty.clone()), value, words, to)?;
        }
        Ok(())
    }

    /// The words a value `expr` given to a definition of type `ty` at compile time holds: a
    /// literal's, a null's (zeros), or a constant's (FTE-13.10).
    pub(super) fn value_words(&mut self, ty: &ValueType, expr: &Written) -> Lowered<Vec<u32>> {
        let span = expr.span;
        // FTEF-34.9: what the semantic model folded the item to, converted to its type, is the
        // value, whatever it is written as.
        if let Some(folded) = self.index.item_value(self.file, span.start) {
            return Ok(folded.words().to_vec());
        }
        // FTE-15.8: a number in a C scalar's place is the words it converts to.
        if let ValueType::Of(scalar) = ty
            && let Some(words) = self.scalar_literal_of(scalar, expr)
        {
            return Ok(words);
        }
        Ok(match self.literal_of(expr) {
            Some(literal) if literal.ty().etype() == ty.etype() => {
                self.program.literal_words(&literal).at(span)?
            }
            // FTEF-19.31: a null, a constant whose word is 0 such as `__NULL__`, casts to any
            // type, its words all 0.
            Some(Literal::Float(zero)) if zero.to_bits() == 0 => {
                vec![
                    0;
                    usize::try_from(ty.type_words(self.index))
                        .map_err(|_| Abort::Internal(Internal::TooLarge, span))?
                ]
            }
            Some(_) => return Err(Abort::Internal(Internal::Unsupported, span)),
            None => self.constant_words(ty, expr)?,
        })
    }

    /// FTE-13.10: the words of an initialiser's value that is no literal but a constant of type
    /// `ty`, a constant's name or an expression that folds with no statement, as
    /// `QCC_PR_GenerateInitializerType` copies `QCC_SRef_EvalConst`.
    pub(super) fn constant_words(&mut self, ty: &ValueType, expr: &Written) -> Lowered<Vec<u32>> {
        let span = expr.span;
        let place = self.constant_place(self.file, expr, span)?;
        let value = self.def_value(place, span)?;
        // FTEF-32.23: a function named before its body is 0 for now, its number filled in
        // once it has one.
        if ty.etype() == Etype::Function
            && self.type_of(&value).etype() == Etype::Function
            && self.program.def(place).is_some_and(|def| !def.initialized)
        {
            self.program.name_function(place);
            return Ok(vec![0]);
        }
        if !self.constant(place) || self.type_of(&value).etype() != ty.etype() {
            return Err(Abort::Internal(Internal::Unsupported, span));
        }
        let ofs = self.program.def(place).at(span)?.ofs;
        Ok((0..ty.type_words(self.index))
            .map(|i| self.program.word(ofs.saturating_add(i)))
            .collect())
    }
}

/// `n` as the float an immediate holds, when it is exact.
fn f32_of(n: u32) -> Option<f32> {
    let small = u16::try_from(n).ok()?;
    Some(f32::from(small))
}
