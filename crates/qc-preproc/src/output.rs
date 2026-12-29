// SPDX-License-Identifier: GPL-3.0-or-later

//! What the preprocessor gives back for a file: its tokens, where each came from, and the problems
//! found.

use qc_lexer::{Code, TokenKind};
use qc_progs::OpcodeTarget;

use super::build_file::{BuildFile, FileKind};
use super::compiler_flags::FlagEdit;
use super::forced_crc::ForcedCrc;
use super::frame_rate::FrameRate;
use super::fte_keywords::KeywordEdit;
use super::fte_warning::WarningSettings;
use super::source::FileSpan;

/// One macro expansion: which macro, where it was used, and the use it sits inside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Expansion {
    /// The macro's name.
    pub name: String,
    /// The use: the macro's name, through the closing `)` for a function-like macro.
    pub use_span: FileSpan,
    /// The macro's name in its `#define`.
    pub definition: FileSpan,
    /// The expansion the use itself came from, when the use was produced by another macro.
    pub parent: Option<ExpansionId>,
}

/// Index of an `Expansion` in `Preprocessor::expansions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExpansionId(usize);

impl ExpansionId {
    /// The id of the expansion at `index` in `Preprocessor::expansions`.
    pub(crate) const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its index in the preprocessor's table of expansions.
    #[must_use]
    pub(crate) const fn index(self) -> usize {
        self.0
    }
}

/// A token after preprocessing.
#[derive(Clone, Debug, PartialEq)]
pub struct PpToken {
    /// What it is. A resolved frame macro reference is a [`TokenKind::Float`]; one that
    /// could not be resolved stays a [`TokenKind::FrameRef`], and its error is reported.
    pub kind: TokenKind,
    /// Where its text is: in the source for an ordinary token or a macro argument, in the
    /// `#define` for a token of a macro body (QC-9.7).
    pub span: FileSpan,
    /// The expansion that produced it, if any.
    pub expansion: Option<ExpansionId>,
    /// Its text when that is not the bytes at [`PpToken::span`]: a token `##` pasted, a string
    /// `#` made, or a built-in constant's value (FTEF-14.14, FTEF-14.31, FTEF-14.82).
    pub spelling: Option<String>,
    /// In an expansion, the span of the token of the same expansion that the expansion's text
    /// has right before this one with nothing between them, if any (QC-9.16). Always `None`
    /// for a token of no expansion, whose place in the source says what it touches
    /// ([`PpToken::touches`]).
    pub follows: Option<FileSpan>,
}

impl PpToken {
    /// Whether this token comes right after `last`, with nothing between them, in the text the
    /// compiler reads (QC-9.16): two tokens of no expansion that touch in the source, or two
    /// of one expansion, this one [`PpToken::follows`] `last`. A token of an expansion never
    /// touches one of another expansion or of none, nor one that came to stand before it
    /// because the tokens between them expanded to nothing.
    #[must_use]
    pub fn touches(&self, last: &Self) -> bool {
        match self.expansion {
            None => {
                last.expansion.is_none()
                    && last.span.file == self.span.file
                    && last.span.span.end == self.span.span.start
            }
            Some(_) => last.expansion == self.expansion && self.follows == Some(last.span),
        }
    }
}

/// A preprocessor or lexical error or warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Its code (QCD-1.1).
    pub code: Code,
    /// The message, with the names filled in.
    pub message: String,
    /// The primary span (QCD-1.3).
    pub span: FileSpan,
}

/// The tokens of one source file, its includes expanded, and the diagnostics found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileOutput {
    /// The tokens the parser reads, in order.
    pub tokens: Vec<PpToken>,
    /// Lexical and preprocessor diagnostics.
    pub diagnostics: Vec<Diagnostic>,
    /// In an FTEQCC dialect, each `#pragma autoproto [N]` in the file: the index of the first
    /// token after it, whether it asks for autoprototyping, and the directive's span
    /// (FTEF-12.18).
    pub autoproto: Vec<(usize, bool, FileSpan)>,
    /// In an FTEQCC dialect, FTEQCC's warning settings where the file starts, at token 0, and
    /// after each `#pragma warning` that changes them: the index of the first token after it and
    /// the settings from there on (FTEF-14.63), for the warnings the parser and the semantic
    /// model report.
    pub warnings: Vec<(usize, WarningSettings)>,
    /// In an FTEQCC dialect, the compiler flags the lexer, the parser and the semantic model read
    /// where the file starts, at token 0, and each change a `#pragma flag`, `noref`, `nosave` or
    /// `defaultstatic` makes to them: the index of the first token after it and the change, which
    /// sets only what the pragma names (FTEF-12.6, FTEF-12.12, FTEF-21.1, FTEF-21.14), for a
    /// parser that lexes the tokens' text again.
    pub flags: Vec<(usize, FlagEdit)>,
    /// In an FTEQCC dialect, the keywords the parser reads where the file starts, at token 0, and
    /// each change a `#pragma keyword`, `#pragma flag` or `#pragma TARGET` makes to them: the
    /// index of the first token after it and the change, which sets only what the pragma names
    /// (FTEF-20.17).
    pub keywords: Vec<(usize, KeywordEdit)>,
    /// In an FTEQCC dialect, the output target and the opcodes it has where the file starts, at
    /// token 0, and after each `#pragma TARGET` and `#pragma opcode`: the index of the first token
    /// after it and the target from there on (FTEF-25), which the check stage reads.
    pub targets: Vec<(usize, OpcodeTarget)>,
    /// In an FTEQCC dialect, `qcc_framerate` where the file starts, at token 0, and after each
    /// `#pragma framerate`: the index of the first token after it and the rate from there on
    /// (FTEF-14.88), which the check stage reads.
    pub frame_rates: Vec<(usize, FrameRate)>,
    /// In an FTEQCC dialect, where FTEQCC's messages say a token is: from the token at each
    /// index on, the file's name, `s_filen`, and how far `pr_source_line` is from the token's
    /// line, which `#pragma file` and `#pragma line` change (FTEF-14.32, FTEF-14.43).
    pub places: Vec<(usize, Vec<u8>, i64)>,
    /// In an FTEQCC dialect, each `#merge` the file runs: the index of the first token after it,
    /// the progs it read and the directive's span (FTEF-14.93).
    pub merges: Vec<(usize, BuildFile, FileSpan)>,
    /// In an FTEQCC dialect, the files the file adds to the zip after the progs, in the order
    /// it adds them: each `#datafile`'s (FTEF-14.94) and each file an `#include` reads
    /// (FTEF-21.40).
    pub embedded: Vec<(FileKind, BuildFile)>,
    /// In an FTEQCC dialect, what FTEQCC prints as it reads the file, each with the index of the
    /// first token after it: each `#message`, and each use of a macro with parameters under
    /// `debugmacros` (FTEF-21.44, FTEF-21.45).
    pub printed: Vec<(usize, Vec<u8>)>,
    /// In an FTEQCC dialect, each `#forcecrc` and `#pragma forcecrc` the file runs: the index of
    /// the first token after it and the CRC it forces (FTEF-12.5).
    pub forced_crcs: Vec<(usize, ForcedCrc)>,
}
