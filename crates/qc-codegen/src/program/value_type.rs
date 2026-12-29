// SPDX-License-Identifier: GPL-3.0-or-later

//! The type of a value as `qcc`'s expressions carry it.

use qc_sema::{FunctionType, ModuleIndex, SimpleType, Type};
use qc_types::Etype;

/// The words of a vector (QC-10.1).
const VECTOR_WORDS: u32 = 3;

/// A type as `qcc`'s expressions carry it (QC-10): one the semantic model gives, or `qcc`'s
/// own `type_floatfield`, the type of a vector field's components, which no type written in the
/// source is (QC-11.12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ValueType {
    /// A type of the semantic model.
    Of(Type),
    /// `type_floatfield`: a field of a float, unequal to every `.float` the source writes.
    FloatField,
}

impl ValueType {
    /// The type of a literal or an operator's result of basic type `etype`: `type_float`,
    /// `type_vector` or `type_string` (QC-16.1, QC-20.1).
    pub(crate) fn simple(etype: Etype) -> Self {
        let simple = match etype {
            Etype::Vector => SimpleType::Vector,
            Etype::String => SimpleType::String,
            Etype::Entity => SimpleType::Entity,
            Etype::Void => SimpleType::Void,
            Etype::Float | Etype::Field | Etype::Function | Etype::Pointer => SimpleType::Float,
        };
        Self::Of(Type::Simple(simple))
    }

    /// The basic type, `type->type` in `qcc` (QC-16.1): what the operator table compares.
    pub(crate) fn etype(&self) -> Etype {
        match self {
            Self::FloatField => Etype::Field,
            Self::Of(ty) => match ty {
                Type::Simple(SimpleType::Float) => Etype::Float,
                Type::Simple(SimpleType::Vector) => Etype::Vector,
                Type::Simple(SimpleType::String) => Etype::String,
                Type::Simple(SimpleType::Entity) => Etype::Entity,
                Type::Field(_) => Etype::Field,
                Type::Function(_) => Etype::Function,
                Type::Pointer(_) => Etype::Pointer,
                Type::Simple(SimpleType::Void) | Type::Unknown | Type::Named(_) => Etype::Void,
            },
        }
    }

    /// The words a value of this type takes, `type_size` (`QC_TYPE_SIZE`, QC-10.1).
    pub(crate) fn words(&self) -> u32 {
        if self.etype() == Etype::Vector {
            VECTOR_WORDS
        } else {
            1
        }
    }

    /// For a field type, the type of what the field holds: `aux_type` (QC-16.1).
    pub(crate) fn field_inner(&self) -> Option<Self> {
        match self {
            Self::FloatField => Some(Self::Of(Type::Simple(SimpleType::Float))),
            Self::Of(Type::Field(inner)) => Some(Self::Of(Type::clone(inner))),
            Self::Of(_) => None,
        }
    }

    /// For a function type, the function's type (QC-18.8).
    pub(crate) fn function(&self) -> Option<&FunctionType> {
        match self {
            Self::Of(Type::Function(function)) => Some(function),
            Self::Of(_) | Self::FloatField => None,
        }
    }

    /// The words a value of this type takes: a struct's layout's (FTE-14.5), a named type's
    /// record's, else `type_size`.
    pub(crate) fn type_words(&self, index: &ModuleIndex) -> u32 {
        match self {
            ValueType::Of(t) => index
                .struct_shape(t)
                .map(|shape| shape.words)
                .or_else(|| index.record(t).map(|record| record.words))
                .unwrap_or_else(|| self.words()),
            ValueType::FloatField => self.words(),
        }
    }

    /// The type number of a definition's record of this type: a named type's own, which the model
    /// gives (`ModuleIndex::record`), else its basic type's.
    pub(crate) fn type_number(&self, index: &ModuleIndex) -> u16 {
        let record = match self {
            ValueType::Of(t) => index.record(t),
            ValueType::FloatField => None,
        };
        record.map_or_else(|| self.etype().number(), |record| record.number)
    }
}
