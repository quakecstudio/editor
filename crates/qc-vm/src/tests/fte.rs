// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! FTE's virtual machine where a recorded vector cannot show it: which opcodes a program gets, the
//! runaway count, Hexen II's frames, and a machine's snapshots. The vectors of
//! `docs/spec/vectors/fte-vm/` run in `qs-differential`, which has their builtins.

#![expect(
    clippy::unwrap_used,
    clippy::unwrap_in_result,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_edict::system::{SysField, SysGlobal, SystemDefs};
use qc_edict::{EdictCapacity, EdictNumber};
use qc_progs::limits::LIMIT_MAX_EDICTS;
use qc_progs::{Game, H2_PROGS_V111_CRC, Op, OpcodeSet, Progs, ReadOptions};
use qc_types::Slot;

use super::harness::{Func, ProgsBuilder, Stmt};
use crate::exec::{Builtins, Context, NoBuiltins, NoObserver, ServerState};
use crate::fte::FTE_RUNAWAY;
use crate::{ErrorKind, HeapError, Machine, RunError, StringValue};

/// A statement of one of FTE's opcodes.
fn fte(op: Op, a: i16, b: i16, c: i16) -> Stmt {
    Stmt::raw(op.statement_number(), a, b, c)
}

/// The machine of `progs` on the opcodes of `opcodes`.
fn machine(progs: &Progs<'_>, opcodes: OpcodeSet) -> Machine {
    let capacity = EdictCapacity::at_least_ids(LIMIT_MAX_EDICTS);
    Machine::with_opcodes(progs, 1, capacity, opcodes).unwrap()
}

/// Runs function 1.
fn run(machine: &mut Machine, progs: &Progs<'_>) -> Result<(), RunError> {
    let active = ServerState::Active;
    machine.execute_program(progs, active, &mut NoBuiltins, &mut NoObserver, 1)
}

/// The progs.dat of `statements` with `globals` set.
fn build(statements: &[Stmt], globals: &[(usize, u32)]) -> Vec<u8> {
    ProgsBuilder::default()
        .statements(statements)
        .globals_init(globals)
        .build()
}

// spec FTEVM-1.1: one program runs on FTE's opcodes, and stops at the first of them on its
// game's own
#[test]
fn the_host_chooses_the_opcodes() {
    let bytes = build(
        &[fte(Op::AddI, 100, 100, 101), fte(Op::Done, 0, 0, 0)],
        &[(100, 21)],
    );
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();

    let mut ftes = machine(&progs, OpcodeSet::Fteqw);
    run(&mut ftes, &progs).unwrap();
    assert_eq!(ftes.global(101).unwrap().as_i32(), 42);

    let mut ids = machine(&progs, OpcodeSet::Game);
    let error = run(&mut ids, &progs).unwrap_err();
    assert_eq!(error.message(), "Bad opcode 116");
}

// spec FTEVM-3.3, FTEVM-3.5: a statement as it runs is the one the loader made: a call that
// carries its arguments, and a bad opcode for an operand past the globals. With the game's opcodes
// it is the one the program stores
#[test]
fn a_statement_is_given_as_it_runs() {
    const PAST_THE_GLOBALS: i16 = 30_000;
    let bytes = build(
        &[
            fte(Op::Call1, 100, 101, 102),
            fte(Op::AddI, 100, PAST_THE_GLOBALS, 101),
            fte(Op::Done, 0, 0, 0),
        ],
        &[],
    );
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let ftes = machine(&progs, OpcodeSet::Fteqw);
    let ids = machine(&progs, OpcodeSet::Game);
    let statement = |machine: &Machine, number| {
        let statement = machine.statement(&progs, number).unwrap();
        (statement.op, statement.a, statement.b, statement.c)
    };
    let number = |op: Op| u32::from(op.statement_number());
    let past = i32::from(PAST_THE_GLOBALS);
    assert_eq!(statement(&ids, 1), (number(Op::Call1), 100, 101, 102));
    assert_eq!(statement(&ids, 2), (number(Op::AddI), 100, past, 101));
    assert_eq!(statement(&ftes, 1), (number(Op::Call1h), 100, 101, 102));
    assert_eq!(statement(&ftes, 2).0, u32::from(u16::MAX));
    for machine in [&ftes, &ids] {
        assert_eq!(machine.statement(&progs, -1), None);
        assert_eq!(machine.statement(&progs, i32::MAX), None);
    }
}

