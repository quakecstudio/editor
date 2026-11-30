// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/common.c, COM_WordLength, COM_AdvanceLineWrapped, COM_WordWrap
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/q_ctype.h, q_isspace

//! QuakeSpasm's word wrap, which its `SCR_CenterPrint` keeps a centre print through when the
//! rerelease's `scr_usekfont` is set (`docs/spec/engine/rerelease.md`, RRE-5).
//!
//! Implements RRE-5.3 and RRE-5.4.

/// The form feed, `'\f'`, which `q_isspace` counts as a space (RRE-5.3).
const FORM_FEED: u8 = 0x0c;
/// The vertical tab, `'\v'`, which `q_isspace` counts as a space (RRE-5.3).
const VERTICAL_TAB: u8 = 0x0b;

/// One line `COM_AdvanceLineWrapped` takes from the head of a text (RRE-5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WrappedLine {
    /// The bytes the line holds, the function's result.
    len: usize,
    /// The bytes of the text the line used up, by which `*text` moves: the line and the
    /// newline or the one space after it.
    consumed: usize,
}

/// `q_isspace (c)` (RRE-5.3): a space, a tab, a newline, a carriage return, a form feed or
/// a vertical tab.
const fn q_isspace(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | FORM_FEED | VERTICAL_TAB)
}

/// `COM_WordLength (text)` (RRE-5.3): the bytes before the text's first space, or its end.
fn com_word_length(text: &[u8]) -> usize {
    text.iter().take_while(|&&c| !q_isspace(c)).count()
}

/// `COM_AdvanceLineWrapped (&text, maxchars)` (RRE-5.3): the line at the head of `text`, at
/// most `maxchars` bytes, ending at a newline or before the word that would pass the limit;
/// a word longer than the limit is cut at it.
fn com_advance_line_wrapped(text: &[u8], maxchars: usize) -> WrappedLine {
    let mut i = 0_usize;
    while i < maxchars {
        let Some(&c) = text.get(i) else {
            break;
        };
        if c == b'\n' {
            return WrappedLine {
                len: i,
                consumed: i.saturating_add(1),
            };
        }
        let after_space = i
            .checked_sub(1)
            .and_then(|before| text.get(before))
            .is_none_or(|&before| q_isspace(before));
        if q_isspace(c) || !after_space {
            i = i.saturating_add(1);
            continue;
        }
        let word = com_word_length(text.get(i..).unwrap_or_default());
        if word > maxchars {
            return WrappedLine {
                len: maxchars,
                consumed: maxchars,
            };
        }
        let end = i.saturating_add(word);
        if end > maxchars {
            return WrappedLine {
                len: i,
                consumed: i,
            };
        }
        i = end;
    }
    let space = text.get(i).is_some_and(|&c| q_isspace(c));
    WrappedLine {
        len: i,
        consumed: i.saturating_add(usize::from(space)),
    }
}

/// `COM_WordWrap (dst, src, dstsize, maxcols)` (RRE-5.4): the bytes it leaves in a `dst` of
/// `dstsize` bytes, without the zero that ends them. With no `maxcols`, or 0 (C's
/// `maxcols <= 0`), that is `q_strlcpy`'s copy; otherwise the lines of RRE-5.3 with a newline
/// between them. A `dstsize` of 0 leaves `dst` untouched, which is nothing here.
pub(crate) fn com_word_wrap(src: &[u8], dstsize: usize, maxcols: Option<usize>) -> Vec<u8> {
    let Some(room) = dstsize.checked_sub(1) else {
        return Vec::new();
    };
    let Some(maxcols) = maxcols.filter(|&columns| columns > 0) else {
        return src.get(..src.len().min(room)).unwrap_or_default().to_vec();
    };
    let mut dst = Vec::new();
    let mut rest = src;
    while !rest.is_empty() {
        let line = com_advance_line_wrapped(rest, maxcols);
        let len = line.len.min(room.saturating_sub(dst.len()));
        dst.extend_from_slice(rest.get(..len).unwrap_or_default());
        rest = rest.get(line.consumed..).unwrap_or_default();
        if dst.len().saturating_add(1) < room && !rest.is_empty() {
            dst.push(b'\n');
        }
    }
    dst
}

#[cfg(test)]
mod tests;
