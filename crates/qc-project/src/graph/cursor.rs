// SPDX-License-Identifier: GPL-3.0-or-later

//! A file being read, and how far the reading is.

use std::collections::VecDeque;
use std::path::PathBuf;

use qc_preproc::{FileStart, FteFileReader, cond};

use super::{UTF8_BOM, Via};

/// What the words of a line are, in the file being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Base {
    /// QuakeC: words are ignored.
    Code,
    /// A list-form `progs.src`: the first word is the output, the rest are files.
    Progs { output_seen: bool },
}

#[derive(Debug)]
pub(super) struct Cursor {
    pub(super) path: PathBuf,
    /// The file's name (PRJ-6.7).
    pub(super) name: Option<String>,
    /// The file being compiled while this one is read, FTEQCC's `compilingfile`: the file
    /// itself, or for an `#include`d one the file that included it is read for.
    pub(super) unit: PathBuf,
    /// The name of [`Self::unit`].
    pub(super) unit_name: Option<String>,
    text: Vec<u8>,
    pos: usize,
    line: u32,
    pub(super) entry: Option<usize>,
    pub(super) base: Base,
    pub(super) include_list: Option<u32>,
    /// The conditional blocks open in the file (PRJ-5.5).
    pub(super) conds: cond::CondStack<()>,
    pub(super) in_comment: bool,
    /// In a list, the bytes of a quoted word open at the end of the line read last, and the line
    /// it opened on (QC-23.9).
    pub(super) quote: Option<(Vec<u8>, u32)>,
    /// The bytes that ended the line read last: `\r\n`, `\n`, or none at the end of the text.
    pub(super) ending: &'static [u8],
    pub(super) pending: VecDeque<(String, u32, Via)>,
    /// Under the FTEQCC and GMQCC dialects, the reader of a QuakeC file, which reads it in place
    /// of the lines above (PRJ-5.13, PRJ-5.15).
    pub(super) fte: Option<FteFileReader>,
}

impl Cursor {
    pub(super) fn new(
        path: PathBuf,
        name: Option<String>,
        text: Vec<u8>,
        entry: Option<usize>,
        base: Base,
    ) -> Self {
        Self {
            unit: path.clone(),
            path,
            unit_name: name.clone(),
            name,
            pos: if text.starts_with(UTF8_BOM) {
                UTF8_BOM.len()
            } else {
                0
            },
            text,
            line: 0,
            entry,
            base,
            include_list: None,
            conds: cond::CondStack::default(),
            in_comment: false,
            quote: None,
            ending: b"",
            pending: VecDeque::new(),
            fte: None,
        }
    }

    /// A list-form `progs.src` whose text is `text`, as [`progs_text`] gives it.
    pub(super) fn list(path: PathBuf, name: Option<String>, text: Vec<u8>) -> Self {
        let base = Base::Progs { output_seen: false };
        // Reading starts at the text's start: `new` of no text gives no mark to pass over.
        Self {
            text,
            ..Self::new(path, name, Vec::new(), None, base)
        }
    }

    /// A QuakeC file of a vanilla module, of `bytes`: its text ends at its first NUL byte, as
    /// id's `LoadFile` and the lexer end it (QC-1.1, PRJ-5.1).
    pub(super) fn vanilla(
        path: PathBuf,
        name: Option<String>,
        mut bytes: Vec<u8>,
        entry: Option<usize>,
    ) -> Self {
        if let Some(nul) = bytes.iter().position(|&b| b == 0) {
            bytes.truncate(nul);
        }
        Self::new(path, name, bytes, entry, Base::Code)
    }

    /// A list-form `progs.src` of an FTEQCC or GMQCC module, of `bytes`, read as FTEQCC reads it
    /// (PRJ-4.9).
    pub(super) fn fteqcc_list(path: PathBuf, name: Option<String>, bytes: Vec<u8>) -> Self {
        let base = Base::Progs { output_seen: true };
        let mut cursor = Self::new(path, name, Vec::new(), None, base);
        cursor.fte = Some(FteFileReader::progs(bytes));
        cursor
    }

    /// A QuakeC file of an FTEQCC or GMQCC module, read as FTEQCC reads it from `start`
    /// (PRJ-5.13, PRJ-5.15).
    pub(super) fn fteqcc(
        path: PathBuf,
        name: Option<String>,
        text: Vec<u8>,
        entry: Option<usize>,
        start: FileStart,
    ) -> Self {
        let mut cursor = Self::new(path, name, Vec::new(), entry, Base::Code);
        cursor.fte = Some(FteFileReader::new(text, start));
        cursor
    }

    pub(super) fn taking(&self) -> bool {
        self.conds.taking()
    }

    /// The next line without its line break, with its 1-based number.
    pub(super) fn next_line(&mut self) -> Option<(Vec<u8>, u32)> {
        let rest = self.text.get(self.pos..).filter(|r| !r.is_empty())?;
        let len = rest.iter().position(|b| *b == b'\n');
        let line = rest.get(..len.unwrap_or(rest.len()))?;
        let crlf = len.is_some() && line.ends_with(b"\r");
        self.ending = match (len, crlf) {
            (Some(_), true) => b"\r\n",
            (Some(_), false) => b"\n",
            (None, _) => b"",
        };
        let line = line.strip_suffix(b"\r").unwrap_or(line).to_vec();
        self.pos = match len {
            Some(len) => self.pos.saturating_add(len).saturating_add(1),
            None => self.text.len(),
        };
        self.line = self.line.saturating_add(1);
        Some((line, self.line))
    }
}
