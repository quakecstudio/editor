// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's VM (H2-3): each of its opcodes, its `CALL` and `STATE`, and its limits, on a
//! hand-built Hexen II 1.11 program with the system globals and fields where H2-1 puts them.

#![expect(
    clippy::unwrap_used,
    clippy::unwrap_in_result,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    reason = "test code: a failed unwrap, index or overflow is a failed test; results are \
              compared exactly"
)]

use qc_edict::EdictNumber;
use qc_edict::system::{Hexen2Global, SysField, SysGlobal, SystemDefs};
use qc_progs::hexen2_opcode::Hexen2Opcode;
use qc_progs::{Game, H2_PROGS_V111_CRC, Progs, ReadOptions};
use qc_types::Slot;

use super::harness::{Func, ProgsBuilder, Stmt};
use crate::exec::{Builtins, Context, NoObserver, Observer, ServerState};
use crate::{Divergence, ErrorKind, H2_RAND_MAX, Machine, RunError};

/// Globals of the test programs: past Hexen II 1.11's system globals, which end at 105.
const NUMGLOBALS: usize = 200;
/// Fields of the test programs: past Hexen II's system fields, which end at 166.
const ENTITYFIELDS: i32 = 170;
/// The first global the tests use for their operands.
const A: i16 = 150;
/// The second.
const B: i16 = 160;
/// The third.
const C: i16 = 170;
/// A fourth, for a pointer.
const P: i16 = 180;
/// The global holding the field index [`set_self_field`] stores through.
const FIELD: i16 = 189;

/// Hexen II 1.11's system definitions, which the test programs' CRC names.
const DEFS: SystemDefs = SystemDefs::HEXEN2_V111;

/// A statement of a Hexen II opcode.
fn h2(opcode: Hexen2Opcode, a: i16, b: i16, c: i16) -> Stmt {
    Stmt::raw(opcode.number(), a, b, c)
}

/// The slot of a Quake-named system global in Hexen II 1.11's definitions.
fn global(var: SysGlobal) -> usize {
    DEFS.global_slot(var).unwrap()
}

/// The slot of a Quake-named system field in Hexen II's definitions.
fn field(var: SysField) -> usize {
    DEFS.field_slot(var).unwrap()
}

/// A Hexen II engine's builtins: each draw of `rand()` from a list, and any call recording the
/// first two parameters' x into slots 190 and 191.
#[derive(Default)]
struct Engine {
    draws: Vec<u32>,
}

impl Builtins for Engine {
    fn call(&mut self, _number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        let machine = context.machine();
        let (parm0, parm1) = (machine.globals()[4], machine.globals()[7]);
        machine.set_global(190, parm0).unwrap();
        machine.set_global(191, parm1).unwrap();
        Ok(())
    }

    fn engine_string(&self, _value: i32) -> Option<&[u8]> {
        None
    }

    fn limit(&self, game: Game) -> Option<u32> {
        Some(game.num_builtins())
    }

    fn rand(&mut self) -> Option<u32> {
        (!self.draws.is_empty()).then(|| self.draws.remove(0))
    }
}

/// What a test program is: its statements, extra functions after function 1, its initial
/// globals and the header CRC; Hexen II 1.11's by default.
struct Program {
    statements: Vec<Stmt>,
    functions: Vec<Func>,
    globals: Vec<(usize, u32)>,
    crc: i32,
    numglobals: usize,
}

impl Default for Program {
    fn default() -> Self {
        Self {
            statements: Vec::new(),
            functions: Vec::new(),
            globals: Vec::new(),
            crc: H2_PROGS_V111_CRC,
            numglobals: NUMGLOBALS,
        }
    }
}

impl Program {
    /// The program's bytes, function 1 starting at statement 1.
    fn bytes(&self) -> Vec<u8> {
        let mut functions = vec![Func {
            first_statement: 1,
            ..Func::default()
        }];
        functions.extend(self.functions.iter().copied());
        ProgsBuilder::default()
            .statements(&self.statements)
            .functions(functions)
            .numglobals(self.numglobals)
            .entityfields(ENTITYFIELDS)
            .globals_init(&self.globals)
            .crc(self.crc)
            .build()
    }
}

/// A run of a program: the machine after it and the run's result.
struct Run {
    machine: Machine,
    result: Result<(), RunError>,
}

impl Run {
    /// Runs function 1 of `program` with `engine` and `observer`, the server `server`, `self`
    /// set to edict 1.
    fn of_with(
        program: &Program,
        engine: &mut Engine,
        observer: &mut dyn Observer,
        server: ServerState,
    ) -> Self {
        let bytes = program.bytes();
        let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
        let mut machine = Machine::new(&progs, 1).unwrap();
        let entity = machine.edicts().edict_num(1).unwrap();
        if let Some(slot) = DEFS.global_slot(SysGlobal::SelfEntity) {
            let slot = i32::try_from(slot).unwrap();
            machine
                .set_global(slot, Slot::from_i32(entity.bits()))
                .unwrap();
        }
        let result = machine.execute_program(&progs, server, engine, observer, 1);
        Self { machine, result }
    }

    /// Runs function 1 of `program` on an active server with `engine`.
    fn of_engine(program: &Program, engine: &mut Engine) -> Self {
        Self::of_with(program, engine, &mut NoObserver, ServerState::Active)
    }

