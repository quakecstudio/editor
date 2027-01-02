// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's builtins (H2-4), each called through its number from a Hexen II 1.11 program.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_in_result,
    reason = "test code: a failed unwrap, index or overflow is a failed test"
)]

use core::f64::consts::PI;

use qc_edict::system::{SysGlobal, SystemDefs};
use qc_progs::opcode::Opcode;
use qc_progs::{Function, H2_PROGS_V111_CRC, Progs, ProgsFile, Statement, write};
use qc_types::{PROGS_OFS_PARM0, PROGS_OFS_RETURN, PROGS_PARM_SLOTS, Slot};
use qc_vm::{H2_RAND_MAX, Machine, NoObserver, ServerState};
use qs_units::{Bounds, Vec3};

use qc_edict::EdictNumber;
use qc_progs::{Engine, Game, GameProfile, ReadOptions};

use crate::engine_state::{
    Cvars, EngineState, EngineStrings, H2_MAX_MODELS, H2_MAX_SOUNDS, H2_NET_MAXMESSAGE,
    MessageDest, Precache, StaticBuffer,
};
use crate::fte::Answer;
use crate::hexen2_effects::{
    EFFECT_ARGUMENTS, Effect, EffectArguments, EffectParams, EffectSend, Effects, H2_MAX_EFFECTS,
};
use crate::hexen2_frames::{FrameCycle, WeaponCycle};
use crate::hexen2_math::{self, Axes};
use crate::hexen2_objectives::Objectives;
use crate::hexen2_strings::{HostStrings, StringsError};
use crate::{BaseBuiltins, FatalError, MockBuiltins, math};

/// The global holding the called function: past Hexen II 1.11's system globals.
const TARGET: i32 = 120;

/// A program of `crc` whose function 1 calls builtin `number` with two arguments.
fn program(number: u32, crc: i32) -> Vec<u8> {
    let mut globals = vec![Slot::ZERO; 128];
    globals[usize::try_from(TARGET).unwrap()] = Slot::from_i32(2);
    let statements = vec![
        Statement {
            op: u32::from(Opcode::Call2.number()),
            a: TARGET,
            b: 0,
            c: 0,
        },
        Statement {
            op: u32::from(Opcode::Done.number()),
            a: i32::from(PROGS_OFS_RETURN),
            b: 0,
            c: 0,
        },
    ];
    let functions = vec![
        Function::default(),
        Function::default(),
        Function {
            first_statement: i32::try_from(number).unwrap().checked_neg().unwrap(),
            ..Function::default()
        },
    ];
    write(&ProgsFile {
        crc,
        entityfields: 170,
        statements,
        functions,
        globals,
        strings: vec![0, 0, 0, 0],
        ..ProgsFile::default()
    })
    .unwrap()
}

/// What a call passes: two vector arguments and the axes `makevectors` left.
#[derive(Default)]
struct Call {
    parms: [[f32; 3]; 2],
    axes: Axes,
    seed: u32,
}

impl Call {
    /// Calls builtin `number` of a program of `crc`, returning `OFS_RETURN`'s three slots.
    /// Hexen II's `CALL2` copies its b and c, both slot 0, over the two arguments first
    /// (H2-3.3), so for Hexen II the one argument is put in slot 0 and reaches both.
    fn run(&self, number: u32, crc: i32) -> [f32; 3] {
        let bytes = program(number, crc);
        let progs = Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).unwrap();
        let mut machine = Machine::new(&progs, 1).unwrap();
        let defs = machine.edicts().layout().system_defs();
        let set = |machine: &mut Machine, slot: i32, v: [f32; 3]| {
            for (i, c) in (0..).zip(v) {
                machine.set_global(slot + i, Slot::from_f32(c)).unwrap();
            }
        };
        for (global, v) in [
            (SysGlobal::VForward, self.axes.forward),
            (SysGlobal::VRight, self.axes.right),
            (SysGlobal::VUp, self.axes.up),
        ] {
            let slot = i32::try_from(defs.global_slot(global).unwrap()).unwrap();
            set(&mut machine, slot, v);
        }
        let parm0 = i32::from(PROGS_OFS_PARM0);
        if crc == H2_PROGS_V111_CRC {
            set(&mut machine, 0, self.parms[0]);
            assert_eq!(
                self.parms[0], self.parms[1],
                "both arguments come from slot 0"
            );
        } else {
            set(&mut machine, parm0, self.parms[0]);
            set(
                &mut machine,
                parm0 + i32::from(PROGS_PARM_SLOTS),
                self.parms[1],
            );
        }
        let mut builtins = MockBuiltins::with_engine(EngineState::new(
            machine.edicts().layout().profile(),
            "test",
            0,
            self.seed,
        ));
        machine
            .execute_program(
                &progs,
                ServerState::Active,
                &mut builtins,
                &mut NoObserver,
                1,
            )
            .unwrap();
        [1, 2, 3].map(|slot| machine.global(slot).unwrap().as_f32())
    }

    /// Calls builtin `number` of Hexen II 1.11 with `v` as both arguments.
    fn hexen2(number: u32, v: [f32; 3]) -> [f32; 3] {
        Self {
            parms: [v, v],
            ..Self::default()
        }
        .run(number, H2_PROGS_V111_CRC)
    }
}

// spec H2-4.1: a number whose builtin is id's in Hexen II's table runs id's: floor (37)
#[test]
fn shared_numbers_run_ids_builtin() {
    assert_eq!(Call::hexen2(37, [2.7, 0.0, 0.0])[0], 2.0);
    assert_eq!(Call::hexen2(43, [-2.5, 0.0, 0.0])[0], 2.5);
}

// spec H2-4.1: a number of Hexen II's own runs Hexen II's builtin, not id's PF_Fixme
#[test]
fn hexen2_numbers_run_hexen2_builtins() {
    assert_eq!(Call::hexen2(84, [16.0, 0.0, 0.0])[0], 4.0);
    assert_eq!(Call::hexen2(50, [3.0, 4.0, 12.0])[0], 5.0);
}

// spec H2-4.2: random is rand() * (1.0 / RAND_MAX), from 0 to 1 inclusive
#[test]
fn hexen2_random() {
    assert_eq!(hexen2_math::random(0), 0.0);
    assert_eq!(hexen2_math::random(H2_RAND_MAX), 1.0);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test code: the expected value rounds as the spec does"
    )]
    let expected = (12_345.0_f64 * (1.0 / 32_767.0)) as f32;
    assert_eq!(hexen2_math::random(12_345), expected);
    let drawn = Call {
        seed: 7,
        ..Call::default()
    }
    .run(7, H2_PROGS_V111_CRC)[0];
    assert!((0.0..=1.0).contains(&drawn));
    for draw in 0..=H2_RAND_MAX {
        assert_eq!(hexen2_math::random(draw), math::random(draw), "{draw}");
    }
}

// spec H2-4.2: normalize and vlen take the length in doubles; normalize of zero is zero
#[test]
fn hexen2_lengths_in_doubles() {
    let v = [1.0e-3, 3.0, 1.0e7];
    let length = (1.0e-3_f64 * 1.0e-3 + 9.0 + 1.0e14).sqrt();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test code: the expected value rounds as the spec does"
    )]
    let expected = length as f32;
    assert_eq!(hexen2_math::vlen(v), expected);
    assert_eq!(Call::hexen2(12, v)[0], expected);
    let inverse = 1.0 / length;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test code: the expected value rounds as the spec does"
    )]
    let unit = v.map(|c| (f64::from(c) * inverse) as f32);
    assert_eq!(hexen2_math::normalize(v), unit);
    assert_eq!(Call::hexen2(9, v), unit);
    assert_eq!(hexen2_math::normalize([0.0; 3]), [0.0; 3]);
    assert_eq!(hexen2_math::normalize([-0.0, 0.0, -0.0]), [0.0; 3]);
    assert_eq!(hexen2_math::vhlen([3.0, 4.0, 100.0]), 5.0);
    assert_eq!(hexen2_math::vlen([3.0, 4.0, 12.0]), 13.0);
    assert_eq!(hexen2_math::vlen([-3.0, -4.0, -12.0]), 13.0);
    assert_eq!(hexen2_math::vlen([12.0, 3.0, 4.0]), 13.0);
    // A square past a float's range: id's float sum is infinite, Hexen II's double is not.
    let huge = [1.0e20, 0.0, 0.0];
    assert_eq!(math::vlen(huge), f32::INFINITY);
    assert_eq!(Call::hexen2(12, huge)[0], 1.0e20);
    assert_eq!(Call::hexen2(9, huge), [1.0, 0.0, 0.0]);
}

// spec H2-4.2: rint adds or subtracts 0.1 before truncating, so 2.5 is 2, not id's 3
#[test]
fn hexen2_rint_rounds_from_a_tenth() {
    for (f, expected) in [
        (2.5, 2.0),
        (2.9, 3.0),
        (2.89, 2.0),
        (-2.5, -2.0),
        (-2.9, -3.0),
        (0.0, 0.0),
        (0.95, 1.0),
    ] {
        assert_eq!(hexen2_math::rint(f), expected, "{f}");
    }
    assert_eq!(Call::hexen2(36, [2.5, 0.0, 0.0])[0], 2.0);
    let quake = Call {
        parms: [[2.5, 0.0, 0.0]; 2],
        ..Call::default()
    }
    .run(36, qc_progs::PROGS_HEADER_CRC)[0];
    assert_eq!(quake, math::rint(2.5));
    assert_eq!(quake, 3.0);
}

// spec H2-4.2: Cos and Sin take degrees, the radians stored in a float
#[test]
fn hexen2_trigonometry_in_degrees() {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test code: the expected value rounds as the spec does"
    )]
    let radians = |d: f32| f64::from((f64::from(d) * PI * 2.0 / 360.0) as f32);
    for degrees in [0.0, 30.0, 90.0, 180.0, -45.0, 1000.0] {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test code: the expected value rounds as the spec does"
        )]
        let (cos, sin) = (radians(degrees).cos() as f32, radians(degrees).sin() as f32);
        assert_eq!(hexen2_math::cos(degrees), cos, "{degrees}");
        assert_eq!(hexen2_math::sin(degrees), sin, "{degrees}");
    }
    assert_eq!(Call::hexen2(61, [0.0; 3])[0], 1.0);
    assert_eq!(Call::hexen2(62, [90.0, 0.0, 0.0])[0], 1.0);
    assert_eq!(hexen2_math::sqrt(2.0), 2.0_f32.sqrt());
    assert!(hexen2_math::sqrt(-1.0).is_nan());
}

