// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseState, QCC_PR_ParseStatement

//! State headers, frame cycles and `thinktime`.

use qc_progs::Op;
use qc_sema::tree::{Animated, Kind, Node, Stmt};
use qc_sema::{Etype, SimpleType, Type};

use super::Fteqcc;
use super::constants::float_immediate;
use super::gap::{Gap, Lowered};
use crate::ir::{BodyStatement, Effect, Name};

impl Fteqcc<'_, '_> {
    /// FTEF-18.3: the state header `[frame, think]`, `OP_STATE` of the frame and the think
    /// function where the target's frame rate needs no other statements.
    pub(super) fn state(&mut self, node: &Node) -> Lowered<()> {
        if let [cycle] = node.children.as_slice()
            && let cycle = self.node(*cycle)?
            && let Kind::Cycle(animated) = cycle.kind
        {
            return self.cycle(cycle, animated);
        }
        let [frame, think] = node.children.as_slice() else {
            return Err(Gap::Stmt(Stmt::State).into());
        };
        let (frame, think) = (self.node(*frame)?, self.node(*think)?);
        let frame = self.value(frame)?;
        let think = self.value(think)?;
        self.state_of(node, Animated::Frame, (frame, think))
    }

    /// FTEF-14.88: `OP_STATE` of `frame` and `think`, as `QCC_PR_StatementFlags` writes it:
    /// the opcode itself at the engine's rate, else, and always for `weaponframe`,
    /// `self.frame = frame; self.think = think; self.nextthink = time + 1/rate;` through the
    /// fields' addresses, each definition the one of its name and of the type FTEQCC asks for.
    fn state_of(
        &mut self,
        node: &Node,
        animated: Animated,
        (frame, think): (Name, Name),
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::State);
        let rate = self.tree.context().frame_rate_at(node.span.start);
        let format = self.context_target(node).format();
        let interval = match animated {
            Animated::WeaponFrame => rate.weapon_interval(format),
            Animated::Frame => match rate.state_interval(format) {
                Some(interval) => interval,
                None => {
                    self.push(BodyStatement {
                        a: Some(frame),
                        b: Some(think),
                        ..BodyStatement::bare(Op::State)
                    });
                    return Ok(());
                }
            },
        };
        let index = self.function.index;
        let typed = |name: &str, wanted: &dyn Fn(&Type) -> bool| {
            index
                .global_named(name)
                .filter(|&def| {
                    index
                        .def(def)
                        .is_some_and(|d| wanted(index.alias(&d.ty).unwrap_or(&d.ty)))
                })
                .map(|def| Name::Def(def, 0))
                .ok_or(gap)
        };
        let float = Type::Simple(SimpleType::Float);
        let float_field = Type::Field(std::rc::Rc::new(float.clone()));
        let entity = typed("self", &|ty| *ty == Type::Simple(SimpleType::Entity))?;
        let time = typed("time", &|ty| *ty == float)?;
        let frame_field = typed(animated.field(), &|ty| *ty == float_field)?;
        let think_field = typed(
            "think",
            &|ty| matches!(ty, Type::Field(held) if held.is_function()),
        )?;
        let nextthink = typed("nextthink", &|ty| *ty == float_field)?;
        let target = self.context_target(node);
        let fields = [(frame_field, Etype::Float), (think_field, Etype::Function)];
        for ((field, etype), value) in fields.into_iter().zip([frame, think]) {
            let through = etype.storep(&target);
            self.store_field(&target, (Some(etype), through), (entity, field), value);
        }
        let step = float_immediate(interval);
        let at = self.next();
        self.body.effects.push((at, Effect::Make(step)));
        let next = self.made(Op::AddF, time, step);
        let through = Etype::Float.storep(&target);
        self.store_field(
            &target,
            (Some(Etype::Float), through),
            (entity, nextthink),
            next,
        );
        Ok(())
    }

    /// FTEF-34.21: `thinktime e : t;`, `t` made a float: `OP_THINKTIME` of the two where the
    /// target has it, else `OP_ADDRESS` of `e.nextthink`, `OP_ADD_F` of `time` and `t`, and
    /// `OP_STOREP_F` of the sum through the address.
    pub(super) fn thinktime(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Thinktime);
        let [entity, time] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let entity = self.value(self.node(*entity)?)?;
        let time_node = self.node(*time)?;
        let read = self.value(time_node)?;
        let (time, _) = self.converted(node, time_node, read, Etype::Float, gap)?;
        if self.context_target(node).valid(Op::Thinktime) {
            self.push(BodyStatement {
                a: Some(entity),
                b: Some(time),
                ..BodyStatement::bare(Op::Thinktime)
            });
            return Ok(());
        }
        let index = self.function.index;
        let named = |name: &str| {
            index
                .global_named(name)
                .map(|def| Name::Def(def, 0))
                .ok_or(gap)
        };
        let (nextthink, now) = (named("nextthink")?, named("time")?);
        let address = self.made(Op::Address, entity, nextthink);
        let next = self.made(Op::AddF, now, time);
        self.push(BodyStatement {
            a: Some(next),
            b: Some(address),
            ..BodyStatement::bare(Op::StorepF)
        });
        Ok(())
    }

    /// FTEF-18.43: the frame cycle `node`, `[++ first .. last]`: the target's `OP_CSTATE` of
    /// the frames, else the frame read from `self`, `cycle_wrapped` cleared when it is
    /// defined, and for each way the frames may run the frame set to the first when outside
    /// them, else moved on by one and set to the first past the last, `cycle_wrapped` set
    /// then; then `OP_STATE` of the frame and the function itself. A cycle of `weaponframe`,
    /// or one whose state is not `OP_STATE`, is not covered yet.
    fn cycle(&mut self, node: &Node, animated: Animated) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::State);
        let [first, last, names @ ..] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let (first, last) = (self.node(*first)?, self.node(*last)?);
        let float = Some(Type::Simple(SimpleType::Float));
        if first.typed.ty != float || last.typed.ty != float {
            return Err(gap.into());
        }
        let constants = (first.typed.constant, last.typed.constant);
        let (first, last) = (self.value(first)?, self.value(last)?);
        if let Some(op @ (Op::Cstate | Op::Cwstate)) = node.typed.opcode {
            self.push(BodyStatement {
                a: Some(first),
                b: Some(last),
                ..BodyStatement::bare(op)
            });
            return Ok(());
        }
        let mut defs = Vec::with_capacity(names.len());
        for &name in names {
            defs.push(Name::Def(self.node(name)?.typed.def.ok_or(gap)?, 0));
        }
        let (entity, field, wrapped) = match *defs.as_slice() {
            [entity, field] => (entity, field, None),
            [entity, field, wrapped] => (entity, field, Some(wrapped)),
            _ => return Err(gap.into()),
        };
        let own = Name::Def(self.function.def, 0);
        let frame = self.made(Op::LoadF, entity, field);
        if let Some(wrapped) = wrapped {
            self.store_made(float_immediate(0.0), wrapped);
        }
        // `dir`, from the constant frames: forwards when the last is at least the first.
        let ways = match constants {
            (Some(a), Some(b)) => {
                let [a, b] = [a, b].map(|c| f32::from_bits(c.words()[0]));
                if b >= a { [true, false] } else { [false, true] }
            }
            _ => [true, true],
        };
        let either = ways == [true, true];
        let fwd = if either {
            let ordered = self.made(Op::GeF, last, first);
            Some(self.jump(Op::IfnotI, Some(ordered)))
        } else {
            None
        };
        let mut entered = Vec::new();
        for (runs, outside, step, past) in [
            (ways[0], [Op::LtF, Op::GtF], Op::AddF, Op::GtF),
            (ways[1], [Op::GtF, Op::LtF], Op::SubF, Op::LtF),
        ] {
            if !runs {
                continue;
            }
            let before = self.made(outside[0], frame, first);
            let after = self.made(outside[1], frame, last);
            let out = self.made(Op::OrF, before, after);
            let inside = self.jump(Op::IfnotI, Some(out));
            self.store(first, frame);
            entered.push(self.jump(Op::Goto, None));
            self.land(inside);
            // The frame moved on in its own temporary, the 1 made where it is.
            let at = self.next();
            self.body
                .effects
                .push((at, Effect::Make(float_immediate(1.0))));
            self.push(BodyStatement {
                a: Some(frame),
                b: Some(float_immediate(1.0)),
                c: Some(frame),
                ..BodyStatement::bare(step)
            });
            let beyond = self.made(past, frame, last);
            let within = self.jump(Op::IfnotI, Some(beyond));
            self.store(first, frame);
            if let Some(wrapped) = wrapped {
                self.store_made(float_immediate(1.0), wrapped);
            }
            self.land(within);
            if let Some(fwd) = fwd.filter(|_| step == Op::AddF) {
                entered.push(self.jump(Op::Goto, None));
                self.land(fwd);
            }
        }
        for jump in entered {
            self.land(jump);
        }
        self.state_of(node, animated, (frame, own))
    }
}
