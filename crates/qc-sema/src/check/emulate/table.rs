// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_StatementFlags

//! What each opcode is replaced by on a target that lacks it.

use qc_progs::Op;

use crate::check::Value;
use crate::check::etype::Etype;
use crate::check::opcodes::row;

/// How an opcode the target lacks is emulated (FTEF-27.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emulation {
    /// Convert the right operand with the first opcode, then emit the second.
    ConvertRight(Op, Op),
    /// Convert the left operand with the first opcode, then emit the second.
    ConvertLeft(Op, Op),
    /// Call the helper the program defines with one of these names, else warn "NAME function
    /// not defined: cannot emulate WHAT", NAME the first, and refuse the opcode.
    Helper(&'static [&'static str], &'static str),
    /// Emit these opcodes on the operands in turn, the last giving the value; each is emitted
    /// or emulated in turn. For `%` when no `mod` function is defined (FTEF-27.27).
    Expand(&'static [Op]),
    /// A 64-bit `==` or `!=` word by word: the first opcode on the operands' low words, then
    /// on their high words, each cast to `int`, joined by the second (FTEF-27.13).
    Words(Op, Op),
    /// `a % b` as `a - b * (a / b)`: the division, the floor (`d | d`) for a float one, the
    /// product of `b` and the quotient and the difference from `a`, each emitted in turn, when
    /// the program defines no function of the name given (`QCC_PR_EmulationFunc`), which is
    /// otherwise called (FTEF-27.27).
    Remainder(&'static str, &'static [Op]),
    /// `~a` as `-1 - a` (`op = SUB; var_b = var_a; var_a = QCC_MakeFloatConst(-1)`,
    /// FTEF-27.9): this subtraction of the constant -1 (a vector of them when it is a vector's)
    /// and the operand, emitted with no further check.
    Complement(Op),
    /// `a ^ b` as `(a & ~b) | (b & ~a)` (FTE-19.7): the complement of `b`, the `&` of `a` and
    /// it, the complement of `a`, the `&` of `b` and it, and the `|` of the two, each emitted in
    /// turn; for an `int`, a call of the program's function of the name given when it has one
    /// (`QCC_PR_EmulationFunc`).
    Xor {
        /// The function called instead, if the program defines it.
        helper: Option<&'static str>,
        /// The complement.
        not: Op,
        /// The `&`.
        and: Op,
        /// The `|`.
        or: Op,
    },
    /// A vector operator as this float one of each word (FTE-19.12): a vector temporary taken
    /// (`QCC_GetTemp(type_vector)`), then three plain statements, `a+i`, `b+i` into `c+i`
    /// (`QCC_PR_SimpleStatement`), which free neither operand.
    ByWord(Op),
    /// `v / f` as `v * (1 / f)` (FTE-19.9): the first opcode of the float constant 1
    /// (`QCC_MakeFloatConst(1)`) and the right operand, then the second of the left operand and
    /// that quotient.
    Reciprocal(Op, Op),
    /// `return QCC_PR_StatementFlags(OTHER, a, b, ...)`: this opcode instead, folded, emitted or
    /// emulated in turn.
    Instead(Op),
    /// `return QCC_PR_StatementFlags(OTHER, b, a, ...)`: this opcode on the operands swapped.
    Swapped(Op),
    /// `op = OTHER; break;`: emitted as this opcode, with no further check (FTEF-27.9).
    Replaced(Op),
    /// A bit clear, `b - (b & a)`: the store opcode when there is one and the target has it,
    /// else the `&` emitted in turn and the `-` replacing the opcode (FTEF-27.9).
    Clear {
        /// The `&` opcode.
        and: Op,
        /// The `-` opcode.
        sub: Op,
        /// The opcode that clears in place, used when the target has it.
        store: Option<Op>,
    },
    /// `QCC_SupplyConversion`'s conversions: fold a constant, else call the helper, else warn
    /// that denormals are unsafe and emit the opcode that stands for it.
    Conversion,
    /// `OP_ADD_SF`, `OP_ADD_SI` and the entity offsets: their own rules (FTEF-27.3).
    Special,
    /// Emitted as statements of another opcode with no check of the target.
    Emitted,
    /// Emitted as these plain statements (`QCC_PR_SimpleStatement`, `force` off), each refused
    /// with the fatal error when the target lacks it: a 64-bit `&`, `|` and `^` word by word,
    /// and a 64-bit field load by two `OP_LOAD_FLD`s.
    Simple(&'static [Op]),
    /// No emulation: "Opcode ... not valid for target" (FTEF-27.5).
    Refuse,
}

/// FTEF-27.2: how `QCC_PR_StatementFlags`'s switch emulates `op`.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per case of QCC_PR_StatementFlags's switch, read against it in order"
)]
#[must_use]
pub const fn emulation(op: Op) -> Emulation {
    use Emulation::{
        ByWord, Conversion, ConvertLeft, ConvertRight, Emitted, Expand, Helper, Instead,
        Reciprocal, Refuse, Remainder, Simple, Special, Words, Xor,
    };
    if let Some(substitution) = substitution(op) {
        return substitution;
    }
    match op {
        Op::AddSf
        | Op::AddSi
        | Op::AddIs
        | Op::AddEf
        | Op::SubEf
        | Op::AddEi
        | Op::SubEi
        | Op::SpaceshipS => Special,
        Op::BitandI => Helper(&["BitandInt"], "int&int"),
        Op::BitorI => Helper(&["BitorInt"], "int|int"),
        Op::AddI => Helper(&["AddInt"], "int+int"),
        Op::SubI => Helper(&["SubInt"], "int-int"),
        Op::MulI => Helper(&["MulInt"], "int*int"),
        Op::DivI => Helper(&["DivInt"], "int/int"),
        Op::ModV => Helper(&["ModVec"], "vector%vector"),
        Op::PowF => Helper(&["pow", "powf"], "float*^float"),
        Op::PowI => Helper(&["pow", "powf"], "int*^int"),
        Op::PowFi => Helper(&["pow", "powf"], "float*^int"),
        Op::PowIf => Helper(&["pow", "powf"], "int*^float"),
        Op::ModF => Remainder("mod", &[Op::DivF, Op::BitorF, Op::MulF, Op::SubF]),
        Op::ModI => Remainder("ModInt", &[Op::DivI, Op::MulI, Op::SubI]),
        Op::ModU => Remainder("ModInt", &[Op::DivU, Op::MulU, Op::SubU]),
        Op::ModFi => Remainder("mod", &[Op::DivFi, Op::BitorF, Op::MulIf, Op::SubF]),
        Op::ModIf => Remainder("mod", &[Op::DivIf, Op::BitorF, Op::MulF, Op::SubIf]),
        Op::BitxorF => Xor {
            helper: None,
            not: Op::BitnotF,
            and: Op::BitandF,
            or: Op::BitorF,
        },
        Op::BitxorI => Xor {
            helper: Some("BitxorInt"),
            not: Op::BitnotI,
            and: Op::BitandI,
            or: Op::BitorI,
        },
        Op::BitxorV => Xor {
            helper: None,
            not: Op::BitnotV,
            and: Op::BitandV,
            or: Op::BitorV,
        },
        Op::DivVf => Reciprocal(Op::DivF, Op::MulVf),
        Op::CrossV => Expand(&[Op::MulF, Op::SubF]),
        Op::SpaceshipF => Expand(&[Op::SubF, Op::GtF, Op::LtF]),
        Op::ConvItof | Op::StoreIf | Op::ConvFtoi | Op::StoreFi | Op::ConvUf => Conversion,
        Op::ConvFu => Instead(Op::ConvFtoi),
        Op::LshiftDi => ConvertLeft(Op::ConvDi64, Op::LshiftI64i),
        Op::RshiftDi => ConvertLeft(Op::ConvDi64, Op::RshiftI64i),
        Op::AddPf
        | Op::AddFp
        | Op::AddPi
        | Op::AddIp
        | Op::AddPu
        | Op::AddUp
        | Op::SubPf
        | Op::SubPi
        | Op::SubPu
        | Op::SubPp
        | Op::AddPiw
        | Op::LoadpF
        | Op::LoadpS
        | Op::LoadpEnt
        | Op::LoadpFld
        | Op::LoadpFnc
        | Op::LoadpI
        | Op::LoadpU8
        | Op::LoadpI8
        | Op::LoadpU16
        | Op::LoadpI16
        | Op::LtU
        | Op::LeU
        | Op::DivU
        | Op::BitextendI
        | Op::BitextendU
        | Op::BitandD
        | Op::BitorD
        | Op::BitxorD
        | Op::IfF
        | Op::IfnotF
        | Op::IfS
        | Op::IfnotS
        | Op::NotI
        | Op::BitnotI => Special,
        Op::LshiftIf => ConvertRight(Op::ConvFtoi, Op::LshiftI),
        Op::RshiftIf => ConvertRight(Op::ConvFtoi, Op::RshiftI),
        Op::LshiftFi => ConvertLeft(Op::ConvFtoi, Op::LshiftI),
        Op::RshiftFi => ConvertLeft(Op::ConvFtoi, Op::RshiftI),
        Op::LshiftF | Op::RshiftF | Op::LshiftI | Op::RshiftI | Op::RshiftU => Special,
        Op::AddFi => ConvertRight(Op::ConvItof, Op::AddF),
        Op::SubFi => ConvertRight(Op::ConvItof, Op::SubF),
        Op::BitandFi => ConvertRight(Op::ConvItof, Op::BitandF),
        Op::BitorFi => ConvertRight(Op::ConvItof, Op::BitorF),
        Op::LtFi => ConvertRight(Op::ConvItof, Op::LtF),
        Op::LeFi => ConvertRight(Op::ConvItof, Op::LeF),
        Op::GtFi => ConvertRight(Op::ConvItof, Op::GtF),
        Op::GeFi => ConvertRight(Op::ConvItof, Op::GeF),
        Op::EqFi => ConvertRight(Op::ConvItof, Op::EqF),
        Op::NeFi => ConvertRight(Op::ConvItof, Op::NeF),
        Op::DivFi => ConvertRight(Op::ConvItof, Op::DivF),
        Op::MulFi => ConvertRight(Op::ConvItof, Op::MulF),
        Op::MulVi => ConvertRight(Op::ConvItof, Op::MulVf),
        Op::AddIf => ConvertLeft(Op::ConvItof, Op::AddF),
        Op::SubIf => ConvertLeft(Op::ConvItof, Op::SubF),
        Op::BitandIf => ConvertLeft(Op::ConvItof, Op::BitandF),
        Op::BitorIf => ConvertLeft(Op::ConvItof, Op::BitorF),
        Op::LtIf => ConvertLeft(Op::ConvItof, Op::LtF),
        Op::LeIf => ConvertLeft(Op::ConvItof, Op::LeF),
        Op::GtIf => ConvertLeft(Op::ConvItof, Op::GtF),
        Op::GeIf => ConvertLeft(Op::ConvItof, Op::GeF),
        Op::EqIf => ConvertLeft(Op::ConvItof, Op::EqF),
        Op::NeIf => ConvertLeft(Op::ConvItof, Op::NeF),
        Op::DivIf => ConvertLeft(Op::ConvItof, Op::DivF),
        Op::MulIf => ConvertLeft(Op::ConvItof, Op::MulF),
        Op::MulIv => ConvertLeft(Op::ConvItof, Op::MulFv),
        Op::LeI => ConvertLeft(Op::ConvItof, Op::LeFi),
        Op::GeI => ConvertLeft(Op::ConvItof, Op::GeFi),
        Op::LtI => ConvertLeft(Op::ConvItof, Op::LtFi),
        Op::GtI => ConvertLeft(Op::ConvItof, Op::GtFi),
        Op::EqFld | Op::EqI => Instead(Op::EqFnc),
        Op::NeFld | Op::NeI => Instead(Op::NeFnc),
        // FTEF-27.6: the logic opcodes are `OP_AND_F` and `OP_OR_F` when the target has no
        // other, their operands' truth taken as FTEQCC takes it.
        Op::AndI | Op::AndFi | Op::AndIf | Op::AndAny => Instead(Op::AndF),
        Op::OrI | Op::OrFi | Op::OrIf | Op::OrAny => Instead(Op::OrF),
        // FTEF-27.7: the unsigned opcodes are the signed ones, the 64-bit pairs of words.
        Op::AddU => Instead(Op::AddI),
        Op::SubU => Instead(Op::SubI),
        Op::MulU => Instead(Op::MulI),
        Op::BitandU => Instead(Op::BitandI),
        Op::BitorU => Instead(Op::BitorI),
        Op::BitxorU => Instead(Op::BitxorI),
        Op::BitnotU => Instead(Op::BitnotI),
        Op::BitclrU => Instead(Op::BitclrI),
        Op::LshiftU => Instead(Op::LshiftI),
        Op::EqU => Instead(Op::EqI),
        Op::NeU => Instead(Op::NeI),
        Op::AddU64 => Instead(Op::AddI64),
        Op::SubU64 => Instead(Op::SubI64),
        Op::MulU64 => Instead(Op::MulI64),
        Op::BitandU64 => Instead(Op::BitandI64),
        Op::BitorU64 => Instead(Op::BitorI64),
        Op::BitxorU64 => Instead(Op::BitxorI64),
        Op::BitnotU64 => Instead(Op::BitnotI64),
        Op::BitclrU64 => Instead(Op::BitclrI64),
        Op::LshiftU64i => Instead(Op::LshiftI64i),
        Op::EqU64 => Instead(Op::EqI64),
        Op::NeU64 => Instead(Op::NeI64),
        Op::EqI64 => Words(Op::EqI, Op::AndI),
        Op::NeI64 => Words(Op::NeI, Op::OrI),
        // `case OP_STORE_I64:` its two words by `OP_STORE_FLD`.
        Op::StoreI64 => Expand(&[Op::StoreFld, Op::StoreFld]),
        // `QCC_PR_SimpleStatement` of the word opcodes, which the target must have.
        Op::LoadI64 => Simple(&[Op::LoadFld, Op::LoadFld]),
        Op::BitandI64 => Simple(&[Op::BitandI, Op::BitandI]),
        Op::BitorI64 => Simple(&[Op::BitorI, Op::BitorI]),
        Op::BitxorI64 => Simple(&[Op::BitxorI, Op::BitxorI]),
        // `QCC_PR_SimpleStatement(op, ..., true)`, forced, per component.
        Op::BitandV => ByWord(Op::BitandF),
        Op::BitorV => ByWord(Op::BitorF),
        // "emit this anyway. if it reaches runtime then you messed up."
        Op::LoadaStruct => Emitted,
        _ => Refuse,
    }
}