    /// Runs function 1 of `program` on an active server with no draws.
    fn of(program: &Program) -> Self {
        Self::of_engine(program, &mut Engine::default())
    }

    /// The error the run ended with.
    fn error(&self) -> ErrorKind {
        self.result.clone().unwrap_err().kind
    }

    /// Global `slot`.
    fn global(&self, slot: usize) -> Slot {
        self.machine.globals()[slot]
    }

    /// Global `slot` as a float.
    fn float(&self, slot: i16) -> f32 {
        self.global(usize::try_from(slot).unwrap()).as_f32()
    }

    /// Field `slot` of edict 1, `self`.
    fn self_field(&self, slot: usize) -> Slot {
        let entity = self.machine.edicts().edict_num(1).unwrap();
        let number: EdictNumber = self.machine.edicts().edict_number(entity).unwrap();
        self.machine.edicts().field(number, slot).unwrap()
    }
}

/// A float's bits as a global's initial value.
fn bits(value: f32) -> u32 {
    value.to_bits()
}

/// The initial globals that put a float vector at `slot`.
fn vector(slot: i16, value: [f32; 3]) -> Vec<(usize, u32)> {
    let base = usize::try_from(slot).unwrap();
    (0..3).map(|i| (base + i, bits(value[i]))).collect()
}

/// `globals` with `time` set to `time`.
fn with_time(time: f32, mut globals: Vec<(usize, u32)>) -> Vec<(usize, u32)> {
    globals.push((global(SysGlobal::Time), bits(time)));
    globals
}

/// Statements that store `value`'s global into the field of `self` that [`field_global`]
/// names, through a pointer.
fn set_self_field(value: i16) -> [Stmt; 2] {
    [
        Stmt::op("ADDRESS", self_slot(), FIELD, P),
        Stmt::op("STOREP_F", value, P, 0),
    ]
}

/// The global holding `self`, as an operand.
fn self_slot() -> i16 {
    i16::try_from(global(SysGlobal::SelfEntity)).unwrap()
}

/// The initial global that makes [`set_self_field`] store to field `slot`.
fn field_global(slot: usize) -> (usize, u32) {
    (
        usize::try_from(FIELD).unwrap(),
        u32::try_from(slot).unwrap(),
    )
}

// spec H2-3.1: Hexen II's VM runs opcodes 66 to 104 and fails above 104; Quake's fails above
// 65, and each opcode has uHexen2's number and name
#[test]
fn hexen2_opcodes_run_only_in_hexen2() {
    assert_eq!(Hexen2Opcode::ALL.len(), 39);
    for (number, opcode) in (66..).zip(Hexen2Opcode::ALL) {
        assert_eq!(opcode.number(), number);
        assert_eq!(Hexen2Opcode::from_number(u32::from(number)), Some(opcode));
        assert!(opcode.name().starts_with("OP_"));
    }
    assert_eq!(Hexen2Opcode::from_number(65), None);
    assert_eq!(Hexen2Opcode::from_number(105), None);
    assert_eq!(Hexen2Opcode::MulstoreF.name(), "OP_MULSTORE_F");
    assert_eq!(Hexen2Opcode::Caserange.name(), "OP_CASERANGE");

    let store = Program {
        statements: vec![
            h2(Hexen2Opcode::MulstoreF, A, B, 0),
            Stmt::op("DONE", 0, 0, 0),
        ],
        globals: vec![(150, bits(3.0)), (160, bits(2.0))],
        ..Program::default()
    };
    let run = Run::of(&store);
    run.result.clone().unwrap();
    assert_eq!(run.float(B), 6.0);

    let quake = Program {
        crc: qc_progs::PROGS_HEADER_CRC,
        ..store
    };
    assert_eq!(Run::of(&quake).error(), ErrorKind::BadOpcode { opcode: 66 });
    let past = Program {
        statements: vec![Stmt::raw(105, 0, 0, 0)],
        ..Program::default()
    };
    assert_eq!(Run::of(&past).error(), ErrorKind::BadOpcode { opcode: 105 });

    // The observer is told each statement's opcode number, Hexen II's as id's.
    let mut steps = Steps::default();
    let fetch = Program {
        statements: vec![h2(Hexen2Opcode::Rand1, A, 0, 0)],
        ..Program::default()
    };
    let mut engine = Engine { draws: vec![1] };
    let _run = Run::of_with(&fetch, &mut engine, &mut steps, ServerState::Active);
    assert_eq!(steps.1, Hexen2Opcode::Rand1.number());
}

/// Counts the statements a run completes, keeping the last's opcode.
#[derive(Default)]
struct Steps(usize, u16);

impl Observer for Steps {
    fn run(&mut self, _machine: &Machine, _function: i32) {}
    fn step(&mut self, _m: &Machine, _f: i32, _s: i32, opcode: u16, _b: Option<u32>) {
        self.0 += 1;
        self.1 = opcode;
    }
    fn exit(&mut self, _machine: &Machine) {}
    fn error(&mut self, _machine: &Machine, _error: &RunError) {}
}

/// The statements a run of `program` completes before it ends.
fn steps(program: &Program) -> (usize, ErrorKind) {
    let mut steps = Steps::default();
    let run = Run::of_with(
        program,
        &mut Engine::default(),
        &mut steps,
        ServerState::Active,
    );
    (steps.0, run.error())
}

