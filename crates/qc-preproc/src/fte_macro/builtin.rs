// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_CheckCompConst

//! The constants FTEQCC knows without a definition, such as `__LINE__`.

use super::chunk::made_spelling;
use crate::run::{Item, Place, Run};
use crate::{Loader, PpToken, Preprocessor};

/// The size of the buffer `QCC_PR_CheckBuiltinCompConst` writes a built-in constant's text in,
/// `char retbuf[256]`, of which `QC_snprintfz` fills at most 255 bytes (FTEF-14.74).
const FTE_BUILTIN_TEXT: usize = 256;

/// The text `QCC_PR_CheckBuiltinCompConst` writes for the built-in constant `name`, which FTEQCC
/// then reads as a chunk of its own (FTEF-14.82, FTEF-14.74), at the line `line` (FTEF-14.27) in
/// the file named `file`; `None` when `name` is none. `__FILE__` is `"%s"` of the name, kept to
/// 255 bytes and ended at its first `:` (`erk = strchr(retbuf, ':'); if (erk) { erk[0] = '\"';
/// erk[1] = 0; }`), nothing in it escaped.
pub(crate) fn builtin_text(name: &[u8], line: i32, file: &[u8]) -> Option<Vec<u8>> {
    Some(match name {
        b"__NULL__" => b"0i".to_vec(),
        b"__FILE__" => {
            let mut text = Vec::with_capacity(file.len().saturating_add(2));
            text.push(b'"');
            text.extend_from_slice(file);
            text.push(b'"');
            text.truncate(FTE_BUILTIN_TEXT.saturating_sub(1));
            if let Some(colon) = text.iter().position(|&b| b == b':') {
                text.truncate(colon);
                text.push(b'"');
            }
            text
        }
        b"__LINE__" => line.to_string().into_bytes(),
        b"__LINESTR__" => format!("\"{line}\"").into_bytes(),
        _ => return None,
    })
}

impl<L: Loader> Preprocessor<L> {
    /// The built-in constant the name `item` is, when no macro has its name (FTEF-14.82): the text
    /// `QCC_PR_CheckBuiltinCompConst` writes for it ([`builtin_text`]), read as a chunk of its
    /// own (`QCC_PR_IncludeChunkEx(tok, true, NULL, NULL);`) before the text after the name, so
    /// its tokens touch nothing beside them (FTEF-14.17), and its lexical errors reported at the
    /// name (FTEF-14.74). Whether `name`, the name of `item`, is one, and was replaced.
    pub(super) fn fte_builtin(&self, run: &mut Run, item: &Item, name: &str) -> bool {
        // `if (constname[0] != '_' || constname[1] != '_') return NULL;`: most names are none,
        // and are known before their line is looked for.
        if !name.starts_with("__") {
            return false;
        }
        let line = match item.place {
            Place::Chunk(_) => run.chunks().last().map_or(0, |chunk| chunk.line),
            Place::File | Place::Builtin => {
                self.fte_line(run, item.tok.span.file, item.tok.span.span.start)
            }
        };
        let Some(text) = self.builtin_text(name.as_bytes(), line, Self::fte_file_name(run)) else {
            return false;
        };
        if let Some(chunk) = run
            .chunk_mut()
            .filter(|_| matches!(item.place, Place::Chunk(_)))
        {
            chunk.detach();
        }
        let lexed = self.lexing().lex(&text);
        for d in lexed.diagnostics {
            run.report(d.code, d.message, item.tok.span);
        }
        let mut items = Vec::with_capacity(lexed.tokens.len());
        let mut end = None;
        for token in lexed.tokens {
            let bytes = text.get(token.span.range()).unwrap_or_default();
            let follows = (item.tok.expansion.is_some() && end == Some(token.span.start))
                .then_some(item.tok.span);
            end = Some(token.span.end);
            items.push(Item {
                tok: PpToken {
                    spelling: Some(made_spelling(&token.kind, bytes)),
                    kind: token.kind,
                    span: item.tok.span,
                    expansion: item.tok.expansion,
                    follows,
                },
                hide: item.hide.clone(),
                place: Place::Builtin,
            });
        }
        run.pending.extend(items.into_iter().rev());
        true
    }
}