/// FTEF-27.9: the opcodes `QCC_PR_StatementFlags` replaces by others: `op = OTHER; break;`,
/// emitted with no further check, a bit clear, and a comparison of the operands swapped.
const fn substitution(op: Op) -> Option<Emulation> {
    use Emulation::{Clear, Complement, Replaced, Swapped};
    Some(match op {
        Op::BitnotF => Complement(Op::SubF),
        Op::BitnotV => Complement(Op::SubV),
        Op::BitnotI64 => Replaced(Op::SubI64),
        Op::StoreP | Op::StoreI => Replaced(Op::StoreF),
        Op::LoadP | Op::LoadI => Replaced(Op::LoadF),
        Op::StorepP => Replaced(Op::StorepI),
        Op::AddstoreF => Replaced(Op::AddF),
        Op::AddstoreI => Replaced(Op::AddI),
        Op::AddstoreFi => Replaced(Op::AddFi),
        Op::SubstoreF => Replaced(Op::SubF),
        Op::SubstoreFi => Replaced(Op::SubFi),
        Op::SubstoreI => Replaced(Op::SubI),
        Op::MulstoreF => Replaced(Op::MulF),
        Op::MulstoreFi => Replaced(Op::MulFi),
        Op::DivstoreF => Replaced(Op::DivF),
        Op::DivstoreFi => Replaced(Op::DivFi),
        Op::DivstoreI => Replaced(Op::DivI),
        Op::AddstoreV => Replaced(Op::AddV),
        Op::SubstoreV => Replaced(Op::SubV),
        Op::MulstoreVf => Replaced(Op::MulVf),
        Op::MulstoreVi => Replaced(Op::MulVi),
        Op::BitsetstoreF => Replaced(Op::BitorF),
        Op::BitsetstoreI => Replaced(Op::BitorI),
        Op::EqP => Replaced(Op::EqE),
        Op::NeP => Replaced(Op::NeE),
        Op::GtP => Replaced(Op::GtI),
        Op::GeP => Replaced(Op::GeI),
        Op::LeP => Replaced(Op::LeI),
        Op::LtP => Replaced(Op::LtI),
        Op::BitclrF => Clear {
            and: Op::BitandF,
            sub: Op::SubF,
            store: Some(Op::BitclrstoreF),
        },
        Op::BitclrstoreF => Clear {
            and: Op::BitandF,
            sub: Op::SubF,
            store: None,
        },
        Op::BitclrI => Clear {
            and: Op::BitandI,
            sub: Op::SubI,
            store: Some(Op::BitclrstoreI),
        },
        Op::BitclrstoreI => Clear {
            and: Op::BitandI,
            sub: Op::SubI,
            store: None,
        },
        Op::BitclrV => Clear {
            and: Op::BitandV,
            sub: Op::SubV,
            store: None,
        },
        Op::BitclrD => Clear {
            and: Op::BitandD,
            sub: Op::SubD,
            store: None,
        },
        Op::BitclrI64 => Clear {
            and: Op::BitandI64,
            sub: Op::SubI64,
            store: None,
        },
        Op::GeU => Swapped(Op::LeU),
        Op::GtU => Swapped(Op::LtU),
        Op::GeU64 => Swapped(Op::LeU64),
        Op::GtU64 => Swapped(Op::LtU64),
        Op::GeI64 => Swapped(Op::LeI64),
        Op::GtI64 => Swapped(Op::LtI64),
        Op::GeD => Swapped(Op::LeD),
        Op::GtD => Swapped(Op::LtD),
        _ => return None,
    })
}

