// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GenerateFunctionCallRef

//! A call's arguments: each read in turn, then all passed, in the slots or as the call's own
//! operands, and the defaults of the parameters no argument is given for.

use qc_progs::{Op, OpcodeTarget};
use qc_sema::tree::{Expr, Kind, Node, NodeId};
use qc_sema::ty::{Passing, VarargFloats};
use qc_sema::{DefId, Etype, FunctionType, ModuleIndex, Type, held_load, slot_load};

use super::Fteqcc;
use super::gap::{Gap, Lowered};
use super::opcodes::{field_load_op, slot_store};
use super::sizes::{ENGINE_SLOTS, PAIR_WORDS, VECTOR_WORDS};
use crate::Internal;
use crate::ir::{BodyStatement, Name};

/// A call whose arguments are read and passed.
pub(super) struct Call<'c> {
    /// What the call names its function by.
    pub(super) callee: &'c Node,
    /// The function's type.
    pub(super) function: &'c FunctionType,
    /// The arguments as written.
    pub(super) args: &'c [NodeId],
    /// How many of the first slots are the call's own operands (FTEF-32.19).
    pub(super) operands: usize,
    /// What stops at an argument the lowering does not cover.
    pub(super) gap: Gap,
}

/// A value read, which a call made since may have copied out of `RETURN`.
#[derive(Clone, Copy)]
struct Held {
    value: Name,
    /// How many copies out of `RETURN` there were when it was read.
    mark: usize,
}

/// A field's load that waits until every argument is read (FTE-18.11).
#[derive(Clone, Copy)]
struct HeldLoad {
    load: BodyStatement,
    mark: usize,
    slot: u8,
    /// The operand of the call it is passed as, when it is one.
    register: Option<usize>,
}

/// A struct of more than a vector's words, passed in pieces (FTEF-32.25).
#[derive(Clone, Copy)]
struct Wide {
    value: Held,
    /// The first slot it takes.
    slot: usize,
    words: u32,
    target: OpcodeTarget,
}

/// The arguments of a call read so far, none passed yet.
#[derive(Default)]
pub(super) struct Arguments {
    /// The values stored to a slot, with the store.
    stores: Vec<(Held, u8, Op)>,
    loads: Vec<HeldLoad>,
    wides: Vec<Wide>,
    /// The values the call's own operands name.
    registers: [Option<Held>; 2],
    /// The slot the next argument starts at, a struct passed in pieces taking one for each
    /// three of its words (FTEF-32.25).
    pub(super) next_slot: usize,
}

/// `self` while a method's call has made it the object (FTEF-9.26).
#[derive(Clone, Copy)]
pub(super) struct KeptSelf {
    /// The definition of `self`.
    pub(super) this: DefId,
    /// Where its value from before the call is.
    pub(super) kept: Name,
}

/// How an argument is passed.
enum ArgumentStore {
    /// By one store.
    Whole(Op),
    /// In pieces, this many words by the stores of the target.
    Pieces(u32, OpcodeTarget),
}

/// The default a parameter takes, its slot and its store.
type DefaultArgument = (Name, u8, Op);

/// FTE-18.7: the default each parameter of `function` in `params` takes, after the arguments
/// a call of `callee` passes, with its slot, a slot each from `first`, and its store: the one
/// the function's definition reads when it is called by name, else its type's; `None` where one
/// is not covered.
fn defaults(
    index: &ModuleIndex,
    callee: &Node,
    function: &FunctionType,
    (params, first): (std::ops::Range<usize>, usize),
) -> Option<Vec<DefaultArgument>> {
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

impl Call<'_> {
    /// The operand of the call that slot `slot` is, when it is one.
    fn register(&self, slot: usize) -> Option<usize> {
        (slot < self.operands).then_some(slot)
    }

    /// The defaults of the parameters after the arguments, to the slots the call passes past
    /// the arguments', which end at `next_slot`. The call counts at most the engine's slots
    /// (FTE-18.6), here `passed`: none follows where no parameter is left, and a count of all
    /// of them is every one left only when they all fit.
    pub(super) fn defaults_after(
        &self,
        index: &ModuleIndex,
        passed: usize,
        next_slot: usize,
    ) -> Lowered<Vec<DefaultArgument>> {
        let slots = usize::try_from(ENGINE_SLOTS).map_err(|_| Internal::TooLarge)?;
        let args = self.args.len();
        let left = self.function.params.len().saturating_sub(args);
        let defaulted = match passed.checked_sub(next_slot) {
            _ if left == 0 => 0,
            Some(defaulted) if passed < slots || next_slot.saturating_add(left) <= slots => {
                defaulted
            }
            _ => return Err(self.gap.into()),
        };
        let params = args..args.saturating_add(defaulted);
        let after = defaults(index, self.callee, self.function, (params, next_slot));
        Ok(after.ok_or(self.gap)?)
    }
}