// spec H2-3.2: Hexen II's runaway fails a run's 100001st statement, one later than id's, and
// its call stack is 64 deep, 32 more than id's
#[test]
fn hexen2_runs_longer_and_deeper() {
    let spin = Program {
        statements: vec![Stmt::op("GOTO", 0, 0, 0)],
        ..Program::default()
    };
    assert_eq!(steps(&spin), (100_000, ErrorKind::Runaway));
    let quake = Program {
        crc: qc_progs::PROGS_HEADER_CRC,
        ..spin
    };
    assert_eq!(steps(&quake), (99_999, ErrorKind::Runaway));

    let recurse = Program {
        statements: vec![Stmt::op("CALL0", 190, 0, 0)],
        globals: vec![(190, 1)],
        ..Program::default()
    };
    let (hexen2, error) = steps(&recurse);
    assert_eq!(error, ErrorKind::StackOverflow);
    let (id, _) = steps(&Program {
        crc: qc_progs::PROGS_HEADER_CRC,
        ..recurse
    });
    assert_eq!(hexen2 - id, 32);
    assert_eq!(Game::Hexen2.max_stack_depth(), 64);
    assert_eq!(Game::Hexen2.runaway(), qc_progs::H2_LIMIT_RUNAWAY);
}

// spec H2-3.2: a bad builtin number is printed, and a full local stack names EnterFunction
#[test]
fn hexen2_error_messages() {
    let bad_builtin = Program {
        statements: vec![Stmt::op("CALL0", 190, 0, 0)],
        functions: vec![Func {
            first_statement: -200,
            ..Func::default()
        }],
        globals: vec![(190, 2)],
        ..Program::default()
    };
    let error = Run::of(&bad_builtin).error();
    assert_eq!(error, ErrorKind::BadBuiltinNumber { number: 200 });
    assert_eq!(error.to_string(), "Bad builtin call number 200");
    let quake = Program {
        crc: qc_progs::PROGS_HEADER_CRC,
        ..bad_builtin
    };
    assert_eq!(Run::of(&quake).error(), ErrorKind::BadBuiltin);

    let locals = Program {
        statements: vec![Stmt::op("CALL0", 190, 0, 0)],
        functions: vec![Func {
            first_statement: 1,
            locals: 3000,
            ..Func::default()
        }],
        globals: vec![(190, 2)],
        ..Program::default()
    };
    let error = Run::of(&locals).error();
    assert_eq!(error, ErrorKind::EnterFunctionLocalsOverflow);
    assert_eq!(error.to_string(), "EnterFunction: locals stack overflow");
    assert!(error.resets_depth());
    assert!(!error.is_fatal());
}

// spec H2-3.3: CALL2 and above copy c to OFS_PARM1 and then b to OFS_PARM0, CALL1 only b,
// CALL0 nothing, before the call, even of the null function
#[test]
fn hexen2_calls_pass_b_and_c() {
    let call = |opcode: &str, function: u32| {
        let mut globals = vector(B, [1.0, 2.0, 3.0]);
        globals.extend(vector(C, [4.0, 5.0, 6.0]));
        globals.extend([(189, function), (4, bits(-1.0)), (7, bits(-2.0))]);
        Program {
            statements: vec![Stmt::op(opcode, 189, B, C), Stmt::op("DONE", 0, 0, 0)],
            functions: vec![Func {
                first_statement: -1,
                ..Func::default()
            }],
            globals,
            ..Program::default()
        }
    };
    let two = Run::of(&call("CALL2", 2));
    two.result.clone().unwrap();
    assert_eq!(
        [4, 5, 6, 7, 8, 9].map(|slot| two.global(slot).as_f32()),
        [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
    );
    assert_eq!([two.float(190), two.float(191)], [1.0, 4.0]);
    let eight = Run::of(&call("CALL8", 2));
    assert_eq!([eight.float(190), eight.float(191)], [1.0, 4.0]);
    let one = Run::of(&call("CALL1", 2));
    assert_eq!([one.float(190), one.float(191)], [1.0, -2.0]);
    let zero = Run::of(&call("CALL0", 2));
    assert_eq!([zero.float(190), zero.float(191)], [-1.0, -2.0]);

    let null = Run::of(&call("CALL2", 0));
    assert_eq!(null.error(), ErrorKind::NullCallFunction);
    assert_eq!(
        [null.global(4).as_f32(), null.global(7).as_f32()],
        [1.0, 4.0]
    );

    // CALL2's c copy comes first, so a b that overlaps OFS_PARM1 is read after it.
    let mut globals = vector(C, [4.0, 5.0, 6.0]);
    globals.extend([(189, 2), (7, bits(-2.0))]);
    let overlap = Program {
        statements: vec![Stmt::op("CALL2", 189, 7, C), Stmt::op("DONE", 0, 0, 0)],
        functions: vec![Func {
            first_statement: -1,
            ..Func::default()
        }],
        globals,
        ..Program::default()
    };
    assert_eq!(Run::of(&overlap).float(190), 4.0);

    let quake = Program {
        crc: qc_progs::PROGS_HEADER_CRC,
        ..call("CALL2", 2)
    };
    let id = Run::of(&quake);
    assert_eq!([id.float(190), id.float(191)], [-1.0, -2.0]);
}

// spec H2-3.4: Hexen II's STATE sets nextthink to time + 0.05 as a double, then frame to a even
// when equal, then think to b
#[test]
fn hexen2_state_thinks_in_a_twentieth() {
    let (frame, think, nextthink) = (
        field(SysField::Frame),
        field(SysField::Think),
        field(SysField::Nextthink),
    );
    let mut statements = set_self_field(B).to_vec();
    statements.extend([Stmt::op("STATE", A, C, 0), Stmt::op("DONE", 0, 0, 0)]);
    let mut globals = with_time(
        1.3,
        vec![
            (150, bits(0.0)),
            (160, bits(-0.0)),
            (170, 7),
            field_global(frame),
        ],
    );
    globals.sort_unstable();
    let program = Program {
        statements,
        globals,
        ..Program::default()
    };
    let run = Run::of(&program);
    run.result.clone().unwrap();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test code: the expected value rounds as the spec does"
    )]
    let expected = (f64::from(1.3_f32) + 0.05) as f32;
    assert_eq!(run.self_field(nextthink).as_f32(), expected);
    assert_eq!(run.self_field(frame).bits(), 0.0_f32.to_bits());
    assert_eq!(run.self_field(think).as_i32(), 7);
}