// spec FTEVM-5.1: the top two bits of a string value say where its text is, and the others are
// the number of a temporary or static string
#[test]
fn a_string_value_says_where_its_text_is() {
    for (kind, value, number) in [
        (StringValue::Address, 0x0000_0123, None),
        (StringValue::Temporary, 0x8000_0123, Some(0x123)),
        (StringValue::Static, 0xC000_0123, Some(0x123)),
    ] {
        let value = u32::cast_signed(value);
        assert_eq!(StringValue::of(value), kind);
        assert_eq!(StringValue::number(value), number);
        assert_eq!(kind.value(0x123), value);
        assert_eq!(kind.value(0xF000_0123), kind.value(0x3000_0123));
    }
}

/// The error of a run whose count starts from `count`.
fn count_from(count: u32, statements: &[Stmt]) -> Result<(), RunError> {
    let bytes = build(statements, &[(100, 0x3F80_0000)]);
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = machine(&progs, OpcodeSet::Fteqw);
    machine.set_runaway(count);
    run(&mut machine, &progs)
}

// spec FTEVM-15.7: a jump, an IF that does not jump, a switch, a case that jumps and the return
// count; a store and a case that does not jump do not. The last of the count is the error
#[test]
fn only_jumps_calls_and_returns_count() {
    assert_eq!(FTE_RUNAWAY, 100_000_000);
    let done = fte(Op::Done, 0, 0, 0);
    let programs: [(&str, &[Stmt], u32); 7] = [
        ("return", &[done], 1),
        ("store", &[fte(Op::StoreF, 100, 101, 0), done], 1),
        ("goto", &[fte(Op::Goto, 1, 0, 0), done], 2),
        ("if", &[fte(Op::IfI, 101, 1, 0), done], 2),
        ("switch", &[fte(Op::SwitchF, 100, 1, 0), done], 2),
        ("no case", &[fte(Op::Case, 100, 1, 0), done], 1),
        ("case", &[fte(Op::Case, 101, 1, 0), done], 2),
    ];
    for (name, statements, counted) in programs {
        assert!(
            count_from(counted.saturating_add(1), statements).is_ok(),
            "{name}"
        );
        let error = count_from(counted, statements).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Runaway, "{name}");
    }
}

// spec FTEVM-16.1: a frame of Hexen II is half as long as one of Quake
#[test]
fn a_frame_lasts_as_long_as_the_game_s() {
    for (crc, defs, nextthink) in [
        (qc_progs::PROGS_HEADER_CRC, SystemDefs::QUAKE, 10.1_f32),
        (H2_PROGS_V111_CRC, SystemDefs::HEXEN2_V111, 10.05),
    ] {
        let time = defs.global_slot(SysGlobal::Time).unwrap();
        let this = defs.global_slot(SysGlobal::SelfEntity).unwrap();
        let bytes = ProgsBuilder::default()
            .crc(crc)
            .entityfields(170)
            .numglobals(200)
            .statements(&[fte(Op::State, 190, 191, 0), fte(Op::Done, 0, 0, 0)])
            .globals_init(&[(time, 10.0_f32.to_bits()), (this, 1), (191, 1)])
            .build();
        let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
        let mut machine = machine(&progs, OpcodeSet::Fteqw);
        run(&mut machine, &progs).unwrap();
        let field = |field| {
            let slot = defs.field_slot(field).unwrap();
            machine.edicts().field(EdictNumber::new(1), slot).unwrap()
        };
        assert_eq!(field(SysField::Nextthink).bits(), nextthink.to_bits());
        assert_eq!(field(SysField::Think).as_i32(), 1);
    }
}

