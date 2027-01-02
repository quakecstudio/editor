// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_CleanUpStatements16, PR_CleanUpStatements32, PR_ReallyLoadProgs

//! A program made ready for FTE's virtual machine (FTEVM-3, FTEVM-4.1).

use qc_edict::FteMemory;
use qc_progs::{Format, Op, Progs, Statement};
use qc_types::{Etype, PROGS_OFS_RETURN, Slot};

use super::heap::Heap;
use super::operand::GlobalSlot;
use super::programs::AddedPrograms;
use super::{FTE_GLOBAL_SLACK, FteState};
use crate::ops::ONE;

/// The bit of a pointer global that says it still counts from the globals: the loader clears it
/// and adds the address of the globals (FTEVM-4.1).
pub(super) const GLOBAL_POINTER_BIT: u32 = 0x8000_0000;

/// A definition's type without `DEF_SAVEGLOBAL`, `(1<<15)`, and `DEF_SHARED`, `(1<<14)`.
pub(super) const DEF_TYPE_MASK: u32 = 0x3FFF;

/// What a 16-bit operand keeps of its sign-extended value.
const LOW_HALF: i32 = 0xFFFF;

/// A statement as the loader leaves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FteStatement {
    /// The opcode; `None` for one the virtual machine refuses (FTEVM-3.2, FTEVM-3.3).
    pub(super) op: Option<Op>,
    /// The opcode's number as `Bad opcode %i` prints it.
    pub(super) stored: i32,
    pub(super) a: GlobalSlot,
    pub(super) b: GlobalSlot,
    pub(super) c: GlobalSlot,
}

/// What an operand of a statement is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operand {
    /// A global slot, which must be one (FTEVM-3.3).
    Slot,
    /// How far to jump, which may be any number.
    Jump,
    /// How far to jump, which must be in a slot's range as well (FTEVM-3.4).
    SwitchJump,
    /// A bound of `OP_BOUNDCHECK`, which may be any number.
    Bound,
}

/// What the three operands of `op` are.
const fn operands(op: Op) -> [Operand; 3] {
    use Operand::{Bound, Jump, Slot, SwitchJump};
    match op {
        Op::Goto => [Jump, Slot, Slot],
        Op::IfnotI | Op::IfI | Op::IfnotF | Op::IfF | Op::IfnotS | Op::IfS | Op::Case => {
            [Slot, Jump, Slot]
        }
        Op::SwitchF | Op::SwitchV | Op::SwitchS | Op::SwitchE | Op::SwitchFnc | Op::SwitchI => {
            [Slot, SwitchJump, Slot]
        }
        Op::Caserange => [Slot, Slot, Jump],
        Op::Boundcheck => [Slot, Bound, Bound],
        _ => [Slot, Slot, Slot],
    }
}

/// How wide a program stores its operands: which statement structure FTE reads it with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Width {
    /// `dstatement16_t`.
    Bits16,
    /// `dstatement32_t`.
    Bits32,
}

impl Width {
    const fn of(format: Format) -> Self {
        match format {
            Format::V6 | Format::Fte16 => Self::Bits16,
            Format::Fte32 | Format::Uhexen2 => Self::Bits32,
        }
    }

    /// `value` as the C reads it for an operand of kind `operand`: a 16-bit field is unsigned,
    /// and `(sofs)` makes a jump signed.
    fn read(self, value: i32, operand: Operand) -> i32 {
        match (self, operand) {
            (Self::Bits32, _) => value,
            (Self::Bits16, Operand::Slot | Operand::Bound) => value & LOW_HALF,
            (Self::Bits16, Operand::Jump | Operand::SwitchJump) => {
                let [low, high, _, _] = value.to_le_bytes();
                i32::from(i16::from_le_bytes([low, high]))
            }
        }
    }

    /// `op = ~0` as `Bad opcode %i` prints the field.
    const fn refused(self) -> i32 {
        match self {
            Self::Bits16 => LOW_HALF,
            Self::Bits32 => -1,
        }
    }
}

impl FteStatement {
    /// One statement through `PR_CleanUpStatements16` or `PR_CleanUpStatements32` (FTEVM-3.2 to
    /// FTEVM-3.6): `slots` is `numglobals+3`.
    fn clean(st: Statement, width: Width, slots: u32, calls: CallStyle) -> Self {
        let op = Op::from_number(st.op).map(|op| calls.apply(op));
        let kinds = op.map_or([Operand::Slot, Operand::Slot, Operand::Slot], operands);
        let [a, b, mut c] = [
            width.read(st.a, kinds[0]),
            width.read(st.b, kinds[1]),
            width.read(st.c, kinds[2]),
        ];
        if calls == CallStyle::Operands
            && c == 0
            && let Some(Op::Rand0 | Op::Rand1 | Op::Rand2 | Op::Randv0 | Op::Randv1 | Op::Randv2) =
                op
        {
            c = i32::from(PROGS_OFS_RETURN);
        }
        // An operand is compared as the unsigned field it is, so a jump back counts as too far.
        let outside = |value: i32, kind: Operand| match kind {
            Operand::Slot => value.cast_unsigned() >= slots,
            Operand::SwitchJump => {
                let field = match width {
                    Width::Bits16 => value & LOW_HALF,
                    Width::Bits32 => value,
                };
                field.cast_unsigned() >= slots
            }
            Operand::Jump | Operand::Bound => false,
        };
        let bad = [a, b, c]
            .into_iter()
            .zip(kinds)
            .any(|(value, kind)| outside(value, kind));
        let stored = if bad {
            width.refused()
        } else {
            st.op.cast_signed()
        };
        Self {
            op: op.filter(|_| !bad),
            stored,
            a: GlobalSlot::new(a),
            b: GlobalSlot::new(b),
            c: GlobalSlot::new(c),
        }
    }