/// The conversion opcodes `QCC_TryEvaluateCast` emits to make a `from` into a `to`, in order
/// (FTEF-27.8); none when it reinterprets the value or the cast is no numeric conversion.
#[must_use]
pub fn conversion_opcodes(from: Etype, to: Etype) -> &'static [Op] {
    use Etype::{Double, Float, Int64, Integer, Uint, Uint64};
    match (from, to) {
        (Uint, Float) => &[Op::ConvUf],
        (Float, Uint) => &[Op::ConvFu],
        (Integer, Float) => &[Op::ConvItof],
        (Float, Integer) => &[Op::ConvFtoi],
        (Double, Float) => &[Op::ConvDf],
        (Float, Double) => &[Op::ConvFd],
        (Int64, Float) => &[Op::ConvI64f],
        (Float, Int64) => &[Op::ConvFi64],
        (Uint64, Float) => &[Op::ConvU64f],
        (Float, Uint64) => &[Op::ConvFu64],
        (Double, Uint64) => &[Op::ConvDu64],
        (Uint64, Double) => &[Op::ConvU64d],
        (Double, Int64) => &[Op::ConvDi64],
        (Int64, Double) => &[Op::ConvI64d],
        (Double, Uint) => &[Op::ConvDu64, Op::ConvI64i],
        (Double, Integer) => &[Op::ConvDi64, Op::ConvI64i],
        (Uint, Double) => &[Op::ConvUi64, Op::ConvI64d],
        (Integer, Double) => &[Op::ConvIi64, Op::ConvI64d],
        (Uint, Int64 | Uint64) => &[Op::ConvUi64],
        (Integer, Int64 | Uint64) => &[Op::ConvIi64],
        (Int64 | Uint64, Integer | Uint) => &[Op::ConvI64i],
        _ => &[],
    }
}

/// The value of `op` emitted: a temporary of the opcode's result type.
pub(super) fn replaced(op: Op) -> Value {
    row(op).map_or_else(Value::unknown, |r| Value::of(r.types[2].value_type()))
}
