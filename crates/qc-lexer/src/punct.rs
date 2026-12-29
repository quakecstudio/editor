// SPDX-License-Identifier: GPL-3.0-or-later

//! Operators and other punctuation: the spellings of each dialect, and reading one.

use qc_diag::{Code, Span};

use super::Lexer;
use super::dialect::Dialect;
use super::flags::LexFlag;
use super::token::TokenKind;

/// A punctuation token, in the order the lexer tries them (QC-7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Punct {
    /// `&&`
    AndAnd,
    /// `||`
    OrOr,
    /// `<=`
    LessEq,
    /// `>=`
    GreaterEq,
    /// `==`
    EqEq,
    /// `!=`
    NotEq,
    /// `;`
    Semicolon,
    /// `,`
    Comma,
    /// `!`
    Not,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `-`
    Minus,
    /// `+`
    Plus,
    /// `=`
    Eq,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `...`
    Ellipsis,
    /// `.`
    Dot,
    /// `<`
    Less,
    /// `>`
    Greater,
    /// `#`
    Hash,
    /// `&`
    And,
    /// `|`
    Or,
    /// `++` (FTEQCC, FTE-5).
    PlusPlus,
    /// `--` (FTEQCC, FTE-5).
    MinusMinus,
    /// `+=` (FTEQCC, FTE-6).
    PlusEq,
    /// `-=` (FTEQCC, FTE-6).
    MinusEq,
    /// `*=` (FTEQCC, FTE-6).
    StarEq,
    /// `/=` (FTEQCC, FTE-6).
    SlashEq,
    /// `%` (FTEQCC, FTE-7).
    Percent,
    /// `?` (FTEQCC, FTE-8).
    Question,
    /// `:` (FTEQCC, FTE-8).
    Colon,
    /// `->` (FTEQCC, FTE-19.2): member access, read as `.`.
    Arrow,
    /// `~` (FTEQCC, FTE-19.4): bitwise not.
    Tilde,
    /// `&=` (FTEQCC, FTE-19.1).
    AndEq,
    /// `|=` (FTEQCC, FTE-19.1).
    OrEq,
    /// `&~=` (FTEQCC, FTE-19.1): clear the bits of the right side.
    AndNotEq,
    /// `(+)` (FTEQCC, FTE-19.2): read as `|=`.
    SetBits,
    /// `(-)` (FTEQCC, FTE-19.2): read as `&~=`.
    ClearBits,
    /// `^` (FTEQCC, FTE-19.1): bitwise exclusive or.
    Caret,
    /// `^=` (FTEQCC, FTE-19.1).
    CaretEq,
    /// `>>` (FTEQCC, FTE-19.1): shift right.
    Shr,
    /// `>>=` (FTEQCC, FTE-19.1).
    ShrEq,
    /// `<<` (FTEQCC, FTE-19.1): shift left.
    Shl,
    /// `<<=` (FTEQCC, FTE-19.1).
    ShlEq,
    /// `::` (FTEQCC, FTEF-13.1): a class member's scope, `Class::member`.
    ColonColon,
    /// `..` (FTEQCC, FTEF-18.18, FTEF-18.10): a range, `[++ a .. b]` and `case a .. b:`.
    DotDot,
    /// `<=>` (FTEQCC, FTEF-13.24): a three-way comparison.
    Spaceship,
    /// `*^` (FTEQCC, FTEF-13.24): a power; `**` under FTEQCC's `ssp` flag.
    StarCaret,
    /// `><` (FTEQCC, FTEF-13.24): a vector cross product.
    Cross,
    /// `@` (FTEQCC, FTEF-13.24).
    At,
    /// `^^` (FTEQCC, FTEF-13.24): a logical exclusive or.
    CaretCaret,
}

impl Punct {
    /// Every vanilla punctuation token in the order the lexer tries them, id's
    /// `pr_punctuation`.
    ///
    /// Implements QC-7.1: the first entry that matches the input wins.
    pub const ALL: [Self; 27] = [
        Self::AndAnd,
        Self::OrOr,
        Self::LessEq,
        Self::GreaterEq,
        Self::EqEq,
        Self::NotEq,
        Self::Semicolon,
        Self::Comma,
        Self::Not,
        Self::Star,
        Self::Slash,
        Self::LParen,
        Self::RParen,
        Self::Minus,
        Self::Plus,
        Self::Eq,
        Self::LBracket,
        Self::RBracket,
        Self::LBrace,
        Self::RBrace,
        Self::Ellipsis,
        Self::Dot,
        Self::Less,
        Self::Greater,
        Self::Hash,
        Self::And,
        Self::Or,
    ];

