// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/translate.c, PO_Merge, PO_AddText, PO_GetText

//! The files that have a program's texts in another language, as gettext writes them: `.po` text and
//! `.mo` tables (FTEBI-51.4).

use std::collections::BTreeMap;

use qs_bytes::cursor::Cursor;
use qs_bytes::unicode::{Encoding, Markup, unicode_encode, utf8_decode};

use super::parse::c_string;

/// `sizeof(msgid)`, the most bytes a text has with its ending 0.
const LONGEST: usize = 32768;
/// The room that `PO_AddText` gives one character.
const CHARACTER: usize = 64;

/// `struct po_s`: texts, each with what it is in the player's language.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Translations(BTreeMap<Vec<u8>, Vec<u8>>);

impl Translations {
    /// `PO_GetText`: `text` in the player's language, when a file has it.
    #[must_use]
    pub(crate) fn of(&self, text: &[u8]) -> Option<&[u8]> {
        self.0.get(text).map(Vec::as_slice)
    }

    /// `PO_Merge`: adds the texts of `file`, for a program that reads `encoding`. A text that an
    /// earlier file has too is as this one says.
    pub(crate) fn read(&mut self, file: &[u8], encoding: Encoding) {
        match Table::of(file) {
            Some(table) => {
                for (text, translated) in table.texts() {
                    self.add(text, translated, encoding);
                }
            }
            None => self.read_text(file, encoding),
        }
    }

    fn read_text(&mut self, file: &[u8], encoding: Encoding) {
        let mut file = Cursor { text: file, at: 0 };
        let mut text = Vec::new();
        while file.at < file.text.len() {
            file.skip_blanks();
            if file.peek(0) == b'#' {
                file.skip_line();
            } else if file.takes_word(b"msgid") {
                text = file.strings();
            } else if file.takes_word(b"msgstr") {
                let translated = file.strings();
                if !text.is_empty() && !translated.is_empty() {
                    self.add(&text, &translated, encoding);
                }
            } else {
                file.skip(1);
                file.skip_line();
            }
        }
    }

    /// `PO_AddText`: the files are UTF-8, whatever the program reads.
    fn add(&mut self, text: &[u8], translated: &[u8], encoding: Encoding) {
        let translated = match encoding {
            Encoding::Utf8 => translated.to_vec(),
            Encoding::Quake | Encoding::Latin | Encoding::Utf8Forced => {
                let mut left = translated;
                let mut out = Vec::new();
                while !left.is_empty() {
                    let (code, taken, _) = utf8_decode(left);
                    left = left.get(taken.max(1)..).unwrap_or_default();
                    out.extend(
                        unicode_encode(code, CHARACTER, encoding, Markup::On).unwrap_or_default(),
                    );
                }
                out
            }
        };
        self.0.insert(text.to_vec(), translated);
    }
}

/// How a `.po` file is read.
trait PoText {
    fn skip_blanks(&mut self);
    fn skip_line(&mut self);
    fn takes_word(&mut self, word: &[u8]) -> bool;
    fn strings(&mut self) -> Vec<u8>;
}

impl PoText for Cursor<'_> {
    fn skip_blanks(&mut self) {
        while matches!(self.peek(0), b' ' | b'\n' | b'\r' | b'\t') {
            self.skip(1);
        }
    }

    fn skip_line(&mut self) {
        while !matches!(self.peek(0), 0 | b'\n') {
            self.skip(1);
        }
    }

    /// Whether `word` and a blank are next, which are then read.
    fn takes_word(&mut self, word: &[u8]) -> bool {
        let rest = self.text.get(self.at..).unwrap_or_default();
        let is_next = rest
            .strip_prefix(word)
            .is_some_and(|rest| matches!(rest, [b' ' | b'\t' | b'\r' | b'\n', ..]));
        if is_next {
            self.skip(word.len());
        }
        is_next
    }

    /// The quoted strings that are next, as one.
    fn strings(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            self.skip_blanks();
            if self.peek(0) != b'"' {
                return out;
            }
            self.skip(1);
            out.extend(c_string(self, LONGEST.saturating_sub(out.len())));
        }
    }
}

/// A `.mo` file, whose numbers are in the byte order of the machine that wrote it. FTE reads its
/// own.
struct Table<'f> {
    file: &'f [u8],
    count: usize,
    texts: usize,
    translated: usize,
}

