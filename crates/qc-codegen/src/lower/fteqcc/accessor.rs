// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_RefToDef, QCC_StoreSRefToRef

//! The get and set functions of an `accessor` type's members.

use qc_progs::Op;
use qc_sema::tree::{Accessor, Constant, Expr, Kind, Node};
use qc_sema::{DefId, Etype};

use super::Fteqcc;
use super::gap::{Gap, Lowered};
use super::opcodes::slot_store;
use super::sizes::VECTOR_COMPONENTS;
use crate::Internal;
use crate::ir::{BodyStatement, Name};

impl Fteqcc<'_, '_> {
    /// FTEF-10.7: a read of the accessor member `node`, a call of its `get` function with the
    /// accessor and its index (FTEF-10.14); the value is the call's, in `RETURN`.
    pub(super) fn accessor_get(&mut self, node: &Node, accessor: &Accessor) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Member);
        let getter = accessor.getter.ok_or(gap)?;
        let args = self.accessor_args(node, accessor, gap)?;
        self.accessor_call(node, getter, (&args, None), gap)?;
        Ok(Name::Return)
    }

    /// FTEF-10.7: `target = value` of the accessor member `target`, a call of its `set` function
    /// with the accessor, its index and the value made the type its `set` member stores; the
    /// value is the one stored.
    pub(super) fn accessor_set(
        &mut self,
        (target, value): (&Node, &Node),
        accessor: &Accessor,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let setter = accessor.setter.ok_or(gap)?;
        let mut args = self.accessor_args(target, accessor, gap)?;
        let to = self.function.index.etype(&accessor.set_ty).ok_or(gap)?;
        let read = self.value(value)?;
        let stored = self.converted(target, value, read, to, gap)?.0;
        let mark = self.copies.len();
        args.push((stored, mark));
        let kept = args.len().checked_sub(1);
        self.accessor_call(target, setter, (&args, kept), gap)?;
        Ok(self.renamed(stored, mark))
    }

    /// The accessor and the index an accessor member's functions take first, each read with
    /// the copies made before it (`accessor_args`): the object of a member that takes an index
    /// is the member's own, and the index is made the indexer's type, an integer 0 when the
    /// member takes one and none is given.
    fn accessor_args(
        &mut self,
        node: &Node,
        accessor: &Accessor,
        gap: Gap,
    ) -> Lowered<Vec<(Name, usize)>> {
        let (object, index) = match (node.kind, node.children.as_slice()) {
            (Kind::Expr(Expr::Index), [base, index]) => {
                let base = self.node(*base)?;
                let indexed = base.kind == Kind::Expr(Expr::Member)
                    && base
                        .typed
                        .accessor
                        .as_ref()
                        .is_some_and(|member| member.indexer.is_some());
                let object = if indexed {
                    self.only_child(base)?
                } else {
                    base
                };
                (object, Some(self.node(*index)?))
            }
            (Kind::Expr(Expr::Member), [object]) => (self.node(*object)?, None),
            _ => return Err(gap.into()),
        };
        let mut args = Vec::with_capacity(VECTOR_COMPONENTS);
        let read = self.value(object)?;
        args.push((read, self.copies.len()));
        if let Some(indexer) = &accessor.indexer {
            let to = self.function.index.etype(indexer).ok_or(gap)?;
            let index = match index {
                Some(index) => {
                    let read = self.value(index)?;
                    self.converted(node, index, read, to, gap)?.0
                }
                None => Name::Immediate(Constant::int(0).immediate().ok_or(gap)?),
            };
            args.push((index, self.copies.len()));
        }
        Ok(args)
    }

    /// FTEF-10.14: the call of an accessor member's function `function` with `args`, as a call
    /// the program writes is (FTE-18.12): on a target with `OP_CALL1H` the first two the call's
    /// own operands, the rest each stored to its slot by its size, the first folded into the
    /// statement that made it; a call's value still live is copied before the call, the one
    /// the argument `kept` reads too, which the store returns (`QCC_UnFreeTemp(source)`).
    fn accessor_call(
        &mut self,
        node: &Node,
        function: DefId,
        (args, kept): (&[(Name, usize)], Option<usize>),
        gap: Gap,
    ) -> Lowered<()> {
        let index = self.function.index;
        let Some(called) = index
            .def(function)
            .and_then(|def| index.function_type(&def.ty))
        else {
            return Err(gap.into());
        };
        let registers = self.context_target(node).valid(Op::Call1h);
        let calls = if registers {
            Op::CALLS_BY_OPERANDS.as_slice()
        } else {
            Op::CALLS.as_slice()
        };
        let op = *calls.get(args.len()).ok_or(gap)?;
        let operands = op.call().map_or(0, |(_, passing)| passing.operands());
        let mut operand = [None; 2];
        let mut first = true;
        for (slot, &(value, mark)) in args.iter().enumerate() {
            let value = self.renamed(value, mark);
            if let Some(operand) = operand.get_mut(slot).filter(|_| slot < operands) {
                *operand = Some(value);
                continue;
            }
            let param = called.params.get(slot).ok_or(gap)?;
            let store = slot_store(index.etype(param).ok_or(gap)?).ok_or(gap)?;
            let to = Some(Name::Parameter(
                u8::try_from(slot).map_err(|_| Internal::TooLarge)?,
            ));
            if first && let Some(made) = self.made_last_temporary(value) {
                made.c = to;
            } else {
                let live = self.live;
                self.push(BodyStatement {
                    a: Some(value),
                    b: to,
                    ..BodyStatement::bare(store)
                });
                if kept == Some(slot) {
                    self.live = live;
                }
            }
            first = false;
        }
        if operand.contains(&Some(Name::Return)) {
            self.live = None;
        }
        self.clobber();
        let [b, c] = operand;
        self.push(BodyStatement {
            a: Some(Name::Def(function, 0)),
            b,
            c,
            ..BodyStatement::bare(op)
        });
        self.live = match index.etype(&called.ret).ok_or(gap)? {
            Etype::Void => None,
            etype => Some(etype.words()),
        };
        Ok(())
    }
}