// spec FTEVM-2.1, FTEVM-5.1: a string is the text at its address, as the program left it; one
// past the memory in use is none
#[test]
fn a_string_is_text_in_memory() {
    let bytes = ProgsBuilder::default()
        .strings(b"\0abc\0".to_vec())
        .statements(&[fte(Op::StorepI8, 100, 101, 0), fte(Op::Done, 0, 0, 0)])
        .globals_init(&[(100, u32::from(b'x')), (101, 1), (102, 0x0079_7978)])
        .build();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = machine(&progs, OpcodeSet::Fteqw);
    assert_eq!(machine.string(&progs, 1).as_deref(), Some(&b"abc"[..]));
    run(&mut machine, &progs).unwrap();
    assert_eq!(machine.string(&progs, 1).as_deref(), Some(&b"xbc"[..]));

    let memory = *machine.edicts().layout().fte_memory().unwrap();
    let global = i32::try_from(memory.globals()).unwrap() + 4 * 102;
    assert_eq!(machine.string(&progs, global).as_deref(), Some(&b"xyy"[..]));
    let end = i32::try_from(memory.used(2)).unwrap();
    assert_eq!(machine.string(&progs, end), None);
    assert_eq!(machine.string(&progs, end - 1).as_deref(), Some(&b""[..]));
    assert_eq!(machine.string(&progs, i32::MIN), None);

    // id's opcodes read the program's own table.
    let ids = self::machine(&progs, OpcodeSet::Game);
    assert_eq!(ids.string(&progs, 1).as_deref(), Some(&b"abc"[..]));
    assert_eq!(ids.string(&progs, global), None);
}

// spec FTEVM-15.6, FTEVM-17.1: after an error no function is active and nothing is pushed, so
// the next run pushes from the start of what its functions use
#[test]
fn an_error_frees_what_was_pushed() {
    let bytes = build(
        &[
            fte(Op::Push, 100, 0, 101),
            fte(Op::IfI, 102, 2, 0),
            fte(Op::Pop, 0, 0, 0),
            fte(Op::Done, 0, 0, 0),
        ],
        &[(100, 5)],
    );
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = machine(&progs, OpcodeSet::Fteqw);
    run(&mut machine, &progs).unwrap_err();
    assert_eq!(machine.depth(), 0);
    let first = machine.global(101).unwrap();
    machine.set_global(102, Slot::from_i32(1)).unwrap();
    run(&mut machine, &progs).unwrap();
    assert_eq!(machine.global(101).unwrap(), first);
}

// No spec statement: a machine copied or restored from a snapshot (DIFF-12.2) is the snapshot,
// the strings a program wrote and what it pushed included.
#[test]
fn a_snapshot_has_fte_s_state() {
    let bytes = ProgsBuilder::default()
        .strings(b"\0abc\0".to_vec())
        .functions(vec![Func {
            first_statement: 1,
            locals: 2,
            parm_start: 110,
            ..Func::default()
        }])
        .statements(&[
            fte(Op::StorepI8, 100, 101, 0),
            fte(Op::Push, 101, 0, 103),
            fte(Op::Pop, 0, 0, 0),
        ])
        .globals_init(&[(100, u32::from(b'x')), (101, 1)])
        .build();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let snapshot = machine(&progs, OpcodeSet::Fteqw);
    let mut changed = snapshot.clone();
    run(&mut changed, &progs).unwrap_err();
    assert_ne!(format!("{changed:?}"), format!("{snapshot:?}"));
    let copy = changed.clone();
    assert_eq!(format!("{copy:?}"), format!("{changed:?}"));
    changed.clone_from(&snapshot);
    assert_eq!(changed.string(&progs, 1), snapshot.string(&progs, 1));
    let mut restored = copy;
    restored.restore_from(&snapshot);
    assert_eq!(format!("{restored:?}"), format!("{snapshot:?}"));
}

/// Builtins that keep the numbers called and the temporary strings left after a run.
#[derive(Default)]
struct Recorded {
    called: Vec<u32>,
    named: Vec<u32>,
    ended: usize,
}