    /// FTEQCC's `pr_punctuation[]`, every punctuation token in the order `QCC_PR_LexPunctuation`
    /// tries them, the first that matches the input winning (FTEF-13.24): "longer symbols must
    /// be before a shorter partial match". `->`, `(+)` and `(-)` are read as `.`, `|=` and `&~=`
    /// by `pr_punctuationremap[]`, which the parser does (FTE-19.2).
    pub(crate) const FTEQCC_TABLE: [Self; 56] = [
        Self::AndAnd,
        Self::OrOr,
        Self::Spaceship,
        Self::LessEq,
        Self::GreaterEq,
        Self::EqEq,
        Self::NotEq,
        Self::SlashEq,
        Self::StarEq,
        Self::PlusEq,
        Self::MinusEq,
        Self::SetBits,
        Self::ClearBits,
        Self::OrEq,
        Self::AndNotEq,
        Self::AndEq,
        Self::PlusPlus,
        Self::MinusMinus,
        Self::Arrow,
        Self::CaretEq,
        Self::ColonColon,
        Self::Semicolon,
        Self::Comma,
        Self::Not,
        Self::StarCaret,
        Self::Star,
        Self::Slash,
        Self::LParen,
        Self::RParen,
        Self::Minus,
        Self::Plus,
        Self::Eq,
        Self::LBracket,
        Self::RBracket,
        Self::LBrace,
        Self::RBrace,
        Self::Ellipsis,
        Self::DotDot,
        Self::Dot,
        Self::Cross,
        Self::ShlEq,
        Self::Shl,
        Self::Less,
        Self::ShrEq,
        Self::Shr,
        Self::Greater,
        Self::Question,
        Self::Hash,
        Self::At,
        Self::And,
        Self::Or,
        Self::Percent,
        Self::CaretCaret,
        Self::Caret,
        Self::Tilde,
        Self::Colon,
    ];

    /// The token's text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AndAnd => "&&",
            Self::OrOr => "||",
            Self::LessEq => "<=",
            Self::GreaterEq => ">=",
            Self::EqEq => "==",
            Self::NotEq => "!=",
            Self::Semicolon => ";",
            Self::Comma => ",",
            Self::Not => "!",
            Self::Star => "*",
            Self::Slash => "/",
            Self::LParen => "(",
            Self::RParen => ")",
            Self::Minus => "-",
            Self::Plus => "+",
            Self::Eq => "=",
            Self::LBracket => "[",
            Self::RBracket => "]",
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::Ellipsis => "...",
            Self::Dot => ".",
            Self::Less => "<",
            Self::Greater => ">",
            Self::Hash => "#",
            Self::And => "&",
            Self::Or => "|",
            Self::PlusPlus => "++",
            Self::MinusMinus => "--",
            Self::PlusEq => "+=",
            Self::MinusEq => "-=",
            Self::StarEq => "*=",
            Self::SlashEq => "/=",
            Self::Percent => "%",
            Self::Question => "?",
            Self::Colon => ":",
            Self::Arrow => "->",
            Self::Tilde => "~",
            Self::AndEq => "&=",
            Self::OrEq => "|=",
            Self::AndNotEq => "&~=",
            Self::SetBits => "(+)",
            Self::ClearBits => "(-)",
            Self::Caret => "^",
            Self::CaretEq => "^=",
            Self::Shr => ">>",
            Self::ShrEq => ">>=",
            Self::Shl => "<<",
            Self::ShlEq => "<<=",
            Self::ColonColon => "::",
            Self::DotDot => "..",
            Self::Spaceship => "<=>",
            Self::StarCaret => "*^",
            Self::Cross => "><",
            Self::At => "@",
            Self::CaretCaret => "^^",
        }
    }
}

impl Lexer<'_> {
    /// Punctuation (QC-7.1), or an unknown byte (QC-7.2), which is skipped.
    ///
    /// In an FTEQCC dialect the punctuation is FTEQCC's table in its order
    /// (`Punct::FTEQCC_TABLE`, FTEF-13.24), so `++`, `+=` and the rest win the longest match
    /// over `+`, `-`, `*` and `/` (FTE-5 to FTE-8).
    pub(super) fn punctuation(&mut self) {
        let start = self.pos;
        let rest = self.text.get(start..).unwrap_or_default();
        let fteqcc = self.dialect.has_fteqcc_extensions();
        // GMQ-24.2: under GMQCC `**` is always the one operator, with no warning.
        if self.dialect == Dialect::Gmqcc && rest.starts_with(b"**") {
            self.bump(2);
            self.push(TokenKind::Punct(Punct::StarCaret), start);
            return;
        }
        if fteqcc && self.flags.has(LexFlag::Ssp) && rest.starts_with(b"**") {
            // FTEF-12.12: `strcpy (pr_token, "*^");` with F321's warning.
            self.bump(2);
            self.error(
                Code::W0118,
                "** is unsafe around pointers, use *^ instead.",
                Span::new(start, self.pos),
            );
            self.push(TokenKind::Punct(Punct::StarCaret), start);
            return;
        }
        let table: &[Punct] = if fteqcc {
            &Punct::FTEQCC_TABLE
        } else {
            &Punct::ALL
        };
        let found = table
            .iter()
            .copied()
            .find(|p| rest.starts_with(p.as_str().as_bytes()));
        if let Some(punct) = found {
            self.bump(punct.as_str().len());
            self.push(TokenKind::Punct(punct), start);
        } else {
            self.bump(1);
            // FTEF-13.15: `QCC_PR_ParseWarning (ERR_UNKNOWNPUCTUATION, "Unknown punctuation:
            // '\\x%x'", *pr_file_p);`.
            let message = if fteqcc {
                let byte = rest.first().copied().unwrap_or(0);
                format!("Unknown punctuation: '\\x{byte:x}'")
            } else {
                "Unknown punctuation".to_owned()
            };
            self.error(Code::E0105, message, Span::new(start, self.pos));
        }
    }
}
