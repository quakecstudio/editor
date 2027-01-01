// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from Novum/vkQuake@27789d7333a46674474d871137bb71e056719628: Quake/pr_ext.c, PF_stov

//! vkQuake's builtins for text: measuring it, changing it, and splitting it into words.

use qc_types::{PROGS_VECTOR_SLOTS, Slot};
use qc_vm::Context;
use qc_vm::convert::int_to_float;
use qs_bytes::atof::atof;

use super::BaseBuiltins;
use crate::dispatch::parms::{
    PARM0, PARM1, PARM2, PARM3, cstr, read_parm_float, read_parm_int, read_parm_raw,
    write_return_float, write_return_string, write_return_vector,
};
use crate::engine_state::EngineState;
use crate::error::{BuiltinError, RuntimeError};
use crate::tokenize::{MAX_SEPARATORS, TokenIndex, com_parse};
use crate::{STRINGTEMP_LENGTH, STRINGTEMP_TEXT, cstring, printf, strconv, vkstrings};

/// [`STRINGTEMP_TEXT`] for `substring`'s `int` arithmetic.
const STRINGTEMP_TEXT_I32: i32 = 1023;

/// Which end of a token `argv_start_index` and `argv_end_index` name (BUILTIN-18.23).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edge {
    /// The byte it starts at.
    Start,
    /// The byte after it.
    End,
}

/// The case `strtolower` and `strtoupper` give (BUILTIN-18.16).
#[derive(Clone, Copy)]
pub(super) enum Case {
    Lower,
    Upper,
}

impl BaseBuiltins {
    /// `sprintf(format, ...)`, vkQuake's `PF_sprintf` (BUILTIN-18.8): a new engine string
    /// holding `format` written out with the arguments after it.
    pub(super) fn b_sprintf(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let format = self.engine.read_parm_string(context, PARM0)?;
        let text = {
            let mut args = ParmArgs {
                context: &mut *context,
                engine: &self.engine,
            };
            printf::sprintf(&format, 1, &mut args)?
        };
        let value = self.engine.strings.make(text);
        write_return_string(context, value)
    }

