// SPDX-License-Identifier: GPL-3.0-or-later

//! The basic type of a value as FTEQCC's checker reads it, its `etype_t` (FTEF-23.3).

use crate::VECTOR_WORDS;
use qc_preproc::FteFlag;
use qc_progs::{Op, OpcodeTarget};
use qc_syntax::CompilerFlags;

use super::constant::Constant;

/// FTEQCC's `etype_t`: what a type is at bottom, the operand types of its opcodes are written
/// in (`progslib.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Etype {
    /// `ev_void`.
    Void,
    /// `ev_string`.
    String,
    /// `ev_float`.
    Float,
    /// `ev_vector`.
    Vector,
    /// `ev_entity`.
    Entity,
    /// `ev_field`.
    Field,
    /// `ev_function`.
    Function,
    /// `ev_pointer`.
    Pointer,
    /// `ev_integer`.
    Integer,
    /// `ev_uint`.
    Uint,
    /// `ev_int64`.
    Int64,
    /// `ev_uint64`.
    Uint64,
    /// `ev_double`.
    Double,
    /// `ev_variant`.
    Variant,
    /// `ev_struct`.
    Struct,
    /// `ev_union`.
    Union,
    /// `ev_enum`.
    Enum,
    /// `ev_boolean`: a truth value of its `parentclass`'s type.
    Boolean,
}

impl Etype {
    /// FTEQCC's `etype_t` from `ev_void`, 0, to `ev_double`, in order.
    const NUMBERED: [Self; 13] = [
        Self::Void,
        Self::String,
        Self::Float,
        Self::Vector,
        Self::Entity,
        Self::Field,
        Self::Function,
        Self::Pointer,
        Self::Integer,
        Self::Uint,
        Self::Int64,
        Self::Uint64,
        Self::Double,
    ];

    /// `ev_variant` in FTEQCC's `etype_t`, after `ev_double` (FTEF-19.84).
    pub(crate) const VARIANT_NUMBER: u16 = 13;

    /// `ev_accessor` in FTEQCC's `etype_t`, after `ev_variant`, `ev_struct` and `ev_union`
    /// (FTEF-10.15).
    pub const ACCESSOR_NUMBER: u16 = 16;

    /// `ev_boolean` in FTEQCC's `etype_t`, after `ev_accessor`, `ev_enum` and `ev_typedef`
    /// (FTEF-19.84).
    pub(crate) const BOOLEAN_NUMBER: u16 = 19;

    /// `ev_bitfld` in FTEQCC's `etype_t`, the last (FTEF-19.84).
    pub(crate) const BITFLD_NUMBER: u16 = 20;

    /// Its number in a definition's record when it is one of C's scalars: an integer of 32
    /// or 64 bits or a double, `ev_integer` to `ev_double` (FTEF-19.81).
    pub(crate) fn scalar_number(self) -> Option<u16> {
        let scalar = matches!(
            self,
            Self::Integer | Self::Uint | Self::Int64 | Self::Uint64 | Self::Double
        );
        scalar.then(|| self.number()).flatten()
    }

    /// Whether it is one of the numbers `QCC_StoreSRefToRef` converts between (FTEF-29.21): a
    /// float, an integer of 32 or 64 bits, a double or a truth value.
    pub const fn is_number(self) -> bool {
        matches!(
            self,
            Self::Float
                | Self::Integer
                | Self::Uint
                | Self::Int64
                | Self::Uint64
                | Self::Double
                | Self::Boolean
        )
    }

    /// Its number in FTEQCC's `etype_t` when it is one of the engine's types, `ev_void` to
    /// `ev_double`.
    pub(crate) fn number(self) -> Option<u16> {
        let place = Self::NUMBERED.iter().position(|etype| *etype == self)?;
        u16::try_from(place).ok()
    }