/// A program that sets `self`'s `cycled` frame to `frame` and runs `opcode` from `start` to
/// `end` at time 2, `cycle_wrapped` set to 5 first.
fn cycle(opcode: Hexen2Opcode, cycled: SysField, frame: f32, start: f32, end: f32) -> Run {
    let slot = field(cycled);
    let wrapped = DEFS.hexen2_global_slot(Hexen2Global::CycleWrapped).unwrap();
    let mut statements = set_self_field(C).to_vec();
    statements.extend([h2(opcode, A, B, 0), Stmt::op("DONE", 0, 0, 0)]);
    let globals = with_time(
        2.0,
        vec![
            (150, bits(start)),
            (160, bits(end)),
            (170, bits(frame)),
            field_global(slot),
            (wrapped, bits(5.0)),
        ],
    );
    Run::of(&Program {
        statements,
        globals,
        ..Program::default()
    })
}

// spec H2-3.5: CSTATE steps frame one towards b from a, a frame outside them becoming a and a
// step past b wrapping to a with cycle_wrapped 1; think becomes the running function and
// nextthink time + 0.05
#[test]
fn hexen2_cycles_frames() {
    let wrapped = DEFS.hexen2_global_slot(Hexen2Global::CycleWrapped).unwrap();
    let (frame, think, nextthink) = (
        field(SysField::Frame),
        field(SysField::Think),
        field(SysField::Nextthink),
    );
    let cases = [
        (3.0, 2.0, 5.0, 4.0, 0.0),
        (5.0, 2.0, 5.0, 2.0, 1.0),
        (9.0, 2.0, 5.0, 2.0, 0.0),
        (1.0, 2.0, 5.0, 2.0, 0.0),
        (0.0, 2.0, 5.0, 2.0, 0.0),
        (2.0, 2.0, 5.0, 3.0, 0.0),
        (4.0, 2.0, 5.0, 5.0, 0.0),
        (7.0, 5.0, 2.0, 5.0, 0.0),
        (5.0, 5.0, 2.0, 4.0, 0.0),
        (3.0, 5.0, 2.0, 2.0, 0.0),
        (4.0, 5.0, 2.0, 3.0, 0.0),
        (2.0, 5.0, 2.0, 5.0, 1.0),
        (6.0, 5.0, 2.0, 5.0, 0.0),
        (1.0, 5.0, 2.0, 5.0, 0.0),
        (3.5, 2.9, 5.9, 4.5, 0.0),
    ];
    for (now, start, end, next, wraps) in cases {
        let run = cycle(Hexen2Opcode::Cstate, SysField::Frame, now, start, end);
        run.result.clone().unwrap();
        assert_eq!(run.self_field(frame).as_f32(), next, "{now} {start} {end}");
        assert_eq!(run.global(wrapped).as_f32(), wraps, "{now} {start} {end}");
        assert_eq!(run.self_field(think).as_i32(), 1);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test code: the expected value rounds as the spec does"
        )]
        let expected = (f64::from(2.0_f32) + 0.05) as f32;
        assert_eq!(run.self_field(nextthink).as_f32(), expected);
    }
    let nan = cycle(Hexen2Opcode::Cstate, SysField::Frame, f32::NAN, 2.0, 5.0);
    assert!(nan.self_field(frame).as_f32().is_nan());

    let weapon = cycle(Hexen2Opcode::Cwstate, SysField::Weaponframe, 5.0, 2.0, 5.0);
    assert_eq!(
        weapon.self_field(field(SysField::Weaponframe)).as_f32(),
        2.0
    );
    assert_eq!(weapon.global(wrapped).as_f32(), 1.0);
}

// spec H2-3.5: a self that names no edict fails
#[test]
fn hexen2_cycle_without_self_fails() {
    let program = Program {
        statements: vec![h2(Hexen2Opcode::Cstate, A, B, 0)],
        globals: vec![(global(SysGlobal::SelfEntity), 7)],
        ..Program::default()
    };
    let bytes = program.bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = Machine::new(&progs, 1).unwrap();
    let error = machine
        .execute_program(
            &progs,
            ServerState::Active,
            &mut Engine::default(),
            &mut NoObserver,
            1,
        )
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Divergence(Divergence::CycleSelf));
    assert_eq!(Divergence::CycleSelf.statement(), "H2-3.5");
}

