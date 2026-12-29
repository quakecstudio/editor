// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseFunctionCall

//! `random` and `randomv` on a target with opcodes for them.

use qc_progs::Op;
use qc_sema::tree::{Node, NodeId};
use qc_sema::{Etype, SimpleType, Type};

use super::Fteqcc;
use super::constants::Val;
use super::gap::{Gap, Lowered};
use super::sizes::VECTOR_WORDS;
use crate::ir::{BodyStatement, Name};

/// A target's `OP_RAND*` or `OP_RANDV*` (FTEF-27.26).
#[derive(Clone, Copy, Debug)]
pub(super) struct Random {
    op: Op,
    /// The arguments it reads.
    args: usize,
    /// Their type and its value's.
    of: SimpleType,
    /// Its value's size.
    words: u32,
}

impl Random {
    /// The random opcode `op` is, if any.
    pub(super) const fn of(op: Op) -> Option<Self> {
        let (args, of) = match op {
            Op::Rand0 => (0, SimpleType::Float),
            Op::Rand1 => (1, SimpleType::Float),
            Op::Rand2 => (2, SimpleType::Float),
            Op::Randv0 => (0, SimpleType::Vector),
            Op::Randv1 => (1, SimpleType::Vector),
            Op::Randv2 => (2, SimpleType::Vector),
            _ => return None,
        };
        let words = match of {
            SimpleType::Vector => VECTOR_WORDS,
            _ => 1,
        };
        Some(Self {
            op,
            args,
            of,
            words,
        })
    }
}

impl Fteqcc<'_, '_> {
    /// FTEF-27.26: `random` or `randomv` on a target with its opcode, `op` of its arguments,
    /// each of its own type, into a temporary; on a Hexen II format into `RETURN`, which is
    /// copied out first, as a call's value is ("hexen2 requires the output be def_ret").
    pub(super) fn random(
        &mut self,
        (node, callee): (&Node, &Node),
        random: Random,
        args: &[NodeId],
        gap: Gap,
    ) -> Lowered<Name> {
        if args.len() != random.args {
            return Err(gap.into());
        }
        // A `randomv` records its opcode on a target that has none: `OP_RANDV0` decides.
        if random.of == SimpleType::Vector && !self.context_target(node).valid(Op::Randv0) {
            return self.randomv_call(callee, args, gap);
        }
        let mut read = [None; 2];
        for (slot, &arg) in read.iter_mut().zip(args) {
            *slot = Some(self.random_arg(node, self.node(arg)?, random.of, gap)?.0);
        }
        let format = self.context_target(node).format();
        let hexen2 = format.random_into_return();
        if hexen2 {
            self.clobber();
        }
        // The operands are named as they were read, before the clobber copied a call's value.
        let [a, b] = read;
        let made = if hexen2 {
            // `out = nullsref;`: the result operand is written as none.
            Name::Count(0)
        } else {
            Name::Made(self.next())
        };
        self.push(BodyStatement {
            a,
            b,
            c: Some(made),
            ..BodyStatement::bare(random.op)
        });
        if !hexen2 {
            return Ok(made);
        }
        self.live = Some(random.words);
        Ok(Name::Return)
    }

    /// FTEF-27.26: an argument of `random`, read and made a float as soon as it is
    /// (`QCC_SupplyConversion(e, ev_float, true)`); one of `randomv` is a vector as it is.
    fn random_arg(&mut self, at: &Node, arg: &Node, of: SimpleType, gap: Gap) -> Lowered<Val> {
        let value = (self.value(arg)?, arg.typed.constant);
        match (of, arg.typed.etype) {
            (SimpleType::Float, Some(Etype::Float)) | (SimpleType::Vector, Some(Etype::Vector)) => {
                Ok(value)
            }
            (SimpleType::Float, Some(_)) => self.converted(at, arg, value.0, Etype::Float, gap),
            _ => Err(gap.into()),
        }
    }

    /// FTEF-27.26: `random(scale)` and `random(low, high)` on a target with no `OP_RAND0`: the
    /// arguments, the call of the function, and its value scaled by `scale`, or by
    /// `high - low` with `low` then added.
    pub(super) fn random_call(
        &mut self,
        callee: &Node,
        args: &[NodeId],
        gap: Gap,
    ) -> Lowered<Name> {
        let mut read = Vec::with_capacity(args.len());
        for &arg in args {
            read.push(self.random_arg(callee, self.node(arg)?, SimpleType::Float, gap)?);
        }
        let function = self.place(callee).map_err(|stop| stop.within(gap))?;
        self.clobber();
        self.push(BodyStatement {
            a: Some(function),
            ..BodyStatement::bare(Op::Call0)
        });
        match *read.as_slice() {
            [(scale, _)] => Ok(self.made(Op::MulF, Name::Return, scale)),
            [low, high] => {
                // `high - low` folds only when both are constants.
                let range = match (high, low) {
                    ((_, Some(_)), (_, Some(_))) => {
                        self.emit(callee, None, Op::SubF, high, Some(low), gap)?.0
                    }
                    _ => self.made(Op::SubF, high.0, low.0),
                };
                let scaled = self.made(Op::MulF, Name::Return, range);
                Ok(self.made(Op::AddF, scaled, low.0))
            }
            _ => Err(gap.into()),
        }
    }

    /// FTEF-27.26: `randomv()`, `randomv(scale)` and `randomv(low, high)` on a target with no
    /// `OP_RANDV0`: the arguments, `high - low` for two, then the function called three times,
    /// each value written to a word of `RETURN`, the last word first, multiplied by that word
    /// of the scale; `low` then added. The arguments are named as they were read.
    fn randomv_call(&mut self, callee: &Node, args: &[NodeId], gap: Gap) -> Lowered<Name> {
        let vector = Some(Type::Simple(SimpleType::Vector));
        let mut read = Vec::with_capacity(args.len());
        for &arg in args {
            let arg = self.node(arg)?;
            if arg.typed.ty != vector {
                return Err(gap.into());
            }
            read.push((self.value(arg)?, arg.typed.constant));
        }
        let function = self.place(callee).map_err(|stop| stop.within(gap))?;
        let (low, scale) = match *read.as_slice() {
            [] => (None, None),
            [(scale, _)] => (None, Some(scale)),
            [low, high] => {
                // `high - low` folds only when both are constants.
                let range = match (high, low) {
                    ((_, Some(_)), (_, Some(_))) => {
                        self.emit(callee, None, Op::SubV, high, Some(low), gap)?.0
                    }
                    _ => self.made(Op::SubV, high.0, low.0),
                };
                (Some(low.0), Some(range))
            }
            _ => return Err(gap.into()),
        };
        self.clobber();
        for word in (0..VECTOR_WORDS).rev() {
            self.push(BodyStatement {
                a: Some(function),
                ..BodyStatement::bare(Op::Call0)
            });
            let to = Name::Return.word(word);
            match scale {
                Some(scale) => self.push(BodyStatement {
                    a: Some(Name::Return),
                    b: scale.word(word),
                    c: to,
                    ..BodyStatement::bare(Op::MulF)
                }),
                None if word > 0 => self.push(BodyStatement {
                    a: Some(Name::Return),
                    b: to,
                    ..BodyStatement::bare(Op::StoreF)
                }),
                None => {}
            }
        }
        let Some(low) = low else {
            self.live = Some(VECTOR_WORDS);
            return Ok(Name::Return);
        };
        Ok(self.made(Op::AddV, Name::Return, low))
    }
}