// spec H2-4.2: concatv holds each component between -range and range, the low bound first
#[test]
fn hexen2_concatv_clamps() {
    assert_eq!(
        hexen2_math::concatv([5.0, -5.0, 1.0], [2.0, 3.0, 4.0]),
        [2.0, -3.0, 1.0]
    );
    // A negative range makes -range the larger: the low bound is applied, then the high.
    assert_eq!(hexen2_math::concatv([0.0; 3], [-1.0; 3]), [-1.0; 3]);
    assert_eq!(Call::hexen2(91, [5.0, -5.0, 1.0]), [5.0, -5.0, 1.0]);
    // A component equal to a bound is left as it is, so its zero keeps its sign.
    let bits = |v: [f32; 3]| v.map(f32::to_bits);
    assert_eq!(
        bits(hexen2_math::concatv([0.0, -0.0, 0.0], [0.0; 3])),
        bits([0.0, -0.0, 0.0])
    );
}

// spec H2-4.2: v_factor sums v_right, v_forward and v_up scaled by the factor's x, y and z,
// and v_factorrange draws the factor between min and max
#[test]
fn hexen2_factors_of_the_axes() {
    let axes = Axes {
        forward: [1.0, 0.0, 0.0],
        right: [0.0, 1.0, 0.0],
        up: [0.0, 0.0, 1.0],
    };
    assert_eq!(axes.v_factor([2.0, 3.0, 4.0]), [3.0, 2.0, 4.0]);
    let call = Call {
        parms: [[2.0, 3.0, 4.0]; 2],
        axes,
        ..Call::default()
    };
    assert_eq!(call.run(94, H2_PROGS_V111_CRC), [3.0, 2.0, 4.0]);
    let skew = Axes {
        forward: [0.5, 0.25, 1.0],
        right: [2.0, 1.0, 3.0],
        up: [1.0, 1.0, 1.0],
    };
    assert_eq!(skew.v_factor([1.0, 2.0, 4.0]), [7.0, 5.5, 9.0]);

    let draws = [0, H2_RAND_MAX, 16_384];
    let num = hexen2_math::random(16_384);
    let factor = [1.0, 6.0, (8.0 - 4.0) * num + 4.0];
    assert_eq!(
        axes.v_factorrange([1.0, 2.0, 4.0], [3.0, 6.0, 8.0], draws),
        axes.v_factor(factor)
    );
    let drawn = Call {
        parms: [[1.0, 1.0, 1.0]; 2],
        axes,
        seed: 3,
    }
    .run(95, H2_PROGS_V111_CRC);
    assert_eq!(drawn, [1.0, 1.0, 1.0]);
}

// spec H2-4.2: the definitions the calls above use are Hexen II 1.11's
#[test]
fn the_calls_use_hexen2_definitions() {
    let bytes = program(37, H2_PROGS_V111_CRC);
    let progs = Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).unwrap();
    let machine = Machine::new(&progs, 1).unwrap();
    assert_eq!(
        machine.edicts().layout().system_defs(),
        SystemDefs::HEXEN2_V111
    );
}

/// The global slot holding the function a [`Fixture`]'s program calls.
const FIXTURE_TARGET: i32 = 120;

/// A Hexen II 1.11 program run through one builtin, with its edicts and engine to set up and
/// read after. Its `CALLn` names the first two parameters as its b and c, so Hexen II's copy of
/// them (H2-3.3) leaves each parameter as the test set it.
struct Fixture {
    machine: Machine,
    builtins: MockBuiltins,
    bytes: Vec<u8>,
    strings: Vec<i32>,
}

impl Fixture {
    /// A program calling builtin `number` with `argc` arguments, the string table holding
    /// `strings`, and `maxclients` client slots.
    fn new(number: u32, argc: u16, strings: &[&str], maxclients: usize) -> Self {
        let mut table = vec![0_u8];
        let mut offsets = Vec::new();
        for text in strings.iter().chain(&["caller", "file.hc"]) {
            offsets.push(i32::try_from(table.len()).unwrap());
            table.extend_from_slice(text.as_bytes());
            table.push(0);
        }
        let s_file = offsets.pop().unwrap();
        let s_name = offsets.pop().unwrap();
        while !table.len().is_multiple_of(4) {
            table.push(0);
        }
        let mut globals = vec![Slot::ZERO; 128];
        globals[usize::try_from(FIXTURE_TARGET).unwrap()] = Slot::from_i32(2);
        let call = Opcode::from_number(51 + u32::from(argc)).unwrap();
        let parm0 = i32::from(PROGS_OFS_PARM0);
        let statements = vec![
            Statement {
                op: u32::from(call.number()),
                a: FIXTURE_TARGET,
                b: parm0,
                c: parm0 + i32::from(PROGS_PARM_SLOTS),
            },
            Statement {
                op: u32::from(Opcode::Done.number()),
                a: i32::from(PROGS_OFS_RETURN),
                b: 0,
                c: 0,
            },
        ];
        let functions = vec![
            Function::default(),
            Function {
                s_name,
                s_file,
                ..Function::default()
            },
            Function {
                first_statement: i32::try_from(number).unwrap().checked_neg().unwrap(),
                ..Function::default()
            },
        ];
        let bytes = write(&ProgsFile {
            crc: H2_PROGS_V111_CRC,
            entityfields: 170,
            statements,
            functions,
            globals,
            strings: table,
            ..ProgsFile::default()
        })
        .unwrap();
        let progs = Progs::read_with(&bytes, ReadOptions::of(Game::Hexen2)).unwrap();
        let machine = Machine::new(&progs, maxclients).unwrap();
        let mut engine = EngineState::new(GameProfile::own(Game::Hexen2), "test", 0, 1);
        engine.cvars = Cvars::of(GameProfile::own(Game::Hexen2));
        Self {
            machine,
            builtins: MockBuiltins::with_engine(engine),
            bytes,
            strings: offsets,
        }
    }

    /// Sets parameter `n`'s first slot.
    fn parm(&mut self, n: u16, value: Slot) -> &mut Self {
        let slot = i32::from(PROGS_OFS_PARM0) + i32::from(PROGS_PARM_SLOTS) * i32::from(n);
        self.machine.set_global(slot, value).unwrap();
        self
    }

    /// Sets parameter `n` to the vector `v`.
    fn parm_v(&mut self, n: u16, v: [f32; 3]) -> &mut Self {
        let slot = i32::from(PROGS_OFS_PARM0) + i32::from(PROGS_PARM_SLOTS) * i32::from(n);
        for (i, c) in (0..).zip(v) {
            self.machine
                .set_global(slot + i, Slot::from_f32(c))
                .unwrap();
        }
        self
    }

    /// Sets parameter `n` to the `i`th string of the table.
    fn parm_s(&mut self, n: u16, i: usize) -> &mut Self {
        let value = self.strings[i];
        self.parm(n, Slot::from_i32(value))
    }

    /// A new edict in use, its number.
    fn spawn(&mut self) -> usize {
        self.machine
            .edicts_mut()
            .alloc(0.0)
            .unwrap()
            .number()
            .index()
    }

    /// The slot of Hexen II 1.11's system field `name`.
    fn field_slot(name: &str) -> usize {
        SystemDefs::HEXEN2_V111.field_by_name(name).unwrap().slot
    }

    /// Sets the slots of field `name` of edict `number` from `values`.
    fn set_field(&mut self, number: usize, name: &str, values: &[f32]) -> &mut Self {
        let slot = Self::field_slot(name);
        for (i, c) in values.iter().enumerate() {
            self.machine
                .edicts_mut()
                .set_field(EdictNumber::new(number), slot + i, Slot::from_f32(*c))
                .unwrap();
        }
        self
    }

    /// Field `name`'s first slot of edict `number`.
    fn field(&self, number: usize, name: &str, offset: usize) -> Slot {
        self.machine
            .edicts()
            .field(EdictNumber::new(number), Self::field_slot(name) + offset)
            .unwrap()
    }

    /// Sets Hexen II 1.11's system global `global` to `value`.
    fn set_global(&mut self, global: SysGlobal, value: Slot) -> &mut Self {
        let slot = SystemDefs::HEXEN2_V111.global_slot(global).unwrap();
        self.machine
            .set_global(i32::try_from(slot).unwrap(), value)
            .unwrap();
        self
    }

    /// Runs the call while the server is in `server`.
    fn run(&mut self, server: ServerState) -> Result<(), qc_vm::RunError> {
        let progs = Progs::read_with(&self.bytes, ReadOptions::of(Game::Hexen2)).unwrap();
        self.machine
            .execute_program(&progs, server, &mut self.builtins, &mut NoObserver, 1)
    }

    /// The error message of a run that fails.
    fn error(&mut self, server: ServerState) -> String {
        self.run(server).unwrap_err().message()
    }

    /// `OFS_RETURN`'s first slot.
    fn ret(&self) -> Slot {
        self.machine.global(i32::from(PROGS_OFS_RETURN)).unwrap()
    }

    /// The engine.
    fn engine(&mut self) -> &mut EngineState {
        self.builtins.engine_mut()
    }
}

// spec H2-4.3: remove refuses the world and every client, and frees any other edict
#[test]
fn hexen2_remove_spares_world_and_clients() {
    for (number, freed) in [(0, false), (1, false), (2, false), (33, true)] {
        let mut f = Fixture::new(15, 1, &[], 2);
        let spawned = f.spawn();
        assert_eq!(spawned, 33);
        let value = f.machine.edicts().edict_num(number).unwrap();
        f.parm(0, Slot::from(value));
        f.run(ServerState::Active).unwrap();
        let free = f
            .machine
            .edicts()
            .is_free(EdictNumber::new(usize::try_from(number).unwrap()))
            .unwrap();
        assert_eq!(free, freed, "{number}");
    }
}

