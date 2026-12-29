// SPDX-License-Identifier: GPL-3.0-or-later

//! The directives of the vanilla dialect (QC-9.1), which are read as tokens.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_lexer::{Code, Directive, Punct, Span, Token, TokenKind};

use super::fte_directive::{FileStart, TextStart};
use super::macros::{Body, Macro, Variadic};
use super::run::{Cursor, Run};
use super::source::{FileId, FileSpan, Loader};
use super::{Preprocessor, normalize};

/// A vanilla directive's line as [`Preprocessor::directive`] reads it once (QC-9.1): its file,
/// its tokens from the `#`, and the span from the `#` to its last token.
#[derive(Clone, Copy)]
struct DirectiveLine<'t> {
    file: FileId,
    tokens: &'t [Token],
    whole: Span,
}

impl<L: Loader> Preprocessor<L> {
    /// If the cursor is at a directive (QC-9.1), the index one past its last token: the
    /// vanilla dialect's directives end with their line.
    pub(super) fn directive_end(&self, cursor: &Cursor) -> Option<usize> {
        let stream = &cursor.stream;
        let hash = stream.tokens.get(stream.pos)?;
        if hash.kind != TokenKind::Punct(Punct::Hash) || !hash.line_start {
            return None;
        }
        let line = self.line(cursor.file, hash.span.start);
        let name = stream.tokens.get(stream.pos.checked_add(1)?)?;
        if !matches!(name.kind, TokenKind::Name(_))
            || self.line(cursor.file, name.span.start) != line
        {
            return None;
        }
        let len = stream
            .tokens
            .get(stream.pos..)?
            .iter()
            .take_while(|t| self.line(cursor.file, t.span.start) == line)
            .count();
        stream.pos.checked_add(len)
    }

    /// Runs one directive line; `line[0]` is the `#` and `line[1]` the name.
    pub(super) fn directive(&mut self, run: &mut Run, line: &[Token]) {
        let (
            Some(hash),
            Some(Token {
                kind: TokenKind::Name(name),
                span: name_span,
                ..
            }),
        ) = (line.first(), line.get(1))
        else {
            return;
        };
        let Some(cursor) = run.cursors.last_mut() else {
            return;
        };
        let file = cursor.file;
        let whole = hash.span.to(line.last().map_or(*name_span, |t| t.span));
        let directive_line = DirectiveLine {
            file,
            tokens: line,
            whole,
        };
        let at = |span: Span| FileSpan { file, span };
        let was_taking = cursor.taking();
        let operand = match line.get(2) {
            Some(Token {
                kind: TokenKind::Name(n),
                ..
            }) => Some(n.as_str()),
            _ => None,
        };
        let directive = Directive::from_word(name);
        match directive {
            Some(Directive::Ifdef | Directive::Ifndef) => {
                let defined = directive == Some(Directive::Ifdef);
                let value = operand.is_some_and(|n| self.macros.contains_key(n) == defined);
                cursor.conds.open(value, whole);
                if was_taking && operand.is_none() {
                    run.report(
                        Code::E0114,
                        format!("#{name} expects a macro name"),
                        at(whole),
                    );
                }
            }
            Some(Directive::Else | Directive::Endif) => {
                let closed = if directive == Some(Directive::Else) {
                    cursor.conds.flip()
                } else {
                    cursor.conds.close().is_some()
                };
                if !closed {
                    run.report(
                        Code::E0109,
                        format!("#{name} without #ifdef or #ifndef"),
                        at(whole),
                    );
                }
            }
            _ if !was_taking => {}
            Some(Directive::Define) => self.define(run, &directive_line),
            Some(Directive::Undef) => {
                if let Some(n) = operand {
                    self.macros.remove(n);
                } else {
                    run.report(Code::E0114, "#undef expects a macro name", at(whole));
                }
            }
            Some(Directive::Include) => self.include(run, &directive_line),
            // QC-9.1: `qcc` knows only the directives above; FTEQCC's others are unknown here.
            Some(
                Directive::Append
                | Directive::If
                | Directive::Elif
                | Directive::Elifdef
                | Directive::Elifndef
                | Directive::EndList
                | Directive::Eof
                | Directive::Error
                | Directive::Warning
                | Directive::Message
                | Directive::Copyright
                | Directive::Package
                | Directive::Pack
                | Directive::ForceCrc
                | Directive::Merge
                | Directive::IncludeList
                | Directive::DataFile
                | Directive::Output
                | Directive::Pragma,
            )
            | None => run.report(Code::E0108, format!("unknown directive #{name}"), at(whole)),
        }
        let Some(cursor) = run.cursors.iter_mut().rev().find(|c| c.file == file) else {
            return;
        };
        let taking = cursor.taking();
        match (was_taking, taking) {
            (true, false) => cursor.skip_start = Some(whole.end),
            (false, true) => {
                let start = cursor.skip_start.take().unwrap_or(whole.start);
                cursor.skipped.push(Span::new(start, whole.start));
            }
            (true, true) | (false, false) => {}
        }
    }