impl KeptSelf {
    /// `name`, or the kept value where it names `self`.
    fn unswapped(kept: Option<Self>, name: Name) -> Name {
        match kept {
            Some(Self { this, kept }) if name == Name::Def(this, 0) => kept,
            _ => name,
        }
    }
}

impl Fteqcc<'_, '_> {
    /// Reads each argument of `call`, in order.
    pub(super) fn read_arguments(&mut self, call: &Call<'_>) -> Lowered<Arguments> {
        let mut read = Arguments::default();
        for (at, &arg) in call.args.iter().enumerate() {
            let arg = self.node(arg)?;
            self.read_argument(call, (at, arg), &mut read)?;
        }
        Ok(read)
    }

    /// Reads the argument `arg` of the parameter at `at`, and keeps in `read` how it is to be
    /// passed.
    fn read_argument(
        &mut self,
        call: &Call<'_>,
        (at, arg): (usize, &Node),
        read: &mut Arguments,
    ) -> Lowered<()> {
        let (index, function, gap) = (self.function.index, call.function, call.gap);
        let slot = read.next_slot;
        read.next_slot = slot.saturating_add(1);
        let register = call.register(slot);
        // FTE-18.7: an argument left empty is its parameter's default, read where it is.
        if arg.kind == Kind::Expr(Expr::Empty) {
            let [(default, to, store)] = defaults(
                index,
                call.callee,
                function,
                (at..at.saturating_add(1), slot),
            )
            .ok_or(gap)?[..] else {
                return Err(gap.into());
            };
            read.hold(register, self.held(default), (to, store));
            return Ok(());
        }
        // FTEF-32.24: `__out args do not actually need to pass anything`: not read, one slot
        // whatever its words, an operand of the call's written as none.
        if function.labels.0.get(at).map(|label| label.passing) == Some(Passing::Out) {
            if let Some(operand) = register.and_then(|at| read.registers.get_mut(at)) {
                *operand = Some(self.held(Name::Count(0)));
            }
            return Ok(());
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
        let store = match self.argument_store(call, (at, arg), to)? {
            ArgumentStore::Whole(store) => store,
            ArgumentStore::Pieces(words, target) => {
                let value = self.value(arg)?;
                if !matches!(value, Name::Def(..) | Name::Made(_)) {
                    return Err(gap.into());
                }
                let taken = usize::try_from(words.div_ceil(VECTOR_WORDS))
                    .map_err(|_| Internal::TooLarge)?;
                read.next_slot = slot.saturating_add(taken);
                read.wides.push(Wide {
                    value: self.held(value),
                    slot,
                    words,
                    target,
                });
                return Ok(());
            }
        };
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
            read.loads.push(self.hold_load(load, slot, register));
            return Ok(());
        }
        let value = self.value(arg)?;
        if let Some(load) = self.last_load(arg, value) {
            if from != to {
                return Err(gap.into());
            }
            self.body.statements.pop();
            read.loads.push(self.hold_load(load, slot, register));
            return Ok(());
        }
        let value = self.converted(arg, arg, value, to, gap)?.0;
        read.hold(register, self.held(value), (slot, store));
        Ok(())
    }

    /// `value`, read now.
    fn held(&self, value: Name) -> Held {
        Held {
            value,
            mark: self.copies.len(),
        }
    }

    /// `load`, made now, to pass in `slot`.
    fn hold_load(&self, load: BodyStatement, slot: u8, register: Option<usize>) -> HeldLoad {
        HeldLoad {
            load,
            mark: self.copies.len(),
            slot,
            register,
        }
    }