    /// Its name in `basictypenames[]`, which some messages print.
    pub(crate) const fn basic_name(self) -> &'static str {
        match self {
            Self::Void => "void",
            Self::String => "string",
            Self::Float => "float",
            Self::Vector => "vector",
            Self::Entity => "entity",
            Self::Field => "field",
            Self::Function => "function",
            Self::Pointer => "pointer",
            Self::Integer => "integer",
            Self::Uint => "uint",
            Self::Int64 => "long",
            Self::Uint64 => "ulong",
            Self::Double => "double",
            Self::Variant => "variant",
            Self::Struct => "struct",
            Self::Union => "union",
            Self::Enum => "enum",
            Self::Boolean => "bool",
        }
    }

    /// `QCC_NumericTypeRanking`: how far up the numeric types a type is, `None` for one that is
    /// not numeric (FTEF-23.2).
    pub(crate) const fn numeric_ranking(self) -> Option<i32> {
        match self {
            Self::Double => Some(15),
            Self::Float => Some(10),
            Self::Uint64 => Some(6),
            Self::Int64 => Some(3),
            Self::Uint => Some(1),
            Self::Integer => Some(0),
            Self::Void
            | Self::String
            | Self::Vector
            | Self::Entity
            | Self::Field
            | Self::Function
            | Self::Pointer
            | Self::Variant
            | Self::Struct
            | Self::Union
            | Self::Enum
            | Self::Boolean => None,
        }
    }

    /// `QCC_PR_GenerateLogicalTruth`: the `!=` a value of this basic type is compared with
    /// zero by under `flags`, and the zero; `None` for a type with no truth. A string's is
    /// `OP_NE_E` under `brokenifstring`, `flag_brokenifstring?OP_NE_E:OP_NE_S` (FTEF-30.22).
    #[must_use]
    pub fn truth(self, flags: CompilerFlags) -> Option<(Op, Option<Constant>)> {
        let int0 = Some(Constant::int(0));
        Some(match self {
            Self::Float => (Op::NeF, Some(Constant::float(0.0))),
            Self::String if flags.has(FteFlag::Brokenifstring) => (Op::NeE, int0),
            Self::String => (Op::NeS, int0),
            Self::Entity => (Op::NeE, int0),
            Self::Vector => (Op::NeV, Some(Constant::vector([0.0, 0.0, 0.0]))),
            Self::Function => (Op::NeFnc, int0),
            Self::Integer | Self::Uint | Self::Pointer => (Op::NeI, int0),
            Self::Double => (Op::NeD, Some(Constant::double(0.0))),
            Self::Int64 => (Op::NeI64, Some(Constant::int64(0))),
            Self::Uint64 => (Op::NeU64, Some(Constant::uint64(0))),
            Self::Void
            | Self::Field
            | Self::Variant
            | Self::Struct
            | Self::Union
            | Self::Enum
            | Self::Boolean => return None,
        })
    }

    /// `QCC_PR_GenerateLogicalNot`: the `NOT` of a value of this basic type under `flags`;
    /// `None` for a type it has none of. A string's is `OP_NOT_ENT` under `brokenifstring`,
    /// `flag_brokenifstring?OP_NOT_ENT:OP_NOT_S` (FTEF-30.22), as `QCC_PR_GenerateBitwiseNot`'s
    /// is.
    #[must_use]
    pub fn logical_not(self, flags: CompilerFlags) -> Option<Op> {
        Some(match self {
            Self::Float => Op::NotF,
            Self::String if flags.has(FteFlag::Brokenifstring) => Op::NotEnt,
            Self::String => Op::NotS,
            Self::Entity => Op::NotEnt,
            Self::Vector => Op::NotV,
            Self::Function => Op::NotFnc,
            Self::Integer | Self::Uint | Self::Pointer => Op::NotI,
            _ => return None,
        })
    }

    /// FTEF-29.5: the `+` a postfix `++` or `--` of this basic type steps by `step` with, and
    /// the constant of this type it adds; `None` for a type no postfix steps, a pointer's
    /// included, which steps by its target's size.
    #[must_use]
    pub fn step(self, step: i8) -> Option<(Op, Constant)> {
        Some(match self {
            Self::Float => (Op::AddF, Constant::float(step.into())),
            Self::Double => (Op::AddD, Constant::double(step.into())),
            Self::String | Self::Integer => (Op::AddI, Constant::int(step.into())),
            Self::Uint => (Op::AddU, Constant::int(step.into())),
            Self::Int64 => (Op::AddI64, Constant::int64(step.into())),
            Self::Uint64 => (Op::AddU64, Constant::int64(step.into())),
            Self::Void
            | Self::Vector
            | Self::Entity
            | Self::Field
            | Self::Function
            | Self::Pointer
            | Self::Variant
            | Self::Struct
            | Self::Union
            | Self::Enum
            | Self::Boolean => return None,
        })
    }

    /// The words a value of this basic type takes, `type->size`: a vector's or a variant's
    /// three, a 64-bit value's two, one for any other; a struct's are its layout's.
    #[must_use]
    pub const fn words(self) -> u32 {
        match self {
            Self::Vector | Self::Variant => VECTOR_WORDS,
            Self::Int64 | Self::Uint64 | Self::Double => 2,
            _ => 1,
        }
    }

    /// FTE-14.9: the store a local's initialiser's last lone word takes by the local's basic
    /// type: `OP_STORE_F` for any but a function, a string, an entity, a field or an integer.
    #[must_use]
    pub const fn initialiser_store(self) -> Op {
        match self {
            Self::Function => Op::StoreFnc,
            Self::String => Op::StoreS,
            Self::Entity => Op::StoreEnt,
            Self::Field => Op::StoreFld,
            Self::Integer | Self::Uint => Op::StoreI,
            _ => Op::StoreF,
        }
    }

    /// FTE-18.5: the store `QCC_ClobberDef` copies a call's value of this basic type out of the
    /// return global by: a vector and a variant by `OP_STORE_V`, a 64-bit number by
    /// `OP_STORE_I64` and any other, a struct of any size too, by `OP_STORE_F`.
    #[must_use]
    pub const fn return_store(self) -> Op {
        match self {
            Self::Vector | Self::Variant => Op::StoreV,
            Self::Int64 | Self::Uint64 | Self::Double => Op::StoreI64,
            _ => Op::StoreF,
        }
    }

    /// FTEF-6.18: `QCC_StoreToPointer`'s opcode for a value of this basic type on `target`: an
    /// integer by `OP_STOREP_I` and a pointer by `OP_STOREP_P` or `OP_STOREP_I`, or else
    /// `OP_STOREP_FLD`; any other by its basic type's, `OP_STOREP_F` for one with none.
    #[must_use]
    pub fn storep(self, target: &OpcodeTarget) -> Op {
        match self {
            Self::Integer | Self::Uint if target.valid(Op::StorepI) => Op::StorepI,
            Self::Pointer if target.valid(Op::StorepP) => Op::StorepP,
            Self::Pointer if target.valid(Op::StorepI) => Op::StorepI,
            Self::Integer | Self::Uint | Self::Pointer | Self::Field => Op::StorepFld,
            Self::Vector => Op::StorepV,
            Self::String => Op::StorepS,
            Self::Entity => Op::StorepEnt,
            Self::Function => Op::StorepFnc,
            Self::Void
            | Self::Float
            | Self::Int64
            | Self::Uint64
            | Self::Double
            | Self::Variant
            | Self::Struct
            | Self::Union
            | Self::Enum
            | Self::Boolean => Op::StorepF,
        }
    }

    /// FTEF-34.5: the `OP_EQ_*` a switch's table compares a case of this type with
    /// (`QCC_PR_ParseStatement`, `switch(e.cast->type)`); `None` for "Bad switch type".
    #[must_use]
    pub const fn switch_eq(self) -> Option<Op> {
        Some(match self {
            Self::Float => Op::EqF,
            Self::Entity => Op::EqE,
            Self::Vector => Op::EqV,
            Self::String => Op::EqS,
            Self::Function | Self::Field => Op::EqFnc,
            Self::Pointer => Op::EqP,
            Self::Integer | Self::Uint => Op::EqI,
            Self::Int64 | Self::Uint64 => Op::EqI64,
            Self::Double => Op::EqD,
            Self::Variant
            | Self::Struct
            | Self::Union
            | Self::Void
            | Self::Boolean
            | Self::Enum => return None,
        })
    }

    /// FTEF-34.5: the `OP_GE_*`, `OP_LE_*` and `OP_AND_*` a switch's table tests a `case min ..
    /// max` of this type with when the target has no `OP_CASERANGE`; `None` for "switch
    /// caserange MUST be a float or integer".
    #[must_use]
    pub const fn case_range(self) -> Option<(Op, Op, Op)> {
        Some(match self {
            Self::Float => (Op::GeF, Op::LeF, Op::AndF),
            Self::Double => (Op::GeD, Op::LeD, Op::AndF),
            Self::Integer => (Op::GeI, Op::LeI, Op::AndI),
            Self::Uint => (Op::GeU, Op::LeU, Op::AndI),
            Self::Int64 => (Op::GeI64, Op::LeI64, Op::AndI),
            Self::Uint64 => (Op::GeU64, Op::LeU64, Op::AndI),
            _ => return None,
        })
    }
}
