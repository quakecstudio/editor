// SPDX-License-Identifier: GPL-3.0-or-later

//! The text of a module's source, and which of its two forms it is in.

use qc_lexer::{Dialect, is_whitespace};
use qc_preproc::{FileStart, com_parse, qcc_load_as};

use super::line::{com_parse_words, single_token};
use super::{Form, UTF8_BOM};

/// The text of a module's source that its form is told from and a list is read from: under
/// the FTEQCC and GMQCC dialects the text FTEQCC's `QCC_LoadFile` gives (PRJ-4.6, FTEF-14.64)
/// past a `#!` first line (PRJ-4.10), under the vanilla dialect its bytes past a UTF-8 byte order
/// mark (PRJ-5.1) up to the NUL byte id's `COM_Parse` ends it at (PRJ-4.11).
pub(super) fn progs_text(bytes: &[u8], dialect: Dialect) -> Vec<u8> {
    if dialect.has_fteqcc_extensions() {
        qcc_load_as(bytes.to_vec(), FileStart::Source).0
    } else {
        let text = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
        text.get(..com_parse_end(text)).unwrap_or(text).to_vec()
    }
}

/// Where id's `COM_Parse` ends the text of a list, read token by token as it reads them, with no
/// `/* */` comments: at the first NUL byte it meets between tokens or that ends a word or a `//`
/// comment, as at the NUL `LoadFile` writes after the file's bytes (QC-23.7). A quoted token runs
/// on past a NUL in it, and across lines, to its closing quote (QC-23.9). The end of `text` when
/// it has no such NUL.
fn com_parse_end(text: &[u8]) -> usize {
    let until = |from: usize, stop: fn(u8) -> bool| {
        let rest = text.get(from..).unwrap_or_default();
        rest.iter()
            .position(|&b| stop(b))
            .map_or(text.len(), |len| from.saturating_add(len))
    };
    let mut i = 0_usize;
    while let Some(&byte) = text.get(i) {
        let next = i.saturating_add(1);
        i = match (byte, text.get(next)) {
            (0, _) => return i,
            (b'/', Some(&b'/')) => until(next, |b| b == 0 || b == b'\n'),
            (b'"', _) => until(next, |b| b == b'"').saturating_add(1),
            _ if is_whitespace(byte) || single_token(byte) => next,
            _ => until(next, |b| is_whitespace(b) || single_token(b)),
        };
    }
    text.len()
}

/// The form of a `progs.src` whose text is `text`: [`Form::Source`] when its first token, split
/// as `COM_Parse` splits (QC-23.2) with `/* */` comments skipped, starts with `#` (PRJ-4.1),
/// under the FTEQCC and GMQCC dialects the first word `QCC_COM_Parse` reads (PRJ-4.9), and
/// [`Form::List`] otherwise; `None` when there is no token.
pub(super) fn source_form(text: &[u8], dialect: Dialect) -> Option<Form> {
    let form = |source: bool| if source { Form::Source } else { Form::List };
    if dialect.has_fteqcc_extensions() {
        return com_parse(text, 0).map(|(word, _)| form(word.first() == Some(&b'#')));
    }
    let mut in_comment = false;
    let mut quote = None;
    for line in text.split(|b| *b == b'\n') {
        let (words, still, open) = com_parse_words(line, b"\n", in_comment, quote);
        in_comment = still;
        quote = open;
        if let Some(first) = words.first() {
            return Some(form(first.starts_with('#')));
        }
    }
    None
}
