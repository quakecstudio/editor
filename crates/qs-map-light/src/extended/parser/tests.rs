// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::*;

/// Every token of `text`, with the warnings of reading them.
fn tokens(text: &[u8]) -> (Vec<Vec<u8>>, Vec<LightWarning>) {
    let mut parser = Parser::new(text, EntityText::EntityLump);
    let mut warnings = Vec::new();
    let mut out = Vec::new();
    while let Some(token) = parser.token(&mut warnings).unwrap() {
        out.push(token);
    }
    (out, warnings)
}

// spec LIGHT-8.10: a token is a run of bytes over 32, or a quoted string; a byte past 127 is
// white space; // and ; start comments; braces are not tokens of their own; a NUL ends the
// text.
#[test]
fn tokens_are_words_and_quoted_strings() {
    let (words, warnings) = tokens(b"{\"a b\"} x\xffy // note\n; note\n{\"c\" z\0 after");
    assert_eq!(
        words,
        [
            b"{\"a".to_vec(),
            b"b\"}".to_vec(),
            b"x".to_vec(),
            b"y".to_vec(),
            b"{\"c\"".to_vec(),
            b"z".to_vec(),
        ]
    );
    assert!(warnings.is_empty());
    let (words, _) = tokens(b"\"a b\"\"c\" d;e");
    assert_eq!(words, [b"a b".to_vec(), b"c".to_vec(), b"d;e".to_vec()]);
    assert_eq!(tokens(b"// only").0, Vec::<Vec<u8>>::new());
    assert_eq!(tokens(b"").0, Vec::<Vec<u8>>::new());
}

// spec LIGHT-8.10: a quoted string keeps each backslash: \n, \', \r, \t, \\ and \b with the
// byte after; \x and a digit as they are; \" with the quote unless a line ends after it, which
// is warned of and ends the string; any other escape is warned of.
#[test]
fn quoted_strings_keep_their_escapes() {
    let (words, warnings) = tokens(b"\"a\\nb\\\\\" \"\\x41\\9\" \"q\\\"q\"");
    assert_eq!(
        words,
        [
            b"a\\nb\\\\".to_vec(),
            b"\\x41\\9".to_vec(),
            b"q\\\"q".to_vec()
        ]
    );
    assert!(warnings.is_empty());
    let (words, warnings) = tokens(b"\"end\\\"\n\"q\\z\"");
    assert_eq!(words, [b"end\\".to_vec(), b"q\\z".to_vec()]);
    assert_eq!(
        warnings,
        [
            LightWarning::EscapedQuoteAtEnd {
                of: EntityText::EntityLump,
                line: 1
            },
            LightWarning::UnknownEscape {
                of: EntityText::EntityLump,
                line: 2,
                escape: b'z'
            },
        ]
    );
}

// spec LIGHT-8.10: lines are counted at each newline between tokens and at each comment's,
// not within a quoted string; a quoted string the text ends in stops light.
#[test]
fn an_unclosed_string_names_its_line() {
    let mut parser = Parser::new(b"a\n// c\n\"x\ny\" \"open", EntityText::LightsRad);
    let mut warnings = Vec::new();
    for _ in 0..2 {
        parser.token(&mut warnings).unwrap();
    }
    assert_eq!(
        parser.token(&mut warnings),
        Err(LightError::QuotedEof {
            of: EntityText::LightsRad,
            line: 3
        })
    );
    assert_eq!(
        Parser::new(b"\"\\", EntityText::EntityLump).token(&mut warnings),
        Err(LightError::QuotedEof {
            of: EntityText::EntityLump,
            line: 1
        })
    );
}

/// The entities of `text`.
fn entities(text: &[u8]) -> Result<Vec<Dict>, LightError> {
    Parser::new(text, EntityText::EntityLump).entities(&mut Vec::new())
}

// spec LIGHT-8.10: an entity is a { and pairs to a }; a key has white space taken off its
// front, then while it ends in white space its first byte is taken off.
#[test]
fn entities_are_pairs_between_braces() {
    let dicts = entities(b"{ \" a\" \"1\" \"b \" \"2\" \"c\" \"3\" \"c\" \"4\" }\n{ }").unwrap();
    assert_eq!(dicts.len(), 2);
    assert_eq!(dicts[0].get(b"a"), b"1");
    assert_eq!(
        dicts[0].get(b""),
        b"2",
        "\"b \" loses its b, then its space"
    );
    assert_eq!(dicts[0].get(b"c"), b"4");
    assert_eq!(dicts[0].pairs().len(), 3);
    assert_eq!(
        entities(b"x"),
        Err(LightError::ExpectedBrace {
            found: b"x".to_vec()
        })
    );
    assert_eq!(entities(b"{ \"a\""), Err(LightError::Unclosed));
    assert_eq!(entities(b"{ \"a\" }"), Err(LightError::NoValue));
    assert_eq!(entities(b"{ \"a\" \"1\""), Err(LightError::Unclosed));
}
