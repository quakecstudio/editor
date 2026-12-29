// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseDefs, PR_ParseImmediateStatements
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GenerateQCFunction, QCC_PR_FinaliseFunctions

//! A function: its record, its body's code or its builtin's number, and the functions defined in
//! its body.

use qc_diag::Span;
use qc_preproc::CompilerFlags;
use qc_progs::Function;
use qc_sema::order::{Declarator, Init};
use qc_sema::{DefId, Dialect, FunctionType, order};
use qc_types::Etype;
use qs_bytes::latin1_encode;

use super::abort::{Abort, At, Lowered};
use super::body::BareReturn;
use super::parameter::RECORD_PARMS;
use super::{Compiler, operand_index};
use crate::back_end::Layout;
use crate::lower::{Function as LoweredFunction, Part, RetLocal};
use crate::program::{Locals, ValueType, operand};
use crate::{Internal, program};

/// A function defined in another's body, compiled once that one is (FTEF-18.2).
pub(super) struct Nested<'a> {
    written: Written,
    declarator: &'a Declarator,
    name: &'a order::Name,
    def: (DefId, usize),
    body: &'a order::Body,
}

/// What a function's declaration writes besides its declarator: whether it is a `wrap`
/// definition (FTEF-15.11), and whether it is a nested function with no name of its own
/// (FTEF-18.2).
pub(super) struct Written {
    pub(super) wrap: bool,
    pub(super) nested: bool,
}

