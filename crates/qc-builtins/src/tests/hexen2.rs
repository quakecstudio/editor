// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's builtins (H2-4), each called through its number from a Hexen II 1.11 program.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or overflow is a failed test"
)]

use core::f64::consts::PI;

use qc_edict::system::{SysGlobal, SystemDefs};
use qc_progs::opcode::Opcode;
use qc_progs::{Function, H2_PROGS_V111_CRC, Progs, ProgsFile, Statement, write};
use qc_types::{PROGS_OFS_PARM0, PROGS_OFS_RETURN, PROGS_PARM_SLOTS, Slot};
use qc_vm::{H2_RAND_MAX, Machine, NoObserver, ServerState};

use crate::hexen2_math::{self, Axes};
use crate::mock::MockEngine;
use crate::{MockBuiltins, math};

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
        let mut builtins = MockBuiltins::with_engine(MockEngine::new("test", 0, self.seed));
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