// spec H2-4.4: findradius sums the squared distance axis by axis against rad squared, with
// no square root; an edict at exactly rad is in, and a NaN distance keeps it in
#[test]
fn hexen2_findradius_squares() {
    let zero = [0.0; 3];
    assert!(hexen2_math::within_radius(
        zero,
        [3.0, 4.0, 0.0],
        Bounds::new(Vec3::from(zero), Vec3::from(zero)),
        25.0
    ));
    assert!(!hexen2_math::within_radius(
        zero,
        [3.0, 4.0, 0.001],
        Bounds::new(Vec3::from(zero), Vec3::from(zero)),
        25.0
    ));
    // x alone is past the radius, so y's NaN is never reached.
    assert!(!hexen2_math::within_radius(
        zero,
        [6.0, f32::NAN, 0.0],
        Bounds::new(Vec3::from(zero), Vec3::from(zero)),
        25.0
    ));
    assert!(hexen2_math::within_radius(
        zero,
        [f32::NAN, 0.0, 0.0],
        Bounds::new(Vec3::from(zero), Vec3::from(zero)),
        25.0
    ));
    // The box's centre counts: mins + maxs over 2 is added to the origin.
    assert!(hexen2_math::within_radius(
        zero,
        [10.0, 0.0, 0.0],
        Bounds::new(Vec3::from([-20.0, 0.0, 0.0]), Vec3::from([0.0; 3])),
        0.0
    ));
    // The centre is origin + (mins + maxs) * 0.5, subtracted from org: 13 - 12 is org's 1.
    assert!(hexen2_math::within_radius(
        [1.0, 0.0, 0.0],
        [13.0, 0.0, 0.0],
        Bounds::new(Vec3::from([-20.0, 0.0, 0.0]), Vec3::from([-4.0, 0.0, 0.0])),
        0.0
    ));

    let mut f = Fixture::new(22, 2, &[], 0);
    let near = f.spawn();
    let far = f.spawn();
    let unsolid = f.spawn();
    let unknown = f.spawn();
    f.set_field(unknown, "origin", &[f32::NAN, 0.0, 0.0])
        .set_field(unknown, "solid", &[2.0]);
    f.set_field(near, "origin", &[3.0, 4.0, 0.0])
        .set_field(near, "solid", &[2.0])
        .set_field(far, "origin", &[0.0, 0.0, 6.0])
        .set_field(far, "solid", &[2.0])
        .set_field(unsolid, "origin", &[0.0; 3]);
    f.parm_v(0, zero).parm(1, Slot::from_f32(5.0));
    f.run(ServerState::Active).unwrap();
    // id's length test drops the NaN edict; Hexen II's keeps it, at the chain's head.
    let entity = |f: &Fixture, n: usize| {
        let value = f.machine.edicts().edict_num(i32::try_from(n).unwrap());
        Slot::from(value.unwrap()).as_i32()
    };
    assert_eq!(f.ret().as_i32(), entity(&f, unknown));
    assert_eq!(f.field(unknown, "chain", 0).as_i32(), entity(&f, near));
    assert_eq!(f.field(near, "chain", 0).as_i32(), 0);
}

// spec FTEVM-20.1: FTE returns a new string where Hexen II's and QuakeWorld's own engines return
// one of their buffers
#[test]
fn a_returned_text_is_a_string_of_its_own_on_fteqw() {
    let profile = GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap();
    let mut strings = EngineStrings::new(profile);
    let first = strings.set_temp_ring(b"first".to_vec());
    for _ in 0..16 {
        strings.set_temp_ring(b"later".to_vec());
    }
    assert_eq!(strings.text(first).unwrap(), b"first");
    let profile = GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap();
    let mut strings = EngineStrings::new(profile);
    let first = strings.set_returned(StaticBuffer::InfoKeyOther, b"first".to_vec());
    strings.set_returned(StaticBuffer::InfoKeyOther, b"later".to_vec());
    assert_eq!(strings.text(first).unwrap(), b"first");
}

// Not a statement: on FTEQW a number that is answered as Hexen II's own is not a gap of its table.
#[test]
fn no_number_is_answered_by_a_gap_of_hexen_iis_table() {
    let numbers = EngineState::new(
        GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
        "test",
        0,
        1,
    )
    .fte_numbers
    .unwrap();
    for number in 1..=1023 {
        let Answer::Function {
            game: Some(own), ..
        } = numbers.answer(number)
        else {
            continue;
        };
        let bytes = program(own, H2_PROGS_V111_CRC);
        let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
        let engine = EngineState::new(GameProfile::own(Game::Hexen2), "test", 0, 1);
        let ran = Machine::new(&progs, 1).unwrap().execute_program(
            &progs,
            ServerState::Active,
            &mut MockBuiltins::with_engine(engine),
            &mut NoObserver,
            1,
        );
        if let Err(error) = ran {
            assert_ne!(
                error.message(),
                "unimplemented bulitin",
                "{number} is {own}"
            );
        }
    }
}

// spec H2-4.5: ftos and vtos write the next of 16 buffers, buffer 1 first, so a result keeps
// its text through the next fifteen calls
#[test]
fn hexen2_temp_strings_ring() {
    let mut strings = EngineStrings::default();
    let values: Vec<i32> = (0..16)
        .map(|n| strings.set_temp_ring(format!("{n}").into_bytes()))
        .collect();
    let mut distinct = values.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 16);
    assert_eq!(strings.text(values[0]).unwrap(), b"0");
    let again = strings.set_temp_ring(b"sixteen".to_vec());
    assert_eq!(again, values[0]);
    assert_eq!(strings.text(values[0]).unwrap(), b"sixteen");
    assert_eq!(strings.text(values[1]).unwrap(), b"1");
    assert_eq!(
        strings.static_value(StaticBuffer::TempRing(1)),
        Some(values[0])
    );
    let mut f = Fixture::new(26, 1, &[], 0);
    f.parm(0, Slot::from_f32(2.5));
    f.run(ServerState::Active).unwrap();
    let value = f.ret().as_i32();
    assert_eq!(f.engine().strings.text(value).unwrap(), b"  2.5");
    // The next call writes the next buffer, so the first result keeps its text.
    f.parm(0, Slot::from_f32(7.0));
    f.run(ServerState::Active).unwrap();
    let next = f.ret().as_i32();
    assert_ne!(next, value);
    assert_eq!(f.engine().strings.text(value).unwrap(), b"  2.5");
    assert_eq!(f.engine().strings.text(next).unwrap(), b"7");
    let mut f = Fixture::new(27, 1, &[], 0);
    f.parm_v(0, [1.0, 2.0, 3.0]);
    f.run(ServerState::Active).unwrap();
    let value = f.ret().as_i32();
    assert_eq!(
        f.engine().strings.text(value).unwrap(),
        b"'  1.0   2.0   3.0'"
    );
    f.run(ServerState::Active).unwrap();
    assert_ne!(f.ret().as_i32(), value);
}

// spec H2-4.6: a lightstyle outside 0 to 63 is the host error PF_lightstyle: style = n
#[test]
fn hexen2_lightstyle_range() {
    for style in [64.0, -1.0] {
        let mut f = Fixture::new(35, 2, &["m"], 0);
        f.parm(0, Slot::from_f32(style)).parm_s(1, 0);
        assert_eq!(
            f.error(ServerState::Active),
            format!("PF_lightstyle: style = {style}")
        );
    }
    let mut f = Fixture::new(35, 2, &["m"], 0);
    f.parm(0, Slot::from_f32(63.0)).parm_s(1, 0);
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.engine().lightstyles[63].as_deref(), Some("m"));
}

// spec H2-4.7: ChangeYaw returns the turn wanted, before yaw_speed limits it, and 0 when the
// yaw is already ideal_yaw
#[test]
fn hexen2_changeyaw_returns_the_turn() {
    for (yaw, ideal, turned, wanted) in [
        (0.0, 90.0, 10.0, 90.0),
        (0.0, 270.0, -10.0, -90.0),
        (0.0, 0.0, 0.0, 0.0),
    ] {
        let mut f = Fixture::new(49, 0, &[], 0);
        let me = f.spawn();
        f.set_field(me, "angles", &[0.0, yaw, 0.0])
            .set_field(me, "ideal_yaw", &[ideal])
            .set_field(me, "yaw_speed", &[10.0]);
        let value = f
            .machine
            .edicts()
            .edict_num(i32::try_from(me).unwrap())
            .unwrap();
        f.set_global(SysGlobal::SelfEntity, Slot::from(value));
        f.run(ServerState::Active).unwrap();
        assert_eq!(f.ret().as_f32(), wanted, "{yaw} {ideal}");
        assert_eq!(
            f.field(me, "angles", 1).as_f32(),
            math::anglemod(turned),
            "{yaw} {ideal}"
        );
    }
}

// spec H2-4.8: the precache error names its function, the lists hold 512, and the second,
// third and fourth sets do nothing unless registered (or, for the third, oem) is set
#[test]
fn hexen2_precache_sets() {
    let mut f = Fixture::new(19, 1, &["a.wav"], 0);
    f.parm_s(0, 0);
    assert_eq!(
        f.error(ServerState::Active),
        "PF_precache_sound: Precache can only be done in spawn functions"
    );
    let mut f = Fixture::new(20, 1, &["a.mdl"], 0);
    f.parm_s(0, 0);
    assert_eq!(
        f.error(ServerState::Active),
        "PF_precache_model: Precache can only be done in spawn functions"
    );

    for (number, kind) in [
        (75, Precache::Model),
        (76, Precache::Sound),
        (101, Precache::Sound),
        (102, Precache::Model),
        (96, Precache::Sound),
        (97, Precache::Model),
    ] {
        // Unregistered: nothing, not even the error, and the return slot is not written.
        let mut f = Fixture::new(number, 1, &["x"], 0);
        f.parm_s(0, 0);
        f.run(ServerState::Active).unwrap();
        assert_eq!(f.ret().as_i32(), 0, "{number}");
        let setting = if matches!(number, 96 | 97) {
            "oem"
        } else {
            "registered"
        };
        let mut f = Fixture::new(number, 1, &["x"], 0);
        f.parm_s(0, 0);
        assert!(f.engine().cvars.set(setting, "1"));
        f.run(ServerState::Loading).unwrap();
        assert_eq!(
            f.engine().precache_index(kind, "x"),
            Some(1 + usize::from(kind == Precache::Model)),
            "{number}"
        );
    }
    for number in [98, 103] {
        let mut f = Fixture::new(number, 1, &["x"], 0);
        f.parm_s(0, 0);
        f.run(ServerState::Active).unwrap();
        assert_eq!(f.ret().as_i32(), f.strings[0]);
    }

    let mut engine = EngineState::new(GameProfile::own(Game::Hexen2), "test", 0, 1);
    for n in engine.precache_names(Precache::Model).len()..H2_MAX_MODELS {
        engine.precache(Precache::Model, &format!("m{n}")).unwrap();
    }
    assert!(engine.precache(Precache::Model, "m1000").is_err());
    assert!(engine.precache(Precache::Model, "m300").is_ok());
    for n in 1..H2_MAX_SOUNDS {
        engine.precache(Precache::Sound, &format!("s{n}")).unwrap();
    }
    assert!(engine.precache(Precache::Sound, "s1000").is_err());
}