impl Builtins for Recorded {
    fn call(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        self.called.push(number);
        if number == NESTED {
            context.execute_program(self, 2)?;
        }
        Ok(())
    }

    fn engine_string(&self, _value: i32) -> Option<&[u8]> {
        None
    }

    fn limit(&self, _game: Game) -> Option<u32> {
        None
    }

    fn run_ended(&mut self, machine: &Machine) {
        self.ended = self.ended.saturating_add(1);
        machine.mark_temporaries(|number| self.named.push(number));
    }
}

/// The builtin of [`Recorded`] that runs function 2.
const NESTED: u32 = 5;

// spec FTEVM-15.8: a function declared as builtin 0 is the builtin of its name, and one with a
// name the engine lacks stays builtin 0
// spec FTEVM-20.2: temporary strings are looked for when no function is running
#[test]
fn a_builtin_is_found_by_its_name() {
    let function = |first_statement, s_name| Func {
        first_statement,
        s_name,
        ..Func::default()
    };
    let bytes = ProgsBuilder::default()
        .strings(b"\0known\0unknown\0".to_vec())
        .functions(vec![
            function(1, 0),
            function(4, 0),
            function(0, 1),
            function(0, 7),
            function(-5, 1),
        ])
        .statements(&[
            fte(Op::Call0, 103, 0, 0),
            fte(Op::Call0, 104, 0, 0),
            fte(Op::Call0, 105, 0, 0),
            fte(Op::Done, 0, 0, 0),
        ])
        .globals_init(&[(103, 3), (104, 4), (105, 5), (106, 0x8000_0007)])
        .build();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = machine(&progs, OpcodeSet::Fteqw);
    machine.name_builtins(&progs, |name| (name == b"known").then_some(900));
    let mut machine = machine.clone();
    let mut builtins = Recorded::default();
    machine
        .execute_program(
            &progs,
            ServerState::Active,
            &mut builtins,
            &mut NoObserver,
            1,
        )
        .unwrap();
    assert_eq!(builtins.called, [900, 0, NESTED]);
    assert_eq!(builtins.ended, 1, "the nested run is not the last");
    assert_eq!(builtins.named, [7]);
}

// spec FTEVM-2.8: allocated memory starts at 0x40000000, and a pointer reaches it
// spec FTEVM-19.1, FTEVM-19.3: what an engine function allocates and frees
// spec FTEVM-18.8: the bytes before a block are not its size, so a program that writes over them
// changes nothing
#[test]
fn a_pointer_reaches_allocated_memory() {
    let bytes = build(
        &[
            fte(Op::StorepI, 100, 101, 0),
            fte(Op::LoadpI, 101, 102, 103),
            fte(Op::Done, 0, 0, 0),
        ],
        &[(100, 0x8000_0009), (102, 1)],
    );
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = machine(&progs, OpcodeSet::Fteqw);
    let block = machine.allocate(100).unwrap();
    assert_eq!(block, 0x4000_0008);
    machine.write_memory(block + 4, b"ab\0c").unwrap();
    let address = block.cast_signed();
    assert_eq!(
        machine.string(&progs, address + 4).as_deref(),
        Some(&b"ab"[..])
    );
    machine.set_global(101, Slot::from_i32(address)).unwrap();
    run(&mut machine, &progs).unwrap();
    assert_eq!(machine.global(103).unwrap().to_le_bytes(), *b"ab\0c");
    assert_eq!(
        machine.read_memory(block, 8).as_deref(),
        Some(&b"\x09\0\0\x80ab\0c"[..])
    );
    let mut named = Vec::new();
    machine.mark_temporaries(|number| named.push(number));
    assert_eq!(named, [9, 9], "global 100 and the block");

    // One byte more than is asked for must be in memory, and address 0 is not a pointer.
    assert!(machine.read_memory(block, 123).is_some());
    assert_eq!(machine.read_memory(block, 124), None);
    assert_eq!(machine.write_memory(block + 120, &[1; 4]), None);
    assert_eq!(machine.read_memory(0, 1), None);
    assert_eq!(machine.read_memory(u32::MAX, 2), None);
    // A pointer past the end stops the program.
    let past = Slot::from_i32(address + 120);
    machine.set_global(101, past).unwrap();
    assert!(run(&mut machine, &progs).is_err());

    machine.write_memory(block - 8, &[0xFF; 8]).unwrap();
    let longer = machine.reallocate(block, 200).unwrap().unwrap();
    assert_eq!(
        machine.read_memory(longer + 4, 2).as_deref(),
        Some(&b"ab"[..])
    );
    assert_eq!(machine.free(longer), Ok(()));
    assert_eq!(machine.free(longer), Err(HeapError::NotABlock));

    let mut again = self::machine(&progs, OpcodeSet::Fteqw);
    assert_eq!(again.free(block), Err(HeapError::OutOfRange));
    let kept = machine.allocate(8).unwrap();
    again.keep_heap(&machine);
    assert_eq!(again.free(kept), Ok(()));

    // id's virtual machine has no pointers.
    let mut ids = self::machine(&progs, OpcodeSet::Game);
    assert_eq!(ids.allocate(8), None);
    assert_eq!(ids.free(block), Err(HeapError::OutOfRange));
    assert_eq!(ids.read_memory(4, 1), None);
}