    /// `stov(s)`, vkQuake's `PF_stov` (BUILTIN-18.56): the numbers that the first three words of
    /// `s` start with.
    pub(super) fn b_stov(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let mut vector = [0.0; PROGS_VECTOR_SLOTS];
        let mut at = Some(0);
        for number in &mut vector {
            let word = at.and_then(|at| com_parse(&text, at));
            at = word.as_ref().map(|(_, end)| *end);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "BUILTIN-18.56: a float of a double is the nearest float, as here"
            )]
            let value = word.map_or(0.0, |(word, _)| atof(&word)) as f32;
            *number = value;
        }
        write_return_vector(context, vector)
    }

    /// `strtolower(s)` and `strtoupper(s)`, vkQuake's `PF_strtolower` and `PF_strtoupper`
    /// (BUILTIN-18.16): a new string of `s` with its ASCII letters in that case, cut to 1023
    /// bytes.
    pub(super) fn b_strcase(
        &mut self,
        context: &mut Context<'_, '_>,
        case: Case,
    ) -> Result<(), BuiltinError> {
        let mut text = self.engine.read_parm_string(context, PARM0)?;
        text.truncate(STRINGTEMP_TEXT);
        match case {
            Case::Lower => text.make_ascii_lowercase(),
            Case::Upper => text.make_ascii_uppercase(),
        }
        let value = self.engine.strings.make(text);
        write_return_string(context, value)
    }

    /// `strconv(ccase, redalpha, rednum, s, ...)`, vkQuake's `PF_strconv` (BUILTIN-18.17): a new
    /// string of the strings from the fourth argument on, joined, converted byte by byte.
    pub(super) fn b_strconv(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let ccase = read_parm_int(context, PARM0)?;
        let redalpha = read_parm_int(context, PARM1)?;
        let rednum = read_parm_int(context, PARM2)?;
        let mut text = self.engine.joined_string(context, PARM3)?;
        text.truncate(STRINGTEMP_TEXT);
        let value = self
            .engine
            .strings
            .make(strconv::strconv(ccase, redalpha, rednum, &text));
        write_return_string(context, value)
    }

    /// `strlen(s)`, vkQuake's `PF_strlen` (BUILTIN-18.21): `s`'s length in bytes.
    pub(super) fn b_strlen(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let len = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        #[expect(
            clippy::cast_precision_loss,
            reason = "BUILTIN-18.21: C's (float) of a size_t rounds to nearest, as this does"
        )]
        let value = len as f32;
        write_return_float(context, value)
    }

    /// `strcat(s, ...)`, vkQuake's `PF_strcat` (BUILTIN-18.21): the strings joined with
    /// `q_strlcat` into 1024 bytes, stopping at the first that does not fit.
    pub(super) fn b_strcat(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let mut out = Vec::new();
        let argc = u16::try_from(context.machine().argc()).unwrap_or(u16::MAX);
        for n in 0..argc {
            let part = self.engine.read_parm_string(context, n)?;
            let part = part.split(|&b| b == 0).next().unwrap_or_default();
            out.extend_from_slice(part);
            if out.len() >= STRINGTEMP_LENGTH {
                out.truncate(STRINGTEMP_TEXT);
                break;
            }
        }
        let value = self.engine.strings.make(out);
        write_return_string(context, value)
    }

    /// `substring(s, start, length)`, vkQuake's `PF_substring` (BUILTIN-18.21).
    pub(super) fn b_substring(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let text = text.split(|&b| b == 0).next().unwrap_or_default().to_vec();
        let mut start = read_parm_int(context, PARM1)?;
        let mut length = read_parm_int(context, PARM2)?;
        let slen = i32::try_from(text.len()).unwrap_or(i32::MAX);
        if start < 0 {
            start = slen.wrapping_add(start);
        }
        if length < 0 {
            length = slen
                .wrapping_sub(start)
                .wrapping_add(length.wrapping_add(1));
        }
        start = start.max(0);
        let piece = if start >= slen || length <= 0 {
            Vec::new()
        } else {
            let rest = slen.wrapping_sub(start);
            let take = length.min(rest).min(STRINGTEMP_TEXT_I32);
            let from = usize::try_from(start).unwrap_or(0);
            let to = from.saturating_add(usize::try_from(take).unwrap_or(0));
            text.get(from..to).unwrap_or_default().to_vec()
        };
        let value = self.engine.strings.make(piece);
        write_return_string(context, value)
    }

    /// `strncmp(a, b, len, aofs, bofs)`, vkQuake's `PF_strncmp`, and with `Case::Lower`
    /// `strcasecmp` and `strncasecmp`, its `PF_strncasecmp` (BUILTIN-18.22).
    pub(super) fn b_strncmp(
        &mut self,
        context: &mut Context<'_, '_>,
        case: Case,
    ) -> Result<(), BuiltinError> {
        let a = self.engine.read_parm_string(context, PARM0)?;
        let b = self.engine.read_parm_string(context, PARM1)?;
        let a = cstr(&a);
        let b = cstr(&b);
        let argc = context.machine().argc();
        let (a, n) = if argc > 2 {
            let len = read_parm_int(context, PARM2)?;
            let aofs = if argc > usize::from(PARM3) {
                read_parm_int(context, PARM3)?
            } else {
                0
            };
            let alen = i32::try_from(a.len()).unwrap_or(i32::MAX);
            let aofs = if aofs < 0 || (aofs != 0 && aofs > alen) {
                alen
            } else {
                aofs
            };
            let from = usize::try_from(aofs).unwrap_or(0);
            // `(size_t) len`: a negative length is past any string.
            (a.get(from..).unwrap_or_default(), usize::try_from(len).ok())
        } else {
            (a, None)
        };
        let result = match case {
            Case::Upper => cstring::strncmp(a, b, n),
            Case::Lower => cstring::strncasecmp(a, b, n),
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "BUILTIN-18.22: a byte difference is small enough for a float"
        )]
        let value = result as f32;
        write_return_float(context, value)
    }

    /// `strstrofs(s, sub, firstofs)`, vkQuake's `PF_strstrofs` (BUILTIN-18.22).
    pub(super) fn b_strstrofs(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let needle = self.engine.read_parm_string(context, PARM1)?;
        let (text, needle) = (cstr(&text), cstr(&needle));
        let first = if context.machine().argc() > 2 {
            read_parm_int(context, PARM2)?
        } else {
            0
        };
        let len = i32::try_from(text.len()).unwrap_or(i32::MAX);
        let found = if first != 0 && (first < 0 || first > len) {
            None
        } else {
            let from = usize::try_from(first).unwrap_or(0);
            cstring::strstr(text.get(from..).unwrap_or_default(), needle)
                .map(|at| at.saturating_add(from))
        };
        let value = found
            .and_then(|at| u16::try_from(at).ok())
            .map_or(-1.0, f32::from);
        write_return_float(context, value)
    }

    /// `str2chr(s, ofs)`, vkQuake's `PF_str2chr` (BUILTIN-18.32): `ofs` is read only when the
    /// call passed it, else 0.
    pub(super) fn b_str2chr(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let ofs = if context.machine().argc() > 1 {
            read_parm_int(context, PARM1)?
        } else {
            0
        };
        write_return_float(context, vkstrings::str2chr(cstr(&text), ofs))
    }

    /// `chr2str(c, ...)`, vkQuake's `PF_chr2str` (BUILTIN-18.32): each argument the call
    /// passed, read as C's `(unsigned int)` of its float.
    pub(super) fn b_chr2str(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let argc = u16::try_from(context.machine().argc()).unwrap_or(u16::MAX);
        let mut codes = Vec::new();
        for n in 0..argc {
            codes.push(vkstrings::float_to_unsigned(read_parm_float(context, n)?));
        }
        let value = self.engine.strings.make(vkstrings::chr2str(&codes));
        write_return_string(context, value)
    }

    /// `strpad(pad, s, ...)`, vkQuake's `PF_strpad` (BUILTIN-18.33): the strings from the
    /// second joined, as `PF_VarString (1)` joins them.
    pub(super) fn b_strpad(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let pad = read_parm_int(context, PARM0)?;
        let text = self.engine.joined_string(context, PARM1)?;
        let value = self
            .engine
            .strings
            .make(vkstrings::strpad(pad, cstr(&text)));
        write_return_string(context, value)
    }

    /// `strreplace(search, replace, subject)`, vkQuake's `PF_strreplace` (BUILTIN-18.33).
    pub(super) fn b_strreplace(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let search = self.engine.read_parm_string(context, PARM0)?;
        let replace = self.engine.read_parm_string(context, PARM1)?;
        let subject = self.engine.read_parm_string(context, PARM2)?;
        let text = vkstrings::strreplace(cstr(&search), cstr(&replace), cstr(&subject));
        let value = self.engine.strings.make(text);
        write_return_string(context, value)
    }

    /// A builtin making a new string of its one string argument: `uri_escape` and
    /// `uri_unescape` (BUILTIN-18.34).
    pub(super) fn b_string_map(
        &mut self,
        context: &mut Context<'_, '_>,
        f: impl Fn(&[u8]) -> Vec<u8>,
    ) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let value = self.engine.strings.make(f(cstr(&text)));
        write_return_string(context, value)
    }

    /// `strzone(s, ...)`, vkQuake's `PF_strzone` (BUILTIN-18.9): every argument's text joined,
    /// in a new string `strunzone` may free.
    pub(super) fn b_strzone(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let mut text = Vec::new();
        let argc = u16::try_from(context.machine().argc()).unwrap_or(u16::MAX);
        for n in 0..argc {
            text.extend(self.engine.read_parm_string(context, n)?);
        }
        let value = self.engine.strings.zone(text);
        write_return_string(context, value)
    }

    /// `strunzone(s)`, vkQuake's `PF_strunzone` (BUILTIN-18.9): `s` is read as a string, then
    /// freed when `strzone` made it; 0 and any other string change nothing.
    pub(super) fn b_strunzone(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let _text = self.engine.read_parm_string(context, PARM0)?;
        let value = read_parm_raw(context, PARM0)?;
        if value != 0 {
            let _freed = self.engine.strings.unzone(value);
        }
        Ok(())
    }

    /// `tokenize(s)` (#441) and `tokenize_console(s)` (#514), vkQuake's `PF_Tokenize` and
    /// `PF_tokenize_console`, both `tokenizeqc` (BUILTIN-18.23): the word count.
    pub(super) fn b_tokenize(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let count = self.engine.tokens.tokenize(&text);
        write_return_float(context, f32_of_count(count))
    }

    /// `tokenizebyseparator(s, separator, ...)` (#479), vkQuake's `PF_tokenizebyseparator`
    /// (BUILTIN-18.24): the separators are the arguments after `s`, at most seven.
    pub(super) fn b_tokenizebyseparator(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let given = context.machine().argc().saturating_sub(1);
        let mut separators = Vec::new();
        for n in 1..=given.min(MAX_SEPARATORS) {
            let n = u16::try_from(n).unwrap_or(u16::MAX);
            let sep = self.engine.read_parm_string(context, n)?;
            separators.push(cstr(&sep).to_vec());
        }
        let count = self.engine.tokens.split(cstr(&text), &separators);
        write_return_float(context, f32_of_count(count))
    }

    /// `argv(n)` (#442), vkQuake's `PF_ArgV` (BUILTIN-18.23): a temporary string of token
    /// `n`, or the null string 0.
    pub(super) fn b_argv(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let index = TokenIndex::new(read_parm_int(context, PARM0)?);
        match self.engine.tokens.argv(index) {
            Some(text) => {
                let value = self.engine.strings.make(text);
                write_return_string(context, value)
            }
            None => write_return_string(context, 0),
        }
    }

    /// `argv_start_index(n)` (#515) and `argv_end_index(n)` (#516), vkQuake's
    /// `PF_argv_start_index` and `PF_argv_end_index` (BUILTIN-18.23): the byte, or -1.
    pub(super) fn b_argv_index(
        &mut self,
        context: &mut Context<'_, '_>,
        edge: Edge,
    ) -> Result<(), BuiltinError> {
        let index = TokenIndex::new(read_parm_int(context, PARM0)?);
        let at = match edge {
            Edge::Start => self.engine.tokens.start(index),
            Edge::End => self.engine.tokens.end(index),
        };
        let at = i32::try_from(at).unwrap_or(i32::MAX);
        write_return_float(context, int_to_float(at))
    }
}