// spec H2-4.9: setmodel of a model not precached is no precache: m, with no newline
#[test]
fn hexen2_setmodel_message() {
    let mut f = Fixture::new(3, 2, &["nothere.mdl"], 0);
    let me = f.spawn();
    let value = f
        .machine
        .edicts()
        .edict_num(i32::try_from(me).unwrap())
        .unwrap();
    f.parm(0, Slot::from(value)).parm_s(1, 0);
    assert_eq!(f.error(ServerState::Active), "no precache: nothere.mdl");
}

// spec H2-4.10: makestatic of a model not precached sends 0, in 18 bytes, and frees e
#[test]
fn hexen2_makestatic() {
    let mut f = Fixture::new(69, 1, &["nothere.mdl"], 0);
    let me = f.spawn();
    let model = f.strings[0];
    f.machine
        .edicts_mut()
        .set_field(
            EdictNumber::new(me),
            Fixture::field_slot("model"),
            Slot::from_i32(model),
        )
        .unwrap();
    let value = f
        .machine
        .edicts()
        .edict_num(i32::try_from(me).unwrap())
        .unwrap();
    f.parm(0, Slot::from(value));
    f.run(ServerState::Loading).unwrap();
    assert_eq!(f.engine().buffers.signon, 18);
    assert!(f.machine.edicts().is_free(EdictNumber::new(me)).unwrap());
}

// spec H2-4.11: ambientsound writes the sound number as a short, 11 bytes
#[test]
fn hexen2_ambientsound() {
    let mut f = Fixture::new(74, 4, &["a.wav", "b.wav"], 0);
    f.engine().sound_precache.push("a.wav".to_owned());
    f.parm_v(0, [0.0; 3])
        .parm_s(1, 0)
        .parm(2, Slot::from_f32(1.0));
    f.run(ServerState::Loading).unwrap();
    assert_eq!(f.engine().buffers.signon, 11);
    let mut f = Fixture::new(74, 4, &["a.wav", "b.wav"], 0);
    f.parm_v(0, [0.0; 3]).parm_s(1, 1);
    f.run(ServerState::Loading).unwrap();
    assert_eq!(f.engine().buffers.signon, 0);
}

// spec H2-4.12: misc/null.wav, in any case, stops the channel in 3 bytes; the range checks
// are host errors; a sound is 13 bytes at most; the buffers hold 16384 bytes
#[test]
fn hexen2_sound() {
    let sound_at = |sample: usize, volume: f32, atten: f32, unreliable: usize| {
        let mut f = Fixture::new(8, 5, &["MISC/Null.wav", "x.wav", "y.wav"], 1);
        f.engine().sound_precache.push("x.wav".to_owned());
        f.engine().buffers.unreliable = unreliable;
        let world = f.machine.edicts().edict_num(1).unwrap();
        f.parm(0, Slot::from(world))
            .parm(1, Slot::from_f32(1.0))
            .parm_s(2, sample)
            .parm(3, Slot::from_f32(volume))
            .parm(4, Slot::from_f32(atten));
        let result = f.run(ServerState::Active).map_err(|e| e.message());
        (result, f.engine().buffers.unreliable)
    };
    let sound =
        |sample: usize, volume: f32, unreliable: usize| sound_at(sample, volume, 2.0, unreliable);
    assert_eq!(sound(0, 9.0, 0), (Ok(()), 3));
    assert_eq!(sound(0, 1.0, 1020), (Ok(()), 1023));
    assert_eq!(sound(0, 1.0, 1021), (Ok(()), 1021));
    assert_eq!(
        sound(1, 2.0, 0).0,
        Err("SV_StartSound: volume = 510".to_owned())
    );
    assert_eq!(sound(1, 1.0, 0), (Ok(()), 12));
    assert_eq!(sound(2, 1.0, 0), (Ok(()), 0));
    for atten in [-0.5, 4.5] {
        assert_eq!(
            sound_at(1, 1.0, atten, 0).0,
            Err(format!("SV_StartSound: attenuation = {atten:.6}")),
        );
    }
    assert!(sound_at(1, 1.0, 0.0, 0).0.is_ok());
    assert!(sound_at(1, 1.0, 4.0, 0).0.is_ok());
    // An entity past num_edicts passes G_EDICT and fails NUM_FOR_EDICT, stopping or starting.
    for sample in [0, 1] {
        let mut f = Fixture::new(8, 5, &["misc/null.wav", "x.wav"], 1);
        f.engine().sound_precache.push("x.wav".to_owned());
        let past = f.machine.edicts().edict_num(500).unwrap();
        f.parm(0, Slot::from(past))
            .parm(1, Slot::from_f32(1.0))
            .parm_s(2, sample)
            .parm(3, Slot::from_f32(1.0))
            .parm(4, Slot::from_f32(1.0));
        assert_eq!(
            f.error(ServerState::Active),
            FatalError::BadPointer.to_string(),
            "{sample}"
        );
    }
    assert_eq!(sound(1, 1.0, 1008), (Ok(()), 1020));
    assert_eq!(sound(1, 1.0, 1009), (Ok(()), 1009));

    // The shared Write builtins fill the same buffers: WriteByte (52) to MSG_ALL past id's
    // 1024 bytes.
    let mut f = Fixture::new(52, 2, &[], 0);
    f.engine().buffers.reliable = H2_NET_MAXMESSAGE - 1;
    f.parm(0, Slot::from_f32(2.0)).parm(1, Slot::from_f32(7.0));
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.engine().buffers.reliable, H2_NET_MAXMESSAGE);
    assert_eq!(
        f.error(ServerState::Active),
        "SZ_GetSpace: overflow without allowoverflow set"
    );

    let mut engine = EngineState::new(GameProfile::own(Game::Hexen2), "test", 0, 1);
    assert!(
        engine
            .append_message(MessageDest::Init, H2_NET_MAXMESSAGE)
            .is_ok()
    );
    assert!(engine.append_message(MessageDest::Init, 1).is_err());
    assert!(
        engine
            .append_message(MessageDest::All, H2_NET_MAXMESSAGE)
            .is_ok()
    );
    assert!(
        engine
            .append_message(MessageDest::One, H2_NET_MAXMESSAGE + 1)
            .is_ok()
    );
}

// spec H2-4.13: changelevel takes the start spot, is marked issued before its strings are
// read, and is changelevel for a new unit or episode, else changelevel2
#[test]
fn hexen2_changelevel() {
    for (flags, command) in [
        (16.0, "changelevel demo2 start\n"),
        (32.0 + 1.0, "changelevel demo2 start\n"),
        (8.0, "changelevel2 demo2 start\n"),
    ] {
        let mut f = Fixture::new(70, 2, &["demo2", "start"], 0);
        f.parm_s(0, 0)
            .parm_s(1, 1)
            .set_global(SysGlobal::Serverflags, Slot::from_f32(flags));
        f.run(ServerState::Active).unwrap();
        assert_eq!(f.engine().command_buffer, command.as_bytes(), "{flags}");
        f.run(ServerState::Active).unwrap();
        assert_eq!(f.engine().command_buffer, command.as_bytes(), "{flags}");
    }
    let mut f = Fixture::new(70, 2, &["demo2"], 0);
    f.parm(0, Slot::from_i32(1_000_000));
    assert_eq!(f.error(ServerState::Active), "invalid string");
    assert!(f.engine().changelevel_issued);
}

// spec H2-4.14: aim reads the shot's origin and the speed as its second and third arguments,
// and walkmove a third, whether to set the trace
#[test]
fn hexen2_aim_and_walkmove_arguments() {
    let mut f = Fixture::new(44, 3, &[], 0);
    let world = f.machine.edicts().edict_num(0).unwrap();
    f.parm(0, Slot::from(world))
        .parm_v(1, [5.0, 5.0, 5.0])
        .parm(2, Slot::from_f32(1000.0));
    let forward = SystemDefs::HEXEN2_V111
        .global_slot(SysGlobal::VForward)
        .unwrap();
    for (i, c) in (0..).zip([0.0, 1.0, 0.0]) {
        f.machine
            .set_global(i32::try_from(forward).unwrap() + i, Slot::from_f32(c))
            .unwrap();
    }
    f.run(ServerState::Active).unwrap();
    let returned = [0, 1, 2].map(|i| f.machine.global(1 + i).unwrap().as_f32());
    assert_eq!(returned, [0.0, 1.0, 0.0]);

    let mut f = Fixture::new(32, 3, &[], 0);
    let me = f.spawn();
    f.set_field(me, "flags", &[1.0]);
    let value = f
        .machine
        .edicts()
        .edict_num(i32::try_from(me).unwrap())
        .unwrap();
    f.set_global(SysGlobal::SelfEntity, Slot::from(value));
    f.parm(0, Slot::from_f32(0.0))
        .parm(1, Slot::from_f32(8.0))
        .parm(2, Slot::from_f32(1.0));
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.ret().as_f32(), 1.0);
    assert_eq!(f.field(me, "origin", 0).as_f32(), 8.0);
}

// spec H2-5.3: SpawnTemp returns a temporary edict, the first after the clients
#[test]
fn hexen2_spawn_temp() {
    let mut f = Fixture::new(93, 0, &[], 2);
    f.run(ServerState::Active).unwrap();
    let first = f.machine.edicts().edict_num(3).unwrap();
    assert_eq!(f.ret().as_i32(), Slot::from(first).as_i32());
    assert_eq!(f.machine.edicts().is_free(EdictNumber::new(3)), Some(false));
    assert_eq!(f.machine.edicts().num_edicts(), 33);
}

