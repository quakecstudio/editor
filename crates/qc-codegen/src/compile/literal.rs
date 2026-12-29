// SPDX-License-Identifier: GPL-3.0-or-later

//! What a constant value written in the source is: a literal, or the words a scalar converts it to.

use qc_diag::Span;
use qc_preproc::CompilerFlags;
use qc_sema::order::{FunctionPart, ValueForm};
use qc_sema::{CScalar, DefId, Type, order};

use super::Compiler;
use super::abort::{At, Lowered};
use crate::ir;
use crate::program::{Literal, ValueType};

impl Compiler<'_> {
    /// FTEF-32.22: under FTEQCC, the string literal `expr` translates, when it is
    /// `_("...")`.
    pub(super) fn translated_literal(&self, value: &order::Value) -> Option<Literal> {
        let ValueForm::Translate(only) = &value.form else {
            return None;
        };
        self.options.dialect.has_fteqcc_extensions().then_some(())?;
        match self.literal_of(only)? {
            Literal::NullString => Some(Literal::String(Vec::new())),
            literal @ Literal::String(_) => Some(literal),
            Literal::Float(_) | Literal::Vector(_) => None,
        }
    }

    /// FTEF-19.81: the two words the model folded the initialiser of the definition `id`, at
    /// `place`, to, when its type is a C scalar of two words.
    pub(super) fn wide_value(&self, place: usize, id: DefId) -> Option<Vec<u32>> {
        let ValueType::Of(ty) = &self.program.def(place)?.ty else {
            return None;
        };
        let scalar = self.index.scalar(ty)?;
        let words = self.index.initial_value(id)?.words();
        (scalar.words > 1 && u32::try_from(words.len()).ok() == Some(scalar.words))
            .then(|| words.to_vec())
    }

    /// FTE-15.8, FTEF-19.81: a number literal initialising a global of a C scalar is the
    /// words of the value it converts to, not the bits of the float the lexer reads: an
    /// integer of 32 bits by C's conversion of that float (`QCC_SupplyConversion` of a
    /// constant), one of 64 bits and a double from the literal's own text, two words, the low
    /// one first.
    pub(super) fn scalar_literal(&self, place: usize, expr: &order::Value) -> Option<Vec<u32>> {
        let ValueType::Of(ty) = &self.program.def(place)?.ty else {
            return None;
        };
        self.scalar_literal_of(ty, expr)
    }

    /// FTE-15.8, FTEF-19.81: the words the number literal `expr` converts to as a value of
    /// the C scalar type `ty`, a global's or an aggregate's item's; `None` for any other type
    /// or expression.
    pub(super) fn scalar_literal_of(&self, ty: &Type, expr: &order::Value) -> Option<Vec<u32>> {
        let Some(Literal::Float(value)) = self.literal_of(expr) else {
            return None;
        };
        let ValueForm::Literal(literal) = &expr.form else {
            return None;
        };
        let text = literal.text.as_str();
        // The literal as a whole number, decimal or hexadecimal, when it is written as one.
        let whole = text
            .strip_prefix("0x")
            .or_else(|| text.strip_prefix("0X"))
            .map_or_else(
                || text.parse::<u64>().ok(),
                |hex| u64::from_str_radix(hex, HEX_RADIX).ok(),
            );
        let halves = |bits: u64| {
            let [a, b, c, d, e, f, g, h] = bits.to_le_bytes();
            vec![
                u32::from_le_bytes([a, b, c, d]),
                u32::from_le_bytes([e, f, g, h]),
            ]
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "spec FTE-15.8: the conversion is C's (int), (unsigned) or (long long) of \
                      the float"
        )]
        match self.index.scalar(ty)?.kind {
            CScalar::Integer => Some(vec![u32::from_ne_bytes((value as i32).to_ne_bytes())]),
            CScalar::Uint => Some(vec![value as u32]),
            CScalar::Int64 | CScalar::Uint64 => {
                Some(halves(whole.unwrap_or_else(|| {
                    u64::from_ne_bytes((value as i64).to_ne_bytes())
                })))
            }
            CScalar::Double => Some(halves(
                text.parse::<f64>()
                    .unwrap_or_else(|_| f64::from(value))
                    .to_bits(),
            )),
            _ => None,
        }
    }

    pub(super) fn constant(&self, place: usize) -> bool {
        self.program.def(place).is_some_and(|def| {
            def.initialized
                && def.count.is_none()
                && def
                    .id
                    .map_or(def.name == "IMMEDIATE", |id| self.index.is_constant(id))
        })
    }

    /// The literal `value` is (QC-11.3; QC-27.8 refuses any other), as the semantic model read
    /// it with the flags it was lexed with (FTEF-12.12). FTEF-14.81: inside a function a string
    /// with a part that is `__FUNC__` is the semantic model's to read, which knows the
    /// function: it is no literal here.
    pub(super) fn literal_of(&self, value: &order::Value) -> Option<Literal> {
        self.literal_in(self.flags, value)
    }

    /// [`Compiler::literal_of`] of a value of the file whose compiler flags are `flags`.
    pub(super) fn literal_in(
        &self,
        flags: &[(usize, CompilerFlags)],
        value: &order::Value,
    ) -> Option<Literal> {
        let literal = match &value.form {
            ValueForm::Literal(text) => {
                if self.body.scope.is_some() && text.function_part == FunctionPart::Present {
                    return None;
                }
                text.value.clone()?
            }
            ValueForm::Name { literal, .. } => literal.clone()?,
            ValueForm::Cast(_) | ValueForm::Translate(_) | ValueForm::Other => return None,
        };
        Some(self.string_made_in(flags, Literal::from(literal), value.span.start))
    }

    /// FTEF-21.29: `literal` as the immediate made at offset `at` of the file being compiled
    /// holds it: under FTEQCC's `nullemptystr` in force there an empty string is
    /// [`Literal::NullString`].
    pub(super) fn string_made(&self, literal: Literal, at: usize) -> Literal {
        self.string_made_in(self.flags, literal, at)
    }

    /// [`Compiler::string_made`] at offset `at` of the file whose compiler flags are `flags`.
    fn string_made_in(
        &self,
        flags: &[(usize, CompilerFlags)],
        literal: Literal,
        at: usize,
    ) -> Literal {
        let null = matches!(&literal, Literal::String(text) if text.is_empty())
            && self.options.dialect.has_fteqcc_extensions()
            && CompilerFlags::at(flags, at).has(qc_preproc::FteFlag::Nullemptystr);
        if null { Literal::NullString } else { literal }
    }

    /// The place of the immediate holding `immediate`'s value, made now if there is none.
    pub(super) fn immediate_place(
        &mut self,
        immediate: ir::Immediate,
        span: Span,
    ) -> Lowered<usize> {
        let [x, y, z] = immediate.words.map(f32::from_bits);
        let literal = match immediate.kind {
            ir::ImmediateKind::Vector => Literal::Vector([x, y, z]),
            ir::ImmediateKind::Float => Literal::Float(x),
            // FTEF-26.14: an integer constant, such as the truth `&&` and `||` of two
            // constants fold to (`QCC_MakeIntConst`).
            ir::ImmediateKind::Integer | ir::ImmediateKind::Uint => {
                let [bits, _, _] = immediate.words;
                let scalar = if immediate.kind == ir::ImmediateKind::Uint {
                    CScalar::Uint
                } else {
                    CScalar::Integer
                };
                let ty = ValueType::Of(Type::Named(scalar.name().into()));
                return self.program.int_immediate(bits, ty).at(span);
            }
            // FTEF-19.81: a constant of two words, of its own scalar type.
            ir::ImmediateKind::Int64 | ir::ImmediateKind::Uint64 | ir::ImmediateKind::Double => {
                let scalar = match immediate.kind {
                    ir::ImmediateKind::Int64 => CScalar::Int64,
                    ir::ImmediateKind::Uint64 => CScalar::Uint64,
                    _ => CScalar::Double,
                };
                let [low, high, _] = immediate.words;
                let ty = ValueType::Of(Type::Named(scalar.name().into()));
                return self.program.wide_immediate([low, high], ty).at(span);
            }
        };
        self.program.immediate(&literal).at(span)
    }
}

/// The radix of a literal written `0x`.
const HEX_RADIX: u32 = 16;
