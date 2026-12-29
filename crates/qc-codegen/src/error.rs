// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a module was not compiled, and where.

use qc_diag::Span;
use qc_progs::{ProgsFile, TableId, WriteError};
use qc_sema::{Db, FileDiagnostic, FileId, ModuleIndex, ModuleInput};

use crate::Gap;

/// Why a module was not compiled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompileError {
    /// The module has errors: the preprocessor's, the parser's, the semantic model's or the
    /// compiler's. Nothing is emitted (QC-24.5, QC-24.6).
    Diagnostics(Vec<FileDiagnostic>),
    /// A compiled file of the input that [`Db::analyze_module`] did not read.
    NotAnalysed(FileId),
    /// The progs does not fit the version 6 format: more globals, statements or strings than
    /// its integers hold (PROGS-22.4).
    Write(WriteError),
    /// The compiler met a construct the semantic model should have refused, or a table grew
    /// past what an offset can hold.
    Internal {
        /// The file it is in.
        file: FileId,
        /// Where.
        span: Span,
        /// What.
        internal: Internal,
    },
}

impl CompileError {
    /// `internal` in a pass over the whole module, which no source span locates: the layout
    /// of its blocks and temporaries, or its writing.
    pub(crate) const fn unlocated(internal: Internal) -> Self {
        Self::Internal {
            file: FileId::new(0),
            span: Span::new(0, 0),
            internal,
        }
    }

    /// Why `progs` does not fit its format, `error` (PROGS-22.4), as the diagnostic QCD-6.12
    /// gives: a definition at the declaration of its name, a statement at the source statement it
    /// came from, by `origins`. An error of no table's limit stays the writer's.
    pub(crate) fn does_not_fit(
        progs: &ProgsFile,
        origins: &[Option<(FileId, usize)>],
        index: &ModuleIndex,
        error: WriteError,
    ) -> Self {
        let diagnostic = |location: Option<(FileId, Span)>, message: String| {
            let (file, span) = location.unwrap_or((FileId::new(0), Span::new(0, 0)));
            CompileError::Diagnostics(vec![FileDiagnostic {
                file,
                diagnostic: qc_diag::Diagnostic {
                    code: qc_diag::Code::E0512,
                    message,
                    span,
                },
            }])
        };
        match error {
            WriteError::DefOutOfRange { table, index: at } => {
                let (defs, kind) = match table {
                    TableId::FieldDefs => (&progs.field_defs, "fields"),
                    TableId::GlobalDefs
                    | TableId::Statements
                    | TableId::Functions
                    | TableId::Strings
                    | TableId::Globals
                    | TableId::LineNumbers
                    | TableId::BodylessFunctions => (&progs.global_defs, "globals"),
                };
                let Some(def) = defs.get(at) else {
                    return CompileError::Write(error);
                };
                let name = usize::try_from(def.s_name)
                    .ok()
                    .and_then(|from| progs.strings.get(from..))
                    .and_then(|rest| rest.split(|&b| b == 0).next())
                    .map_or_default(|bytes| String::from_utf8_lossy(bytes).into_owned());
                // A global before a local of the same name, as the program's own scope reads it.
                let mut found = None;
                for (_, definition) in index.definitions() {
                    if definition.name == name && (found.is_none() || definition.owner.is_none()) {
                        found = Some((definition.location.file, definition.location.span));
                        if definition.owner.is_none() {
                            break;
                        }
                    }
                }
                diagnostic(
                    found,
                    format!(
                        "too many {kind} for progs.dat: {name} is at slot {}, which a \
                         definition's 16-bit offset cannot hold",
                        def.ofs
                    ),
                )
            }
            WriteError::StatementOutOfRange { index: at } => {
                let operand = progs.statements.get(at).map_or(0, |statement| {
                    let mut widest = statement.a;
                    for operand in [statement.b, statement.c] {
                        if operand.unsigned_abs() > widest.unsigned_abs() {
                            widest = operand;
                        }
                    }
                    widest
                });
                let place = origins
                    .get(at)
                    .copied()
                    .flatten()
                    .map(|(file, start)| (file, Span::new(start, start)));
                diagnostic(
                    place,
                    format!(
                        "too many globals for progs.dat: this statement's operand {operand} does \
                         not fit its 16-bit operands (too many globals, or a jump over too many \
                         statements)"
                    ),
                )
            }
            WriteError::TooLarge { table } => diagnostic(
                None,
                format!("the {table} table is too large for progs.dat"),
            ),
            WriteError::FtePartsInV6
            | WriteError::LineNumberCount { .. }
            | WriteError::NulInBodylessName { .. }
            | WriteError::OpaqueTableWithoutLayout => CompileError::Write(error),
        }
    }

    /// The error with each file and span of a unit's text located in its source file (QC-9.7).
    pub(crate) fn located(self, db: &Db, input: &ModuleInput) -> Self {
        let at = |file: FileId, span: Span| {
            let id = input.compiled.get(file.index()).copied().unwrap_or(file);
            db.expanded_origins(id)
                .and_then(|origins| origins.locate(span))
                .map_or((id, span), |location| (location.file, location.span))
        };
        match self {
            CompileError::Diagnostics(diagnostics) => CompileError::Diagnostics(
                diagnostics
                    .into_iter()
                    .map(|mut d| {
                        let (file, span) = at(d.file, d.diagnostic.span);
                        d.file = file;
                        d.diagnostic.span = span;
                        d
                    })
                    .collect(),
            ),
            CompileError::Internal {
                file,
                span,
                internal,
            } => {
                let (file, span) = at(file, span);
                CompileError::Internal {
                    file,
                    span,
                    internal,
                }
            }
            CompileError::NotAnalysed(_) | CompileError::Write(_) => self,
        }
    }
}

/// What the compiler could not lower, which no module the semantic model accepts under the
/// vanilla profile has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Internal {
    /// A name the semantic model resolved to no definition.
    Unresolved,
    /// A name used before the compiler made its definition.
    Unallocated,
    /// A definition id the semantic model does not have, or a vector component it did not make.
    NoDefinition,
    /// A construct of another dialect.
    Unsupported,
    /// A part of a construct the parser left out.
    Unlowered,
    /// A body no statements are written for: a function with no typed body, a construct `qcc`
    /// has no statements of, or statements that name a value none of them makes.
    Unwritable,
    /// A call that passes, or stops before, a parameter default this compiler keeps and the
    /// semantic model did not know of (FTE-18.7, FTE-18.8).
    DefaultUnknown,
    /// A table or offset past what the format's integers hold.
    TooLarge,
    /// A body with a construct the lowering of the typed tree does not cover yet (ADR-0032).
    Uncovered(Gap),
    /// A body whose typed tree the semantic model left a part of out, which it could not lay
    /// out (`qc_sema::TypedBody::omitted`).
    Incomplete(qc_sema::Omission),
}

impl Internal {
    /// For a part of the dialect the compiler does not compile yet, what it is: "not compiled
    /// yet: ..."; `None` for any other stop.
    #[must_use]
    pub fn uncompiled(self) -> Option<String> {
        let what = match self {
            Self::Uncovered(gap) => gap.to_string(),
            Self::Incomplete(omission) => omission.to_string(),
            _ => return None,
        };
        Some(format!("not compiled yet: {what}"))
    }
}