// spec H2-4.15: dprintf and dprintv read their string, so a bad one fails; nothing else shows
#[test]
fn hexen2_developer_prints() {
    for number in [60, 64] {
        let mut f = Fixture::new(number, 2, &["%s"], 0);
        f.parm_s(0, 0).parm(1, Slot::from_f32(2.5));
        f.run(ServerState::Active).unwrap();
        f.parm(0, Slot::from_i32(1_000_000));
        assert_eq!(f.error(ServerState::Active), "invalid string", "{number}");
    }
}

// spec H2-4.16: setclass sets a client's playerclass and leaves any other edict alone
#[test]
fn hexen2_setclass() {
    for (number, set) in [(0, false), (1, true), (2, true), (33, false)] {
        let mut f = Fixture::new(66, 2, &[], 2);
        assert_eq!(f.spawn(), 33);
        let value = f.machine.edicts().edict_num(number).unwrap();
        f.parm(0, Slot::from(value)).parm(1, Slot::from_f32(3.0));
        f.run(ServerState::Active).unwrap();
        let class = f.field(usize::try_from(number).unwrap(), "playerclass", 0);
        assert_eq!(class.as_f32(), if set { 3.0 } else { 0.0 }, "{number}");
    }
}

// spec H2-4.17: lightstylestatic sets the one letter a plus the value held from 0 to 25; a
// style outside 0 to 63 ends the server
#[test]
fn hexen2_lightstylestatic() {
    for (value, letter) in [(-3.0, "a"), (12.7, "m"), (25.0, "z"), (30.0, "z")] {
        let mut f = Fixture::new(5, 2, &[], 0);
        f.parm(0, Slot::from_f32(63.0))
            .parm(1, Slot::from_f32(value));
        f.run(ServerState::Active).unwrap();
        assert_eq!(
            f.engine().lightstyles[63].as_deref(),
            Some(letter),
            "{value}"
        );
    }
    for style in [64.0, -1.0] {
        let mut f = Fixture::new(5, 2, &[], 0);
        f.parm(0, Slot::from_f32(style))
            .parm(1, Slot::from_f32(1.0));
        assert_eq!(
            f.error(ServerState::Active),
            format!("PF_lightstylestatic: style = {style}")
        );
    }
}

// spec H2-4.18: lightstylevalue is R_AnimateLight's brightness over 22, the letter picked
// by the clock at 10 a second, or at 10, 20 or 30 after a leading 1, 2 or 3
#[test]
fn hexen2_lightstylevalue() {
    let value =
        |style: &str, time: f64| hexen2_math::lightstyle_value(&[Some(style.to_owned())], 0, time);
    // No letters: 256 / 22, truncated.
    assert_eq!(hexen2_math::lightstyle_value(&[None], 0, 1.0), 11.0);
    assert_eq!(value("", 1.0), 11.0);
    assert_eq!(value("m", 1.0), 12.0);
    assert_eq!(value("az", 0.05), 0.0);
    assert_eq!(value("az", 0.15), 25.0);
    assert_eq!(value("az", 0.25), 0.0);
    // A rate and no letters after it.
    assert_eq!(value("3", 1.0), 11.0);
    // 10 a second: locus 2 picks the first letter after the rate; 20 and 30, the second.
    assert_eq!(value("1ab", 0.25), 0.0);
    assert_eq!(value("2ab", 0.25), 1.0);
    assert_eq!(value("3abc", 0.25), 1.0);
    // A signed char: 0xe1 is -31, (-31 - 97) * 22 / 22.
    let high = String::from_utf8_lossy(&[0xe1]).into_owned();
    assert!(value(&high, 1.0) < 0.0);
    // The client keeps 63 bytes, so the 64th letter is never picked.
    let long = format!("{}z", "a".repeat(63));
    assert_eq!(value(&long, 6.35), 0.0);
    for style in [-1, 64] {
        let styles = vec![Some("z".to_owned()); 65];
        assert_eq!(hexen2_math::lightstyle_value(&styles, style, 1.0), 0.0);
    }
    let mut f = Fixture::new(71, 1, &[], 0);
    f.engine().lightstyles[4] = Some("am".to_owned());
    f.engine().clock = 0.1;
    f.parm(0, Slot::from_f32(4.0));
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.ret().as_f32(), 12.0);
}

// spec H2-4.19: AdvanceFrame starts a frame outside the range, wraps the end to the start,
// and steps any other up, 2 when it lands on the end
#[test]
fn hexen2_advance_frame() {
    assert_eq!(
        FrameCycle::advance(2.0, 3.0, 6.0),
        (3.0, FrameCycle::Stepped)
    );
    assert_eq!(
        FrameCycle::advance(7.0, 3.0, 6.0),
        (3.0, FrameCycle::Stepped)
    );
    assert_eq!(
        FrameCycle::advance(6.0, 3.0, 6.0),
        (3.0, FrameCycle::Wrapped)
    );
    assert_eq!(
        FrameCycle::advance(3.0, 3.0, 6.0),
        (4.0, FrameCycle::Stepped)
    );
    assert_eq!(FrameCycle::advance(5.0, 3.0, 6.0), (6.0, FrameCycle::Ended));
    assert_eq!(
        FrameCycle::advance(4.0, 6.0, 3.0),
        (6.0, FrameCycle::Stepped)
    );
    let (nan, cycle) = FrameCycle::advance(f32::NAN, 3.0, 6.0);
    assert!(nan.is_nan());
    assert_eq!(cycle, FrameCycle::Stepped);
    assert_eq!(
        [FrameCycle::Stepped, FrameCycle::Wrapped, FrameCycle::Ended].map(FrameCycle::value),
        [0.0, 1.0, 2.0]
    );
    assert_eq!(step_self(63, "frame", 5.0, [3.0, 6.0]), (6.0, 2.0));
}

// spec H2-4.20: RewindFrame starts a frame outside the range, wraps the end to the start,
// and steps any other down, 2 when it lands on the end
#[test]
fn hexen2_rewind_frame() {
    assert_eq!(
        FrameCycle::rewind(7.0, 6.0, 3.0),
        (6.0, FrameCycle::Stepped)
    );
    assert_eq!(
        FrameCycle::rewind(2.0, 6.0, 3.0),
        (6.0, FrameCycle::Stepped)
    );
    assert_eq!(
        FrameCycle::rewind(3.0, 6.0, 3.0),
        (6.0, FrameCycle::Wrapped)
    );
    assert_eq!(
        FrameCycle::rewind(6.0, 6.0, 3.0),
        (5.0, FrameCycle::Stepped)
    );
    assert_eq!(FrameCycle::rewind(4.0, 6.0, 3.0), (3.0, FrameCycle::Ended));
    assert_eq!(step_self(65, "frame", 6.0, [6.0, 3.0]), (5.0, 0.0));
}

// spec H2-4.21: advanceweaponframe steps toward the end either way, starts outside the range,
// wraps the end, and returns WF_NORMAL_ADVANCE to WF_LAST_FRAME
#[test]
fn hexen2_advance_weapon_frame() {
    use WeaponCycle::{CycleStarted, CycleWrapped, LastFrame, NormalAdvance};
    assert_eq!(WeaponCycle::advance(9.0, 3.0, 6.0), (3.0, CycleStarted));
    assert_eq!(WeaponCycle::advance(2.0, 3.0, 6.0), (3.0, CycleStarted));
    assert_eq!(WeaponCycle::advance(2.0, 6.0, 3.0), (6.0, CycleStarted));
    assert_eq!(WeaponCycle::advance(7.0, 6.0, 3.0), (6.0, CycleStarted));
    assert_eq!(WeaponCycle::advance(6.0, 3.0, 6.0), (3.0, CycleWrapped));
    assert_eq!(WeaponCycle::advance(3.0, 3.0, 6.0), (4.0, NormalAdvance));
    assert_eq!(WeaponCycle::advance(5.0, 3.0, 6.0), (6.0, LastFrame));
    assert_eq!(WeaponCycle::advance(6.0, 6.0, 3.0), (5.0, NormalAdvance));
    assert_eq!(WeaponCycle::advance(4.0, 6.0, 3.0), (3.0, LastFrame));
    assert_eq!(WeaponCycle::advance(3.0, 6.0, 3.0), (6.0, CycleWrapped));
    // Equal start and end: the range is no range, and the end wraps to itself.
    assert_eq!(WeaponCycle::advance(9.0, 4.0, 4.0), (9.0, NormalAdvance));
    assert_eq!(WeaponCycle::advance(4.0, 4.0, 4.0), (4.0, CycleWrapped));
    assert_eq!(
        [NormalAdvance, CycleStarted, CycleWrapped, LastFrame].map(WeaponCycle::value),
        [0.0, 1.0, 2.0, 3.0]
    );
    assert_eq!(step_self(83, "weaponframe", 9.0, [3.0, 6.0]), (3.0, 1.0));
}

/// Runs frame builtin `number` on a new `self` whose `field` is `frame`, with the range
/// `range`; the field after and the value returned.
fn step_self(number: u32, field: &str, frame: f32, range: [f32; 2]) -> (f32, f32) {
    let mut f = Fixture::new(number, 2, &[], 0);
    let me = f.spawn();
    f.set_field(me, field, &[frame]);
    let value = f
        .machine
        .edicts()
        .edict_num(i32::try_from(me).unwrap())
        .unwrap();
    f.set_global(SysGlobal::SelfEntity, Slot::from(value));
    f.parm(0, Slot::from_f32(range[0]))
        .parm(1, Slot::from_f32(range[1]));
    f.run(ServerState::Active).unwrap();
    (f.field(me, field, 0).as_f32(), f.ret().as_f32())
}

// spec H2-6.1: a strings file with no line ends the server
#[test]
fn hexen2_strings_need_a_line() {
    for bytes in [&b""[..], b"no newline", b"\0a\n"] {
        let error = HostStrings::parse(bytes).unwrap_err();
        assert_eq!(error, StringsError::NoLines);
        assert_eq!(error.to_string(), "Host_LoadStrings: no string lines found");
    }
}

