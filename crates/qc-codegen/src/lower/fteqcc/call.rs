// SPDX-License-Identifier: GPL-3.0-or-later

//! Calls: the arguments passed, the function called, and the out arguments stored back.

use qc_progs::Op;
use qc_sema::tree::{BinaryOp, Expr, Kind, Node, NodeId};
use qc_sema::ty::{Passing, VarargCount, VarargFloats};
use qc_sema::{DefKind, Etype, FunctionType, ModuleIndex, Type, held_load, slot_load};

use super::Fteqcc;
use super::constants::float_immediate;
use super::gap::{Gap, Lowered};
use super::opcodes::{field_load_op, slot_store, stored_by};
use super::random::Random;
use super::sizes::{ENGINE_SLOTS, PAIR_WORDS, VECTOR_WORDS};
use crate::Internal;
use crate::ir::{BodyStatement, Effect, Name};

/// FTE-18.7: the default each parameter of `function` in `params` takes, after the arguments
/// a call of `callee` passes, with its slot, a slot each from `first`, and its store: the one
/// the function's definition reads when it is called by name, else its type's; `None` where one
/// is not covered.
fn defaults(
    index: &ModuleIndex,
    callee: &Node,
    function: &FunctionType,
    (params, first): (std::ops::Range<usize>, usize),
) -> Option<Vec<(Name, u8, Op)>> {
    let named = callee.kind == Kind::Expr(Expr::Name);
    let mut defaults = Vec::with_capacity(params.len());
    for (at, slot) in params.zip(first..) {
        let slot = u8::try_from(slot).ok()?;
        let param = u8::try_from(at).ok()?;
        let label = function.labels.0.get(at)?;
        let default = match (named, label.default_value) {
            (true, _) => Name::Default(param),
            (false, Some(value)) => Name::Immediate(value),
            (false, None) => return None,
        };
        let store = if function
            .params
            .get(at)
            .is_some_and(Type::is_variant_parameter)
        {
            Op::StoreV
        } else {
            slot_store(index.etype(function.params.get(at)?)?)?
        };
        defaults.push((default, slot, store));
    }
    Some(defaults)
}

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
    #[expect(
        clippy::too_many_lines,
        reason = "FTEF-32.27: a call's statements in the order FTEQCC emits them, read whole"
    )]
    pub(super) fn call(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let [callee, args @ ..] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let callee = self.callee(self.node(*callee)?)?;
        // GMQ-33.6: `__builtin_debug_typestring(x)` is a string constant; `x` makes no code.
        if node.typed.opcode.is_none() && node.typed.string.is_some() {
            return self.literal(node);
        }
        // FTEF-32.32, FTEF-32.17: a builtin of constants folds, its value a constant and no
        // call, once its arguments' statements are emitted: `floor(0 & f())` still calls `f`.
        if node.typed.opcode.is_none() && node.typed.constant.is_some() {
            for &id in args {
                let arg = self.node(id)?;
                // FTE-18.7: an argument left empty is its parameter's default, which emits nothing.
                if arg.kind != Kind::Expr(Expr::Empty) {
                    self.value(arg)?;
                }
            }
            return self.literal(node);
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
        // FTEF-32.22: `_("text")` is the `dotranslate_N` global of its literal, no call.
        let translation = callee
            .typed
            .def
            .and_then(|def| self.function.index.def(def))
            .is_some_and(|def| def.generated && def.name == "_");
        if translation {
            let [literal] = args else {
                return Err(gap.into());
            };
            let literal = self.node(*literal)?;
            let Name::String(index) = self.literal(literal)? else {
                return Err(gap.into());
            };
            // FTEF-21.41: the translation is made where its literal starts.
            self.body.translated.push((index.get(), literal.span.start));
            return Ok(Name::Translated(index));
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
        // A function read from a field is loaded before the arguments.
        let bare = self.member_field(callee);
        // FTEF-9.26: a method's object is read once, before the function a virtual method
        // loads from it, and the call makes it `self`; a method named bare is `this`'s.
        let (called, newself) = match (callee.typed.helper, bare) {
            (Some(this), Some((object, _))) => {
                let called = self.field_load(callee, gap)?;
                (called, Some((this, self.entity(object)?)))
            }
            (Some(this), None) if callee.kind == Kind::Expr(Expr::Member) && !computed => {
                let (called, object) = self.method(callee, gap)?;
                (called, Some((this, object)))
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
                (called, None)
            }
        };
        let mut stores = Vec::with_capacity(args.len());
        let mut loads = Vec::new();
        let mut wides = Vec::new();
        let mut registers = [None; 2];
        // FTEF-32.25: the slot each argument starts at, a struct passed in pieces taking one
        // for each three of its words.
        let mut next_slot: usize = 0;
        for (at, &arg) in args.iter().enumerate() {
            let arg = self.node(arg)?;
            let slot = next_slot;
            next_slot = next_slot.saturating_add(1);
            // FTE-18.7: an argument left empty is its parameter's default, read where it is.
            if arg.kind == Kind::Expr(Expr::Empty) {
                let [(default, to, store)] =
                    defaults(index, callee, function, (at..at.saturating_add(1), slot))
                        .ok_or(gap)?[..]
                else {
                    return Err(gap.into());
                };
                match (slot < operands).then(|| registers.get_mut(slot)).flatten() {
                    Some(operand) => *operand = Some((default, self.copies.len())),
                    None => stores.push((default, self.copies.len(), to, store)),
                }
                continue;
            }
            // FTEF-32.24: `__out args do not actually need to pass anything`: not read, one slot
            // whatever its words, an operand of the call's written as none.
            if function.labels.0.get(at).map(|label| label.passing) == Some(Passing::Out) {
                if let Some(operand) = (slot < operands).then(|| registers.get_mut(slot)).flatten()
                {
                    *operand = Some((Name::Count(0), self.copies.len()));
                }
                continue;
            }
            // An argument of another basic type is converted first (FTEF-29.21), one cast to a
            // boolean compared with zero (FTEF-23.8); one past the parameters of a variadic
            // function is passed as it is.
            // An array named alone is passed as its address.
            let from = if self.array_head(self.unparenthesised(arg)?).is_some() {
                Etype::Pointer
            } else {
                arg.typed.etype.ok_or(gap)?
            };
            let to = match function.params.get(at) {
                Some(param) => index.etype(param).ok_or(gap)?,
                // FTEF-21.37: a float past the parameters a type passes as a double is cast
                // to one.
                None if from == Etype::Float && function.varargs == VarargFloats::Doubles => {
                    Etype::Double
                }
                None => from,
            };
            let store = match to {
                // FTEF-32.25: a struct or a union of up to three words is stored to its slot by
                // its size; one of more is copied in pieces, a slot for each three words, once
                // every argument is read.
                Etype::Struct | Etype::Union => {
                    // FTEF-6.34: a struct an entity's field holds is loaded in pieces, held back
                    // as a field's load is, each to its slot's word, which is not lowered.
                    if self.field_of(self.unparenthesised(arg)?, gap).is_ok() {
                        return Err(gap.into());
                    }
                    // Its layout is kept by the type as it is written, its parameter's.
                    let ty = function
                        .params
                        .get(at)
                        .or(arg.typed.ty.as_ref())
                        .ok_or(gap)?;
                    let words = self.shape_of(ty).ok_or(gap)?.words;
                    let target = self.context_target(arg);
                    match words {
                        VECTOR_WORDS => Op::StoreV,
                        PAIR_WORDS if target.valid(Op::StoreI64) => Op::StoreI64,
                        PAIR_WORDS => Op::StoreV,
                        1 => Op::StoreF,
                        _ => {
                            let value = self.value(arg)?;
                            if !matches!(value, Name::Def(..) | Name::Made(_)) {
                                return Err(gap.into());
                            }
                            let taken = usize::try_from(words.div_ceil(VECTOR_WORDS))
                                .map_err(|_| Internal::TooLarge)?;
                            next_slot = slot.saturating_add(taken);
                            wides.push((value, self.copies.len(), slot, (words, target)));
                            continue;
                        }
                    }
                }
                // FTE-18.9: a variant or a field of one takes three words, whatever is passed.
                _ if function
                    .params
                    .get(at)
                    .is_some_and(Type::is_variant_parameter) =>
                {
                    Op::StoreV
                }
                // FTEF-32.27: two words by `OP_STORE_I64` where the target has it, else
                // `OP_STORE_V`.
                Etype::Int64 | Etype::Uint64 | Etype::Double => {
                    if self.context_target(arg).valid(Op::StoreI64) {
                        Op::StoreI64
                    } else {
                        Op::StoreV
                    }
                }
                _ => slot_store(to).ok_or(gap)?,
            };
            let register = (slot < operands).then_some(slot);
            let slot = u8::try_from(slot).map_err(|_| Internal::TooLarge)?;
            // FTE-18.11: a field read as an argument, in parentheses or not, is loaded once
            // every argument is read: to its slot by its size, or as the field's own load to
            // a value an operand names.
            let arg = self.unparenthesised(arg)?;
            // FTEF-32.20, FTEF-32.28: one whose type is not the parameter's is loaded where it
            // is read, by its own type's load, and its value converted.
            let same = from == to
                && function
                    .params
                    .get(at)
                    .is_none_or(|param| self.same_type(arg.typed.ty.as_ref(), param));
            if same && self.is_field(arg)? {
                let (entity, field) = self.field_place(arg, Gap::Expr(Expr::Member))?;
                let load = BodyStatement {
                    a: Some(entity),
                    b: Some(field),
                    ..BodyStatement::bare(field_load_op(arg.typed.etype).ok_or(gap)?)
                };
                loads.push((load, self.copies.len(), (slot, register)));
                continue;
            }
            let value = self.value(arg)?;
            // FTEF-32.29: an element's is loaded as a field is: the load its reading made last,
            // into a temporary.
            let referenced = matches!(arg.kind, Kind::Expr(Expr::Index | Expr::Member))
                || self.array_head(arg).is_some();
            let held = self.body.statements.last().copied().filter(|last| {
                referenced
                    && held_load(last.op)
                    && matches!(value, Name::Made(_))
                    && last.c == Some(value)
            });
            if let Some(load) = held {
                if from != to {
                    return Err(gap.into());
                }
                self.body.statements.pop();
                loads.push((load, self.copies.len(), (slot, register)));
                continue;
            }
            let value = self.converted(arg, arg, value, to, gap)?.0;
            match register.and_then(|register| registers.get_mut(register)) {
                Some(operand) => *operand = Some((value, self.copies.len())),
                None => stores.push((value, self.copies.len(), slot, store)),
            }
        }
        // The parameters after the arguments take their defaults, to the slots the call passes
        // past the arguments', a struct's in pieces among them. The call counts at most the
        // engine's slots (FTE-18.6): none follows where no parameter is left, and a count of all
        // of them is every one left only when they all fit.
        let left = function.params.len().saturating_sub(args.len());
        let defaulted = match passed.checked_sub(next_slot) {
            _ if left == 0 => 0,
            Some(defaulted) if passed < slots || next_slot.saturating_add(left) <= slots => {
                defaulted
            }
            _ => return Err(gap.into()),
        };
        let after = defaults(
            index,
            callee,
            function,
            (args.len()..args.len().saturating_add(defaulted), next_slot),
        )
        .ok_or(gap)?;
        let after_count = after.len();
        // FTEF-9.26: `self` kept and the object made `self` before the arguments are passed,
        // an argument that names `self` the kept one.
        let kept = newself.map(|(this, object)| {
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
            (this, kept)
        });
        let unswapped = |name: Name| match kept {
            Some((this, kept)) if name == Name::Def(this, 0) => kept,
            _ => name,
        };
        let mut operand = [None; 2];
        // FTE-18.11: a register's is the argument's own load, a slot's by its size.
        for (load, mark, (slot, register)) in loads.iter().copied() {
            let from = load.a.map(|from| unswapped(self.renamed(from, mark)));
            let (op, to) = match register.and_then(|register| operand.get_mut(register)) {
                Some(operand) => {
                    let made = Name::Made(self.next());
                    *operand = Some(made);
                    (load.op, made)
                }
                None => (slot_load(load.op), Name::Parameter(slot)),
            };
            self.push(BodyStatement {
                op,
                a: from,
                c: Some(to),
                ..load
            });
        }
        // FTEF-32.25: a struct in pieces is copied before the other arguments are stored, by the
        // widest store the target has for each piece, to the words of its slots: of a slot that
        // is one of the call's operands, to a value of its own, made at its first piece, which
        // the operand names.
        for &(value, mark, slot, (words, target)) in &wides {
            let value = unswapped(self.renamed(value, mark));
            self.wide_pieces(value, (slot, operands), (words, target), &mut operand)?;
        }
        // FTE-18.12: only the first store can fold, into the statement that made its value,
        // and none after a field's load or a struct's pieces.
        let mut first = loads.is_empty() && wides.is_empty();
        for (value, mark, slot, store) in stores {
            let value = unswapped(self.renamed(value, mark));
            let to = Some(Name::Parameter(slot));
            if first && let Some(made) = self.made_last_temporary(value) {
                made.c = to;
            } else {
                self.push(BodyStatement {
                    a: Some(value),
                    b: to,
                    ..BodyStatement::bare(store)
                });
            }
            first = false;
        }
        for (default, slot, store) in after {
            match operand
                .get_mut(usize::from(slot))
                .filter(|_| usize::from(slot) < operands)
            {
                Some(operand) => *operand = Some(default),
                None => self.push(BodyStatement {
                    a: Some(default),
                    b: Some(Name::Parameter(slot)),
                    ..BodyStatement::bare(store)
                }),
            }
        }
        // An operand read where it is names a call's value it reads, which is not copied.
        for (operand, register) in operand.iter_mut().zip(registers) {
            if let Some((value, mark)) = register {
                *operand = Some(unswapped(self.renamed(value, mark)));
            }
        }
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
        if operand.contains(&Some(Name::Return)) {
            self.live = None;
        }
        self.clobber();
        let [b, c] = operand;
        self.push(BodyStatement {
            a: Some(called),
            b,
            c,
            ..BodyStatement::bare(op)
        });
        // `self` restored from where it was kept.
        if let Some((this, kept)) = kept {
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