// spec H2-3.6: THINKTIME sets entity a's nextthink to time + b, failing on the world while the
// server is active and not while it loads
#[test]
fn hexen2_thinktime() {
    let nextthink = field(SysField::Nextthink);
    let think = |entity: i16| Program {
        statements: vec![
            h2(Hexen2Opcode::Thinktime, entity, B, 0),
            Stmt::op("DONE", 0, 0, 0),
        ],
        globals: with_time(1.5, vec![(160, bits(0.25))]),
        ..Program::default()
    };
    let run = Run::of(&think(self_slot()));
    run.result.clone().unwrap();
    assert_eq!(run.self_field(nextthink).as_f32(), 1.75);
    assert_eq!(Run::of(&think(0)).error(), ErrorKind::AssignmentToWorld);
    let loading = Run::of_with(
        &think(0),
        &mut Engine::default(),
        &mut NoObserver,
        ServerState::Loading,
    );
    loading.result.unwrap();

    let program = Program {
        statements: vec![h2(Hexen2Opcode::Thinktime, A, B, 0)],
        globals: vec![(150, 3)],
        ..Program::default()
    };
    assert_eq!(
        Run::of(&program).error(),
        ErrorKind::Divergence(Divergence::ThinktimeEntity)
    );
}

/// `draw * (1.0 / RAND_MAX)`, as the spec computes it.
fn unit(draw: u32) -> f64 {
    f64::from(draw) * (1.0 / f64::from(H2_RAND_MAX))
}

/// A double rounded to a float.
#[expect(
    clippy::cast_possible_truncation,
    reason = "test code: the expected value rounds as the spec does"
)]
fn float(value: f64) -> f32 {
    value as f32
}

/// Runs `opcode` with a = `a`, b = `b` and `draws`, and returns `OFS_RETURN`'s three slots.
fn rand(opcode: Hexen2Opcode, a: [f32; 3], b: [f32; 3], draws: &[u32]) -> [f32; 3] {
    let mut globals = vector(A, a);
    globals.extend(vector(B, b));
    globals.sort_unstable();
    let program = Program {
        statements: vec![h2(opcode, A, B, 0), Stmt::op("DONE", 1, 0, 0)],
        globals,
        ..Program::default()
    };
    let mut engine = Engine {
        draws: draws.to_vec(),
    };
    let run = Run::of_engine(&program, &mut engine);
    run.result.clone().unwrap();
    [1, 2, 3].map(|slot| run.global(slot).as_f32())
}

// spec H2-3.7: the RAND opcodes scale each draw by 1 / RAND_MAX as doubles and write
// OFS_RETURN, one draw per component, RAND2 between a and b whichever is smaller
#[test]
fn hexen2_random_numbers() {
    let (a, b) = ([0.5, 2.0, 7.0], [4.0, 1.0, 7.0]);
    let draws = [10_000, 20_000, 30_000];
    let u = draws.map(unit);
    assert_eq!(rand(Hexen2Opcode::Rand0, a, b, &draws)[0], float(u[0]));
    assert_eq!(
        rand(Hexen2Opcode::Rand1, a, b, &draws)[0],
        float(u[0] * 0.5)
    );
    assert_eq!(
        rand(Hexen2Opcode::Rand2, a, b, &draws)[0],
        float(0.5 + u[0] * f64::from(4.0_f32 - 0.5))
    );
    assert_eq!(
        rand(Hexen2Opcode::Rand2, b, a, &draws)[0],
        float(0.5 + u[0] * f64::from(4.0_f32 - 0.5))
    );
    assert_eq!(rand(Hexen2Opcode::Randv0, a, b, &draws), u.map(float));
    assert_eq!(
        rand(Hexen2Opcode::Randv1, a, b, &draws),
        [0, 1, 2].map(|i| float(u[i] * f64::from(a[i])))
    );
    assert_eq!(
        rand(Hexen2Opcode::Randv2, a, b, &draws),
        [
            float(0.5 + u[0] * 3.5),
            float(1.0 + u[1] * 1.0),
            float(7.0 + u[2] * 0.0)
        ]
    );
    assert_eq!(rand(Hexen2Opcode::Rand0, a, b, &[H2_RAND_MAX])[0], 1.0);

    let program = Program {
        statements: vec![h2(Hexen2Opcode::Rand0, 0, 0, 0)],
        ..Program::default()
    };
    struct NoRand;
    impl Builtins for NoRand {
        fn call(&mut self, _number: u32, _context: &mut Context<'_, '_>) -> Result<(), RunError> {
            Ok(())
        }
        fn engine_string(&self, _value: i32) -> Option<&[u8]> {
            None
        }
        fn limit(&self, _game: Game) -> Option<u32> {
            None
        }
    }
    let bytes = program.bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = Machine::new(&progs, 1).unwrap();
    let error = machine
        .execute_program(&progs, ServerState::Active, &mut NoRand, &mut NoObserver, 1)
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Divergence(Divergence::NoRand));
}

// spec H2-3.7: RANDV1 reads each component of a after the one before it is written, so an a
// at OFS_RETURN scales by the components just drawn
#[test]
fn hexen2_random_vector_reads_after_each_write() {
    let globals = vec![
        (0, bits(3.0)),
        (1, bits(9.0)),
        (2, bits(9.0)),
        (3, bits(9.0)),
    ];
    let program = Program {
        statements: vec![h2(Hexen2Opcode::Randv1, 0, 0, 0), Stmt::op("DONE", 1, 0, 0)],
        globals,
        ..Program::default()
    };
    let mut engine = Engine {
        draws: vec![H2_RAND_MAX; 3],
    };
    // a is slot 0, whose y and z are OFS_RETURN's x and y, each read after it is written: read
    // first, they would give 3, 9, 9.
    let run = Run::of_engine(&program, &mut engine);
    run.result.clone().unwrap();
    assert_eq!([1, 2, 3].map(|slot| run.global(slot).as_f32()), [3.0; 3]);
}