// spec H2-6.2: the first CR or LF is the newline; the other moves the next start on by one;
// the text ends at a zero, and text after the last newline is no line
#[test]
fn hexen2_strings_lines() {
    let lines = |bytes: &[u8]| {
        let strings = HostStrings::parse(bytes).unwrap();
        let lines: Vec<_> = strings
            .lines()
            .map(|line| String::from_utf8(line.to_vec()).unwrap())
            .collect();
        assert_eq!(lines.len(), strings.count());
        lines
    };
    assert_eq!(lines(b"one\ntwo\nthree"), ["one", "two"]);
    assert_eq!(lines(b"one\r\ntwo\r\n"), ["one", "two"]);
    assert_eq!(lines(b"\n\nx\n"), ["", "", "x"]);
    // The stray CR moves the start from c onto itself, a zero, so the line is empty.
    assert_eq!(lines(b"ab\nc\rd\n"), ["ab", ""]);
    assert_eq!(lines(b"ab\n\rcd\n"), ["ab", "cd"]);
    assert_eq!(lines(b"x\ra\nb\n"), ["x"]);
    assert_eq!(lines(b"a\nb\0c\n"), ["a"]);
    assert_eq!(HostStrings::default().count(), 0);
    assert_eq!(HostStrings::default().lines().count(), 0);
}

// spec H2-6.3: GetString takes 1 to the count and returns the line as the same engine string
// each time; plaque_draw takes 0 to the count, checked before its destination
#[test]
fn hexen2_strings_builtins() {
    let strings = HostStrings::parse(b"one\ntwo\n").unwrap();
    let mut f = Fixture::new(92, 1, &[], 0);
    f.engine().host_strings = strings.clone();
    f.parm(0, Slot::from_f32(2.9));
    f.run(ServerState::Active).unwrap();
    let value = f.ret().as_i32();
    assert_eq!(f.engine().strings.text(value).unwrap(), b"two");
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.ret().as_i32(), value);
    for index in [0.0, 3.0, -1.0] {
        f.parm(0, Slot::from_f32(index));
        assert_eq!(
            f.error(ServerState::Active),
            format!("PF_GetString: unexpected index {index} (host_string_count: 2)")
        );
    }

    let plaque = |to: f32, index: f32| {
        let mut f = Fixture::new(79, 2, &[], 0);
        f.engine().host_strings = strings.clone();
        f.parm(0, Slot::from_f32(to)).parm(1, Slot::from_f32(index));
        let result = f.run(ServerState::Active).map_err(|e| e.message());
        (result, f.engine().buffers.reliable)
    };
    assert_eq!(plaque(2.0, 0.0), (Ok(()), 3));
    assert_eq!(plaque(2.0, 2.0), (Ok(()), 3));
    for index in [-1.0, 3.0] {
        assert_eq!(
            plaque(9.0, index).0,
            Err(format!(
                "PF_plaque_draw: unexpected index {index} (host_string_count: 2)"
            ))
        );
    }
    assert!(plaque(9.0, 1.0).0.is_err());
}

// spec H2-4.22: makevectors negates each sum of v_right, so a zero sum is -0 where id's is +0
#[test]
fn hexen2_makevectors() {
    let axes = Axes::of_angles([0.0; 3]);
    assert_eq!(axes.right, [0.0, -1.0, 0.0]);
    assert!(axes.right[0].is_sign_negative());
    let (_, id_right, _) = math::makevectors([0.0; 3]);
    assert!(id_right[0].is_sign_positive());
    // Away from zero the two agree.
    let ang = [30.0, 45.0, 10.0];
    let (forward, right, up) = math::makevectors(ang);
    let axes = Axes::of_angles(ang);
    assert_eq!((axes.forward, axes.right, axes.up), (forward, right, up));

    let mut f = Fixture::new(1, 1, &[], 0);
    f.parm_v(0, [0.0; 3]);
    f.run(ServerState::Active).unwrap();
    let global = |f: &Fixture, g: SysGlobal| {
        let slot = i32::try_from(SystemDefs::HEXEN2_V111.global_slot(g).unwrap()).unwrap();
        [0, 1, 2].map(|i| f.machine.global(slot + i).unwrap().as_f32())
    };
    let right = global(&f, SysGlobal::VRight);
    assert_eq!(right, [0.0, -1.0, 0.0]);
    assert!(right[0].is_sign_negative());
    assert_eq!(global(&f, SysGlobal::VForward), [1.0, 0.0, -0.0]);
    assert_eq!(global(&f, SysGlobal::VUp), [0.0, 0.0, 1.0]);
}

// spec H2-4.23: matchAngleToSlope shares the slope's pitch less 90 between the actor's pitch
// and roll by how its facing meets the slope's yaw, and leaves vectoangles and the globals
#[test]
fn hexen2_match_angle_to_slope() {
    // A slope facing the actor: all the pitch, none of the roll.
    let facing = hexen2_math::SlopeMatch::of([0.0, 0.0, 1.0], [0.0; 3]);
    assert_eq!(facing.angles, math::vectoangles([0.0, 0.0, 1.0]));
    assert_eq!(facing.pitch, 0.0);
    let tilted = [1.0, 0.0, 1.0];
    let slope = math::vectoangles(tilted);
    let ahead = hexen2_math::SlopeMatch::of(tilted, [0.0; 3]);
    assert_eq!(ahead.pitch, slope[0] - 90.0);
    // old_right is (+0, -1, -0) and v_forward (1, 0, -0): the side's dot is +0, not below 0,
    // so mod is -1 and the roll (1-1) * -45 * -1 is +0.
    assert_eq!(ahead.roll.to_bits(), 0.0_f32.to_bits());
    // Facing 90 degrees away, the roll takes it, its sign from which side the slope is on.
    let left = hexen2_math::SlopeMatch::of(tilted, [0.0, 90.0, 0.0]);
    let right = hexen2_math::SlopeMatch::of(tilted, [0.0, -90.0, 0.0]);
    // cos(90) in floats is -4.4e-8, not 0, so a sliver of the pitch stays.
    assert!(left.pitch.abs() < 1e-5);
    assert!((left.roll.abs() - (90.0 - slope[0])).abs() < 1e-4);
    assert_eq!(left.roll, -right.roll);
    // Facing yaw 90, old_right is +x, the slope's forward: mod -1, pitch 45 - 90, roll +45.
    assert!(left.roll > 0.0);
    // A pitched, rolled actor at yaw 45 on a slope rising along +y: each dot reads all three
    // components, the actor's forward having a z.
    let actor = [30.0, 45.0, 20.0];
    let rising = [0.0, 1.0, 1.0];
    let got = hexen2_math::SlopeMatch::of(rising, actor);
    let old = Axes::of_angles(actor);
    let [rising_pitch, rising_yaw, _] = math::vectoangles(rising);
    let new = Axes::of_angles([0.0, rising_yaw, 0.0]);
    let [f0, f1, f2] = new.forward;
    let facing = f0 * old.forward[0] + f1 * old.forward[1] + f2 * old.forward[2];
    let across = f0 * old.right[0] + f1 * old.right[1] + f2 * old.right[2];
    let side = if across < 0.0 { 1.0 } else { -1.0 };
    let pitch = rising_pitch - 90.0;
    assert!(facing > 0.5 && facing < 0.9, "{facing}");
    assert_eq!(got.pitch, facing * pitch);
    assert_eq!(got.roll, (1.0 - facing.abs()) * pitch * side);
    // The globals come from 'pitch 0, the slope's yaw, roll 0'.
    let axes = Axes::of_angles([0.0, slope[1], 0.0]);
    assert_eq!((ahead.v_right, ahead.v_up), (axes.right, axes.up));

    let mut f = Fixture::new(99, 2, &[], 0);
    let actor = f.spawn();
    f.set_field(actor, "angles", &[5.0, 90.0, 7.0]);
    let value = f
        .machine
        .edicts()
        .edict_num(i32::try_from(actor).unwrap())
        .unwrap();
    f.parm_v(0, tilted).parm(1, Slot::from(value));
    f.run(ServerState::Active).unwrap();
    let expected = hexen2_math::SlopeMatch::of(tilted, [5.0, 90.0, 7.0]);
    let angles = [0, 1, 2].map(|i| f.field(actor, "angles", i).as_f32());
    assert_eq!(angles, [expected.pitch, 90.0, expected.roll]);
    let returned = [0, 1, 2].map(|i| f.machine.global(1 + i).unwrap().as_f32());
    assert_eq!(returned, expected.angles);
}

// spec H2-4.24: updateInfoPlaque flips objective bits 0 to 63 across the two masks, unless
// forced on and set or forced off and clear; 64 and above fail
#[test]
fn hexen2_update_info_plaque() {
    let mut objectives = Objectives::default();
    objectives.update(3, 0).unwrap();
    objectives.update(33, 0).unwrap();
    assert_eq!(objectives.masks(), [1 << 3, 1 << 1]);
    objectives.update(3, 1).unwrap();
    assert_eq!(objectives.masks()[0], 1 << 3);
    objectives.update(3, 0).unwrap();
    assert_eq!(objectives.masks()[0], 0);
    objectives.update(3, 2).unwrap();
    assert_eq!(objectives.masks()[0], 0);
    objectives.update(3, 1).unwrap();
    assert_eq!(objectives.masks()[0], 1 << 3);
    objectives.update(3, 2).unwrap();
    assert_eq!(objectives.masks()[0], 0);
    objectives.update(31, 0).unwrap();
    objectives.update(63, 0).unwrap();
    assert_eq!(objectives.masks(), [1 << 31, (1 << 31) | (1 << 1)]);
    objectives.set_masks([0, 0x8000_0000]);
    assert_eq!(objectives.masks(), [0, 0x8000_0000]);

    let mut f = Fixture::new(100, 2, &[], 0);
    f.parm(0, Slot::from_f32(40.0)).parm(1, Slot::from_f32(0.0));
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.engine().objectives.masks(), [0, 1 << 8]);
    for (index, shown) in [(64.0, 64), (-1.0, u32::MAX)] {
        f.parm(0, Slot::from_f32(index));
        assert_eq!(
            f.error(ServerState::Active),
            format!("PF_updateInfoPlaque: bad objective index {shown}")
        );
    }
}