/// A token count as `G_FLOAT` holds it: at most 64, exact.
fn f32_of_count(count: usize) -> f32 {
    int_to_float(i32::try_from(count).unwrap_or(i32::MAX))
}

/// A call's parameters as `sprintf` reads them (BUILTIN-18.8).
struct ParmArgs<'c, 'm, 'p, 'e> {
    context: &'c mut Context<'m, 'p>,
    engine: &'e EngineState,
}

impl printf::Args for ParmArgs<'_, '_, '_, '_> {
    fn count(&self) -> usize {
        self.context.machine_view().argc()
    }

    fn word(&self, arg: usize, offset: usize) -> u32 {
        let slot = arg
            .checked_mul(qc_types::PROGS_VECTOR_SLOTS)
            .and_then(|n| n.checked_add(usize::from(qc_types::PROGS_OFS_PARM0)))
            .and_then(|n| n.checked_add(offset))
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(i32::MAX);
        self.context
            .machine_view()
            .global(slot)
            .map_or(0, Slot::bits)
    }

    fn string(&mut self, arg: usize) -> Result<Vec<u8>, BuiltinError> {
        let n = u16::try_from(arg)
            .map_err(|_| BuiltinError::from(RuntimeError::ParameterOutOfRange))?;
        self.engine.read_parm_string(self.context, n)
    }
}