/// Runs `statements` with the initial `globals` and returns the run.
fn run(statements: Vec<Stmt>, mut globals: Vec<(usize, u32)>) -> Run {
    globals.sort_unstable();
    let mut statements = statements;
    statements.push(Stmt::op("DONE", 0, 0, 0));
    Run::of(&Program {
        statements,
        globals,
        ..Program::default()
    })
}

// spec H2-3.8: the global stores write op(b, a) back to b, the vector ones component by
// component, MULSTORE_V reading a again for each
#[test]
fn hexen2_stores() {
    let scalar = |opcode, a: f32, b: f32| {
        run(
            vec![h2(opcode, A, B, 0)],
            vec![(150, bits(a)), (160, bits(b))],
        )
        .float(B)
    };
    assert_eq!(scalar(Hexen2Opcode::MulstoreF, 3.0, 2.0), 6.0);
    assert_eq!(scalar(Hexen2Opcode::DivstoreF, 4.0, 2.0), 0.5);
    assert_eq!(scalar(Hexen2Opcode::AddstoreF, 3.0, 2.0), 5.0);
    assert_eq!(scalar(Hexen2Opcode::SubstoreF, 3.0, 2.0), -1.0);
    assert_eq!(scalar(Hexen2Opcode::Bitset, 4.0, 3.0), 7.0);
    assert_eq!(scalar(Hexen2Opcode::Bitclr, 6.0, 7.0), 1.0);
    assert_eq!(scalar(Hexen2Opcode::Bitset, 1.9, 2.5), 3.0);
    assert_eq!(scalar(Hexen2Opcode::Bitset, 6.0, 3.0), 7.0);

    let vectors = |opcode| {
        let mut globals = vector(A, [1.0, 2.0, 3.0]);
        globals.extend(vector(B, [10.0, 20.0, 30.0]));
        let run = run(vec![h2(opcode, A, B, 0)], globals);
        [0, 1, 2].map(|i| run.float(B + i))
    };
    assert_eq!(vectors(Hexen2Opcode::AddstoreV), [11.0, 22.0, 33.0]);
    assert_eq!(vectors(Hexen2Opcode::SubstoreV), [9.0, 18.0, 27.0]);
    assert_eq!(vectors(Hexen2Opcode::MulstoreV), [10.0, 20.0, 30.0]);

    // a is b's x, so y and z are scaled by the x already scaled.
    let aliased = run(
        vec![h2(Hexen2Opcode::MulstoreV, B, B, 0)],
        vector(B, [2.0, 3.0, 4.0]),
    );
    assert_eq!([0, 1, 2].map(|i| aliased.float(B + i)), [4.0, 12.0, 16.0]);
}

/// Runs `opcode` through a pointer to `self`'s field 0 to 2, holding `field`, with a = `a` and
/// c set to 9s, and returns the three fields and c's three slots.
fn through_pointer(opcode: Hexen2Opcode, field: [f32; 3], a: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let mut statements = Vec::new();
    for i in 0..3_i16 {
        statements.extend([
            Stmt::op("ADDRESS", self_slot(), 186 + i, P),
            Stmt::op("STOREP_F", 183 + i, P, 0),
        ]);
    }
    statements.extend([
        Stmt::op("ADDRESS", self_slot(), 186, P),
        h2(opcode, A, P, C),
    ]);
    let mut globals = vector(A, a);
    globals.extend(vector(183, field));
    globals.extend(vector(C, [9.0, 9.0, 9.0]));
    globals.extend([(186, 0), (187, 1), (188, 2)]);
    let run = run(statements, globals);
    run.result.clone().unwrap();
    (
        [0, 1, 2].map(|i| run.self_field(i).as_f32()),
        [0, 1, 2].map(|i| run.float(C + i)),
    )
}