/// One of the numbers of a comparison, in the type its opcode reads.
#[derive(Clone, Copy)]
enum Number {
    Float,
    Int,
    Long,
    Double,
}

impl Number {
    /// The two slots of `value`, the second 0 where the type has one.
    fn slots(self, value: i8) -> [u32; 2] {
        let long = |bits: u64| {
            let [a, b, c, d, e, f, g, h] = bits.to_le_bytes();
            [
                u32::from_le_bytes([a, b, c, d]),
                u32::from_le_bytes([e, f, g, h]),
            ]
        };
        match self {
            Self::Float => [f32::from(value).to_bits(), 0],
            Self::Int => [i32::from(value).cast_unsigned(), 0],
            Self::Long => long(i64::from(value).cast_unsigned()),
            Self::Double => long(f64::from(value).to_bits()),
        }
    }
}

// spec FTEVM-8.2, FTEVM-8.3, FTEVM-8.4: each comparison of a lesser, an equal and a greater number
#[test]
fn comparisons_tell_less_equal_and_greater_apart() {
    use Number::{Double, Float, Int, Long};
    const LESS: [bool; 3] = [true, false, false];
    const MOST: [bool; 3] = [true, true, false];
    const GREATER: [bool; 3] = [false, false, true];
    const LEAST: [bool; 3] = [false, true, true];
    const EQUAL: [bool; 3] = [false, true, false];
    const OTHER: [bool; 3] = [true, false, true];
    let table = [
        (Op::LtF, Float, Float, LESS),
        (Op::GtF, Float, Float, GREATER),
        (Op::LeF, Float, Float, MOST),
        (Op::GeF, Float, Float, LEAST),
        (Op::LtI, Int, Int, LESS),
        (Op::GtI, Int, Int, GREATER),
        (Op::LeI, Int, Int, MOST),
        (Op::GeI, Int, Int, LEAST),
        (Op::LtU, Int, Int, LESS),
        (Op::LeU, Int, Int, MOST),
        (Op::LtIf, Int, Float, LESS),
        (Op::GtIf, Int, Float, GREATER),
        (Op::LeIf, Int, Float, MOST),
        (Op::GeIf, Int, Float, LEAST),
        (Op::EqIf, Int, Float, EQUAL),
        (Op::NeIf, Int, Float, OTHER),
        (Op::LtFi, Float, Int, LESS),
        (Op::GtFi, Float, Int, GREATER),
        (Op::LeFi, Float, Int, MOST),
        (Op::GeFi, Float, Int, LEAST),
        (Op::EqFi, Float, Int, EQUAL),
        (Op::NeFi, Float, Int, OTHER),
        (Op::LtI64, Long, Long, LESS),
        (Op::LeI64, Long, Long, MOST),
        (Op::EqI64, Long, Long, EQUAL),
        (Op::NeI64, Long, Long, OTHER),
        (Op::LtU64, Long, Long, LESS),
        (Op::LeU64, Long, Long, MOST),
        (Op::LtD, Double, Double, LESS),
        (Op::LeD, Double, Double, MOST),
        (Op::EqD, Double, Double, EQUAL),
        (Op::NeD, Double, Double, OTHER),
    ];
    for (op, left, right, expected) in table {
        let answers = [1, 2, 3].map(|value| {
            let [a, a_high] = left.slots(value);
            let [b, b_high] = right.slots(2);
            let bytes = build(
                &[fte(op, 100, 102, 104), fte(Op::Done, 0, 0, 0)],
                &[(100, a), (101, a_high), (102, b), (103, b_high)],
            );
            let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
            let mut machine = machine(&progs, OpcodeSet::Fteqw);
            run(&mut machine, &progs).unwrap();
            machine.global(104).unwrap().bits() != 0
        });
        assert_eq!(answers, expected, "{op:?}");
    }
}