    /// How the argument `arg` of the parameter at `at`, of the basic type `to`, is passed.
    fn argument_store(
        &self,
        call: &Call<'_>,
        (at, arg): (usize, &Node),
        to: Etype,
    ) -> Lowered<ArgumentStore> {
        let gap = call.gap;
        let param = call.function.params.get(at);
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
                let ty = param.or(arg.typed.ty.as_ref()).ok_or(gap)?;
                let words = self.shape_of(ty).ok_or(gap)?.words;
                let target = self.context_target(arg);
                match words {
                    VECTOR_WORDS => Op::StoreV,
                    PAIR_WORDS if target.valid(Op::StoreI64) => Op::StoreI64,
                    PAIR_WORDS => Op::StoreV,
                    1 => Op::StoreF,
                    _ => return Ok(ArgumentStore::Pieces(words, target)),
                }
            }
            // FTE-18.9: a variant or a field of one takes three words, whatever is passed.
            _ if param.is_some_and(Type::is_variant_parameter) => Op::StoreV,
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
        Ok(ArgumentStore::Whole(store))
    }

    /// FTEF-32.29: an element's is loaded as a field is: the load its reading made last,
    /// into the temporary `value`.
    fn last_load(&self, arg: &Node, value: Name) -> Option<BodyStatement> {
        let referenced = matches!(arg.kind, Kind::Expr(Expr::Index | Expr::Member))
            || self.array_head(arg).is_some();
        self.body.statements.last().copied().filter(|last| {
            referenced
                && held_load(last.op)
                && matches!(value, Name::Made(_))
                && last.c == Some(value)
        })
    }

    /// Passes the arguments `read` and the defaults `after` them, in the order FTEQCC does:
    /// the loads held back, the structs in pieces, the stores, then the defaults. Gives the
    /// call's own operands. An argument that names `self` names the one `kept`.
    pub(super) fn pass_arguments(
        &mut self,
        call: &Call<'_>,
        read: Arguments,
        after: Vec<DefaultArgument>,
        kept: Option<KeptSelf>,
    ) -> Lowered<[Option<Name>; 2]> {
        let mut operands = [None; 2];
        // FTE-18.11: a register's is the argument's own load, a slot's by its size.
        for held in &read.loads {
            let load = held.load;
            let from = load
                .a
                .map(|from| KeptSelf::unswapped(kept, self.renamed(from, held.mark)));
            let (op, to) = match held.register.and_then(|at| operands.get_mut(at)) {
                Some(operand) => {
                    let made = Name::Made(self.next());
                    *operand = Some(made);
                    (load.op, made)
                }
                None => (slot_load(load.op), Name::Parameter(held.slot)),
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
        for wide in &read.wides {
            let value = self.passed(wide.value, kept);
            self.wide_pieces(
                value,
                (wide.slot, call.operands),
                (wide.words, wide.target),
                &mut operands,
            )?;
        }
        // FTE-18.12: only the first store can fold, into the statement that made its value,
        // and none after a field's load or a struct's pieces.
        let mut first = read.loads.is_empty() && read.wides.is_empty();
        for (held, slot, store) in read.stores {
            let value = self.passed(held, kept);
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
            let register = call.register(usize::from(slot));
            match register.and_then(|at| operands.get_mut(at)) {
                Some(operand) => *operand = Some(default),
                None => self.push(BodyStatement {
                    a: Some(default),
                    b: Some(Name::Parameter(slot)),
                    ..BodyStatement::bare(store)
                }),
            }
        }
        // An operand read where it is names a call's value it reads, which is not copied.
        for (operand, register) in operands.iter_mut().zip(read.registers) {
            if let Some(held) = register {
                *operand = Some(self.passed(held, kept));
            }
        }
        Ok(operands)
    }

    /// The name a value read as an argument has now that every argument is read.
    fn passed(&self, held: Held, kept: Option<KeptSelf>) -> Name {
        KeptSelf::unswapped(kept, self.renamed(held.value, held.mark))
    }
}

impl Arguments {
    /// Keeps `value` to pass as the call's operand `register`, or by a store to a slot.
    fn hold(&mut self, register: Option<usize>, value: Held, (slot, store): (u8, Op)) {
        match register.and_then(|at| self.registers.get_mut(at)) {
            Some(operand) => *operand = Some(value),
            None => self.stores.push((value, slot, store)),
        }
    }
}
