// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_Precompiler
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs

//! `ForcedCRC` as the module's files set it, in their order (FTEF-12.5, FTEF-35.3).
//! Ported from FTEQCC's behaviour under ADR-0017's clean-port policy.

use crate::resolve::resolver::Resolver;
use qc_diag::Code;

use crate::lower::FileDecls;
use crate::symbol::FileId;

/// Where a forced CRC is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::resolve) enum CrcSource {
    /// `#forcecrc` or `#pragma forcecrc`, which set it whatever it was.
    Directive,
    /// Reacc's `CodeSys`, refused once it is set.
    CodeSys,
}

/// `QCC_PR_ParseError(ERR_BADEXTENSION, ...)` of a second `CodeSys`.
const ALREADY_SPECIFIED: &str = "progs crc was already specified - only one is allowed";

impl Resolver<'_> {
    /// Sets the CRC each `#forcecrc`, `#pragma forcecrc` and `CodeSys` of compiled file `file`,
    /// whose declarations are `decls`, that stands before offset `before` forces, in their
    /// order (FTEF-12.5, FTEF-35.3).
    pub(in crate::resolve) fn force_crcs(
        &mut self,
        file: FileId,
        decls: &FileDecls,
        before: usize,
    ) {
        let directives = self
            .source(file)
            .map_or(&[][..], |source| source.forced_crcs);
        let mut due: Vec<(usize, CrcSource, usize)> = Vec::new();
        for (nth, (at, _)) in directives.iter().enumerate() {
            due.push((*at, CrcSource::Directive, nth));
        }
        for (nth, (span, _)) in decls.code_sys.iter().enumerate() {
            due.push((span.start, CrcSource::CodeSys, nth));
        }
        due.sort_by_key(|&(at, _, _)| at);
        for (at, source, nth) in due {
            if at > before || !self.merges.crcs_run.insert((file, source, nth)) {
                continue;
            }
            match source {
                CrcSource::Directive => {
                    if let Some((_, crc)) = directives.get(nth) {
                        self.index.forced_crc = *crc;
                    }
                }
                CrcSource::CodeSys => {
                    let Some((span, crc)) = decls.code_sys.get(nth) else {
                        continue;
                    };
                    // `if (ForcedCRC) QCC_PR_ParseError(...)`, which abandons the definition.
                    if self.index.forced_crc.is_set() {
                        let location = self.at(file, *span);
                        self.report(Code::E0513, location, ALREADY_SPECIFIED.to_owned());
                    } else {
                        self.index.forced_crc = *crc;
                    }
                }
            }
        }
    }
}