// spec TRACE-4.7: a run that fails before its first statement names the function it was to run
#[test]
fn an_error_before_the_first_statement_is_the_function_s() {
    let bytes = ProgsBuilder::default()
        .functions(vec![Func {
            first_statement: 1,
            locals: i32::MAX,
            parm_start: 110,
            ..Func::default()
        }])
        .statements(&[fte(Op::Done, 0, 0, 0)])
        .build();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = machine(&progs, OpcodeSet::Fteqw);
    let error = run(&mut machine, &progs).unwrap_err();
    assert_eq!((error.function, error.statement), (1, -1));
}

// spec FTEVM-11.3: a host that keeps no temporary strings has no bytes for a pointer into one
#[test]
fn a_host_without_strings_has_no_buffer() {
    assert_eq!(NoBuiltins.engine_buffer(i32::MIN), None);
}

// spec FTEVM-3.3, FTEVM-3.4, FTEVM-14.1: a jump is a signed number, which only a switch's must be
// less than the globals
#[test]
fn a_jump_is_a_signed_number() {
    const GLOBALS: usize = 40_000;
    const FAR: i16 = 30_000;
    let statements = [
        fte(Op::SwitchF, 100, i16::MIN, 101),
        fte(Op::Caserange, 100, 101, FAR),
        fte(Op::Goto, -2, 0, 0),
    ];
    let wide = ProgsBuilder::default()
        .numglobals(GLOBALS)
        .statements(&statements)
        .build();
    let progs = Progs::read_with(&wide, ReadOptions::UNCHECKED).unwrap();
    let many = machine(&progs, OpcodeSet::Fteqw);
    assert_eq!(many.statement(&progs, 1).unwrap().b, i32::from(i16::MIN));
    assert_eq!(many.statement(&progs, 3).unwrap().a, -2);

    let bytes = build(&statements, &[]);
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let few = machine(&progs, OpcodeSet::Fteqw);
    let opcode = |number| few.statement(&progs, number).unwrap().op;
    assert_eq!(opcode(1), u32::from(u16::MAX), "past the globals");
    assert_eq!(opcode(2), u32::from(Op::Caserange.statement_number()));
}

// spec FTEVM-14.6: a case of two bounds matches from the first to the last, both included
#[test]
fn a_range_has_both_its_bounds() {
    let float = |value: i8| f32::from(value).to_bits();
    let whole = |value: i8| i32::from(value).cast_unsigned();
    let kinds: [(Op, &dyn Fn(i8) -> u32); 2] = [(Op::SwitchF, &float), (Op::SwitchI, &whole)];
    for (switch, bits) in kinds {
        let answers = [2, 3, 4, 5, 6].map(|value| {
            let bytes = build(
                &[
                    fte(switch, 100, 1, 0),
                    fte(Op::Caserange, 101, 102, 2),
                    fte(Op::Done, 0, 0, 0),
                    fte(Op::StoreI, 103, 104, 0),
                    fte(Op::Done, 0, 0, 0),
                ],
                &[(100, bits(value)), (101, bits(3)), (102, bits(5)), (103, 1)],
            );
            let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
            let mut machine = machine(&progs, OpcodeSet::Fteqw);
            run(&mut machine, &progs).unwrap();
            machine.global(104).unwrap().as_i32()
        });
        assert_eq!(answers, [0, 1, 1, 1, 0], "{switch:?}");
    }
}