    /// The statement with `slot` applied to each operand that is a global slot.
    pub(super) fn moved(self, slot: impl Fn(i32) -> i32) -> Self {
        let kinds = self
            .op
            .map_or([Operand::Bound, Operand::Bound, Operand::Bound], operands);
        let moved = |operand: GlobalSlot, kind: Operand| match kind {
            Operand::Slot => GlobalSlot::new(slot(operand.number())),
            Operand::Jump | Operand::SwitchJump | Operand::Bound => operand,
        };
        Self {
            a: moved(self.a, kinds[0]),
            b: moved(self.b, kinds[1]),
            c: moved(self.c, kinds[2]),
            ..self
        }
    }
}

/// How the program's calls pass their first two arguments, `hexencalling`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CallStyle {
    /// In the parameter slots, as qcc's do.
    Parms,
    /// As operands of the call, as HexenC's do (FTEVM-3.5).
    Operands,
}

impl CallStyle {
    /// The style of `progs`: Hexen II's for uHexen2's format, and for any program in which a
    /// `CALL1` to `CALL8` has a second operand.
    fn of(progs: &Progs<'_>) -> Self {
        let carries = |st: Statement| {
            st.b != 0
                && Op::from_number(st.op).is_some_and(|op| {
                    (Op::Call1.number()..=Op::Call8.number()).contains(&op.number())
                })
        };
        let hexenc = match progs.format() {
            Format::Uhexen2 => true,
            Format::V6 | Format::Fte16 | Format::Fte32 => false,
        };
        if hexenc || progs.statements().iter().any(carries) {
            Self::Operands
        } else {
            Self::Parms
        }
    }

    /// `op`, or for a call that carries its arguments the opcode that says so.
    fn apply(self, op: Op) -> Op {
        match (self, op.call()) {
            (Self::Operands, Some((arguments, _))) => {
                Op::CALLS_BY_OPERANDS.get(arguments).copied().unwrap_or(op)
            }
            (Self::Operands, None) | (Self::Parms, _) => op,
        }
    }
}

/// `PR_CleanUpStatements16` or `PR_CleanUpStatements32` for one program.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cleaner {
    width: Width,
    calls: CallStyle,
    /// `numglobals+3`.
    slots: u32,
}

impl Cleaner {
    /// How the statements of `progs` are read.
    pub(super) fn of(progs: &Progs<'_>) -> Self {
        let slots = progs.globals().len().saturating_add(FTE_GLOBAL_SLACK);
        Self {
            width: Width::of(progs.format()),
            calls: CallStyle::of(progs),
            slots: u32::try_from(slots).unwrap_or(u32::MAX),
        }
    }

    /// The statements of `progs` as they run, their operands the program's own slots.
    pub(super) fn statements(self, progs: &Progs<'_>) -> impl Iterator<Item = FteStatement> {
        let statements = progs.statements();
        statements
            .iter()
            .map(move |st| FteStatement::clean(st, self.width, self.slots, self.calls))
            .collect::<Vec<_>>()
            .into_iter()
    }
}

impl FteState {
    /// The state of a program just loaded, whose memory is laid out as `memory`; `globals` get
    /// what the loader changes in them (FTEVM-4).
    pub(crate) fn load(progs: &Progs<'_>, memory: FteMemory, globals: &mut [Slot]) -> Self {
        let statements = Cleaner::of(progs).statements(progs).collect();
        let mut programs = AddedPrograms::default();
        programs.share(progs);

        for def in progs.global_defs().iter() {
            let pointer = def.type_bits & DEF_TYPE_MASK == u32::from(Etype::Pointer.number());
            if let Some(slot) = usize::try_from(def.ofs)
                .ok()
                .and_then(|index| globals.get_mut(index))
                && pointer
                && slot.bits() & GLOBAL_POINTER_BIT != 0
            {
                let within = slot.bits() & !GLOBAL_POINTER_BIT;
                *slot = Slot::from_bits(within.wrapping_add(memory.globals()));
            }
        }
        let named = |name: &[u8]| {
            let slot = progs.ed_find_global(name)?.ofs;
            i32::try_from(slot).ok()
        };
        // FTEVM-4.2: the program may test these to see what runs it.
        for (name, value) in [
            (&b"thisprogs"[..], Slot::ZERO),
            (b"__ext__fasttrackarrays", ONE),
        ] {
            if let Some(slot) = named(name)
                .and_then(|slot| usize::try_from(slot).ok())
                .and_then(|slot| globals.get_mut(slot))
            {
                *slot = value;
            }
        }

        let mut strings = progs.strings().to_vec();
        strings.resize(usize::try_from(memory.string_bytes()).unwrap_or(0), 0);
        Self {
            statements,
            memory,
            strings,
            programs,
            heap: Heap::default(),
            named: std::collections::BTreeMap::new(),
            spushed: 0,
            callers: Vec::new(),
            cycle_wrapped: named(b"cycle_wrapped"),
            watch: None,
            is_stopping: false,
        }
    }
}