    /// `#define` in the vanilla dialect (QC-9.3), with the operand errors of QC-9.9; under
    /// FTEQCC [`Self::fte_define`] reads it.
    fn define(&mut self, run: &mut Run, directive: &DirectiveLine<'_>) {
        let DirectiveLine {
            file,
            tokens: line,
            whole,
        } = *directive;
        let at = |span: Span| FileSpan { file, span };
        let Some(Token {
            kind: TokenKind::Name(name),
            span: name_span,
            ..
        }) = line.get(2)
        else {
            run.report(Code::E0114, "#define expects a macro name", at(whole));
            return;
        };
        let mut body_start = 3;
        let mut params = None;
        if let Some(open) = line.get(3)
            && open.kind == TokenKind::Punct(Punct::LParen)
            && open.span.start == name_span.end
        {
            let Some((list, after)) = parse_params(line, 4) else {
                run.report(
                    Code::E0115,
                    format!("bad parameter list for macro {name}"),
                    at(whole),
                );
                return;
            };
            params = Some(list);
            body_start = after;
        }
        let body: Vec<(FileId, Token)> = line
            .get(body_start..)
            .unwrap_or_default()
            .iter()
            .map(|t| (file, t.clone()))
            .collect();
        // PRJ-5.19: a fixed name's definition changes nothing, and is no redefinition.
        if self.macros.is_fixed(name) {
            return;
        }
        if let Some(old) = self.macros.get(name) {
            let old_body = old.tokens();
            let same_body = old_body.len() == body.len()
                && old_body
                    .iter()
                    .zip(&body)
                    .all(|(a, b)| a.1.kind == b.1.kind);
            if old.params != params || !same_body {
                run.report(
                    Code::W0102,
                    format!("macro {name} redefined"),
                    at(*name_span),
                );
            }
        }
        let mac = Macro {
            params,
            variadic: Variadic::No,
            body: Body::Tokens(body),
            file,
            name_span: *name_span,
            evil: false,
            spelled: None,
        };
        self.macros.insert(name.clone(), Rc::new(mac));
    }

    /// `#include` in the vanilla dialect (QC-9.2, QC-9.20), with the errors of QC-9.9 and
    /// QC-9.11; under FTEQCC `fte_directive` reads it (FTEF-14.40).
    fn include(&mut self, run: &mut Run, directive: &DirectiveLine<'_>) {
        let DirectiveLine {
            file,
            tokens: line,
            whole,
        } = *directive;
        let Some(current) = run.cursors.last() else {
            return;
        };
        let Some(Token {
            kind: TokenKind::String(bytes),
            ..
        }) = line.get(2)
        else {
            run.report(
                Code::E0113,
                "#include expects a file name in quotes",
                FileSpan { file, span: whole },
            );
            return;
        };
        let relative = PathBuf::from(String::from_utf8_lossy(bytes).into_owned());
        let beside = current.path.parent().map_or_default(Path::to_path_buf);
        // QC-9.20: beside the including file, then in each include directory in order.
        let mut candidates = vec![normalize(&beside.join(&relative))];
        if relative.is_relative() {
            for dir in &self.include_dirs {
                candidates.push(normalize(&dir.join(&relative)));
            }
        }
        let mut first_error = None;
        let mut found = None;
        for candidate in &candidates {
            match self.file_rules.open(&mut self.loader, candidate) {
                Ok(opened) => {
                    found = Some(opened);
                    break;
                }
                Err(err) => {
                    first_error.get_or_insert(err);
                }
            }
        }
        let Some((path, bytes)) = found else {
            let shown = candidates.first().cloned().unwrap_or_default();
            let reason = first_error.map_or_default(|e| e.to_string());
            let message = format!("cannot include {}: {reason}", shown.display());
            run.report(Code::E0111, message, FileSpan { file, span: whole });
            return;
        };
        if run.cursors.iter().any(|c| c.path == path) {
            let message = format!("recursive #include of {}", path.display());
            run.report(Code::E0112, message, FileSpan { file, span: whole });
            return;
        }
        let included = self.add_source(run, path.clone(), bytes, FileStart::Included);
        let name = path.as_os_str().as_encoded_bytes().to_vec();
        let cursor = self.cursor(included, path, name, TextStart::Included);
        run.cursors.push(cursor);
    }
}

/// Parses `name, name, ...)` from `line[start..]`; returns the names and the index after `)`.
fn parse_params(line: &[Token], start: usize) -> Option<(Vec<Vec<u8>>, usize)> {
    let mut params = Vec::new();
    let mut i = start;
    if line
        .get(i)
        .is_some_and(|t| t.kind == TokenKind::Punct(Punct::RParen))
    {
        return Some((params, i.checked_add(1)?));
    }
    loop {
        match &line.get(i)?.kind {
            TokenKind::Name(name) => params.push(name.clone().into_bytes()),
            // FTEF-14.5: the vanilla dialect has no `...` parameter.
            _ => return None,
        }
        i = i.checked_add(1)?;
        match &line.get(i)?.kind {
            TokenKind::Punct(Punct::Comma) => i = i.checked_add(1)?,
            TokenKind::Punct(Punct::RParen) => return Some((params, i.checked_add(1)?)),
            TokenKind::Name(_)
            | TokenKind::Float(_)
            | TokenKind::Vector(_)
            | TokenKind::String(_)
            | TokenKind::Punct(_)
            | TokenKind::FrameRef(_)
            | TokenKind::Frames(_)
            | TokenKind::FrameCommand(_) => return None,
        }
    }
}