// spec H2-3.8: the pointer stores write op(*b, a) through the pointer and to c; MULSTOREP_V
// writes each component's result to c's x, leaving its y and z
#[test]
fn hexen2_pointer_stores() {
    let (fields, c) = through_pointer(Hexen2Opcode::MulstorepF, [2.0, 0.0, 0.0], [3.0; 3]);
    assert_eq!((fields[0], c[0], c[1]), (6.0, 6.0, 9.0));
    let (fields, c) = through_pointer(Hexen2Opcode::DivstorepF, [3.0, 0.0, 0.0], [2.0; 3]);
    assert_eq!((fields[0], c[0]), (1.5, 1.5));
    let (fields, c) = through_pointer(Hexen2Opcode::AddstorepF, [3.0, 0.0, 0.0], [2.0; 3]);
    assert_eq!((fields[0], c[0]), (5.0, 5.0));
    let (fields, c) = through_pointer(Hexen2Opcode::SubstorepF, [3.0, 0.0, 0.0], [2.0; 3]);
    assert_eq!((fields[0], c[0]), (1.0, 1.0));

    let (fields, c) = through_pointer(
        Hexen2Opcode::AddstorepV,
        [1.0, 2.0, 3.0],
        [10.0, 20.0, 30.0],
    );
    assert_eq!((fields, c), ([11.0, 22.0, 33.0], [11.0, 22.0, 33.0]));
    let (fields, c) = through_pointer(
        Hexen2Opcode::SubstorepV,
        [1.0, 2.0, 3.0],
        [10.0, 20.0, 30.0],
    );
    assert_eq!((fields, c), ([-9.0, -18.0, -27.0], [-9.0, -18.0, -27.0]));
    let (fields, c) = through_pointer(Hexen2Opcode::MulstorepV, [1.0, 2.0, 3.0], [2.0; 3]);
    assert_eq!((fields, c), ([2.0, 4.0, 6.0], [6.0, 9.0, 9.0]));

    let (fields, c) = through_pointer(Hexen2Opcode::Bitsetp, [4.0, 0.0, 0.0], [3.0; 3]);
    assert_eq!((fields[0], c[0]), (7.0, 9.0));
    let (fields, c) = through_pointer(Hexen2Opcode::Bitclrp, [7.0, 0.0, 0.0], [6.0; 3]);
    assert_eq!((fields[0], c[0]), (1.0, 9.0));
}

// spec H2-3.8: a vector pointer store whose last field is past the edict's fails as STOREP_V
// does
#[test]
fn hexen2_vector_pointer_store_past_the_fields_fails() {
    let store = |field: i32| {
        run(
            vec![
                Stmt::op("ADDRESS", self_slot(), 186, P),
                h2(Hexen2Opcode::AddstorepV, A, P, C),
            ],
            vec![(186, u32::try_from(field).unwrap())],
        )
    };
    for field in [ENTITYFIELDS - 1, ENTITYFIELDS - 2] {
        assert_eq!(
            store(field).error(),
            ErrorKind::Divergence(Divergence::Pointer(
                crate::FieldFault::VectorPointerOutOfRange
            )),
            "{field}"
        );
    }
    store(ENTITYFIELDS - 3).result.unwrap();
}

// spec H2-3.9: FETCH_GBL copies element (int)b of the array at a to c, the vector form three
// slots at a + 3 * (int)b, failing below 0 or past the last index in the slot before a
#[test]
fn hexen2_fetches_array_elements() {
    let array = |opcode, index: f32| {
        let mut globals = vec![(149, 2), (160, bits(index))];
        globals.extend((0..9).map(|i| (150 + i, bits(f32::from(u8::try_from(i).unwrap())))));
        run(vec![h2(opcode, A, B, C)], globals)
    };
    assert_eq!(array(Hexen2Opcode::FetchGblF, 2.0).float(C), 2.0);
    assert_eq!(array(Hexen2Opcode::FetchGblS, 1.7).float(C), 1.0);
    assert_eq!(array(Hexen2Opcode::FetchGblE, 0.0).float(C), 0.0);
    assert_eq!(array(Hexen2Opcode::FetchGblFnc, 1.0).float(C), 1.0);
    let vector = array(Hexen2Opcode::FetchGblV, 2.0);
    assert_eq!([0, 1, 2].map(|i| vector.float(C + i)), [6.0, 7.0, 8.0]);

    for (index, printed) in [(3.0, 3), (-1.0, -1), (-0.5, 0)] {
        let run = array(Hexen2Opcode::FetchGblF, index);
        if printed == 0 {
            run.result.unwrap();
            continue;
        }
        let error = run.error();
        assert_eq!(error, ErrorKind::ArrayIndexOutOfBounds { index: printed });
        assert_eq!(
            error.to_string(),
            format!("array index out of bounds: {printed}")
        );
    }
}

// spec H2-3.10: SWITCH_F sets the run's switch and jumps by b; CASE jumps by b on an equal
// float and CASERANGE by c on one from a to b
#[test]
fn hexen2_switch_and_case() {
    // 1 SWITCH_F 150 +2; 2 DONE; 3 CASE 160 +2; 4 CASERANGE 161 162 +2; 5 DONE (missed);
    // 6 STORE_F 163 -> 170; 7 DONE.
    let program = |value: f32| {
        run(
            vec![
                h2(Hexen2Opcode::SwitchF, A, 2, 0),
                Stmt::op("DONE", 0, 0, 0),
                h2(Hexen2Opcode::Case, B, 3, 0),
                h2(Hexen2Opcode::Caserange, 161, 162, 2),
                Stmt::op("DONE", 0, 0, 0),
                Stmt::op("STORE_F", 163, C, 0),
            ],
            vec![
                (150, bits(value)),
                (160, bits(1.0)),
                (161, bits(5.0)),
                (162, bits(8.0)),
                (163, bits(42.0)),
            ],
        )
    };
    for (value, hit) in [
        (1.0, true),
        (5.0, true),
        (8.0, true),
        (6.5, true),
        (2.0, false),
        (8.5, false),
        (f32::NAN, false),
    ] {
        let run = program(value);
        run.result.clone().unwrap();
        assert_eq!(run.float(C) == 42.0, hit, "{value}");
    }
}

