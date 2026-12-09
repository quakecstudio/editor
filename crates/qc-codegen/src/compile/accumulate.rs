// SPDX-License-Identifier: GPL-3.0-or-later

//! The functions `accumulate` marks (FTEF-15.5, GMQ-16.2): every body of one is a part of one
//! function, run one after another in the order they are compiled. FTEQCC keeps the record its
//! first body made and resumes the function at each later body (`QCC_PR_ResumeFunction`), the
//! later bodies naming the first's parameters (`mergeargs`); GMQCC adds each body's block to the
//! one function (`func->m_blocks.emplace_back(block)`). Here the record is made at the first
//! body, and the bodies are written together once every file is compiled.

use qc_diag::Span;
use qc_progs::Function;
use qc_sema::order::{self, Declarator};
use qc_sema::{DefId, FileId};

use super::{
    Abort, At, Compiler, FunctionInit, Internal, Lowered, Recovery, Written, operand_index,
};
use crate::lower::{Body, Part, RetLocal};

/// A function `accumulate` marks: its record, made at its first body, and its bodies.
pub(super) struct Accumulated<'a> {
    /// Its definition.
    def: DefId,
    /// Its definition's place in the list.
    place: usize,
    /// The number of its record.
    pub(super) record: usize,
    /// Its bodies, in the order they are compiled.
    pub(super) parts: Vec<AccumulatedPart<'a>>,
}

/// One body of a function `accumulate` marks, with the file it is in.
#[derive(Clone, Copy)]
pub(super) struct AccumulatedPart<'a> {
    file: FileId,
    declarator: &'a Declarator,
    name: &'a order::Name,
    pub(super) body: &'a order::Body,
}

impl<'a> Compiler<'a> {
    /// Keeps the body `body` of the function `id` that `accumulate` marks; at its first body
    /// the function's record is made and its global holds the record's number, as
    /// `QCC_PR_GenerateQCFunction` makes it there.
    pub(super) fn accumulate(
        &mut self,
        (declarator, name): (&'a Declarator, &'a order::Name),
        (id, place): (DefId, usize),
        body: &'a order::Body,
    ) -> Lowered<()> {
        let part = AccumulatedPart {
            file: self.file,
            declarator,
            name,
            body,
        };
        if let Some(function) = self.accumulated.iter_mut().find(|f| f.def == id) {
            function.parts.push(part);
            return Ok(());
        }
        let span = name.span;
        let record = self.program.functions.len();
        let number = operand_index(record).at(span)?;
        self.program.functions.push(Function::default());
        let ofs = self.program.def(place).at(span)?.ofs;
        self.program
            .set_words(ofs, &[u32::from_ne_bytes(number.to_ne_bytes())])
            .at(span)?;
        self.accumulated.push(Accumulated {
            def: id,
            place,
            record,
            parts: vec![part],
        });
        Ok(())
    }

    /// Writes each function `accumulate` marks, its bodies one after another, into the record
    /// its first body made.
    pub(crate) fn accumulated_functions(&mut self) -> Result<(), (Internal, FileId, Span)> {
        for at in 0..self.accumulated.len() {
            let Some(function) = self.accumulated.get(at) else {
                continue;
            };
            let (def, place) = (function.def, function.place);
            let Some(first) = function.parts.first().copied() else {
                continue;
            };
            self.enter_file(first.file);
            self.scope = None;
            let written = Written {
                wrap: false,
                nested: false,
            };
            let result = self.function(
                (&written, first.declarator),
                first.name,
                (def, place),
                FunctionInit::Accumulated(at),
            );
            if let Err(Abort::Internal(internal, span)) = result {
                return Err((internal, self.file, span));
            }
        }
        Ok(())
    }

    /// The statements of each body of the accumulated function `at`, in order: the first
    /// declares the parameters, each later one names them by its own names, and only the last
    /// is followed by the function's end (FTEF-15.5, GMQ-16.2).
    pub(super) fn write_accumulated(&mut self, at: usize, span: Span) -> Lowered<()> {
        let function = self.accumulated.get(at).at(span)?;
        let (def, parts) = (function.def, function.parts.clone());
        let first = parts.first().at(span)?;
        let first_start = first.body.span.start;
        let mut ret_local = RetLocal::Unused;
        for (number, part) in parts.iter().enumerate() {
            let named = part.name.span;
            self.enter_file(part.file);
            let start = part.body.span.start;
            self.body_start = Some(start);
            self.set_line(named);
            if number == 0 {
                self.parameters(part.declarator, named)?;
            } else {
                let firsts = self.index.body_params(def, first_start);
                for (&own, &of) in self.index.body_params(def, start).iter().zip(firsts) {
                    self.program
                        .alias_parameter(self.index, own, of)
                        .at(named)?;
                }
            }
            ret_local =
                self.write_part(part.body, named, (Part::of(number, parts.len()), ret_local))?;
        }
        self.enter_file(first.file);
        self.body_start = Some(first_start);
        Ok(())
    }

    /// Writes the body `body` of the function being compiled as the part `part` of its code,
    /// with the `ret*` local as the parts before it left it, and returns how the parts so far
    /// leave it.
    pub(super) fn write_part(
        &mut self,
        body: &'a order::Body,
        span: Span,
        part: (Part, RetLocal),
    ) -> Lowered<RetLocal> {
        // Every body is written from its lowering; a function with no typed body has none.
        let typed = self
            .typed_body()
            .ok_or(Abort::Internal(Internal::Unwritable, span))?;
        let function = self.lowered_function(part).at(span)?;
        let lowered = Body::lowered(typed, self.dialect, &function, Recovery::Refuse).at(span)?;
        self.write_body(&lowered, Some(body), span)?;
        // FTEF-15.5: the `ret*` local a part before returned stays the function's to return at
        // its end, though this part does not name it.
        Ok(match part.1 {
            RetLocal::Returned => RetLocal::Returned,
            RetLocal::Unused => lowered.ret_local(),
        })
    }

    /// The bodies `init` writes, each with its file.
    pub(super) fn bodies_of(&self, init: FunctionInit<'a>) -> Vec<(FileId, &'a order::Body)> {
        match init {
            FunctionInit::Body(body) => vec![(self.file, body)],
            FunctionInit::Builtin(_) => Vec::new(),
            FunctionInit::Accumulated(at) => self.accumulated.get(at).map_or_else(Vec::new, |f| {
                f.parts.iter().map(|part| (part.file, part.body)).collect()
            }),
        }
    }

    /// The file the function `init` writes is recorded in: its first body's.
    pub(super) fn parts_file(&self, init: FunctionInit<'a>) -> FileId {
        match init {
            FunctionInit::Accumulated(at) => self
                .accumulated
                .get(at)
                .and_then(|function| function.parts.first())
                .map_or(self.file, |part| part.file),
            FunctionInit::Body(_) | FunctionInit::Builtin(_) => self.file,
        }
    }

    /// Compiles on in `file`: its flags and its `s_file`.
    pub(super) fn enter_file(&mut self, file: FileId) {
        self.file = file;
        if let Some(flags) = self.file_flags.get(&file) {
            self.flags = flags;
        }
        if let Some(&s_file) = self.s_files.get(&file) {
            self.s_file = s_file;
        }
    }
}
