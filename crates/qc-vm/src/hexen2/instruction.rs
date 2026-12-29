// SPDX-License-Identifier: GPL-3.0-or-later

//! An instruction of either VM, id's or Hexen II's, from its number.

use qc_progs::hexen2_opcode::Hexen2Opcode;
use qc_progs::opcode::Opcode;
use qc_progs::{Game, Statement};

/// What a statement's opcode number runs as: one of id's opcodes, or for Hexen II one of its
/// own (VM-3.4, H2-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Instruction {
    /// One of id's 66 opcodes.
    Id(Opcode),
    /// One of Hexen II's opcodes past id's.
    Hexen2(Hexen2Opcode),
}

impl Instruction {
    /// The instruction `number` is in `game`'s VM, or `None` for a bad opcode: one above 65
    /// in Quake's and QuakeWorld's (VM-3.4), above 104 in Hexen II's (H2-3.1).
    pub(crate) const fn decode(number: u32, game: Game) -> Option<Self> {
        if let Some(opcode) = Opcode::from_number(number) {
            return Some(Self::Id(opcode));
        }
        match game {
            Game::Quake | Game::QuakeWorld => None,
            Game::Hexen2 => match Hexen2Opcode::from_number(number) {
                Some(opcode) => Some(Self::Hexen2(opcode)),
                None => None,
            },
        }
    }

    /// The number the statement stores.
    pub(crate) const fn number(self) -> u16 {
        match self {
            Self::Id(opcode) => opcode.number(),
            Self::Hexen2(opcode) => opcode.number(),
        }
    }

    /// The operand that holds a jump, read as a signed short: `GOTO`'s a, `IF`'s, `IFNOT`'s,
    /// `OP_SWITCH_F`'s and `OP_CASE`'s b, `OP_CASERANGE`'s c (H2-3.11).
    const fn jump_operand(self) -> Option<Operand> {
        match self {
            Self::Id(Opcode::Goto) => Some(Operand::A),
            Self::Id(Opcode::If | Opcode::IfNot)
            | Self::Hexen2(Hexen2Opcode::SwitchF | Hexen2Opcode::Case) => Some(Operand::B),
            Self::Hexen2(Hexen2Opcode::Caserange) => Some(Operand::C),
            _ => None,
        }
    }

    /// `statement`'s operands as Hexen II's VM reads a version 6 program's,
    /// `PR_ConvertV6Stmts`: each 16-bit operand zero-extended, so a global past slot 32767 is
    /// reached, but for the jump, which `(signed short)` sign-extends back (H2-3.11).
    pub(crate) fn hexen2_v6_operands(self, statement: Statement) -> Statement {
        let jump = self.jump_operand();
        let widen = |operand: Operand, value: i32| {
            if jump == Some(operand) {
                return value;
            }
            i16::try_from(value).map_or(value, |short| i32::from(short.cast_unsigned()))
        };
        Statement {
            a: widen(Operand::A, statement.a),
            b: widen(Operand::B, statement.b),
            c: widen(Operand::C, statement.c),
            ..statement
        }
    }
}

/// A statement's operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operand {
    A,
    B,
    C,
}