// spec H2-3.10: CASE and CASERANGE with no SWITCH_F in the run fail, and the other SWITCHes fail
// with their name
#[test]
fn hexen2_switch_errors() {
    let case = run(vec![h2(Hexen2Opcode::Case, A, 1, 0)], Vec::new()).error();
    assert_eq!(case, ErrorKind::CaseWithoutSwitch);
    assert_eq!(case.to_string(), "fucked case!");
    let range = run(vec![h2(Hexen2Opcode::Caserange, A, B, 1)], Vec::new()).error();
    assert_eq!(range, ErrorKind::CaseRangeWithoutSwitch);
    assert_eq!(range.to_string(), "caserange fucked!");
    for opcode in [
        Hexen2Opcode::SwitchV,
        Hexen2Opcode::SwitchS,
        Hexen2Opcode::SwitchE,
        Hexen2Opcode::SwitchFnc,
    ] {
        let error = run(vec![h2(opcode, A, 1, 0)], Vec::new()).error();
        assert_eq!(error, ErrorKind::SwitchNotDone { opcode });
        assert_eq!(
            error.to_string(),
            format!("{} not done yet!", opcode.name())
        );
    }
}

// spec H2-3.10: the switch is the run's own: a nested run starts unset
#[test]
fn hexen2_nested_run_has_its_own_switch() {
    struct Nest;
    impl Builtins for Nest {
        fn call(&mut self, _number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
            context.execute_program(self, 3)
        }
        fn engine_string(&self, _value: i32) -> Option<&[u8]> {
            None
        }
        fn limit(&self, _game: Game) -> Option<u32> {
            None
        }
    }
    // Function 1: SWITCH_F then call builtin 1; function 3 (statement 4): CASE.
    let program = Program {
        statements: vec![
            h2(Hexen2Opcode::SwitchF, A, 1, 0),
            Stmt::op("CALL0", 189, 0, 0),
            Stmt::op("DONE", 0, 0, 0),
            h2(Hexen2Opcode::Case, A, 1, 0),
            Stmt::op("DONE", 0, 0, 0),
        ],
        functions: vec![
            Func {
                first_statement: -1,
                ..Func::default()
            },
            Func {
                first_statement: 4,
                ..Func::default()
            },
        ],
        globals: vec![(189, 2)],
        ..Program::default()
    };
    let bytes = program.bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = Machine::new(&progs, 1).unwrap();
    let error = machine
        .execute_program(&progs, ServerState::Active, &mut Nest, &mut NoObserver, 1)
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::CaseWithoutSwitch);
}

/// A global past slot 32767, which a version 6 operand reaches only zero-extended (H2-3.11).
const HIGH: usize = 32_778;
/// [`HIGH`] as the operand stores it, a signed short.
const HIGH_OPERAND: i16 = -32_758;

// spec H2-3.11: a version 6 program's operands are zero-extended, so an operand of -32758
// stores to global 32778, where Quake's VM reads slot -32758 and fails; each jump's offset
// stays signed, so GOTO's a, IF's, IFNOT's, SWITCH_F's and CASE's b and CASERANGE's c jump back
#[test]
fn hexen2_widens_version_6_operands_but_not_jumps() {
    // 1 GOTO +3; 2 STORE_F 150 -> HIGH; 3 DONE; 4 the jump back to 2, or after a SWITCH_F
    // the CASE or CASERANGE at 5.
    let program = |jump: Vec<Stmt>, crc: i32| Program {
        statements: [
            vec![
                Stmt::op("GOTO", 3, 0, 0),
                Stmt::op("STORE_F", A, HIGH_OPERAND, 0),
                Stmt::op("DONE", 0, 0, 0),
            ],
            jump,
            vec![Stmt::op("DONE", 0, 0, 0)],
        ]
        .concat(),
        globals: vec![(150, bits(7.0)), (161, bits(5.0)), (162, bits(8.0))],
        crc,
        numglobals: HIGH + 1,
        ..Program::default()
    };
    let switch = h2(Hexen2Opcode::SwitchF, A, 1, 0);
    for jump in [
        vec![Stmt::op("GOTO", -2, 0, 0)],
        vec![Stmt::op("IF", A, -2, 0)],
        vec![Stmt::op("IFNOT", B, -2, 0)],
        vec![h2(Hexen2Opcode::SwitchF, A, -2, 0)],
        vec![switch, h2(Hexen2Opcode::Case, A, -3, 0)],
        vec![switch, h2(Hexen2Opcode::Caserange, 161, 162, -3)],
    ] {
        let run = Run::of(&program(jump.clone(), H2_PROGS_V111_CRC));
        run.result.clone().unwrap();
        assert_eq!(run.global(HIGH).as_f32(), 7.0, "{jump:?}");
    }
    // ADD_F reads a and writes c past slot 32767 too.
    let add = Run::of(&Program {
        statements: vec![
            Stmt::op("ADD_F", HIGH_OPERAND, A, HIGH_OPERAND + 1),
            Stmt::op("DONE", 0, 0, 0),
        ],
        globals: vec![(150, bits(2.0)), (HIGH, bits(3.0))],
        numglobals: HIGH + 2,
        ..Program::default()
    });
    add.result.clone().unwrap();
    assert_eq!(add.global(HIGH + 1).as_f32(), 5.0);
    let quake = Run::of(&program(
        vec![Stmt::op("GOTO", -2, 0, 0)],
        qc_progs::PROGS_HEADER_CRC,
    ));
    assert_eq!(
        quake.error(),
        ErrorKind::Divergence(Divergence::GlobalOutOfRange {
            slot: i32::from(HIGH_OPERAND)
        })
    );
}
