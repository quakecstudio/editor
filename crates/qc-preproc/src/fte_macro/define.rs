// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_PreProcessor_Define, QCC_PR_SkipToEndOfLine

//! `#define` and `#append`: a macro's name, parameters and body.

use std::ops::Range;
use std::rc::Rc;

use qc_lexer::{Code, Dialect};

use super::text::{Origin, Reading, Text};
use crate::fte_directive::{
    Bytes, Definer, FTE_MAX_MACRO_NAME, WORD_TOO_LONG, byte_at, simple_get_token, too_long,
};
use crate::macros::{Body, Macro, Variadic};
use crate::run::Run;
use crate::{Loader, Preprocessor};

/// The most parameters an FTEQCC macro has: `MAXCONSTANTPARAMS` in FTEQCC's `qcc.h`,
/// `#define MAXCONSTANTPARAMS 32` (FTEF-14.23).
pub(super) const FTE_MAX_PARAMS: usize = 32;

/// The length a macro parameter's name stays under: `MAXCONSTANTPARAMLENGTH` in `qcc.h`,
/// `#define MAXCONSTANTPARAMLENGTH 32` (FTEF-14.23).
const FTE_MAX_PARAM_LENGTH: usize = 32;

/// A `#define` or `#append` as `QCC_PR_PreProcessor_Define` reads it.
pub(crate) struct Definition {
    /// The macro's name.
    pub(crate) name: Range<usize>,
    /// The parameters of a function-like macro, as written.
    pub(crate) params: Option<Vec<Vec<u8>>>,
    /// Whether the last parameter is `...`.
    pub(crate) variadic: Variadic,
    /// The body as stored.
    pub(crate) value: Text,
    /// The first `#` that starts a continued line of the body, "preprocessor directive within
    /// preprocessor macro" (FTEF-14.46).
    evil: Option<usize>,
    /// The first `/*` of the body with no `*/`, "EOF inside quote in define" (FTEF-14.58).
    unclosed: Option<usize>,
}

/// Why a `#define` defines nothing.
pub(crate) enum DefineError {
    /// "No name defined for compiler constant".
    NoName,
    /// A name of 64 bytes or more, "Compiler constant name length is too long or short"
    /// (FTEF-14.42).
    NameTooLong,
    /// A name past the 1023 bytes `QCC_PR_SimpleGetToken` reads, "token exceeds 1023 chars"
    /// (FTEF-14.66).
    WordTooLong,
    /// A parameter list FTEQCC refuses (FTEF-14.23), and FTEQCC's error for it.
    BadParams(ParamError),
}

/// A parameter list `QCC_PR_PreProcessor_Define` takes (FTEF-14.23).
struct ParamList {
    /// The parameters' names, `...` not among them.
    params: Vec<Vec<u8>>,
    /// Whether the last is `...`.
    variadic: Variadic,
    /// The offset after the `)`.
    after: usize,
}

/// Why `QCC_PR_PreProcessor_Define` refuses a parameter list (FTEF-14.23), each with FTEQCC's
/// text (FTEF-14.58).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ParamError {
    /// "May not have more than 32 parameters to a macro".
    TooMany,
    /// "parameter name is too long (max 32)".
    NameTooLong,
    /// "varadic argument must be last".
    VariadicNotLast,
    /// "duplicate macro paramter name 'NAME'".
    Duplicate(Vec<u8>),
    /// "missing ) in macro parameter list".
    MissingParen,
}

impl DefineError {
    /// FTEQCC's error for it.
    fn diagnostic(&self) -> (Code, String) {
        match self {
            Self::NoName => (
                Code::E0114,
                "No name defined for compiler constant".to_owned(),
            ),
            Self::NameTooLong => (
                Code::E0121,
                "Compiler constant name length is too long or short".to_owned(),
            ),
            Self::WordTooLong => (Code::E0121, WORD_TOO_LONG.to_owned()),
            Self::BadParams(error) => (Code::E0115, error.message()),
        }
    }
}

impl ParamError {
    /// FTEQCC's text for the error.
    pub(crate) fn message(&self) -> String {
        match self {
            Self::TooMany => {
                format!("May not have more than {FTE_MAX_PARAMS} parameters to a macro")
            }
            Self::NameTooLong => format!("parameter name is too long (max {FTE_MAX_PARAM_LENGTH})"),
            Self::VariadicNotLast => "varadic argument must be last".to_owned(),
            Self::Duplicate(name) => format!(
                "duplicate macro paramter name '{}'",
                String::from_utf8_lossy(name)
            ),
            Self::MissingParen => "missing ) in macro parameter list".to_owned(),
        }
    }
}

