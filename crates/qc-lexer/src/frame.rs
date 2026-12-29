// SPDX-License-Identifier: GPL-3.0-or-later

//! The commands that start with `$`, such as `$frame`, which name a model's frames.

use qc_diag::{Code, Span};

use super::dialect::is_fteqcc_whitespace;
use super::token::{FrameCommand, FrameName, TokenKind};
use super::{Lexer, QC_MAX_FRAME_NAME};

/// The `$` commands `qcc` skips with the rest of their line (QC-8.4).
const IGNORED_COMMANDS: [&str; 6] = ["cd", "origin", "base", "flags", "scale", "skin"];

/// A `$` command word (QC-8.2, QC-8.4), with FTEQCC's further ones (FTEF-18.16); any other word
/// is a frame macro reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DollarCommand {
    /// `$frame`, and FTEQCC's `$framesave`: frame names follow.
    Frame,
    /// A model command skipped with its operands (QC-8.4).
    Ignored,
    /// FTEQCC's `$flush`.
    Flush,
    /// FTEQCC's `$frame_reset`.
    FrameReset,
    /// FTEQCC's `$framevalue N`.
    FrameValue,
    /// FTEQCC's `$framerestore NAME`.
    FrameRestore,
    /// FTEQCC's `$modelname NAME`.
    ModelName,
}

impl DollarCommand {
    /// The command `word` names, FTEQCC's only under `fteqcc`.
    pub(super) fn from_word(word: &str, fteqcc: bool) -> Option<Self> {
        let command = match word {
            "frame" => return Some(Self::Frame),
            _ if IGNORED_COMMANDS.contains(&word) => return Some(Self::Ignored),
            "framesave" => Self::Frame,
            "flush" => Self::Flush,
            "frame_reset" => Self::FrameReset,
            "framevalue" => Self::FrameValue,
            "framerestore" => Self::FrameRestore,
            "modelname" => Self::ModelName,
            _ => return None,
        };
        fteqcc.then_some(command)
    }
}

impl Lexer<'_> {
    /// A `$` command or frame macro reference (QC-8).
    ///
    /// In an FTEQCC dialect the word after the `$` is read as `QCC_PR_LexGrab` reads it: it
    /// must follow the `$` at once, and it ends where FTEQCC's frame macro names end
    /// (FTEF-18.13); `$framesave` is `$frame` (FTEF-18.14), the further commands of FTEF-18.16
    /// are tokens of their own, and an ignored command takes only the words after it.
    pub(super) fn dollar(&mut self) {
        let start = self.pos;
        self.bump(1);
        let fteqcc = self.dialect.has_fteqcc_extensions();
        let word = if fteqcc {
            // `if (qcc_iswhite(*pr_file_p)) QCC_PR_ParseError (ERR_BADFRAMEMACRO, "hanging $");`
            let white = self.peek(0).is_some_and(is_fteqcc_whitespace);
            if white { None } else { self.macro_name() }
        } else {
            self.word()
        };
        let Some(word) = word else {
            self.error(Code::E0107, "hanging $", Span::new(start, self.pos));
            return;
        };
        self.check_length(word.len(), word);
        let command = self.word_text(word);
        let Some(known) = DollarCommand::from_word(&command, fteqcc) else {
            self.push(TokenKind::FrameRef(command), start);
            return;
        };
        match known {
            DollarCommand::Frame => self.frames(start),
            DollarCommand::Ignored => {
                if fteqcc {
                    // `while (QCC_PR_LexMacroName ()) ;`: the words, up to the first that
                    // ends at once.
                    while self.macro_name().is_some() {}
                } else {
                    // QC-27.14: the rest of the line goes, `,` and `;` included.
                    while self.peek(0).is_some_and(|b| b != b'\n') {
                        self.bump(1);
                    }
                }
            }
            DollarCommand::Flush | DollarCommand::FrameReset => {
                while self.macro_name().is_some() {}
                let command = if known == DollarCommand::Flush {
                    FrameCommand::Flush
                } else {
                    FrameCommand::Reset
                };
                self.push(TokenKind::FrameCommand(command), start);
            }
            DollarCommand::FrameValue => {
                let command = FrameCommand::Value(self.frame_operand());
                self.push(TokenKind::FrameCommand(command), start);
            }
            DollarCommand::FrameRestore => {
                let command = FrameCommand::Restore(self.frame_operand());
                self.push(TokenKind::FrameCommand(command), start);
            }
            DollarCommand::ModelName => {
                let command = FrameCommand::ModelName(self.frame_operand());
                self.push(TokenKind::FrameCommand(command), start);
            }
        }
    }

    /// The word after `$framevalue`, `$framerestore` or `$modelname` (FTEF-18.16), read by
    /// `QCC_PR_LexMacroName`; empty when there is none.
    fn frame_operand(&mut self) -> String {
        self.macro_name()
            .map_or_default(|span| self.word_text(span))
    }

    /// The next name of a `$frame` line: `PR_SimpleGetToken`'s word (QC-8.1), or in an FTEQCC
    /// dialect `QCC_PR_LexMacroName`'s (FTEF-18.13), where a `,` or `;` is an empty word.
    fn frame_word(&mut self) -> Option<Span> {
        if !self.dialect.has_fteqcc_extensions() {
            return self.word();
        }
        if let Some(span) = self.macro_name() {
            return Some(span);
        }
        matches!(self.peek(0), Some(b',' | b';')).then(|| Span::new(self.pos, self.pos))
    }

    /// The names of a `$frame` line (QC-8.2), with the errors of QC-27.5 and the warning of
    /// QC-27.6.
    fn frames(&mut self, start: usize) {
        let mut names = Vec::new();
        while let Some(span) = self.frame_word() {
            if span.is_empty() {
                self.bump(1);
                self.error(
                    Code::E0503,
                    "`,` or `;` in a $frame list",
                    Span::new(span.start, self.pos),
                );
                continue;
            }
            self.check_length(span.len(), span);
            let name = self.word_text(span);
            if name.len() > QC_MAX_FRAME_NAME {
                self.error(
                    Code::W0101,
                    "frame name longer than 15 bytes; id's qcc cannot look it up",
                    span,
                );
            }
            names.push(FrameName { name, span });
        }
        self.push(TokenKind::Frames(names), start);
    }
}
