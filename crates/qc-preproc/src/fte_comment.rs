// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_LexComment, QCC_PR_NewLine

//! The comment FTEQCC reads after a token as a definition's description (FTEF-21.41).

/// `QCC_PR_LexComment(&comment)` run at byte `from` of `text`, the text `QCC_LoadFile` reads,
/// with no comment before: the comment it reads, `None` when it reads none. Implements
/// FTEF-21.41.
///
/// White space is passed over up to the first line ending, which ends the reading ("allow new
/// lines, but only if there's whitespace before any tokens, and no double newlines"); a `//`
/// comment is the text after its `//` and the spaces and tabs after them, up to and past its line
/// feed and, as `QCC_PR_NewLine` reads on, the next line's indentation, with the white space at
/// its end removed; a `/*` comment is the text between its `/*` and `*/`, and ends the reading.
/// After a `//` comment white space other than a line ending reads on to the next `//` comment,
/// which is added on a new line; anything else ends the reading. A `/*` with no `*/` before the
/// text's end reads nothing more.
#[must_use]
pub fn qcc_lex_comment(text: &[u8], from: usize) -> Option<Vec<u8>> {
    let at = |p: usize| text.get(p).copied().unwrap_or(0);
    let white = |c: u8| matches!(c, b' ' | b'\r' | b'\n' | b'\t' | b'\x0b');
    let line_ending = |c: u8, n: u8| c == b'\n' || (c == b'\r' && n != b'\n');
    // `QCC_PR_NewLine`: past the next line's spaces and tabs.
    let new_line = |mut p: usize| {
        while matches!(at(p), b' ' | b'\t') {
            p = p.saturating_add(1);
        }
        p
    };
    let mut comment: Option<Vec<u8>> = None;
    let mut p = from;
    let mut nl = false;
    let mut next_comment = true;
    while next_comment {
        next_comment = false;
        while white(at(p)) {
            if line_ending(at(p), at(p.saturating_add(1))) {
                if nl {
                    p = new_line(p.saturating_add(1));
                    break;
                }
                nl = true;
            } else {
                p = p.saturating_add(1);
                nl = false;
            }
        }
        if nl {
            break;
        }
        let c = at(p);
        let n = at(p.saturating_add(1));
        if c == b'/' && n == b'/' {
            p = p.saturating_add(2);
            while matches!(at(p), b' ' | b'\t') {
                p = p.saturating_add(1);
            }
            let start = p;
            while at(p) != 0 && at(p) != b'\n' {
                p = p.saturating_add(1);
            }
            if at(p) == b'\n' {
                p = new_line(p.saturating_add(1));
            }
            let mut joined = comment.take().map_or_else(Vec::new, |mut old| {
                old.push(b'\n');
                old
            });
            joined.extend_from_slice(text.get(start..p).unwrap_or_default());
            while joined
                .last()
                .is_some_and(|&b| matches!(b, b'\r' | b'\n' | b'\t' | b' '))
            {
                joined.pop();
            }
            comment = Some(joined);
            next_comment = true;
            nl = true;
        } else if c == b'/' && n == b'*' && comment.is_none() {
            let start = p.saturating_add(2);
            p = p.saturating_add(1);
            loop {
                p = p.saturating_add(1);
                if at(p) != b'\n' && at(p.saturating_add(1)) == 0 {
                    // "EOF inside comment".
                    return comment;
                }
                if at(p) == b'*' && at(p.saturating_add(1)) == b'/' {
                    break;
                }
            }
            comment = Some(text.get(start..p).unwrap_or_default().to_vec());
        }
    }
    comment
}

#[cfg(test)]
mod tests {
    use super::qcc_lex_comment;

    /// The comment read after the `;` of `text`.
    fn after_semicolon(text: &str) -> Option<String> {
        let from = text.find(';').map_or(0, |at| at.saturating_add(1));
        qcc_lex_comment(text.as_bytes(), from).map(|c| String::from_utf8(c).unwrap_or_default())
    }

    // spec FTEF-21.41: a `//` comment on the line is read, past the spaces after `//` and
    // without the white space at its end
    #[test]
    fn reads_a_line_comment() {
        assert_eq!(
            after_semicolon("float x; //  a cvar  \n"),
            Some("a cvar".into())
        );
        assert_eq!(after_semicolon("float x;\t// tab\r\n"), Some("tab".into()));
        assert_eq!(after_semicolon("float x;// end"), Some("end".into()));
    }

    // spec FTEF-21.41: a line ending before any comment ends the reading
    #[test]
    fn a_line_ending_ends_the_reading() {
        assert_eq!(after_semicolon("float x;\n// next\n"), None);
        assert_eq!(after_semicolon("float x; \r// mac\n"), None);
        assert_eq!(after_semicolon("float x; y // no\n"), None);
        assert_eq!(after_semicolon("float x;"), None);
    }

    // spec FTEF-21.41: a `/*` comment is its text between the markers and ends the reading; one
    // with no end reads nothing
    #[test]
    fn reads_a_block_comment() {
        assert_eq!(
            after_semicolon("float x; /* a\nb */ // c\n"),
            Some(" a\nb ".into())
        );
        assert_eq!(after_semicolon("float x; /* open"), None);
        assert_eq!(after_semicolon("float x; /**/\n"), Some(String::new()));
        // Only `*` and `/` together end it.
        assert_eq!(
            after_semicolon("float x; /* a*b /c */\n"),
            Some(" a*b /c ".into())
        );
    }

    // spec FTEF-21.41: after a `//` comment the next line's indentation is passed over, so only
    // white space other than a line ending reads on to another `//` comment, added on a new line
    #[test]
    fn joins_comments_only_after_other_white_space() {
        assert_eq!(after_semicolon("float x; // a\n// b\n"), Some("a".into()));
        assert_eq!(after_semicolon("float x; // a\n  // b\n"), Some("a".into()));
        assert_eq!(
            after_semicolon("float x; // a\n\x0b// b\n"),
            Some("a\nb".into())
        );
        assert_eq!(
            after_semicolon("float x; // a\n\x0b/* b */\n"),
            Some("a".into())
        );
    }
}