/// How a `#define`'s parameter list reads a `\` before a line break (GMQ-21.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Splices {
    /// FTEQCC's: as bytes of the name.
    Kept,
    /// The C preprocessor's: the lines joined first.
    Joined,
}

/// GMQ-21.5: a parameter's name as C reads it, each `\` before a line break taken out with the
/// line break, then its white space at either end.
fn spliced_name(param: &[u8]) -> Vec<u8> {
    // A `\` and the line break after it, `\n` or `\r\n`.
    const SPLICE: usize = 2;
    const CRLF_SPLICE: usize = 3;
    let mut out = Vec::with_capacity(param.len());
    let mut at = 0_usize;
    while let Some(&byte) = param.get(at) {
        let next = param.get(at.saturating_add(1)).copied();
        match (byte, next) {
            (b'\\', Some(b'\n')) => at = at.saturating_add(SPLICE),
            (b'\\', Some(b'\r')) if param.get(at.saturating_add(SPLICE)) == Some(&b'\n') => {
                at = at.saturating_add(CRLF_SPLICE);
            }
            _ => {
                out.push(byte);
                at = at.saturating_add(1);
            }
        }
    }
    out.trim_ascii().to_vec()
}

/// The parameter list of a `#define` whose `(` is at `open`, as `QCC_PR_PreProcessor_Define`
/// reads it (FTEF-14.23): each parameter runs from after the spaces and tabs that follow the
/// `(` or a `,` to the next `,` or `)`, its trailing spaces and tabs dropped; the first byte of
/// every parameter after the first is passed over before a delimiter is looked for. The
/// parameters, whether the last is `...`, and the offset after the `)`; `Err` with where reading
/// stopped for a list FTEQCC refuses.
fn read_params(
    text: &[u8],
    open: usize,
    splices: Splices,
) -> Result<ParamList, (ParamError, usize)> {
    let same_line = |b: u8| b == b' ' || b == b'\t';
    let skip = |mut at: usize| {
        while byte_at(text, at).is_some_and(same_line) {
            at = at.saturating_add(1);
        }
        at
    };
    let mut params: Vec<Vec<u8>> = Vec::new();
    let mut variadic = Variadic::No;
    let mut at = skip(open.saturating_add(1));
    let mut start = at;
    loop {
        let byte = byte_at(text, at);
        if let Some(delimiter @ (b',' | b')')) = byte {
            let mut param = text.get(start..at).unwrap_or_default().to_vec();
            while param.last().copied().is_some_and(same_line) {
                param.pop();
            }
            // GMQ-21.5: the name as written across the lines a `\` continues.
            if splices == Splices::Joined {
                param = spliced_name(&param);
            }
            if params.len() >= FTE_MAX_PARAMS {
                return Err((ParamError::TooMany, at));
            }
            if param.len() >= FTE_MAX_PARAM_LENGTH {
                return Err((ParamError::NameTooLong, at));
            }
            if param == b"..." {
                if delimiter != b')' {
                    return Err((ParamError::VariadicNotLast, at));
                }
                variadic = Variadic::Yes;
            } else if params.contains(&param) {
                return Err((ParamError::Duplicate(param), at));
            } else {
                params.push(param);
            }
            at = at.saturating_add(1);
            if delimiter == b')' {
                return Ok(ParamList {
                    params,
                    variadic,
                    after: at,
                });
            }
            at = skip(at);
            start = at;
        }
        // `if(!*pr_file_p++)`: "missing ) in macro parameter list".
        if byte_at(text, at).is_none() {
            return Err((ParamError::MissingParen, at));
        }
        at = at.saturating_add(1);
    }
}

