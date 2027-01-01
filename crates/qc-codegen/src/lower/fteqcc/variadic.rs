// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_LoadFromArray

//! The arguments of a variadic function, read by `va_arg` or an index.

use qc_progs::Op;
use qc_sema::tree::{Constant, Expr, Node};
use qc_sema::{Etype, Folded, fold};

use super::Fteqcc;
use super::array_functions::{ArrayOf, IndexRead, VECTOR_WORDS_FLOAT};
use super::call_value::CallValue;
use super::element::IndexWord;
use super::gap::{Gap, Lowered};
use super::opcodes::{array_load_op, global_load_op};
use super::sizes::VECTOR_WORDS;
use crate::ir::{Effect, Name};

/// [`VECTOR_WORDS`] as the integer an integer index of `__va_list` is scaled by (FTEF-32.36).
const VECTOR_WORDS_INT: i32 = 3;

/// How `QCC_LoadFromArray` reads an array on a target (FTEF-32.36).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrayRead {
    /// FTE's `OP_LOADA_*`, at an integer index.
    Loada,
    /// DarkPlaces' `OP_GLOAD_*`, at the array's first global's number plus an integer index.
    Gload,
    /// Hexen II's `OP_FETCH_GBL_*`, at a float index.
    Fetch,
    /// A call of the array's `ArrayGet*`.
    Getter,
}

/// An array's word index as FTEQCC carries it: a constant each statement of which folds, or
/// a value (FTEF-32.36).
#[derive(Clone, Copy, Debug)]
enum WordIndex {
    /// A constant.
    Constant(Constant),
    /// The value of a statement or a definition.
    Value(Name),
}

impl Fteqcc<'_, '_> {
    /// FTEF-32.36: `va_arg(i, T)` or `...(i, T)`: `QCC_LoadFromArray` of the function's
    /// `__va_list` at the word index `i * 3`, `OP_MUL_F` of a float index and `OP_MUL_I` of an
    /// integer one, read as `T`. `OP_LOADA_*` where the index is an integer or `T` no vector,
    /// else `OP_FETCH_GBL_*`; `OP_GLOAD_*` where the target has no `OP_LOADA_*`, else
    /// `OP_FETCH_GBL_*`; with neither, `OP_LOADA_*` where the target has it, else the call of
    /// `ArrayGet*__va_list` at the index divided by 3. Statements of a constant index fold.
    pub(super) fn va_arg(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::VaArg);
        let [callee, index] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let (callee, index) = (self.node(*callee)?, self.node(*index)?);
        self.intrinsic(callee);
        let etype = node.typed.etype.ok_or(gap)?;
        let word = IndexWord::of(index.typed.etype).ok_or(gap)?;
        let value = self.value(index)?;
        let at = match index.typed.constant {
            Some(constant) => WordIndex::Constant(constant),
            None => WordIndex::Value(value),
        };
        let at = match word {
            IndexWord::Float => {
                self.index_op(Op::MulF, at, Some(Constant::float(VECTOR_WORDS_FLOAT)), gap)?
            }
            IndexWord::Integer => {
                self.index_op(Op::MulI, at, Some(Constant::int(VECTOR_WORDS_INT)), gap)?
            }
        };
        let target = self.context_target(node);
        let mut read = if word == IndexWord::Integer || etype != Etype::Vector {
            ArrayRead::Loada
        } else {
            ArrayRead::Fetch
        };
        if read == ArrayRead::Loada && !target.valid(Op::LoadaF) {
            read = if target.valid(Op::GloadF) {
                ArrayRead::Gload
            } else {
                ArrayRead::Fetch
            };
        }
        if read == ArrayRead::Fetch && !target.valid(Op::FetchGblF) {
            read = if target.valid(Op::LoadaF) {
                ArrayRead::Loada
            } else {
                ArrayRead::Getter
            };
        }
        // The index made the integer or the float the read takes.
        let conversion = match (read, word) {
            (ArrayRead::Loada | ArrayRead::Gload, IndexWord::Float) => Some(Op::ConvFtoi),
            (ArrayRead::Fetch | ArrayRead::Getter, IndexWord::Integer) => Some(Op::ConvItof),
            _ => None,
        };
        let at = match conversion {
            Some(op) => self.index_op(op, at, None, gap)?,
            None => at,
        };
        match read {
            ArrayRead::Loada => {
                let load = array_load_op(etype).ok_or(gap)?;
                let at = self.index_name(at, gap)?;
                Ok(self.made(load, Name::VaList(0), at))
            }
            ArrayRead::Gload => {
                let load = global_load_op(etype).ok_or(gap)?;
                let at = self.index_name(at, gap)?;
                let number = self.made(Op::AddI, Name::VaListNumber, at);
                Ok(self.made_from(load, number))
            }
            ArrayRead::Fetch => {
                let fetch = match etype {
                    Etype::Float | Etype::Integer | Etype::Pointer | Etype::Field => Op::FetchGblF,
                    Etype::Vector => Op::FetchGblV,
                    Etype::String => Op::FetchGblS,
                    Etype::Entity => Op::FetchGblE,
                    Etype::Function => Op::FetchGblFnc,
                    _ => return Err(gap.into()),
                };
                let at = if fetch == Op::FetchGblV {
                    let three = Some(Constant::float(VECTOR_WORDS_FLOAT));
                    self.index_op(Op::DivF, at, three, gap)?
                } else {
                    at
                };
                let at = self.index_name(at, gap)?;
                Ok(self.made(fetch, Name::VaList(0), at))
            }
            ArrayRead::Getter => {
                // The getter returns a vector, whose words hold a value of up to three.
                if etype.words() > VECTOR_WORDS {
                    return Err(gap.into());
                }
                let three = Some(Constant::float(VECTOR_WORDS_FLOAT));
                let at = self.index_op(Op::DivF, at, three, gap)?;
                let at = self.index_name(at, gap)?;
                let value =
                    self.getter_call(node, Name::VaListGet, (at, ArrayOf::Words), IndexRead::Once);
                // `RETURN` holds the words of the type read.
                self.returns(Some(CallValue::of(etype)));
                Ok(value)
            }
        }
    }

    /// FTEF-32.36: `op` of the word index `at` and `b`, folded where `at` is a constant, as
    /// `QCC_PR_Statement` folds one, else into a temporary.
    fn index_op(
        &mut self,
        op: Op,
        at: WordIndex,
        b: Option<Constant>,
        gap: Gap,
    ) -> Lowered<WordIndex> {
        match at {
            WordIndex::Constant(constant) => match fold(op, Some(constant), b, &mut Vec::new()) {
                Some(Folded::Constant(folded)) => Ok(WordIndex::Constant(folded)),
                _ => Err(gap.into()),
            },
            WordIndex::Value(value) => Ok(WordIndex::Value(match b {
                Some(b) => {
                    let b = Name::Immediate(b.immediate().ok_or(gap)?);
                    self.made(op, value, b)
                }
                None => self.made_from(op, value),
            })),
        }
    }

    /// The name of the word index `at`: a constant's immediate, made where it is first named.
    fn index_name(&mut self, at: WordIndex, gap: Gap) -> Lowered<Name> {
        match at {
            WordIndex::Value(value) => Ok(value),
            WordIndex::Constant(constant) => {
                let made = Name::Immediate(constant.immediate().ok_or(gap)?);
                let at = self.next();
                self.body.effects.push((at, Effect::Make(made)));
                Ok(made)
            }
        }
    }
}