/// What initialises a function.
#[derive(Clone, Copy)]
pub(super) enum FunctionInit<'t> {
    /// `= { ... }` or `= [frame, next] { ... }`.
    Body(&'t order::Body),
    /// `= #n`.
    Builtin(&'t order::Builtin),
    /// The bodies of a function `accumulate` marks, by its place among
    /// [`Compiler`]'s accumulated functions (FTEF-15.5, GMQ-16.2).
    Accumulated(usize),
}

impl<'a> Compiler<'a> {
    /// A function definition, the function branch of `PR_ParseDefs` and
    /// `PR_ParseImmediateStatements` (QC-13): a body's parameters, state header and
    /// statements, or a builtin number; then the function's record (QC-13.9, QC-21.4,
    /// QC-25.2).
    pub(super) fn function(
        &mut self,
        (written, declarator): (&Written, &'a Declarator),
        name: &'a order::Name,
        (id, place): (DefId, usize),
        init: FunctionInit<'a>,
    ) -> Lowered<()> {
        // FTEF-15.5, GMQ-16.2: the bodies of a function `accumulate` marks are one function,
        // written once every file is compiled.
        if let FunctionInit::Body(body) = init
            && !written.nested
            && self.index.accumulates(id)
        {
            return self.accumulate((declarator, name), (id, place), body);
        }
        let span = name.span;
        let def = self.program.def(place).at(span)?.clone();
        let function_type = def.ty.function().at(span)?.clone();
        self.set_line(span);
        let wrapped = match init {
            FunctionInit::Accumulated(at) => Some(self.accumulated.get(at).at(span)?.record),
            FunctionInit::Body(_) | FunctionInit::Builtin(_) => {
                self.wrap(written, &def, init, span)?
            }
        };
        self.enter_function(id, init, wrapped, span)?;
        self.static_locals(init, &function_type, span)?;
        let locals_start = self.program.next_global().at(span)?;
        self.body.locals_end = locals_start;
        // FTE-21.9: under the block layout the parameters, locals and temporaries of a body form
        // a block laid out after every global, static and immediate of the module
        // (`QCC_UnmarshalLocals`).
        let block = self.options.back_end.layout == Layout::Blocks
            && !matches!(init, FunctionInit::Builtin(_));
        if block {
            self.program.open_block();
        }
        let first_statement = self.code(declarator, init, &function_type, span)?;
        self.leave_function();
        // `PR_ParseDefs` marks the function initialised here, which nothing reads for a
        // function: no literal is a function (QC-20.2), and no function is saved (QC-21.6).
        // FTEF-18.2: a nested function's local is stored when the outer function runs.
        if wrapped.is_none() && !written.nested {
            let number = operand_index(self.program.functions.len()).at(span)?;
            self.program
                .set_words(def.ofs, &[u32::from_ne_bytes(number.to_ne_bytes())])
                .at(span)?;
        }
        let record_name = match init {
            // FTE-23.17: FTEQCC names a builtin's function after its engine name, when it
            // has one, read with the lexer flags it was lexed with (FTEF-12.12).
            FunctionInit::Builtin(order::Builtin {
                engine_name: Some(engine_name),
                ..
            }) => engine_name,
            _ if written.nested => "",
            _ => &def.name,
        };
        let s_name = self
            .program
            .copy_string(&latin1_encode(record_name))
            .at(span)?;
        let (parm_start, locals) = if block {
            let record = wrapped.unwrap_or(self.program.functions.len());
            (0, self.close_locals(record, span)?)
        } else {
            self.locals_from(locals_start, init, span)?
        };
        let (numparms, parm_size) = self.recorded_parameters(&function_type, init, span)?;
        let record = Function {
            first_statement,
            parm_start,
            locals,
            profile: 0,
            s_name,
            s_file: self.s_file,
            numparms,
            parm_size,
        };
        match wrapped {
            Some(number) => {
                *self.program.functions.get_mut(number).at(span)? = record;
            }
            None => self.program.functions.push(record),
        }
        // FTEF-18.2: `QCC_PR_FinaliseFunctions` writes each function's statements in the order
        // of the records, so a nested function's follow its outer function's.
        for nested in std::mem::take(&mut self.body.nested) {
            self.function(
                (&nested.written, nested.declarator),
                nested.name,
                nested.def,
                FunctionInit::Body(nested.body),
            )?;
        }
        Ok(())
    }

    /// Makes `id` the function being compiled, `wrapped` the record it takes over from the
    /// function it wraps.
    fn enter_function(
        &mut self,
        id: DefId,
        init: FunctionInit<'a>,
        wrapped: Option<usize>,
        span: Span,
    ) -> Lowered<()> {
        // FTEF-18.2: the functions this body defines take the records after its own.
        self.body.next_nested = self
            .program
            .functions
            .len()
            .checked_add(usize::from(wrapped.is_none()))
            .at(span)?;
        self.body.scope = Some(id);
        self.body.start = match init {
            FunctionInit::Body(body) => Some(body.span.start),
            FunctionInit::Accumulated(at) => self
                .accumulated
                .get(at)
                .and_then(|function| function.parts.first())
                .map(|part| part.body.span.start),
            FunctionInit::Builtin(_) => None,
        };
        self.body.va_list = None;
        Ok(())
    }

    /// No function is being compiled, its code written.
    fn leave_function(&mut self) {
        self.body.scope = None;
        self.body.prior = None;
        self.body.returns = None;
        self.body.ret_local = None;
    }

    /// FTEF-32.16: under FTEQCC a body's static locals and its initialised constant ones take
    /// storage before its own, outside the locals its record names.
    fn static_locals(
        &mut self,
        init: FunctionInit<'a>,
        function_type: &FunctionType,
        span: Span,
    ) -> Lowered<()> {
        if matches!(init, FunctionInit::Builtin(_)) || !self.options.dialect.has_fteqcc_extensions()
        {
            return Ok(());
        }
        for (file, body) in self.bodies_of(init) {
            self.enter_file(file);
            self.hoist_static_locals(body)?;
        }
        self.enter_file(self.parts_file(init));
        // FTE-18.6: the `__va_list` is a static of the function, `QCC_PR_GetSRef` with the
        // scope and `saved`, so it takes the globals before the parameters, which FTEQCC's
        // deferred locals follow.
        if function_type.variadic {
            let vector = ValueType::simple(Etype::Vector);
            self.body.va_list = Some(
                self.program
                    .generated_array("__va_list", vector, VA_COUNT)
                    .at(span)?,
            );
        }
        Ok(())
    }

    /// Writes the code of the function being compiled, and gives what its record's
    /// `first_statement` holds: its first statement, or a builtin's number, negative.
    fn code(
        &mut self,
        declarator: &'a Declarator,
        init: FunctionInit<'a>,
        function_type: &FunctionType,
        span: Span,
    ) -> Lowered<i32> {
        if let FunctionInit::Builtin(builtin) = init {
            return self.builtin_code(builtin);
        }
        if matches!(init, FunctionInit::Body(_)) {
            self.parameters(declarator, span)?;
            // FTE-21.10: FTEQCC's record counts the parameters among the locals, so a call
            // that enters the function again restores them; id's `qcc` counts only up to
            // the last `local` declaration (QC-21.4).
            if self.options.dialect == Dialect::Fteqcc {
                self.body.locals_end = self.program.next_global().at(span)?;
            }
        }
        let first_statement = operand_index(self.program.statements.len()).at(span)?;
        self.body.returns = Some(ValueType::Of(function_type.ret.clone()));
        self.body.ret_local = None;
        match init {
            FunctionInit::Body(body) => {
                self.write_part(body, span, (Part::Whole, RetLocal::Unused))?;
            }
            FunctionInit::Accumulated(at) => self.write_accumulated(at, span)?,
            FunctionInit::Builtin(_) => {}
        }
        Ok(first_statement)
    }

    /// QC-13.3: `#n` is builtin `n`, `-n` in its record; no parameter or local storage is made.
    fn builtin_code(&self, builtin: &order::Builtin) -> Lowered<i32> {
        let whole = builtin.span;
        let number = match builtin.number {
            Some(number) => number.value.at(number.span)?,
            // GMQ-15.2: GMQCC's number written as an expression, which the model folded.
            None if let Some(folded) = self.index.builtin_number(self.file, whole.start) => {
                i32::try_from(folded).map_err(|_| Abort::new(Internal::TooLarge, whole))?
            }
            // FTE-17.5: FTEQCC binds builtin 0 when it reads a string or a name in place of
            // the number; the parser refuses any other builtin without one.
            None => 0,
        };
        number.checked_neg().ok_or(Internal::TooLarge).at(whole)
    }

    /// FTE-21.9: closes the block of locals of the function whose record is `record`, and
    /// gives its words, temporaries among them, which are the record's locals. The record's
    /// `parm_start` is set when the module's blocks are laid out.
    fn close_locals(&mut self, record: usize, span: Span) -> Lowered<i32> {
        // FTEF-21.34: `allowuninit` where the body ends shares its block with the others'.
        let sharing = if self.options.dialect.has_fteqcc_extensions()
            && CompilerFlags::at(self.flags, span.end).has(qc_preproc::FteFlag::Allowuninit)
        {
            Locals::Shared
        } else {
            Locals::Private
        };
        let len = self.program.close_block(record, sharing).at(span)?;
        i32::try_from(len).map_err(|_| Abort::new(Internal::TooLarge, span))
    }

    /// The first local of the function's record, at `locals_start`, and how many follow, where
    /// they are globals like any others.
    fn locals_from(
        &self,
        locals_start: u32,
        init: FunctionInit<'a>,
        span: Span,
    ) -> Lowered<(i32, i32)> {
        // FTE-23.18: FTEQCC's `QCC_WriteData` writes a builtin's record with no local slots.
        if matches!(init, FunctionInit::Builtin(_)) && self.options.dialect == Dialect::Fteqcc {
            return Ok((0, 0));
        }
        let locals = self
            .body
            .locals_end
            .checked_sub(locals_start)
            .and_then(|locals| i32::try_from(locals).ok())
            .at(span)?;
        Ok((operand(locals_start).at(span)?, locals))
    }

    /// How many parameters the function's record has, and their sizes.
    fn recorded_parameters(
        &self,
        function_type: &FunctionType,
        init: FunctionInit<'a>,
        span: Span,
    ) -> Lowered<(i32, [u8; RECORD_PARMS])> {
        let too_large = |_| Abort::new(Internal::TooLarge, span);
        let written = function_type.params.len();
        // FTE-23.18: FTEQCC's `QCC_WriteData` writes a builtin's record with no parameter
        // slots and its named parameters' count, at most 8, whether or not it is variadic.
        if matches!(init, FunctionInit::Builtin(_)) && self.options.dialect == Dialect::Fteqcc {
            let numparms = i32::try_from(written.min(RECORD_PARMS)).map_err(too_large)?;
            return Ok((numparms, [0; RECORD_PARMS]));
        }
        let (parm_size, taken) = self.parameter_sizes(function_type, span)?;
        // FTE-21.10: FTEQCC's record counts the named parameters of a variadic function
        // (`funcs[i].numparms = p`); id's `qcc` writes -1 (QC-13.3). `p` is the slots the
        // record sizes, more than the parameters where one took several and at most eight.
        let numparms = if self.options.dialect.has_fteqcc_extensions() {
            taken
        } else if function_type.variadic {
            -1
        } else {
            i32::try_from(written).map_err(too_large)?
        };
        Ok((numparms, parm_size))
    }

    /// FTEF-18.2: numbers the nested function `body` the local `id` at `place` is given, and
    /// each nested in it, and keeps it to compile after this one; the word of its number.
    pub(super) fn register_nested(
        &mut self,
        written: Written,
        declarator: &'a Declarator,
        name: &'a order::Name,
        (id, place): (DefId, usize),
        body: &'a order::Body,
    ) -> Lowered<u32> {
        let span = name.span;
        let number = self.body.next_nested;
        self.body.next_nested = number.checked_add(body.records).at(span)?;
        let word = u32::from_ne_bytes(operand_index(number).at(span)?.to_ne_bytes());
        self.body.nested.push(Nested {
            written,
            declarator,
            name,
            def: (id, place),
            body,
        });
        Ok(word)
    }

    /// FTEF-15.11: for a `wrap` definition's body, the function it wraps moves to a new
    /// record at the end, `prior*NAME`, as `QCC_PR_GenerateQCFunction` moves it, and `prior` in
    /// the body is a constant of its number; the wrapper takes the old record's number, which
    /// is returned. `None` for any other definition.
    pub(super) fn wrap(
        &mut self,
        written: &Written,
        def: &program::Def,
        init: FunctionInit<'_>,
        span: Span,
    ) -> Lowered<Option<usize>> {
        let wraps = self.options.dialect.has_fteqcc_extensions()
            && matches!(init, FunctionInit::Body(_))
            && written.wrap;
        let number = usize::try_from(self.program.word(def.ofs))
            .map_err(|_| Abort::new(Internal::TooLarge, span))?;
        if !wraps || number == 0 {
            return Ok(None);
        }
        let mut moved = *self.program.functions.get(number).at(span)?;
        moved.s_name = self
            .program
            .copy_string(&latin1_encode(&format!("prior*{}", def.name)))
            .at(span)?;
        let prior_number = operand_index(self.program.functions.len()).at(span)?;
        self.program.functions.push(moved);
        // FTE-21.9: the moved body's block of locals goes with its record.
        self.program.rekey_block(
            number,
            usize::try_from(prior_number).map_err(|_| Abort::new(Internal::TooLarge, span))?,
        );
        let prior = self
            .program
            .generated("prior", def.ty.clone(), 1)
            .at(span)?;
        self.program
            .initialise_words(prior, &[u32::from_ne_bytes(prior_number.to_ne_bytes())])
            .at(span)?;
        self.body.prior = Some(prior);
        Ok(Some(number))
    }

    /// FTEF-32.16: `QCC_UnmarshalLocals` finalises each `static` local and each initialised
    /// constant one with the globals, before the locals it lays out: so they are made here,
    /// before the body's parameters, and the body's own locals of nested functions are left to
    /// those functions.
    fn hoist_static_locals(&mut self, body: &order::Body) -> Lowered<()> {
        for at in &body.locals {
            let Some(declarator) = body.declarators.get(at) else {
                continue;
            };
            let Some(name) = &declarator.name else {
                continue;
            };
            let init = &declarator.init;
            let id = self.def_of(name)?;
            // Written `static` or made so by `#pragma defaultstatic` (FTEF-21.14).
            let is_static = self.index.is_static(id);
            // A nested function's local is stored at run time (FTEF-18.2), a static one's
            // word holds its record's number, so only the static takes storage now.
            if matches!(init, Some(Init::Body(_))) && !is_static {
                continue;
            }
            if is_static || (init.is_some() && self.index.is_constant(id)) {
                let place = self.program.get_def(self.index, id).at(name.span)?;
                // A `static` local's aggregate is its initial value, as a global's is.
                if let (true, Some(Init::Aggregate(aggregate))) = (is_static, init) {
                    let span = aggregate.span;
                    let def = self.program.def(place).at(span)?;
                    let (ty, count) = (def.ty.clone(), def.count);
                    let words = self.aggregate_words(&ty, count, aggregate)?;
                    self.program.initialise_words(place, &words).at(span)?;
                }
            }
        }
        Ok(())
    }

    /// The function being compiled, as its body's lowering reads it.
    pub(super) fn lowered_function(
        &self,
        (part, ret_local): (Part, RetLocal),
    ) -> Result<LoweredFunction<'a>, Internal> {
        let index = self.index;
        let scope = self.body.scope.ok_or(Internal::Unlowered)?;
        let ty = index
            .def(scope)
            .and_then(|def| index.function_type(&def.ty))
            .ok_or(Internal::Unlowered)?;
        let start = self.body.start.ok_or(Internal::Unlowered)?;
        Ok(LoweredFunction {
            part,
            ret_local,
            ..LoweredFunction::whole(ty, scope, index, start)
        })
    }

    /// The typed body of the function being compiled, as the semantic model checked it.
    pub(super) fn typed_body(&self) -> Option<&'a qc_sema::TypedBody> {
        let index = self.index;
        let function = self.body.scope?;
        match self.body.start {
            Some(start) => index.body_at(function, start),
            None => index.body(function),
        }
    }

    /// FTE-18.10: what a bare `return;` returns: under FTEQCC, in a function that returns a
    /// value, its local `ret*` of the return type, made at the first such `return`; else 0.
    pub(super) fn bare_return(&mut self, span: Span) -> Lowered<u32> {
        if self.bare_return_kind() == BareReturn::Plain {
            return Ok(0);
        }
        let Some(ty) = self.body.returns.clone() else {
            return Ok(0);
        };
        if let Some(place) = self.body.ret_local {
            return Ok(self.program.def(place).at(span)?.ofs);
        }
        let place = self
            .program
            .generated(qc_sema::RET_LOCAL, ty.clone(), ty.type_words(self.index))
            .at(span)?;
        self.body.ret_local = Some(place);
        self.body.locals_end = self.program.next_global().at(span)?;
        Ok(self.program.def(place).at(span)?.ofs)
    }
}

/// The elements of a variadic function's `__va_list` (FTE-18.6: `int maxvacount = 24;`).
const VA_COUNT: u32 = 24;