impl<'f> Table<'f> {
    const MAGIC: usize = 0x9504_12de;
    /// Where the header has the number of texts, their table and the one of the translations.
    const COUNT: usize = 8;
    const TEXTS: usize = 12;
    const TRANSLATED: usize = 16;
    /// `sizeof(*moheader)`.
    const HEADER: usize = 20;
    /// The bytes of an entry of a table: how long the text is, and where.
    const ENTRY: usize = 8;
    /// Where an entry has that.
    const PLACE: usize = 4;

    fn of(file: &'f [u8]) -> Option<Self> {
        let number = |at| Self::number(file, at);
        (file.len() >= Self::HEADER && number(0)? == Self::MAGIC).then_some(())?;
        Some(Self {
            file,
            count: number(Self::COUNT)?,
            texts: number(Self::TEXTS)?,
            translated: number(Self::TRANSLATED)?,
        })
    }

    fn number(file: &[u8], at: usize) -> Option<usize> {
        let bytes = file.get(at..)?.first_chunk()?;
        usize::try_from(u32::from_le_bytes(*bytes)).ok()
    }

    /// Each text and its translation, as far as the file has them.
    fn texts(&self) -> impl Iterator<Item = (&'f [u8], &'f [u8])> {
        let (file, texts, translated) = (self.file, self.texts, self.translated);
        let text = move |table: usize, entry: usize| {
            let entry = table.checked_add(entry.checked_mul(Self::ENTRY)?)?;
            let place = Self::number(file, entry.checked_add(Self::PLACE)?)?;
            file.get(place..)?.split(|byte| *byte == 0).next()
        };
        (0..self.count)
            .map_while(move |entry| Some((text(texts, entry)?, text(translated, entry)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::Translations;
    use qs_bytes::unicode::Encoding;

    fn read(file: &[u8], encoding: Encoding) -> Translations {
        let mut texts = Translations::default();
        texts.read(file, encoding);
        texts
    }

    // spec FTEBI-51.4: a `.po` file has each text and its translation, in one string or in more; one
    // with no translation is left as it is
    #[test]
    fn a_po_file_has_texts_with_their_translations() {
        let file = b"# a comment msgid \"no\"\nmsgid \"\"\nmsgstr \"header\"\n\
            msgid \"one\"\nmsgstr \"ein\" \"s\\n\"\n\njunk\nmsgid \"two\"\nmsgstr \"\"\n\
            msgid\n\"th\"\n\"ree\"\nmsgstr \"d\\\"rei\"";
        let texts = read(file, Encoding::Utf8);
        assert_eq!(texts.of(b"one"), Some(&b"eins\n"[..]));
        assert_eq!(texts.of(b"three"), Some(&b"d\"rei"[..]));
        for none in [&b""[..], b"two", b"no", b"four"] {
            assert_eq!(texts.of(none), None);
        }
    }

    // spec FTEBI-51.4: a later file says how a text is, and the texts are in the program's characters
    #[test]
    fn a_later_file_wins() {
        let mut texts = read(b"msgid \"a\" msgstr \"b\"", Encoding::Latin);
        texts.read("msgid \"a\" msgstr \"\u{fc}\"".as_bytes(), Encoding::Latin);
        assert_eq!(texts.of(b"a"), Some(&b"\xfc"[..]));
    }

    // spec FTEBI-51.4: a `.mo` file is the same as a table; one that ends too soon has the texts
    // before that
    #[test]
    fn a_mo_file_is_a_table() {
        let mut file = Vec::new();
        for number in [0x9504_12de_u32, 0, 3, 20, 44, 1, 68, 1, 70, 9, 900] {
            file.extend(number.to_le_bytes());
        }
        for number in [1_u32, 72, 1, 74, 0, 0] {
            file.extend(number.to_le_bytes());
        }
        file.extend(b"a\0b\0c\0d\0");
        let texts = read(&file, Encoding::Utf8);
        assert_eq!(texts.of(b"a"), Some(&b"c"[..]));
        assert_eq!(texts.of(b"b"), Some(&b"d"[..]));
        assert_eq!(texts.0.len(), 2);
        assert_eq!(
            read(&0x9504_12de_u32.to_le_bytes(), Encoding::Utf8).0.len(),
            0
        );
    }
}