// spec H2-4.25: the particle builtins write 35, 14 and 12 bytes when the datagram has room;
// rain_go and particleexplosion always write; doWhiteFlash goes to the reliable datagram
#[test]
fn hexen2_effects() {
    let effect = |number: u32, unreliable: usize| {
        let mut f = Fixture::new(number, 6, &[], 0);
        f.engine().buffers.unreliable = unreliable;
        f.run(ServerState::Active).unwrap();
        let buffers = f.engine().buffers;
        (buffers.unreliable - unreliable, buffers.reliable)
    };
    for (number, bytes, slack) in [(42, 35, 36), (85, 14, 15), (86, 12, 13)] {
        assert_eq!(effect(number, 0), (bytes, 0), "{number}");
        assert_eq!(effect(number, 1024 - slack), (bytes, 0), "{number}");
        assert_eq!(effect(number, 1025 - slack), (0, 0), "{number}");
    }
    for (number, bytes) in [(80, 19), (81, 13)] {
        assert_eq!(effect(number, 0), (bytes, 0), "{number}");
        assert_eq!(effect(number, 2000), (bytes, 0), "{number}");
    }
    assert_eq!(effect(104, 0), (0, 5));
}

// spec H2-4.26: UpdateSoundPos and StopSound end the server for a channel outside 0 to 7,
// then write 9 and 3 bytes when the datagram has room, NUM_FOR_EDICT first
#[test]
fn hexen2_sound_channels() {
    let run = |number: u32, entity: i32, channel: f32, unreliable: usize| {
        let mut f = Fixture::new(number, 2, &[], 1);
        f.engine().buffers.unreliable = unreliable;
        let value = f.machine.edicts().edict_num(entity).unwrap();
        f.parm(0, Slot::from(value))
            .parm(1, Slot::from_f32(channel));
        let result = f.run(ServerState::Active).map_err(|e| e.message());
        (result, f.engine().buffers.unreliable - unreliable)
    };
    for (number, name, bytes) in [(105, "PF_UpdateSoundPos", 9), (106, "PF_StopSound", 3)] {
        assert_eq!(run(number, 1, 7.0, 0), (Ok(()), bytes));
        assert_eq!(run(number, 1, 0.0, 1020), (Ok(()), bytes));
        assert_eq!(run(number, 1, 0.0, 1021), (Ok(()), 0));
        for channel in [8.0, -1.0] {
            assert_eq!(
                run(number, 1, channel, 0).0,
                Err(format!("{name}: channel = {channel}"))
            );
        }
        assert_eq!(
            run(number, 500, 1.0, 0).0,
            Err(FatalError::BadPointer.to_string())
        );
        assert_eq!(run(number, 500, 1.0, 1021), (Ok(()), 0));
    }
}

// spec H2-4.27: the puzzle builtins name models/puzzle/<name>.mdl; setpuzzlemodel adds a
// missing one at any state, precache_puzzle_model only while loading
#[test]
fn hexen2_puzzle_models() {
    let mut f = Fixture::new(90, 1, &["key", " bad"], 0);
    f.parm_s(0, 0);
    f.run(ServerState::Loading).unwrap();
    assert_eq!(f.ret().as_i32(), f.strings[0]);
    let names = f.engine().precache_names(Precache::Model).to_vec();
    assert_eq!(names.last().unwrap(), "models/puzzle/key.mdl");
    f.run(ServerState::Loading).unwrap();
    assert_eq!(
        f.engine().precache_names(Precache::Model).len(),
        names.len()
    );
    assert_eq!(
        f.error(ServerState::Active),
        "PF_precache_puzzle_model: Precache can only be done in spawn functions"
    );
    f.parm_s(0, 1);
    assert_eq!(f.error(ServerState::Loading), "Bad string");
    // A name already listed is found before the list is counted.
    f.engine()
        .model_precache
        .resize(H2_MAX_MODELS, "m".to_owned());
    f.parm_s(0, 0);
    f.run(ServerState::Loading).unwrap();
    let mut full = Fixture::new(90, 1, &["key"], 0);
    full.engine()
        .model_precache
        .resize(H2_MAX_MODELS, "m".to_owned());
    full.parm_s(0, 0);
    assert_eq!(
        full.error(ServerState::Loading),
        "PF_precache_puzzle_model: overflow"
    );

    let mut f = Fixture::new(87, 2, &["gem"], 0);
    let piece = f.spawn();
    let value = f
        .machine
        .edicts()
        .edict_num(i32::try_from(piece).unwrap())
        .unwrap();
    f.parm(0, Slot::from(value)).parm_s(1, 0);
    f.run(ServerState::Active).unwrap();
    let index = f.engine().precache_names(Precache::Model).len() - 1;
    assert_eq!(
        f.engine().precache_names(Precache::Model)[index],
        "models/puzzle/gem.mdl"
    );
    let model = f.field(piece, "model", 0).as_i32();
    assert_eq!(
        f.engine().strings.text(model).unwrap(),
        b"models/puzzle/gem.mdl"
    );
    assert_eq!(
        f.field(piece, "modelindex", 0).as_f32(),
        f32::from(u16::try_from(index).unwrap())
    );
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.engine().precache_names(Precache::Model).len(), index + 1);
    let mut g = Fixture::new(87, 2, &["other"], 0);
    g.engine()
        .model_precache
        .resize(H2_MAX_MODELS, "m".to_owned());
    g.parm(0, Slot::from(value)).parm_s(1, 0);
    assert_eq!(g.error(ServerState::Active), "PF_setpuzzlemodel: overflow");
}

// spec BUILTIN-4.4: Hexen II's builtins that need the map, tracearea and movestep, are
// unimplemented in `BaseBuiltins`
#[test]
fn hexen2_mocked_builtins_are_not_in_the_base() {
    for number in [33, 82] {
        let bytes = program(number, H2_PROGS_V111_CRC);
        let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
        let error = Machine::new(&progs, 1)
            .unwrap()
            .execute_program(
                &progs,
                ServerState::Active,
                &mut BaseBuiltins::with_engine(EngineState::new(
                    GameProfile::own(Game::Hexen2),
                    "test",
                    0,
                    1,
                )),
                &mut NoObserver,
                1,
            )
            .unwrap_err();
        assert_eq!(error.message(), "unimplemented bulitin", "{number}");
    }
}

// spec H2-4.28: tracearea reads its six arguments, forent by G_EDICT, and sets the nine trace
// globals as the mocked traceline does
#[test]
fn hexen2_tracearea() {
    let mut f = Fixture::new(33, 6, &[], 0);
    let world = f.machine.edicts().edict_num(0).unwrap();
    f.parm_v(1, [4.0, 5.0, 6.0]).parm(5, Slot::from(world));
    f.run(ServerState::Active).unwrap();
    let global = |f: &Fixture, g: SysGlobal| {
        let slot = i32::try_from(SystemDefs::HEXEN2_V111.global_slot(g).unwrap()).unwrap();
        f.machine.global(slot).unwrap()
    };
    let endpos = SystemDefs::HEXEN2_V111
        .global_slot(SysGlobal::TraceEndpos)
        .unwrap();
    let end = [0, 1, 2].map(|i| {
        f.machine
            .global(i32::try_from(endpos).unwrap() + i)
            .unwrap()
            .as_f32()
    });
    assert_eq!(end, [4.0, 5.0, 6.0]);
    assert_eq!(global(&f, SysGlobal::TraceFraction).as_f32(), 1.0);
    assert_eq!(global(&f, SysGlobal::TraceInopen).as_f32(), 1.0);
    f.parm(5, Slot::from_i32(3));
    assert_eq!(f.error(ServerState::Active), "invalid entity");
}

// spec H2-4.29: movestep moves self by the whole vector without linking and returns an int,
// 1 when self may move and 0, unmoved, when it may not
#[test]
fn hexen2_movestep() {
    for (flags, moved) in [(512.0, true), (1.0, true), (0.0, false)] {
        let mut f = Fixture::new(82, 4, &[], 0);
        let me = f.spawn();
        f.set_field(me, "flags", &[flags])
            .set_field(me, "origin", &[1.0, 2.0, 3.0]);
        let value = f
            .machine
            .edicts()
            .edict_num(i32::try_from(me).unwrap())
            .unwrap();
        f.set_global(SysGlobal::SelfEntity, Slot::from(value));
        f.parm(0, Slot::from_f32(10.0))
            .parm(1, Slot::from_f32(-4.0))
            .parm(2, Slot::from_f32(0.5));
        f.run(ServerState::Active).unwrap();
        let origin = [0, 1, 2].map(|i| f.field(me, "origin", i).as_f32());
        if moved {
            assert_eq!(origin, [11.0, -2.0, 3.5], "{flags}");
            assert_eq!(f.ret().as_i32(), 1, "{flags}");
        } else {
            assert_eq!(origin, [1.0, 2.0, 3.0]);
            assert_eq!(f.ret().as_i32(), 0);
        }
        assert_eq!(f.field(me, "absmin", 0).as_f32(), 0.0, "not linked");
    }
}

/// `starteffect`'s arguments after the type, all zeros.
const ARGUMENTS: EffectArguments = [[0.0; 3]; EFFECT_ARGUMENTS];

// spec H2-7.1: the effect slots start free, 256 of them
#[test]
fn hexen2_effect_slots() {
    let mut effects = Effects::default();
    for n in 0..H2_MAX_EFFECTS {
        let (slot, _) = effects.start(18, &ARGUMENTS, 0.0, 0.0).unwrap();
        assert_eq!(slot.index(), n);
        assert_eq!(effects.kind(slot), Some(18));
    }
    assert_eq!(
        effects
            .start(18, &ARGUMENTS, 0.0, 0.0)
            .unwrap_err()
            .to_string(),
        "MAX_EFFECTS reached"
    );
}

