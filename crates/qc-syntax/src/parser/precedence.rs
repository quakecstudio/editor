// SPDX-License-Identifier: GPL-3.0-or-later

//! How tightly each operator binds, in each compiler.

use qc_lexer::Dialect;
use qc_preproc::Priorities;

use super::Parser;
use crate::input::Tok;
use crate::kind::SyntaxKind as K;

/// The operator priorities an expression is read with (FTEF-21.4, FTEF-21.5): QuakeC's,
/// `PR_Expression`'s and FTEQCC's without `flag_cpriority`, in id's numbering, one below
/// FTEQCC's, or FTEQCC's C priorities, in its own numbering. Under both a binary operator of
/// priority `p` takes a right operand of priority `p - 1`, an assignment one of its own, and a
/// unary operand is of [`UNARY_PRIORITY`], below every binary operator. Or GMQCC's
/// `-std=gmqcc` priorities (GMQ-24.1), C's in this numbering but for `**`, at
/// [`UNARY_PRIORITY`] and right-associative, and `<=>`, among the relational operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Precedence {
    /// QuakeC's, `flag_cpriority` off.
    Qc,
    /// C's, `flag_cpriority` on.
    C,
    /// GMQCC's `c_operators` (GMQ-24.1).
    Gmqcc,
}

impl From<Priorities> for Precedence {
    fn from(priorities: Priorities) -> Self {
        match priorities {
            Priorities::Qc => Self::Qc,
            Priorities::C => Self::C,
        }
    }
}

impl Precedence {
    /// `TOP_PRIORITY`: the loosest binary operator priority,
    /// `priority_class[MAX_PRIORITY_CLASSES]`.
    pub(super) const fn top(self) -> u8 {
        match self {
            Self::Qc => 6,
            Self::C | Self::Gmqcc => 13,
        }
    }

    /// `NOT_PRIORITY`, `priority_class[PC_UNARYNOT]`: the priority of the operand of `!`
    /// (QC-15.6) and `~` (FTE-19.4); under C's, [`UNARY_PRIORITY`].
    pub(super) const fn not(self) -> u8 {
        match self {
            Self::Qc => 4,
            Self::C | Self::Gmqcc => UNARY_PRIORITY,
        }
    }

    /// FTEQCC's `TERNARY_PRIORITY`, `priority_class[PC_TERNARY]`: the priority `?:` is read at.
    /// Under QuakeC's it equals the assignment priority and is tighter than `&&` and `||`
    /// (FTE-8.4): `priority_class[PC_TERNARY] = 6; priority_class[PC_STORE] = 6;` and
    /// `priority_class[PC_LOGICAND] = 7;`, one above this numbering, whose `&&` and `||` are 6.
    /// Under C's it is looser than `||` and tighter than the assignments.
    pub(super) const fn ternary(self) -> u8 {
        match self {
            Self::Qc => 5,
            Self::C | Self::Gmqcc => 12,
        }
    }

    /// The priority of `+` and `-` (QC-15.1), `priority_class[PC_ADDSUB]`.
    const fn add(self) -> u8 {
        ADD_PRIORITY
    }