/// `QCC_PR_PreProcessor_Define`: the `#define` whose name starts after `at` in `reading`, and
/// the offset where it stopped reading, from which `QCC_PR_SkipToEndOfLine` reads to the end
/// of its line. The name is a word `QCC_PR_SimpleGetToken` reads, of at most 63 bytes
/// (`QCC_PR_DefineName`, FTEF-14.42). The body runs from after the spaces and tabs that follow
/// the name or the `)` to a line break, to the end of the text, or to a `//` outside a quote
/// (the quote flag flipping at every `"`, an escaped one included); each `/* */` comment outside
/// a quote and each `\` before a line break is dropped, the line break with it, and the spaces
/// and tabs at its end are dropped (FTEF-14.24).
pub(crate) fn read_define(
    reading: &Reading<'_>,
    at: usize,
    splices: Splices,
) -> (Result<Definition, DefineError>, usize) {
    let text = reading.bytes();
    let (name, stop) = simple_get_token(text, at);
    let Some(name) = name else {
        return (Err(DefineError::NoName), stop);
    };
    if too_long(Some(&name)) {
        return (Err(DefineError::WordTooLong), stop);
    }
    if name.len() > FTE_MAX_MACRO_NAME {
        let end = name.end;
        return (Err(DefineError::NameTooLong), end);
    }
    let mut at = name.end;
    let mut params = None;
    let mut variadic = Variadic::No;
    if text.get(at) == Some(&b'(') {
        match read_params(text, at, splices) {
            Ok(list) => {
                params = Some(list.params);
                variadic = list.variadic;
                at = list.after;
            }
            Err((error, stop)) => return (Err(DefineError::BadParams(error)), stop),
        }
    }
    let (value, end, evil, unclosed) = read_body(reading, at, splices);
    let definition = Definition {
        name,
        params,
        variadic,
        value,
        evil,
        unclosed,
    };
    (Ok(definition), end)
}

/// The body of a `#define` from `at`, as `QCC_PR_PreProcessor_Define` stores it, where it
/// stopped reading, and the first `#` that starts a continued line (FTEF-14.24, FTEF-14.46).
/// After a `\` and a line break, a line that starts with `#` (after spaces and tabs) keeps the
/// line break, and so does the next continued line: "#define hacks however, require that it
/// becomes foo\nbar\nmoo". Under [`Splices::Joined`] the byte after a continued line ends the
/// body as any other does, so an empty line after a `\` ends it (GMQ-21.9).
fn read_body(
    reading: &Reading<'_>,
    mut at: usize,
    splices: Splices,
) -> (Text, usize, Option<usize>, Option<usize>) {
    let text = reading.bytes();
    while matches!(text.get(at), Some(b' ' | b'\t')) {
        at = at.saturating_add(1);
    }
    let mut value = Text::default();
    let mut quote = false;
    let mut directive_lines = false;
    let mut evil = None;
    let mut unclosed = None;
    loop {
        let next = text.get(at.saturating_add(1)).copied();
        match byte_at(text, at) {
            Some(b'\\') if matches!(next, Some(b'\n' | b'\r')) => {
                at = at.saturating_add(1);
                if text.get(at..at.saturating_add(2)) == Some(b"\r\n") {
                    at = at.saturating_add(1);
                }
                let line_break = at;
                at = at.saturating_add(1);
                let mut first = at;
                while matches!(text.get(first), Some(b' ' | b'\t')) {
                    first = first.saturating_add(1);
                }
                let kept = if text.get(first) == Some(&b'#') {
                    directive_lines = true;
                    evil.get_or_insert(first);
                    true
                } else {
                    std::mem::take(&mut directive_lines)
                };
                // FTEQCC's `#define` hack; C has joined the lines (GMQ-21.9).
                if kept && splices == Splices::Kept {
                    value.push(b"\n", reading.origin(line_break));
                }
                // GMQ-21.9: C joins the lines first, so the next line's own line break ends
                // the directive.
                if splices == Splices::Joined {
                    continue;
                }
            }
            None | Some(b'\r' | b'\n') => break,
            Some(_) => {}
        }
        // The byte after a continued line is read without looking for the body's end first.
        let Some(byte) = byte_at(text, at) else {
            break;
        };
        let rest = text.get(at..).unwrap_or_default();
        if !quote && rest.starts_with(b"//") {
            break;
        }
        if !quote && rest.starts_with(b"/*") {
            let body = at.saturating_add(2);
            let close = text
                .get(body..)
                .and_then(|rest| rest.windows(2).position(|pair| pair == b"*/"));
            at = match close {
                Some(len) => body.saturating_add(len).saturating_add(2),
                // "EOF inside quote in define %s" (FTEF-14.58).
                None => {
                    unclosed.get_or_insert(at);
                    text.len()
                }
            };
            continue;
        }
        if byte == b'"' {
            quote = !quote;
        }
        value.push(&[byte], reading.origin(at));
        at = at.saturating_add(1);
    }
    value.trim_end();
    (value, at, evil, unclosed)
}

impl Macro {
    /// FTEQCC's warning for an `#append` to `old` with the parameters `params`: FTEF-14.58: it keeps
    /// the old body only when the counts and the names of the parameters are the same, else it warns
    /// and defines the macro anew.
    fn append_mismatch(
        &self,
        params: Option<&[Vec<u8>]>,
        variadic: Variadic,
    ) -> Option<&'static str> {
        if self.params.as_ref().map(Vec::len) != params.map(<[_]>::len) || self.variadic != variadic
        {
            Some("different number of macro arguments in macro append")
        } else if self.params.as_deref() != params {
            Some("arguments differ in macro append")
        } else {
            None
        }
    }
}