// spec H2-7.2: starteffect takes the first slot free or expired, the type a byte of the
// float, the expiry by kind; a bad type keeps its slot
#[test]
fn hexen2_starteffect_slots() {
    let mut effects = Effects::default();
    // Lasting kinds hold their slot; brief ones free it a second on.
    for kind in [1, 2, 3, 18, 43, 44] {
        _ = effects.start(kind, &ARGUMENTS, 5.0, 0.0).unwrap();
    }
    let (smoke, _) = effects.start(4, &ARGUMENTS, 5.0, 0.0).unwrap();
    assert_eq!(smoke.index(), 6);
    assert_eq!(
        effects.start(15, &ARGUMENTS, 5.5, 0.0).unwrap().0.index(),
        7
    );
    assert_eq!(
        effects.start(15, &ARGUMENTS, 6.0, 0.0).unwrap().0.index(),
        6
    );
    for (kind, life) in [(40, 10.0), (55, 3.0), (39, 1.0), (38, 1.0), (62, 1.0)] {
        let mut one = Effects::default();
        _ = one.start(kind, &ARGUMENTS, 5.0, 0.0).unwrap();
        assert_eq!(
            one.start(18, &ARGUMENTS, 5.0 + life - 0.25, 0.0)
                .unwrap()
                .0
                .index(),
            1
        );
        assert_eq!(
            one.start(18, &ARGUMENTS, 5.0 + life, 0.0)
                .unwrap()
                .0
                .index(),
            0,
            "{kind}"
        );
    }
    let mut bad = Effects::default();
    for kind in [0, 63, 255] {
        let error = bad.start(kind, &ARGUMENTS, 0.0, 0.0).unwrap_err();
        assert_eq!(error.to_string(), "SV_ParseEffect: bad type");
    }
    // A bad type 0 leaves slot 0 free, so 63 takes it and 255 slot 1, and both keep them.
    assert_eq!(bad.start(18, &ARGUMENTS, 0.0, 0.0).unwrap().0.index(), 2);

    let mut f = Fixture::new(88, 1, &[], 0);
    f.parm(0, Slot::from_f32(256.0 + 15.0));
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.ret().as_f32(), 0.0);
    assert_eq!(
        f.engine()
            .effects
            .start(18, &ARGUMENTS, 0.0, 0.0)
            .unwrap()
            .0
            .index(),
        1
    );
    f.parm(0, Slot::from_f32(99.0));
    assert_eq!(f.error(ServerState::Active), "SV_ParseEffect: bad type");
    assert_eq!(f.ret().as_f32(), 2.0);
}

// spec H2-7.3: the start message's bytes by kind go to the reliable datagram, or, with
// sv_ce_scale above 0, to the clients near enough for all but five kinds
#[test]
fn hexen2_starteffect_messages() {
    for (kind, bytes) in [
        (1, 35),
        (43, 23),
        (2, 21),
        (3, 13),
        (4, 29),
        (46, 29),
        (15, 9),
        (10, 9),
        (18, 9),
        (38, 9),
        (44, 15),
        (39, 25),
        (40, 45),
        (55, 17),
    ] {
        let mut effects = Effects::default();
        let (_, send) = effects.start(kind, &ARGUMENTS, 0.0, 0.0).unwrap();
        assert_eq!(send, EffectSend::Reliable { bytes }, "{kind}");
        let tested = !matches!(kind, 1 | 43 | 2 | 18 | 44);
        let (_, scaled) = effects.start(kind, &ARGUMENTS, 0.0, 1.0).unwrap();
        let expected = if tested {
            EffectSend::Clients
        } else {
            EffectSend::Reliable { bytes }
        };
        assert_eq!(scaled, expected, "{kind}");
    }
    let mut f = Fixture::new(88, 1, &[], 0);
    f.parm(0, Slot::from_f32(55.0));
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.engine().buffers.reliable, 17);
    f.engine().cvars.set("sv_ce_scale", "1");
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.engine().buffers.reliable, 17);
}

// spec H2-7.2: each kind keeps the arguments SV_ParseEffect copies, its ints and bytes
// truncated, the mission pack's smoke with framelength 0.05 and its frame, a bone missile's
// angular velocity its velocity; a bad type keeps none
// spec H2-7.3: the kinds sent to each client are tested at their own distance
#[test]
fn hexen2_starteffect_keeps_its_arguments() {
    let mut arguments = ARGUMENTS;
    for (n, argument) in arguments.iter_mut().enumerate() {
        let n = f32::from(u8::try_from(n).unwrap());
        *argument = [n + 0.75, n + 10.0, n + 20.0];
    }
    fn held(kind: u8, arguments: &EffectArguments) -> (bool, Effect) {
        let mut effects = Effects::default();
        let started = effects.start(kind, arguments, 0.0, 0.0);
        let slot = effects.returned(0.0).unwrap();
        (started.is_ok(), effects.effect(slot).unwrap())
    }
    let [_, p1, p2, p3, p4, _, _, _] = arguments;
    assert_eq!(
        held(1, &arguments).1.params(),
        Some(EffectParams::Rain {
            min_org: p1,
            max_org: p2,
            e_size: p3,
            dir: p4,
            color: 5,
            count: 6,
            wait: 7.75,
        })
    );
    assert_eq!(
        held(43, &arguments).1.params(),
        Some(EffectParams::Snow {
            min_org: p1,
            max_org: p2,
            flags: 3,
            dir: p4,
            count: 5,
        })
    );
    assert_eq!(
        held(2, &arguments).1.params(),
        Some(EffectParams::Fountain {
            pos: p1,
            angle: p2,
            movedir: p3,
            color: 4,
            count: 5,
        })
    );
    assert_eq!(
        held(3, &arguments).1.params(),
        Some(EffectParams::Quake {
            origin: p1,
            radius: 2.75,
        })
    );
    assert_eq!(
        held(4, &arguments).1.params(),
        Some(EffectParams::Smoke {
            origin: p1,
            velocity: p2,
            framelength: 3.75,
            frame: 0.0,
        })
    );
    assert_eq!(
        held(42, &arguments).1.params(),
        Some(EffectParams::Smoke {
            origin: p1,
            velocity: p2,
            framelength: 0.05,
            frame: 3.75,
        })
    );
    for kind in [10, 18, 38] {
        assert_eq!(
            held(kind, &arguments).1.params(),
            Some(EffectParams::Burst { origin: p1 })
        );
    }
    assert_eq!(
        held(44, &arguments).1.params(),
        Some(EffectParams::GravityWell {
            origin: p1,
            color: 2,
            lifetime: 3.75,
        })
    );
    assert_eq!(
        held(39, &arguments).1.params(),
        Some(EffectParams::TeleporterBody {
            origin: p1,
            velocity: p2,
            skin: 3.75,
        })
    );
    assert_eq!(
        held(41, &arguments).1.params(),
        Some(EffectParams::Missile {
            origin: p1,
            velocity: p2,
            angle: p3,
            avelocity: p2,
        })
    );
    arguments[2][0] = 258.0;
    assert_eq!(
        held(55, &arguments).1.params(),
        Some(EffectParams::Chunk {
            origin: p1,
            kind: 2,
            src_vel: p3,
            count: 4,
        })
    );
    let (started, bad) = held(99, &arguments);
    assert!(!started);
    assert_eq!((bad.kind(), bad.params()), (99, None));
    for (kind, distance) in [
        (3, Some(700.0)),
        (4, Some(250.0)),
        (15, Some(250.0)),
        (38, Some(350.0)),
        (39, Some(350.0)),
        (40, Some(600.0)),
        (55, Some(600.0)),
        (1, None),
        (43, None),
        (2, None),
        (18, None),
        (44, None),
        (99, None),
    ] {
        let test = held(kind, &arguments).1.test();
        assert_eq!(test.map(|(_, d)| d), distance, "{kind}");
        if let Some((origin, _)) = test {
            assert_eq!(origin, p1, "{kind}");
        }
    }
    let mut effects = Effects::default();
    assert_eq!(effects.returned(256.0), None);
    assert_eq!(effects.returned(-1.0), None);
    for kind in [18, 44, 4] {
        _ = effects.start(kind, &arguments, 0.0, 0.0);
    }
    _ = effects.end(1);
    let held: Vec<_> = effects
        .held()
        .map(|(slot, effect)| (slot.index(), effect.kind()))
        .collect();
    assert_eq!(held, [(0, 18), (2, 4)]);
}

// spec H2-7.4: endeffect frees a taken slot and sends 2 bytes; a free slot, or one outside
// the array, is left alone
#[test]
fn hexen2_endeffect() {
    let mut f = Fixture::new(89, 2, &[], 0);
    let (slot, _) = f.engine().effects.start(18, &ARGUMENTS, 0.0, 0.0).unwrap();
    f.parm(0, Slot::from_f32(7.0)).parm(1, Slot::from_f32(0.5));
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.engine().effects.kind(slot), Some(0));
    assert_eq!(f.engine().buffers.reliable, 2);
    f.run(ServerState::Active).unwrap();
    assert_eq!(f.engine().buffers.reliable, 2);
    for outside in [-1.0, 256.0] {
        f.parm(1, Slot::from_f32(outside));
        f.run(ServerState::Active).unwrap();
        assert_eq!(f.engine().buffers.reliable, 2);
    }
}

// spec H2-4.11, H2-4.12, H2-4.16: a builtin that does nothing for what it was given says so on the
// console, as `Con_Printf` does
#[test]
fn a_builtin_says_what_is_wrong_on_the_console() {
    // Each builtin, the parameter that has the name, how many it has, and its message.
    let cases = [
        (8, 2, 5, "SV_StartSound: x.wav not precached\n"),
        (74, 1, 4, "no precache: x.wav\n"),
        (66, 1, 2, "tried to change class of a non-client\n"),
        (
            87,
            1,
            2,
            "NO PRECACHE FOR PUZZLE PIECE: models/puzzle/x.wav.mdl\n",
        ),
    ];
    for (number, parm, argc, message) in cases {
        let mut f = Fixture::new(number, argc, &["x.wav"], 1);
        f.parm_s(parm, 0);
        f.run(ServerState::Loading).unwrap();
        let printed = String::from_utf8_lossy(&f.engine().console).into_owned();
        assert_eq!(printed, message, "builtin {number}");
    }
}

// spec H2-4.3: `remove` says which edict it would not remove to a developer alone
#[test]
fn remove_tells_a_developer_what_it_refused() {
    for (number, refused) in [(0, "the world"), (1, "a client")] {
        let mut f = Fixture::new(15, 1, &[], 1);
        let value = f.machine.edicts().edict_num(number).unwrap();
        f.parm(0, Slot::from(value));
        f.run(ServerState::Active).unwrap();
        assert_eq!(f.engine().console, b"");
        f.engine().cvars.create("developer", "1");
        f.engine().cvars.set("developer", "1");
        f.run(ServerState::Active).unwrap();
        let printed = String::from_utf8_lossy(&f.engine().console).into_owned();
        assert_eq!(
            printed,
            format!("Tried to remove {refused} at caller in file.hc!\n")
        );
    }
}