    /// The priority of a binary operator (QC-15.1), from `pr_opcodes`' priority classes. Under
    /// QuakeC's, FTEQCC's operators at the matching vanilla priority (FTE-6, FTE-7, FTE-19.3):
    /// `QCC_PrioritiseOpcodes` puts shifts, `^`, `&` and `|` in the class of `*` and `/`, with
    /// `*^` and `><` (`PC_MULDIV`), and `<=>` in the class of `==` (`PC_EQUALITY`, FTEF-13.24).
    /// Under C's, each class at its C priority (FTEF-21.5).
    pub(super) const fn binary(self, kind: K) -> Option<u8> {
        match self {
            Self::Qc => match kind {
                K::Star
                | K::Slash
                | K::Amp
                | K::Pipe
                | K::Percent
                | K::Caret
                | K::Shr
                | K::Shl
                | K::StarCaret
                | K::Cross => Some(2),
                K::Plus | K::Minus => Some(ADD_PRIORITY),
                K::EqEq
                | K::NotEq
                | K::LessEq
                | K::GreaterEq
                | K::Less
                | K::Greater
                | K::Spaceship => Some(4),
                // `=` and the FTEQCC compound assignments (FTE-6, FTE-19.3) are
                // right-associative at the assignment priority.
                kind if is_assignment(kind) => Some(5),
                K::AndAnd | K::OrOr => Some(6),
                _ => None,
            },
            // `priority_class[PC_MULDIV] = 2; ... priority_class[PC_STORE] = 13;`
            // GMQ-24.1, GMQ-24.3: `**` with the prefix operators, `<=>` with `<`.
            Self::Gmqcc => match kind {
                K::StarCaret => Some(UNARY_PRIORITY),
                K::Spaceship => Some(5),
                _ => Self::C.binary(kind),
            },
            Self::C => match kind {
                K::Star | K::Slash | K::Percent | K::StarCaret | K::Cross => Some(2),
                K::Plus | K::Minus => Some(ADD_PRIORITY),
                K::Shl | K::Shr => Some(4),
                K::Less | K::LessEq | K::Greater | K::GreaterEq => Some(5),
                K::EqEq | K::NotEq | K::Spaceship => Some(6),
                K::Amp => Some(7),
                K::Caret => Some(8),
                K::Pipe => Some(9),
                K::AndAnd => Some(10),
                K::OrOr => Some(11),
                kind if is_assignment(kind) => Some(13),
                _ => None,
            },
        }
    }

    /// Whether a binary operator `kind` is right-associative, its right operand read at its
    /// own priority: `=` and the compound assignments, and under GMQCC `**` (GMQ-24.3).
    pub(super) fn right_associative(self, kind: K) -> bool {
        is_assignment(kind) || (self == Self::Gmqcc && kind == K::StarCaret)
    }
}

/// The priority of `+` and `-` (QC-15.1).
const ADD_PRIORITY: u8 = 3;

/// FTEQCC's `UNARY_PRIORITY`: the operand of a prefix `-`, `+` or of a cast is a term with its
/// postfix forms and no binary operator (FTE-19.4, FTE-19.6).
pub(super) const UNARY_PRIORITY: u8 = 1;

/// Whether a binary operator kind is an assignment (`=` or an FTEQCC compound assignment),
/// so its left operand must be assignable (QC-27.10, FTE-6, FTE-19.3).
pub(super) const fn is_assignment(kind: K) -> bool {
    matches!(
        kind,
        K::Eq
            | K::PlusEq
            | K::MinusEq
            | K::StarEq
            | K::SlashEq
            | K::AndEq
            | K::OrEq
            | K::AndNotEq
            | K::SetBits
            | K::ClearBits
            | K::CaretEq
            | K::ShlEq
            | K::ShrEq
    )
}

impl Parser<'_> {
    /// The operator priorities at the current token (FTEF-21.4): under GMQCC its own
    /// (GMQ-24.1), under an FTEQCC dialect those `QCC_PrioritiseOpcodes` set last, else
    /// QuakeC's.
    pub(super) fn precedence(&self) -> Precedence {
        if self.dialect == Dialect::Gmqcc {
            Precedence::Gmqcc
        } else if self.fteqcc() {
            Precedence::from(self.flags_ahead(0).priorities())
        } else {
            Precedence::Qc
        }
    }

    /// The priority of `tok` as a binary operator after an operand. In an FTEQCC dialect a
    /// negative number literal there is also one (FTE-19.5): FTEQCC's `QCC_PR_RefExpression`
    /// "work[s] around (4-3) being parsed as 4 -3 with no operator between" by reading it as
    /// `+` and the negative number, at the priority of `+`.
    pub(super) fn operator_priority(&self, tok: &Tok) -> Option<u8> {
        let precedence = self.precedence();
        precedence.binary(tok.kind).or_else(|| {
            let negative = tok.kind == K::FloatLit && tok.text.starts_with('-');
            (self.fteqcc() && negative).then_some(precedence.add())
        })
    }
}
