// SPDX-License-Identifier: GPL-3.0-or-later

//! What the lexer gives back: tokens, their kinds, and the whole result.

use qc_diag::{Diagnostic, Span};

use super::punct::Punct;

/// One frame name on a `$frame` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameName {
    /// The name as written.
    pub name: String,
    /// Where it is.
    pub span: Span,
}

/// What a token is.
#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    /// A name (QC-3.1). Keywords are names too (QC-3.2).
    Name(String),
    /// A float literal, its value rounded to 32 bits (QC-4.1).
    Float(f32),
    /// A vector literal (QC-5.1).
    Vector([f32; 3]),
    /// A string literal's contents, escapes replaced (QC-6.2).
    String(Vec<u8>),
    /// A punctuation token (QC-7.1).
    Punct(Punct),
    /// `$word`: a frame macro reference, the word without the `$` (QC-8.5).
    FrameRef(String),
    /// `$frame` and the names after it on its line (QC-8.2), or FTEQCC's `$framesave`
    /// (FTEF-18.14).
    Frames(Vec<FrameName>),
    /// One of FTEQCC's further `$` commands, which change the frame numbering (FTEF-18.16).
    FrameCommand(FrameCommand),
}

/// An FTEQCC `$` command that changes how the next frame names are numbered (FTEF-18.16):
/// `QCC_PR_LexGrab`'s cases beyond `$frame` and the ignored model commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameCommand {
    /// `$flush`: the next frame name is numbered 0 again.
    Flush,
    /// `$frame_reset`: every frame macro is forgotten and the next is numbered 0.
    Reset,
    /// `$framevalue N`: the next frame name is numbered `N`, the word read with `atoi`.
    Value(String),
    /// `$framerestore NAME`: the next frame name is numbered as the macro `NAME` is.
    Restore(String),
    /// `$modelname NAME`: a new model, whose name becomes a frame macro of its own.
    ModelName(String),
}

/// A token and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    /// What it is.
    pub kind: TokenKind,
    /// Its bytes in the source, delimiters and the `$` included.
    pub span: Span,
    /// Whether only whitespace stands between the start of its line and the token, so a `#`
    /// token may start a directive (QC-9.1).
    pub line_start: bool,
}

/// The tokens of one file and the diagnostics found while lexing it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lexed {
    /// The tokens in source order. Spans are increasing and do not overlap.
    pub tokens: Vec<Token>,
    /// Diagnostics in source order.
    pub diagnostics: Vec<Diagnostic>,
}