impl<L: Loader> Preprocessor<L> {
    /// `#define` and `#append` under FTEQCC (FTEF-14.23, FTEF-14.24, FTEF-14.39, FTEF-14.42), as
    /// `QCC_PR_PreProcessor_Define` reads them in `bytes` from after `word_end`, the end of the
    /// word the directive's `#` at `hash` starts: the macro is stored with its body's text, and
    /// the offset where reading stopped is returned, from which the directive's line is read to
    /// its end, as `Err` when FTEQCC refuses the definition and stops; the text is never lexed
    /// as code. An `#append` whose parameters differ from the macro's defines it again with the
    /// warning W0102. A body with a continued line that starts with `#` is reported as
    /// `#pragma warning` sets F303 (FTEF-14.46).
    pub(crate) fn fte_define(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        (hash, word_end): (usize, usize),
        definer: Definer,
    ) -> Result<usize, usize> {
        let reading = bytes.reading();
        let text = reading.bytes();
        let splices = if self.dialect == Dialect::Gmqcc {
            Splices::Joined
        } else {
            Splices::Kept
        };
        let (read, end) = read_define(&reading, word_end, splices);
        let whole = reading.place(hash..end);
        let definition = match read {
            Ok(definition) => definition,
            Err(error) => {
                let (code, message) = error.diagnostic();
                run.report(code, message, whole);
                return Err(end);
            }
        };
        let name_bytes = text.get(definition.name.clone()).unwrap_or_default();
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        let at_name = reading.place(definition.name.clone());
        if let Some(evil) = definition.evil {
            // `QCC_PR_ParseWarning(WARN_EVILPREPROCESSOR, "preprocessor directive within
            // preprocessor macro %s", cnst->name);`, an error unless a pragma says otherwise.
            let message = format!("preprocessor directive within preprocessor macro {name}");
            let at = reading.place(evil..evil.saturating_add(1));
            // F303 is an error unless a `#pragma warning` made it otherwise (FTEF-14.63).
            run.report(Code::W0109, message, at);
        }
        if let Some(open) = definition.unclosed {
            let message = format!("EOF inside quote in define {name}");
            run.report(
                Code::W0115,
                message,
                reading.place(open..open.saturating_add(2)),
            );
        }
        let params = definition.params;
        let variadic = definition.variadic;
        let mut value = definition.value;
        // PRJ-5.19: a fixed name's definition changes nothing, and is no redefinition.
        if self.macros.is_fixed(&name) {
            return Ok(end);
        }
        let old = self.macros.get(&name).cloned();
        // "append with no previous define is treated as just a regular define".
        let mismatch = old
            .as_deref()
            .filter(|_| definer == Definer::Append)
            .and_then(|old| old.append_mismatch(params.as_deref(), variadic));
        if let Some(message) = mismatch {
            run.report(Code::W0115, message, at_name);
        }
        let append = definer == Definer::Append && old.is_some() && mismatch.is_none();
        match old.as_deref().and_then(Macro::text) {
            Some(old_value) if append => {
                let mut joined = Text::clone(old_value);
                joined.push(b" ", Origin::Made(at_name));
                joined.push_from(&value, 0..value.bytes.len());
                joined.trim_end();
                value = joined;
            }
            // "we always warn if it was already defined": F315 for another body, F316, ignored
            // unless a pragma says otherwise, for the same one; the parameters are not compared.
            Some(old_value) if old_value.bytes() != value.bytes() => {
                let message = format!(
                    "Alternate precompiler definition of {name} ({} -> {})",
                    String::from_utf8_lossy(old_value.bytes()),
                    String::from_utf8_lossy(value.bytes())
                );
                // FTEF-14.58: after an append's mismatch, the second F315 at the name.
                if mismatch.is_some() {
                    run.report_also(Code::W0115, message, at_name);
                } else {
                    run.report(Code::W0115, message, at_name);
                }
            }
            Some(_) => {
                let message = format!("Identical precompiler definition of {name}");
                run.report(Code::W0116, message, at_name);
            }
            None => {}
        }
        let mac = Macro {
            params,
            variadic,
            body: Body::Text(Rc::new(value)),
            file: at_name.file,
            name_span: at_name.span,
            evil: definition.evil.is_some(),
            spelled: None,
        };
        self.macros.insert(name, Rc::new(mac));
        self.macros_changed();
        Ok(end)
    }
}
