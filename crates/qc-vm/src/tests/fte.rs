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
use qc_progs::{Engine, FTE_RUNAWAY, Game, GameProfile, H2_PROGS_V111_CRC, Op, Progs, ReadOptions};
use qc_types::Slot;

use super::harness::{Func, ProgsBuilder, Stmt};
use crate::exec::{Builtins, Context, NoBuiltins, NoObserver, ServerState};
use crate::{ErrorKind, Machine, RunError, StringValue};

/// A statement of one of FTE's opcodes.
fn fte(op: Op, a: i16, b: i16, c: i16) -> Stmt {
    Stmt::raw(op.statement_number(), a, b, c)
}

/// Quake on FTEQW.
fn fteqw() -> GameProfile {
    GameProfile::new(Game::Quake, Engine::Fteqw).unwrap()
}

/// The machine of `progs` run as `profile`.
fn machine(progs: &Progs<'_>, profile: GameProfile) -> Machine {
    let capacity = EdictCapacity::at_least_ids(LIMIT_MAX_EDICTS);
    Machine::with_profile(progs, 1, capacity, profile).unwrap()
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

    let mut ftes = machine(&progs, fteqw());
    run(&mut ftes, &progs).unwrap();
    assert_eq!(ftes.global(101).unwrap().as_i32(), 42);

    let mut ids = machine(&progs, GameProfile::default());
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
    let ftes = machine(&progs, fteqw());
    let ids = machine(&progs, GameProfile::default());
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
    let mut machine = machine(&progs, fteqw());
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
    for (game, crc, defs, nextthink) in [
        (
            Game::Quake,
            qc_progs::PROGS_HEADER_CRC,
            SystemDefs::QUAKE,
            10.1_f32,
        ),
        (
            Game::Hexen2,
            H2_PROGS_V111_CRC,
            SystemDefs::HEXEN2_V111,
            10.05,
        ),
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
        let profile = GameProfile::new(game, Engine::Fteqw).unwrap();
        let mut machine = machine(&progs, profile);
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
    let mut machine = machine(&progs, fteqw());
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
    let ids = self::machine(&progs, GameProfile::default());
    assert_eq!(ids.string(&progs, 1).as_deref(), Some(&b"abc"[..]));
    assert_eq!(ids.string(&progs, global), None);
}

/// A table of `BUILTINS` builtins that notes the numbers called and the warnings printed.
#[derive(Default)]
struct Noted {
    called: Vec<u32>,
    warnings: Vec<String>,
}

/// The builtins of [`Noted`]'s table, number 0 included.
const BUILTINS: u32 = 10;

impl Builtins for Noted {
    fn call(&mut self, number: u32, _context: &mut Context<'_, '_>) -> Result<(), RunError> {
        self.called.push(number);
        Ok(())
    }

    fn engine_string(&self, _value: i32) -> Option<&[u8]> {
        None
    }

    fn limit(&self) -> Option<u32> {
        Some(BUILTINS)
    }

    fn warn(&mut self, message: &str) {
        self.warnings.push(message.to_owned());
    }
}

// spec FTEVM-2.5: the first address past the memory in use holds no string and no local
#[test]
fn memory_ends_after_the_last_entity() {
    // The program compares the string `string`, and its one local is global slot `local`.
    let run_with = |string: u32, local: i32| {
        let bytes = ProgsBuilder::default()
            .statements(&[fte(Op::EqS, 100, 101, 102), fte(Op::Done, 0, 0, 0)])
            .globals_init(&[(100, string), (101, 1)])
            .functions(vec![Func {
                first_statement: 1,
                parm_start: local,
                locals: 1,
                ..Func::default()
            }])
            .build();
        let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
        let mut machine = machine(&progs, fteqw());
        let memory = *machine.edicts().layout().fte_memory().unwrap();
        let end = memory.used(machine.edicts().num_edicts());
        let slots = (end - memory.globals())
            .checked_div(4)
            .unwrap()
            .cast_signed();
        let mut noted = Noted::default();
        let active = ServerState::Active;
        let ran = machine.execute_program(&progs, active, &mut noted, &mut NoObserver, 1);
        (end, slots, noted.warnings, ran.map_err(|error| error.kind))
    };
    let (end, slots, ..) = run_with(0, 100);
    let (_, _, warnings, ran) = run_with(end - 1, slots - 1);
    assert_eq!((warnings, ran), (vec![], Ok(())));
    let (_, _, warnings, _) = run_with(end, slots - 1);
    let printed = warnings.concat();
    assert!(printed.contains("invalid string offset"), "{printed}");
    let (.., ran) = run_with(0, slots);
    let past = crate::Divergence::GlobalOutOfRange { slot: slots };
    assert_eq!(ran, Err(ErrorKind::Divergence(past)));
}

// spec FTEVM-15.1, FTEVM-15.4: a builtin the engine's table has is called by its number, from the
// program and from the engine; the first number past the table stops the program, and is only a
// message when the engine calls it
#[test]
fn a_builtin_is_one_of_the_engines_table() {
    let runs = |number: i32| {
        let bytes = ProgsBuilder::default()
            .functions(vec![
                Func {
                    first_statement: 1,
                    ..Func::default()
                },
                Func {
                    first_statement: number.wrapping_neg(),
                    ..Func::default()
                },
            ])
            .statements(&[fte(Op::Call0, 100, 0, 0), fte(Op::Done, 0, 0, 0)])
            .globals_init(&[(100, 2)])
            .build();
        let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
        [1, 2].map(|function| {
            let mut builtins = Noted::default();
            let run = machine(&progs, fteqw()).execute_program(
                &progs,
                ServerState::Active,
                &mut builtins,
                &mut NoObserver,
                function,
            );
            (
                run.map_err(|error| error.message()),
                builtins.called,
                builtins.warnings,
            )
        })
    };
    assert_eq!(
        runs(9),
        [(Ok(()), vec![9], vec![]), (Ok(()), vec![9], vec![])]
    );
    assert_eq!(
        runs(10),
        [
            (
                Err("Bad builtin call number - 10".to_owned()),
                vec![],
                vec![]
            ),
            (
                Ok(()),
                vec![],
                vec!["Bad builtin call number 10 (from exe)\n".to_owned()]
            ),
        ]
    );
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
    let mut machine = machine(&progs, fteqw());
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
    let snapshot = machine(&progs, fteqw());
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

// spec FTEBI-9.3: an engine function reads and writes the bytes of a pointer when they are all in
// memory with one more after them, and address 0 names none
#[test]
fn an_engine_function_reaches_the_bytes_of_a_pointer() {
    const ROOM: u32 = 112;
    let bytes = build(&[fte(Op::Done, 0, 0, 0)], &[]);
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut ftes = machine(&progs, fteqw());
    let block = ftes.allocate(ROOM).unwrap();
    let left = ftes.memory_end(block) - block;
    assert!(left >= ROOM);
    ftes.write_memory(block + 4, b"ab\0c").unwrap();
    assert_eq!(
        ftes.read_memory(block + 3, 6).as_deref(),
        Some(&b"\0ab\0c\0"[..])
    );

    // Bytes that no slot starts with.
    ftes.write_memory(block + 17, b"abcdefg").unwrap();
    assert_eq!(
        ftes.read_memory(block + 16, 9).as_deref(),
        Some(&b"\0abcdefg\0"[..])
    );

    let last = block + left - 4;
    assert_eq!(ftes.write_memory(last, &[1; 4]), None);
    assert_eq!(ftes.read_memory(last, 4), None);
    assert_eq!(
        ftes.read_memory(last, 3).as_deref(),
        Some(&[0; 3][..]),
        "none was stored"
    );
    ftes.write_memory(last, &[1; 3]).unwrap();
    assert_eq!(ftes.read_memory(last, 3).as_deref(), Some(&[1; 3][..]));
    for address in [0, u32::MAX, u32::MAX - 1] {
        assert_eq!(ftes.read_memory(address, 2), None, "{address}");
        assert_eq!(ftes.write_memory(address, &[1; 2]), None, "{address}");
    }

    // id's virtual machine has no pointers.
    let mut ids = machine(&progs, GameProfile::default());
    assert_eq!(ids.read_memory(4, 1), None);
    assert_eq!(ids.write_memory(4, &[1]), None);
    assert_eq!(ids.memory_end(4), 0);
}
