// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseFunctionCall, QCC_PR_GenerateFunctionCallRef

//! Calls: the arguments passed, the function called, and the out arguments stored back.

use qc_progs::Op;
use qc_sema::tree::{BinaryOp, Expr, Kind, Node, NodeId};
use qc_sema::ty::VarargCount;
use qc_sema::{DefId, DefKind, Etype, FunctionType, Type};

use super::Fteqcc;
use super::arguments::{Call, KeptSelf};
use super::constants::float_immediate;
use super::gap::{Gap, Lowered};
use super::opcodes::stored_by;
use super::random::Random;
use super::sizes::{ENGINE_SLOTS, VECTOR_WORDS};
use crate::Internal;
use crate::ir::{BodyStatement, Effect, Name};

impl<'t> Fteqcc<'t, '_> {
    /// FTEF-32.37: the function a call's callee names: one in parentheses is the function they
    /// hold, and the last operand of a comma the function, its operands before it run first.
    fn callee(&mut self, mut node: &'t Node) -> Lowered<&'t Node> {
        loop {
            match node.kind {
                Kind::Expr(Expr::Paren) => node = self.only_child(node)?,
                Kind::Expr(Expr::Binary(Some(BinaryOp::Comma))) => {
                    let [left, right] = node.children.as_slice() else {
                        return Err(Internal::Unlowered.into());
                    };
                    self.discarded(self.node(*left)?)?;
                    // FTEF-18.5: the value discarded is freed, which no call copies.
                    self.live = None;
                    node = self.node(*right)?;
                }
                _ => return Ok(node),
            }
        }
    }

    /// FTEF-32.27: a call of a function by its name, each argument of its parameter's type
    /// stored to its slot by its size, then `OP_CALLn` of the function; the call's value is in
    /// `RETURN`; each parameter after the arguments the call passes is given its default, an
    /// out parameter passes nothing and is stored back after the call (FTEF-32.24), and on a
    /// target that passes arguments as the call's operands the first two go there
    /// (FTEF-32.19). `gap` is what stops at an argument past the slots. A call's value still
    /// live is copied before the call.
    pub(super) fn call(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let [callee, args @ ..] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let callee = self.callee(self.node(*callee)?)?;
        if let Some(value) = self.call_of_constants(node, args)? {
            return Ok(value);
        }
        self.intrinsic(callee);
        // FTEF-32.39: a callee that names no function, `(c ? f : g)`, is a value made first.
        let computed = matches!(callee.kind, Kind::Expr(Expr::Ternary));
        if !computed
            && !matches!(
                callee.kind,
                Kind::Expr(Expr::Name | Expr::Member | Expr::Prior)
            )
        {
            return Err(gap.into());
        }
        if self.is_translation(callee) {
            return self.translation(args, gap);
        }
        let variant;
        let called = callee
            .typed
            .ty
            .as_ref()
            .and_then(|ty| self.function.index.function_type(ty));
        let function = match called {
            // FTEF-15.11: `prior` is of the wrapping function's own type.
            _ if callee.kind == Kind::Expr(Expr::Prior) => self.function.ty,
            Some(function) => function,
            // A variant is called as a function of any arguments returning a variant.
            _ if callee.typed.etype == Some(Etype::Variant) => {
                variant = FunctionType::variant_call();
                &variant
            }
            _ => return Err(gap.into()),
        };
        let index = self.function.index;
        // The words of the call's value, by its type's layout (`QCC_ClobberDef` copies the
        // whole of it, FTE-18.13).
        let returned = match index.etype(&function.ret).ok_or(gap)? {
            Etype::Void => None,
            Etype::Struct | Etype::Union => {
                Some(index.struct_shape(&function.ret).ok_or(gap)?.words)
            }
            etype => Some(etype.words()),
        };
        let op = node.typed.opcode.ok_or(gap)?;
        if let Some(random) = Random::of(op) {
            return self.random((node, callee), random, args, gap);
        }
        // A call of no arguments with some is `random`'s on a target with no `OP_RAND0`.
        if op == Op::Call0 && !args.is_empty() {
            return self.random_call(callee, args, gap);
        }
        // A float past the parameters a type passes as a double is converted (FTEF-21.37).
        let (passed, passing) = op.call().ok_or(gap)?;
        // FTEF-32.19: on a target with `OP_CALL1H` the first two arguments are the call's own
        // operands, read where they are.
        let operands = passing.operands();
        // FTE-18.6: the call counts at most the engine's slots, the arguments past them stored
        // to their `$parmN` globals.
        let slots = usize::try_from(ENGINE_SLOTS).map_err(|_| Internal::TooLarge)?;
        if passed < args.len() && passed < slots {
            return Err(gap.into());
        }
        let call = Call {
            callee,
            function,
            args,
            operands,
            gap,
        };
        let (called, newself) = self.called(callee, computed, gap)?;
        let read = self.read_arguments(&call)?;
        let after = call.defaults_after(index, passed, read.next_slot)?;
        let after_count = after.len();
        // FTEF-9.26: `self` kept and the object made `self` before the arguments are passed,
        // an argument that names `self` the kept one.
        let kept = newself.map(|(this, object)| self.make_self(this, object));
        let [b, c] = self.pass_arguments(&call, read, after, kept)?;
        // FTEF-32.35: a function with `...NAME` is passed its arguments' count, defaults
        // included, in `__va_count`, once every argument is stored.
        if function.count == VarargCount::Counted {
            let count = u16::try_from(args.len().saturating_add(after_count))
                .map_err(|_| Internal::TooLarge)?;
            self.push(BodyStatement {
                a: Some(float_immediate(f32::from(count))),
                b: Some(Name::VaCount),
                ..BodyStatement::bare(Op::StoreF)
            });
        }
        if [b, c].contains(&Some(Name::Return)) {
            self.live = None;
        }
        self.clobber();
        self.push(BodyStatement {
            a: Some(called),
            b,
            c,
            ..BodyStatement::bare(op)
        });
        // `self` restored from where it was kept.
        if let Some(KeptSelf { this, kept }) = kept {
            self.push(BodyStatement {
                a: Some(kept),
                b: Some(Name::Def(this, 0)),
                ..BodyStatement::bare(Op::StoreEnt)
            });
        }
        self.store_back(function, args, gap)?;
        self.live = returned;
        Ok(Name::Return)
    }

    /// The value of a call that is a constant, which makes no call; `None` for any other.
    fn call_of_constants(&mut self, node: &Node, args: &[NodeId]) -> Lowered<Option<Name>> {
        if node.typed.opcode.is_some() {
            return Ok(None);
        }
        // GMQ-33.6: `__builtin_debug_typestring(x)` is a string constant; `x` makes no code.
        if node.typed.string.is_some() {
            return self.literal(node).map(Some);
        }
        if node.typed.constant.is_none() {
            return Ok(None);
        }
        // FTEF-32.32, FTEF-32.17: a builtin of constants folds, its value a constant and no
        // call, once its arguments' statements are emitted: `floor(0 & f())` still calls `f`.
        for &id in args {
            let arg = self.node(id)?;
            // FTE-18.7: an argument left empty is its parameter's default, which emits nothing.
            if arg.kind != Kind::Expr(Expr::Empty) {
                self.value(arg)?;
            }
        }
        self.literal(node).map(Some)
    }

    /// Whether `callee` is the `_` of `_("text")`.
    fn is_translation(&self, callee: &Node) -> bool {
        callee
            .typed
            .def
            .and_then(|def| self.function.index.def(def))
            .is_some_and(|def| def.generated && def.name == "_")
    }

    /// FTEF-32.22: `_("text")` is the `dotranslate_N` global of its literal, no call.
    fn translation(&mut self, args: &[NodeId], gap: Gap) -> Lowered<Name> {
        let [literal] = args else {
            return Err(gap.into());
        };
        let literal = self.node(*literal)?;
        let Name::String(index) = self.literal(literal)? else {
            return Err(gap.into());
        };
        // FTEF-21.41: the translation is made where its literal starts.
        self.body.translated.push((index.get(), literal.span.start));
        Ok(Name::Translated(index))
    }

    /// The function `callee` is, read before the arguments, and for a method the definition of
    /// `self` and the object the call makes it.
    fn called(
        &mut self,
        callee: &Node,
        computed: bool,
        gap: Gap,
    ) -> Lowered<(Name, Option<(DefId, Name)>)> {
        // A function read from a field is loaded before the arguments.
        let bare = self.member_field(callee);
        // FTEF-9.26: a method's object is read once, before the function a virtual method
        // loads from it, and the call makes it `self`; a method named bare is `this`'s.
        match (callee.typed.helper, bare) {
            (Some(this), Some((object, _))) => {
                let called = self.field_load(callee, gap)?;
                Ok((called, Some((this, self.entity(object)?))))
            }
            (Some(this), None) if callee.kind == Kind::Expr(Expr::Member) && !computed => {
                let (called, object) = self.method(callee, gap)?;
                Ok((called, Some((this, object))))
            }
            _ => {
                // FTEF-24.5: a member read through a pointer is loaded from it.
                let called = if computed || callee.kind == Kind::Expr(Expr::Member) {
                    self.value(callee)?
                } else if callee.kind == Kind::Expr(Expr::Prior) {
                    Name::Prior
                } else if bare.is_some() {
                    self.field_load(callee, gap)?
                } else {
                    self.place(callee).map_err(|stop| stop.within(gap))?
                };
                Ok((called, None))
            }
        }
    }

    /// FTEF-9.26: `self`, the definition `this`, kept in a value of its own and made `object`.
    fn make_self(&mut self, this: DefId, object: Name) -> KeptSelf {
        let kept = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(Name::Def(this, 0)),
            b: Some(kept),
            ..BodyStatement::bare(Op::StoreEnt)
        });
        self.push(BodyStatement {
            a: Some(object),
            b: Some(Name::Def(this, 0)),
            ..BodyStatement::bare(Op::StoreEnt)
        });
        KeptSelf { this, kept }
    }

    /// FTEF-32.24: each `__out` and `__inout` argument of a call of `function` stored back after
    /// it from its parameter's slot (`QCC_StoreSRefToRef(arglist[i], d, false, false)`), a slot
    /// for each three words of the parameters before it (`parm += (func.cast->params[i].type->
    /// size+2)/3`): to an entity's field by its store, to a definition or an element at a
    /// constant index by its type's store; one of more than a vector's words a piece from each
    /// slot's words to the definition's (FTEF-32.25). Any other place is not covered yet.
    fn store_back(&mut self, function: &FunctionType, args: &[NodeId], gap: Gap) -> Lowered<()> {
        let mut slot: u32 = 0;
        for (at, (param, label)) in function
            .params
            .iter()
            .zip(function.labels.0.iter())
            .enumerate()
        {
            let held = slot;
            let words = self.element_words(Some(param)).ok_or(gap)?;
            slot = slot.saturating_add(
                words
                    .saturating_add(2)
                    .checked_div(VECTOR_WORDS)
                    .unwrap_or(1),
            );
            let Some(&arg) = args.get(at).filter(|_| label.passing.comes_back()) else {
                continue;
            };
            if slot > ENGINE_SLOTS {
                return Err(gap.into());
            }
            let target = self.unparenthesised(self.node(arg)?)?;
            let first = u8::try_from(held).map_err(|_| Internal::TooLarge)?;
            let etype = self.function.index.etype(param).ok_or(gap)?;
            if words > VECTOR_WORDS || self.copied_by_size(param) {
                // A field's pieces go through `OP_ADDRESS` of each word, a definition's to it.
                let to = if self.is_field(target)? {
                    let (base, field) = self.field_of(target, gap)?;
                    Err((self.entity(base)?, field))
                } else {
                    Ok(self.struct_place(target)?)
                };
                for (op, word) in self.context_target(target).store_pieces(words) {
                    let from = first
                        .checked_add(
                            u8::try_from(word.checked_div(VECTOR_WORDS).unwrap_or(0))
                                .map_err(|_| Internal::TooLarge)?,
                        )
                        .ok_or(Internal::TooLarge)?;
                    let piece =
                        Name::Parameter(from).word(word.checked_rem(VECTOR_WORDS).unwrap_or(0));
                    let (op, b) = match to {
                        Err((entity, field)) => {
                            let through = match op {
                                Op::StoreV => Op::StorepV,
                                Op::StoreI64 => Op::StorepI64,
                                _ => Op::StorepF,
                            };
                            (
                                through,
                                Some(self.made(Op::Address, entity, Name::Def(field, word))),
                            )
                        }
                        Ok(to) => (op, to.word(word)),
                    };
                    self.push(BodyStatement {
                        a: piece,
                        b,
                        ..BodyStatement::bare(op)
                    });
                }
                continue;
            }
            let value = Name::Parameter(first);
            if self.is_field(target)? {
                let (entity, field) = self.field_place(target, gap)?;
                let through = etype.storep(&self.context_target(target));
                self.write_field(target, (entity, field), value, through);
                continue;
            }
            let place = self.update_place(target, gap)?;
            let store = stored_by(&self.context_target(target), etype).ok_or(gap)?;
            self.push(BodyStatement {
                a: Some(value),
                b: Some(place),
                ..BodyStatement::bare(store)
            });
        }
        Ok(())
    }

    /// FTEF-9.23: `spawn(Class)`, `spawn` called, then `spawnfunc_Class` with the new entity as
    /// `self`, which is kept in a temporary and restored after; the value is the new entity,
    /// copied out of `RETURN` before the second call.
    pub(super) fn spawn(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Spawn);
        let callee = self.node(*node.children.first().ok_or(gap)?)?;
        let (Some(spawn), Some(this), Some(spawnfunc)) =
            (callee.typed.def, node.typed.helper, node.typed.def)
        else {
            return Err(gap.into());
        };
        let def = |def| Some(Name::Def(def, 0));
        self.clobber();
        self.push(BodyStatement {
            a: def(spawn),
            ..BodyStatement::bare(Op::Call0)
        });
        let kept = Name::Made(self.next());
        self.push(BodyStatement {
            a: def(this),
            b: Some(kept),
            ..BodyStatement::bare(Op::StoreEnt)
        });
        self.push(BodyStatement {
            a: Some(Name::Return),
            b: def(this),
            ..BodyStatement::bare(Op::StoreEnt)
        });
        // The new entity is still to be read: the next call copies it out of `RETURN`.
        self.live = Some(1);
        let mark = self.copies.len();
        self.clobber();
        self.push(BodyStatement {
            a: def(spawnfunc),
            ..BodyStatement::bare(Op::Call0)
        });
        self.push(BodyStatement {
            a: Some(kept),
            b: def(this),
            ..BodyStatement::bare(Op::StoreEnt)
        });
        Ok(self.renamed(Name::Return, mark))
    }

    /// FTEF-17.22: an intrinsic's global, a function the compiler defined for a name the program
    /// did not, is made where the call's `callee` names it, before its arguments.
    pub(super) fn intrinsic(&mut self, callee: &Node) {
        let defined = callee.typed.def.filter(|&def| {
            self.function.index.def(def).is_some_and(|def| {
                def.generated && def.kind == DefKind::Global && matches!(def.ty, Type::Function(_))
            })
        });
        if let Some(def) = defined {
            let at = self.next();
            self.body
                .effects
                .push((at, Effect::Make(Name::Def(def, 0))));
        }
    }
}