// spec FTEVM-16.4: an entity one past the most there can be is the world
#[test]
fn an_entity_that_cannot_be_thinks_as_the_world() {
    let time = SystemDefs::QUAKE.global_slot(SysGlobal::Time).unwrap();
    let most = EdictCapacity::at_least_ids(LIMIT_MAX_EDICTS).get();
    let bytes = build(
        &[fte(Op::Thinktime, 100, 101, 0), fte(Op::Done, 0, 0, 0)],
        &[
            (100, u32::try_from(most).unwrap()),
            (101, 2.0_f32.to_bits()),
            (time, 1.0_f32.to_bits()),
        ],
    );
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = machine(&progs, OpcodeSet::Fteqw);
    run(&mut machine, &progs).unwrap();
    let slot = SystemDefs::QUAKE.field_slot(SysField::Nextthink).unwrap();
    let nextthink = machine.edicts().field(EdictNumber::WORLD, slot).unwrap();
    assert_eq!(nextthink.bits(), 3.0_f32.to_bits());
}

/// Builtin 1 forks the run it is called from, and goes on with the thread at once.
struct Resumes;

impl Builtins for Resumes {
    fn call(&mut self, _number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        let (machine, progs) = context.program();
        let thread = machine.fork(progs);
        machine.resume(progs, ServerState::Active, self, &mut NoObserver, &thread)
    }

    fn engine_string(&self, _value: i32) -> Option<&[u8]> {
        None
    }

    fn limit(&self, _game: Game) -> Option<u32> {
        None
    }
}

// spec FTEVM-21.4: the functions of a thread, and their locals, must fit
#[test]
fn a_thread_that_does_not_fit_stops_the_program() {
    // It calls itself until the count is 0, then forks.
    let statements = [
        fte(Op::SubF, 100, 101, 100),
        fte(Op::IfnotF, 100, 3, 0),
        fte(Op::Call0, 103, 0, 0),
        fte(Op::Done, 0, 0, 0),
        fte(Op::Call0, 104, 0, 0),
        fte(Op::Done, 0, 0, 0),
    ];
    let message = |statements: &[Stmt], deep: f32, locals: i32| {
        let calls_itself = Func {
            first_statement: 1,
            parm_start: 200,
            locals,
            ..Func::default()
        };
        let builtin = Func {
            first_statement: -1,
            ..Func::default()
        };
        let bytes = ProgsBuilder::default()
            .functions(vec![calls_itself, builtin])
            .numglobals(10_000)
            .statements(statements)
            .globals_init(&[
                (105, 2),
                (100, deep.to_bits()),
                (101, 1.0_f32.to_bits()),
                (103, 1),
                (104, 2),
            ])
            .build();
        let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
        let mut machine = machine(&progs, OpcodeSet::Fteqw);
        let active = ServerState::Active;
        let error = machine
            .execute_program(&progs, active, &mut Resumes, &mut NoObserver, 1)
            .unwrap_err();
        error.message()
    };
    assert_eq!(
        message(&statements, 100.0, 9000),
        "Too many locals on resumtion of QC thread"
    );
    assert_eq!(
        message(&statements, 600.0, 0),
        "Too large stack on resumtion of QC thread"
    );
    // Nor can a function go on that had pushed memory.
    let pushes = [
        fte(Op::Push, 105, 0, 106),
        fte(Op::Call0, 104, 0, 0),
        fte(Op::Done, 0, 0, 0),
    ];
    assert_eq!(
        message(&pushes, 1.0, 0),
        "Thread stores incorrect locals count"
    );
}
