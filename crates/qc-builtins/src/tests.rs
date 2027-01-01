// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! Unit tests for the vanilla builtins and the table.
//!
//! The math and string vectors are the test tables of `docs/spec/builtins.md`; each test cites
//! the statement it pins. Floats are compared bit for bit, as the spec gives the exact f32.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed lookup is a test failure"
)]

mod hexen2;

use crate::math;
use crate::table::{self, BUILTIN_MAX_NUMBER, Class};
use qc_progs::{Engine, Game, GameProfile};
use qc_vm::convert::float_to_int;
use qs_units::Vec3;

/// Quake on vkQuake.
fn vkquake() -> GameProfile {
    GameProfile::new(Game::Quake, Engine::VkQuake).unwrap()
}

/// Quake on FTEQW.
fn fteqw() -> GameProfile {
    GameProfile::new(Game::Quake, Engine::Fteqw).unwrap()
}

/// Compares two f32 by bits, so NaNs and signed zeros are distinguished (DIFF-9.4).
fn same_bits(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits()
}

fn vec_same(a: [f32; 3], b: [f32; 3]) -> bool {
    same_bits(a[0], b[0]) && same_bits(a[1], b[1]) && same_bits(a[2], b[2])
}

// spec BUILTIN-5.1: the table has builtins 1 to 78, with the PF_Fixme gaps absent.
#[test]
fn table_has_the_vanilla_numbers() {
    // The present numbers: 1 to 78 minus the gaps (BUILTIN-1.2).
    let gaps = [5u32, 33, 39, 42, 50, 60, 61, 62, 63, 64, 65, 66, 71];
    for number in 1..=BUILTIN_MAX_NUMBER {
        let present = table::BuiltinNumber::new(number).builtin().is_some();
        if gaps.contains(&number) {
            assert!(!present, "number {number} should be a PF_Fixme gap");
            assert!(table::is_fixme(number), "{number} should be is_fixme");
        } else {
            assert!(present, "number {number} should be a builtin");
            assert!(!table::is_fixme(number), "{number} should not be is_fixme");
        }
    }
}

// spec BUILTIN-5.2: three numbers share a C function under two names.
#[test]
fn precache_variants_share_a_c_function() {
    assert_eq!(
        table::BuiltinNumber::new(75).builtin().unwrap().c_function,
        "PF_precache_model"
    );
    assert_eq!(
        table::BuiltinNumber::new(76).builtin().unwrap().c_function,
        "PF_precache_sound"
    );
    assert_eq!(
        table::BuiltinNumber::new(77).builtin().unwrap().c_function,
        "PF_precache_file"
    );
    assert_eq!(
        table::BuiltinNumber::new(75).builtin().unwrap().name,
        "precache_model2"
    );
}

// spec BUILTIN-4.4: the class world builtins are the ones that need the map.
#[test]
fn world_builtins_have_the_world_class() {
    for number in [16u32, 17, 32, 34, 40, 41, 44, 67] {
        assert_eq!(
            table::BuiltinNumber::new(number).builtin().unwrap().class,
            Class::World
        );
    }
}

// spec BUILTIN-7.1: ftos of a whole value is "%d"; a fraction is "%5.1f".
#[test]
fn ftos_whole_and_fraction() {
    assert_eq!(math::ftos(0.0), "0");
    assert_eq!(math::ftos(-0.0), "0");
    assert_eq!(math::ftos(1.0), "1");
    assert_eq!(math::ftos(-5.0), "-5");
    assert_eq!(math::ftos(0.5), "  0.5");
    assert_eq!(math::ftos(1.25), "  1.2");
    assert_eq!(math::ftos(1.35), "  1.4");
    assert_eq!(math::ftos(0.05), "  0.1");
    assert_eq!(math::ftos(-0.04), " -0.0");
}

// spec BUILTIN-7.6: ftos of a NaN or infinity is fixed.
#[test]
fn ftos_nan_and_infinity() {
    assert_eq!(math::ftos(f32::NAN), "  nan");
    assert_eq!(math::ftos(f32::INFINITY), "  inf");
    assert_eq!(math::ftos(f32::NEG_INFINITY), " -inf");
}

// spec BUILTIN-7.2: vtos is '%5.1f %5.1f %5.1f' with the single quotes.
#[test]
fn vtos_formats_each_component() {
    assert_eq!(math::vtos([0.0, 0.0, 0.0]), "'  0.0   0.0   0.0'");
    assert_eq!(math::vtos([1.0, -2.0, 3.5]), "'  1.0  -2.0   3.5'");
}

// spec BUILTIN-7.7: vtos of NaN, infinity, minus infinity.
#[test]
fn vtos_nan_and_infinity() {
    assert_eq!(
        math::vtos([f32::NAN, f32::INFINITY, f32::NEG_INFINITY]),
        "'  nan   inf  -inf'"
    );
}

// spec BUILTIN-6.7: rint rounds halves away from zero; 0 and -0 give +0.
#[test]
fn rint_rounds_halves_away_from_zero() {
    assert!(same_bits(math::rint(0.0), 0.0));
    assert!(same_bits(math::rint(-0.0), 0.0));
    assert_eq!(math::rint(0.5), 1.0);
    assert_eq!(math::rint(-0.5), -1.0);
    assert_eq!(math::rint(1.5), 2.0);
    assert_eq!(math::rint(2.5), 3.0);
    assert_eq!(math::rint(-2.5), -3.0);
    assert_eq!(math::rint(0.499_999_97), 0.0);
    assert_eq!(math::rint(-1.7), -2.0);
    assert_eq!(math::rint(3.2), 3.0);
}

// spec BUILTIN-6.8: floor, ceil keep a zero's sign; fabs clears the sign bit.
#[test]
fn floor_ceil_fabs() {
    assert_eq!(math::floor(-0.5), -1.0);
    assert!(same_bits(math::ceil(-0.5), -0.0));
    assert_eq!(math::ceil(1.2), 2.0);
    assert_eq!(math::floor(1.8), 1.0);
    assert!(same_bits(math::fabs(-0.0), 0.0));
}

// spec BUILTIN-6.2: vlen is (f32)sqrt(x*x + y*y + z*z).
#[test]
fn vlen_values() {
    assert_eq!(math::vlen([3.0, 4.0, 0.0]), 5.0);
    assert_eq!(math::vlen([1.0, 1.0, 1.0]), 1.732_050_8);
    assert_eq!(math::vlen([0.0, 0.0, 0.0]), 0.0);
}

// spec BUILTIN-6.3: normalize is '0 0 0' at length 0, else v * (f32)(1/len).
#[test]
fn normalize_values() {
    assert!(vec_same(math::normalize([3.0, 4.0, 0.0]), [0.6, 0.8, 0.0]));
    assert!(vec_same(
        math::normalize([0.0, 0.0, -2.0]),
        [0.0, 0.0, -1.0]
    ));
    assert!(vec_same(math::normalize([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]));
}

// spec SND-3.2: VectorNormalize scales to length 1 and returns the length; a zero-length
// vector is returned as it is, which differs from normalize only below the float range
#[test]
fn vector_normalize_values() {
    assert_eq!(
        Vec3::new(3.0, 4.0, 0.0).normalize(),
        (Vec3::new(0.6, 0.8, 0.0), 5.0)
    );
    assert_eq!(
        Vec3::new(0.0, 0.0, -2.0).normalize(),
        (Vec3::new(0.0, 0.0, -1.0), 2.0)
    );
    assert_eq!(Vec3::ZERO.normalize(), (Vec3::ZERO, 0.0));
    // The squares of 1e-30 underflow to 0, so the length is 0 and the vector is kept.
    let tiny = Vec3::new(1e-30, -1e-30, 1e-30);
    assert_eq!(tiny.normalize(), (tiny, 0.0));
    assert_eq!(math::normalize(tiny.get()), [0.0; 3]);
    // 1/length is a float: (1, 2, 2) has length 3 and 1/3 rounds to 0.333_333_34.
    let (unit, length) = Vec3::new(1.0, 2.0, 2.0).normalize();
    assert_eq!(length, 3.0);
    assert_eq!(unit, Vec3::new(0.333_333_34, 0.666_666_7, 0.666_666_7));
}

// spec BUILTIN-6.4: vectoyaw is a whole yaw from 0 to 359.
#[test]
fn vectoyaw_values() {
    assert_eq!(math::vectoyaw([1.0, 0.0, 0.0]), 0.0);
    assert_eq!(math::vectoyaw([0.0, 1.0, 0.0]), 90.0);
    assert_eq!(math::vectoyaw([-1.0, 0.0, 0.0]), 180.0);
    assert_eq!(math::vectoyaw([0.0, -1.0, 0.0]), 270.0);
    assert_eq!(math::vectoyaw([1.0, -1.0, 0.0]), 315.0);
    assert_eq!(math::vectoyaw([1.0, 0.01, 0.0]), 0.0);
    assert_eq!(math::vectoyaw([-1.0, -0.01, 0.0]), 181.0);
    assert_eq!(math::vectoyaw([0.0, 0.0, 5.0]), 0.0);
}

// spec BUILTIN-6.5: vectoangles is 'pitch yaw 0', with '0 0 0' giving '270 0 0'.
#[test]
fn vectoangles_values() {
    assert!(vec_same(
        math::vectoangles([0.0, 0.0, 1.0]),
        [90.0, 0.0, 0.0]
    ));
    assert!(vec_same(
        math::vectoangles([0.0, 0.0, -1.0]),
        [270.0, 0.0, 0.0]
    ));
    assert!(vec_same(
        math::vectoangles([0.0, 0.0, 0.0]),
        [270.0, 0.0, 0.0]
    ));
    assert!(vec_same(
        math::vectoangles([1.0, 0.0, 1.0]),
        [45.0, 0.0, 0.0]
    ));
    assert!(vec_same(
        math::vectoangles([1.0, 0.0, -1.0]),
        [315.0, 0.0, 0.0]
    ));
    assert!(vec_same(
        math::vectoangles([-3.0, 4.0, 5.0]),
        [45.0, 126.0, 0.0]
    ));
}

// spec BUILTIN-6.5: the root is rounded to f32 before `atan2`; unrounded, this pitch is 9
#[test]
fn vectoangles_rounds_the_root_to_a_float() {
    let [pitch, _, _] = math::vectoangles([255.813_95, 495.939_67, 88.383_194]);
    assert_eq!(pitch.to_bits(), 8.0_f32.to_bits());
}

// spec BUILTIN-6.1: makevectors of zero angles gives forward '1 0 -0'.
#[test]
fn makevectors_zero_angles() {
    let (forward, right, up) = math::makevectors([0.0, 0.0, 0.0]);
    assert!(vec_same(forward, [1.0, 0.0, -0.0]));
    assert!(vec_same(right, [0.0, -1.0, -0.0]));
    assert!(vec_same(up, [0.0, 0.0, 1.0]));
}

// spec BUILTIN-6.1: makevectors rounds the angle to f32 before sine and cosine, as id's
// AngleVectors stores it in a float; a 360-degree yaw gives id's f32-rounded sine, bits
// 0x343bbd2e (about 1.748e-7), not the f64 value bits 0xa58d3132 (about -2.449e-16).
#[test]
fn makevectors_full_yaw_rounds_to_f32() {
    let (forward, right, up) = math::makevectors([0.0, 360.0, 0.0]);
    // forward = (cp*cy, cp*sy, -sp): cy ~ 1, sy is the f32-rounded sine of 2*PI.
    assert_eq!(forward[0].to_bits(), 0x3f80_0000); // 1.0
    assert_eq!(forward[1].to_bits(), 0x343b_bd2e); // ~1.748e-7, not ~-2.449e-16
    assert_eq!(forward[2].to_bits(), 0x8000_0000); // -0.0
    assert_eq!(right[0].to_bits(), 0x343b_bd2e);
    assert_eq!(right[1].to_bits(), 0xbf80_0000); // -1.0
    assert_eq!(right[2].to_bits(), 0x8000_0000); // -0.0
    assert!(vec_same(up, [0.0, 0.0, 1.0]));
}

// spec BUILTIN-6.1: makevectors of a representative non-axis yaw matches id's AngleVectors
// bit for bit (yaw 45: sin and cos are 0x3f3504f3, about 0.70710677).
#[test]
fn makevectors_non_axis_yaw() {
    let (forward, right, up) = math::makevectors([0.0, 45.0, 0.0]);
    assert_eq!(forward[0].to_bits(), 0x3f35_04f3);
    assert_eq!(forward[1].to_bits(), 0x3f35_04f3);
    assert_eq!(forward[2].to_bits(), 0x8000_0000); // -0.0
    assert_eq!(right[0].to_bits(), 0x3f35_04f3);
    assert_eq!(right[1].to_bits(), 0xbf35_04f3);
    assert_eq!(right[2].to_bits(), 0x8000_0000); // -0.0
    assert!(vec_same(up, [0.0, 0.0, 1.0]));
}

// spec BUILTIN-15.5: anglemod wraps to 0 up to 360 and truncates to a multiple of 360/65536.
#[test]
fn anglemod_values() {
    assert_eq!(math::anglemod(0.0), 0.0);
    assert_eq!(math::anglemod(20.0), 19.995_117);
    assert_eq!(math::anglemod(-90.0), 270.0);
    assert_eq!(math::anglemod(360.0), 0.0);
    assert_eq!(math::anglemod(45.5), 45.499_878);
    assert_eq!(math::anglemod(720.5), 0.499_877_93);
}

// spec BUILTIN-2.1: a float used as an integer truncates toward zero.
#[test]
fn float_to_int_truncates() {
    assert_eq!(float_to_int(1.9), 1);
    assert_eq!(float_to_int(-1.9), -1);
    assert_eq!(float_to_int(0.0), 0);
}

// spec BUILTIN-2.2: an out-of-range float or a NaN converts to 0x80000000.
#[test]
fn float_to_int_saturates() {
    assert_eq!(float_to_int(f32::NAN), i32::MIN);
    assert_eq!(float_to_int(1e30), i32::MIN);
    assert_eq!(float_to_int(-1e30), i32::MIN);
}

// spec BUILTIN-6.6: random of a 15-bit value is (r & 0x7fff) / (f32)0x7fff.
#[test]
fn random_bounds() {
    assert_eq!(math::random(32767), 1.0);
    assert_eq!(math::random(1), 3.051_851e-5);
    assert_eq!(math::random(0), 0.0);
}

// spec BUILTIN-6.1: makevectors with a non-zero pitch, yaw and roll exercises every product
// and sum of AngleVectors; the three vectors match id's form bit for bit (pitch 30, yaw 60,
// roll 45), so a changed operator in forward, right or up is caught.
#[test]
fn makevectors_pitch_yaw_roll() {
    let (forward, right, up) = math::makevectors([30.0, 60.0, 45.0]);
    assert_eq!(forward[0].to_bits(), 0x3edd_b3d6);
    assert_eq!(forward[1].to_bits(), 0x3f40_0000);
    assert_eq!(forward[2].to_bits(), 0xbf00_0000);
    assert_eq!(right[0].to_bits(), 0x3edf_0669);
    assert_eq!(right[1].to_bits(), 0xbf28_e4b2);
    assert_eq!(right[2].to_bits(), 0xbf1c_c470);
    assert_eq!(up[0].to_bits(), 0x3f4a_05ae);
    assert_eq!(up[1].to_bits(), 0xbd42_0408);
    assert_eq!(up[2].to_bits(), 0x3f1c_c470);
}

// spec BUILTIN-6.5: vectoangles of a straight-up vector gives pitch 90, and a straight-down
// one gives 270 (the v[2] > 0 branch), so the sign test is pinned.
#[test]
fn vectoangles_vertical_pitch() {
    assert!(vec_same(
        math::vectoangles([0.0, 0.0, 2.0]),
        [90.0, 0.0, 0.0]
    ));
    assert!(vec_same(
        math::vectoangles([0.0, 0.0, -2.0]),
        [270.0, 0.0, 0.0]
    ));
    // Exactly zero is not greater than zero, so it takes the 270 branch (BUILTIN-6.5).
    assert!(vec_same(
        math::vectoangles([0.0, 0.0, 0.0]),
        [270.0, 0.0, 0.0]
    ));
    // A purely horizontal vector has pitch atan2(0, fwd) = 0 exactly, which is not negative,
    // so it is not wrapped to 360 (pins the `p < 0` pitch-wrap test in vectoangles).
    assert!(vec_same(
        math::vectoangles([1.0, 0.0, 0.0]),
        [0.0, 0.0, 0.0]
    ));
}

// spec BUILTIN-6.7: rint of a strictly positive value adds 0.5 then truncates, so 0.5 rounds
// to 1 but a value just below 0 takes the subtract branch; the `f > 0.0` test is pinned.
#[test]
fn rint_positive_and_negative_branch() {
    assert_eq!(math::rint(0.5), 1.0);
    assert_eq!(math::rint(0.4), 0.0);
    // A strictly negative value subtracts 0.5: -0.5 - 0.5 = -1 truncated is -1.
    assert_eq!(math::rint(-0.5), -1.0);
    assert_eq!(math::rint(-0.4), 0.0);
}

// spec BUILTIN-7.1: ftos uses the integer form only when f equals its truncation exactly; a
// fraction uses %5.1f. A value just below a whole number must not read as whole.
#[test]
fn ftos_whole_vs_fraction_boundary() {
    assert_eq!(math::ftos(2.0), "2");
    assert_eq!(math::ftos(1.999_999_9), "  2.0");
    assert_eq!(math::ftos(2.000_000_5), "  2.0");
}

// spec BUILTIN-7.2: a vtos component just below a whole number prints %5.1f, not the integer
// form; pins the component rounding boundary.
#[test]
fn vtos_component_boundary() {
    assert_eq!(math::vtos([1.999_999_9, 0.0, 0.0]), "'  2.0   0.0   0.0'");
}

// spec BUILTIN-11.7: Q_atof reads a leading 0x hexadecimal integer, with an optional sign.
#[test]
fn q_atof_hexadecimal() {
    assert_eq!(math::q_atof("0xff"), 255.0);
    assert_eq!(math::q_atof("0X10"), 16.0);
    assert_eq!(math::q_atof("-0x10"), -16.0);
    assert_eq!(math::q_atof("0xAb"), 171.0);
}

// spec BUILTIN-11.7: Q_atof of a leading quote takes the code of the next character.
#[test]
fn q_atof_character_code() {
    assert_eq!(math::q_atof("'A"), 65.0);
    assert_eq!(math::q_atof("-'A"), -65.0);
}

// spec BUILTIN-11.7: Q_atof reads decimal digits with at most one dot, stops at the first
// other character, skips no leading spaces, and applies the sign.
#[test]
fn q_atof_decimal() {
    assert_eq!(math::q_atof("12.5"), 12.5);
    assert_eq!(math::q_atof("-3.25"), -3.25);
    // A second dot stops the parse at 12.5.
    assert_eq!(math::q_atof("12.5.5"), 12.5);
    // A non-digit stops the parse.
    assert_eq!(math::q_atof("7x"), 7.0);
    // A leading space is not skipped, so the whole thing reads 0.
    assert_eq!(math::q_atof(" 5"), 0.0);
    assert_eq!(math::q_atof(""), 0.0);
}

// spec BUILTIN-11.7: the spec's own examples and the three empty-prefix edges. The text
// states Q_atof has "no exponent" and gives "`\"1e3\"` is 1"; it also reads a hexadecimal
// number after `0x` and the code of the character after a `'`. An adversarial reviewer pins
// the normative example and the empty tails those two prefixes allow: "0x" with no hex digit
// and a lone "'" with no following character both read 0.
#[test]
fn q_atof_spec_examples_and_empty_prefixes() {
    // The spec's explicit example: the exponent is not read, so "1e3" stops at 'e' and is 1.
    assert_eq!(math::q_atof("1e3"), 1.0);
    // "0x" with no following hex digit reads 0 (the hex loop finds no digit).
    assert_eq!(math::q_atof("0x"), 0.0);
    // A lone "'" takes the code of the next character, which is absent, so it reads 0.
    assert_eq!(math::q_atof("'"), 0.0);
    // A leading dot with no second dot still parses: ".5" is 0.5.
    assert_eq!(math::q_atof(".5"), 0.5);
}

// spec BUILTIN-18.25: C's atof reads a `+` sign, and a hexadecimal number's binary exponent
// with its sign
#[test]
fn atof_signs() {
    use qs_bytes::atof::atof;
    assert_eq!(atof(b"+5"), 5.0);
    assert_eq!(atof(b"+0x10"), 16.0);
    assert_eq!(atof(b"0x1p-1"), 0.5);
    assert_eq!(atof(b"0x1p+1"), 2.0);
    assert_eq!(atof(b"0x1p1"), 2.0);
    assert_eq!(atof(b"0x1p"), 1.0);
    assert_eq!(atof(b"0x1p-"), 1.0);
    assert_eq!(atof(b"0x.8"), 0.5);
}

// spec BUILTIN-18.25: a hexadecimal number needs a digit after `0x`, else the `0` alone is
// read; its point and exponent letters take either case (P2-R1B re-review)
#[test]
fn rereview_atof_hexadecimal_edges() {
    use qs_bytes::atof::atof;
    assert_eq!(atof(b"0x").to_bits(), 0.0_f64.to_bits());
    assert_eq!(atof(b"-0x.p1").to_bits(), (-0.0_f64).to_bits());
    assert_eq!(atof(b"0xg"), 0.0);
    assert_eq!(atof(b"0X1P+3"), 8.0);
    assert_eq!(atof(b"0x1.8p1"), 3.0);
    assert_eq!(atof(b" \t-0xA.8"), -10.5);
}

// spec BUILTIN-18.25: a hexadecimal number is correctly rounded whatever its length and
// exponent (C99 7.20.1.3 paragraph 5), never NaN for a finite input, the cases of #717
#[test]
fn a_hexadecimal_number_is_correctly_rounded() {
    use qs_bytes::atof::atof;
    let zeros = |n: usize| "0".repeat(n);
    assert_eq!(atof(format!("0x1.{}p0", zeros(300)).as_bytes()), 1.0);
    assert_eq!(atof(format!("0x1{}p-1200", zeros(300)).as_bytes()), 1.0);
    assert_eq!(
        atof(format!("0x1{}p-1100", zeros(256)).as_bytes()),
        2.0_f64.powi(-76)
    );
    assert_eq!(
        atof(b"0x1.000001000000081").to_bits(),
        0x3FF0_0000_1000_0001
    );
    // A tie rounds to even, and any later nonzero digit breaks it upward.
    assert_eq!(atof(b"0x1.00000000000008").to_bits(), 0x3FF0_0000_0000_0000);
    assert_eq!(atof(b"0x1.00000000000018").to_bits(), 0x3FF0_0000_0000_0002);
    assert_eq!(
        atof(b"0x1.000000000000080001").to_bits(),
        0x3FF0_0000_0000_0001
    );
    // Past the largest double is infinity, below half the least is 0, the least is itself.
    assert_eq!(atof(b"0x1p1024"), f64::INFINITY);
    assert_eq!(atof(b"0x1p-1076"), 0.0);
    assert_eq!(atof(b"0x1p-1074").to_bits(), 1);
    assert_eq!(atof(b"0x1.8p-1074").to_bits(), 2);
    assert_eq!(atof(b"0x0.0000000000001p-1022").to_bits(), 1);
    assert_eq!(atof(format!("0x0.{}1p-1", zeros(300)).as_bytes()), 0.0);
    // A tie whose later digits are all zero stays a tie; a round-up that carries into the
    // next power of two is that power; the largest exponent is finite and past it infinite;
    // a value 128 bits below the least subnormal is 0.
    assert_eq!(
        atof(b"0x1.000000000000080000").to_bits(),
        0x3FF0_0000_0000_0000
    );
    assert_eq!(atof(b"0x1.fffffffffffff8"), 2.0);
    assert_eq!(atof(b"0x1p1023"), 2.0_f64.powi(1023));
    assert_eq!(atof(b"0x1p2000"), f64::INFINITY);
    assert_eq!(atof(b"0x1p-1202").to_bits(), 0);
}

// spec BUILTIN-18.25: at the top of the doubles the largest is itself, a value below the
// halfway point to 2^1024 rounds down to it, and one at that point rounds to infinity
// (P2-R1B re-review)
#[test]
fn rereview_atof_hexadecimal_overflow_boundary() {
    use qs_bytes::atof::atof;
    assert_eq!(atof(b"0x1.fffffffffffffp1023"), f64::MAX);
    assert_eq!(atof(b"0x1fffffffffffffp971"), f64::MAX);
    assert_eq!(atof(b"0x1.fffffffffffff7ffffp1023"), f64::MAX);
    assert_eq!(atof(b"0x1.fffffffffffff8p1023"), f64::INFINITY);
    assert_eq!(atof(b"-0x1.fffffffffffff8p1023"), f64::NEG_INFINITY);
}

// spec BUILTIN-18.25: at the bottom, half the least subnormal is a tie that rounds to 0, a hair
// more is the least subnormal, and the subnormal tie just under the least normal rounds up
// to it; a negative result too small to keep is -0 (P2-R1B re-review)
#[test]
fn rereview_atof_hexadecimal_underflow_boundary() {
    use qs_bytes::atof::atof;
    assert_eq!(atof(b"0x1p-1075").to_bits(), 0);
    assert_eq!(atof(b"0x1.00001p-1075").to_bits(), 1);
    assert_eq!(
        atof(b"0x0.fffffffffffff8p-1022").to_bits(),
        0x0010_0000_0000_0000
    );
    assert_eq!(
        atof(b"0x0.fffffffffffff7p-1022").to_bits(),
        0x000F_FFFF_FFFF_FFFF
    );
    assert_eq!(atof(b"-0x1p-2000").to_bits(), (-0.0_f64).to_bits());
    assert_eq!(atof(b"-0x0p0").to_bits(), (-0.0_f64).to_bits());
}

// spec BUILTIN-18.25: an exponent with more digits than any integer holds still means a value
// past every double or below every one, and zero digits are 0 whatever the exponent; an
// exponent that cancels hundreds of fraction digits, and hundreds of leading zero digits, are
// exact (P2-R1B re-review)
#[test]
fn rereview_atof_hexadecimal_huge_exponents_and_zero_runs() {
    use qs_bytes::atof::atof;
    let zeros = |n: usize| "0".repeat(n);
    assert_eq!(atof(b"0x1p99999999999999999999999"), f64::INFINITY);
    assert_eq!(atof(b"0x1p-99999999999999999999999").to_bits(), 0);
    assert_eq!(atof(b"0x0p99999999999999999999999").to_bits(), 0);
    assert_eq!(atof(b"0x.0001p99999999999999999999999"), f64::INFINITY);
    assert_eq!(atof(b"0x1000p-99999999999999999999999").to_bits(), 0);
    assert_eq!(atof(format!("0x0.{}1p1201", zeros(300)).as_bytes()), 0.125);
    assert_eq!(atof(format!("0x{}1p0", zeros(400)).as_bytes()), 1.0);
}

// spec BUILTIN-18.25: a `p` with no digit after it, or after its sign, is not part of the
// number, and either case of the letter takes the exponent (P2-R1B re-review)
#[test]
fn rereview_atof_hexadecimal_exponent_without_digits() {
    use qs_bytes::atof::atof;
    assert_eq!(atof(b"0x1p"), 1.0);
    assert_eq!(atof(b"0x1p+"), 1.0);
    assert_eq!(atof(b"0x1p-x"), 1.0);
    assert_eq!(atof(b"0x1.8P+1"), 3.0);
    assert_eq!(atof(b"0x1.8p-1q"), 0.75);
}

// spec BUILTIN-18.17: each row of strconv's table is reached by a byte of its own: the white,
// red, special (`rednum` 3 and 4) digit rows, each case of each half of the letters, and the
// punctuation of each half; a control byte (under 16 in its half) is kept whatever the
// colouring, and so is punctuation when no colouring is asked
#[test]
fn strconv_reaches_every_row() {
    use crate::strconv::strconv;
    for (ccase, redalpha, rednum, text, expected) in [
        (0, 0, 1, &b"\xB1"[..], &b"1"[..]),
        (0, 0, 1, b"\x92", b"0"),
        (0, 0, 2, b"1", b"\xB1"),
        (0, 0, 3, b"\xB5", b"\x17"),
        (0, 0, 4, b"0", b"\x92"),
        (0, 0, 0, b"\xB1", b"\xB1"),
        (1, 0, 0, b"A", b"a"),
        (2, 0, 0, b"a", b"A"),
        (1, 0, 0, b"\xC1", b"\xE1"),
        (2, 0, 0, b"\xE1", b"\xC1"),
        (0, 1, 0, b"\xC1", b"A"),
        (0, 2, 0, b"a", b"\xE1"),
        (0, 1, 0, b"\xA1", b"!"),
        (0, 2, 0, b"!", b"\xA1"),
        (0, 0, 0, b"\xA1", b"\xA1"),
        (0, 2, 0, b"\x05", b"\x05"),
        (0, 1, 0, b"\x85", b"\x85"),
        (0, 2, 0, b"\x10", b"\x90"),
        (0, 1, 0, b"\x90", b"\x10"),
    ] {
        assert_eq!(
            strconv(ccase, redalpha, rednum, text),
            expected,
            "{ccase} {redalpha} {rednum} {text:?}"
        );
    }
}

// spec BUILTIN-18.22: q_strncasecmp compares lowered bytes up to the first difference or the
// end of the first string, and at most n of them; n of 0 compares nothing
#[test]
fn strncasecmp_stops_at_a_difference_an_end_or_n() {
    use crate::cstring::strncasecmp;
    assert_eq!(strncasecmp(b"ab", b"ac", None), -1);
    assert_eq!(strncasecmp(b"ab", b"AB", None), 0);
    assert_eq!(strncasecmp(b"ab", b"ac", Some(1)), 0);
    assert_eq!(strncasecmp(b"ab", b"ac", Some(2)), -1);
    assert_eq!(strncasecmp(b"ab", b"ac", Some(0)), 0);
    assert_eq!(strncasecmp(b"", b"a", None), -97);
    assert_eq!(strncasecmp(b"a", b"", None), 97);
    assert_eq!(strncasecmp(b"a", b"ab", None), -98);
}

// spec BUILTIN-6.8: fabs clears the sign bit of a negative value (pins fabs against a 0.0
// mutant: fabs(-3) is 3, not 0).
#[test]
fn fabs_of_negative() {
    assert_eq!(math::fabs(-3.5), 3.5);
    assert_eq!(math::fabs(3.5), 3.5);
}

// ===== the engine state (DIFF-6, EDICT-13) =====

mod engine_state {
    //! Unit tests of the engine state's public methods (DIFF-6, DIFF-7),
    //! exercised directly rather than through a builtin so each rule is pinned on its own.

    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        reason = "test code: a failed unwrap or index is a failed test"
    )]

    use super::fteqw;
    use crate::engine_state::{
        BUILTIN_SIGNON_SIZE, Buffers, Cvars, EngineState, EngineStrings, LIMIT_MAX_DATAGRAM,
        MessageDest, ModelBounds, Overflow, Precache, Rng,
    };
    use crate::{BuiltinError, Class, FatalError, RuntimeError, table};
    use qc_edict::system::{SysField, SysGlobal};
    use qc_progs::GameProfile;

    // spec DIFF-2.4: a known setting reads and sets its text; an unknown one reads None and
    // set leaves it unchanged, reporting whether it existed.
    #[test]
    fn cvars_known_and_unknown() {
        let mut cvars = Cvars::default();
        assert_eq!(cvars.text("skill"), Some("1"));
        assert!(cvars.set("skill", "2"));
        assert_eq!(cvars.text("skill"), Some("2"));
        assert!(!cvars.set("nope", "5"));
        assert_eq!(cvars.text("nope"), None);
    }

    // spec BUILTIN-11.7: a setting's value is its text read by Q_atof; one that does not
    // exist has none
    #[test]
    fn a_settings_value_is_its_text_read_by_q_atof() {
        let mut cvars = Cvars::default();
        assert_eq!(cvars.value("skill"), Some(1.0));
        cvars.create("sv_gravity", "0x20");
        assert_eq!(cvars.value("sv_gravity"), Some(32.0));
        assert!(cvars.set("sv_gravity", "-2.5x"));
        assert_eq!(cvars.value("sv_gravity"), Some(-2.5));
        assert_eq!(cvars.value("nope"), None);
    }

    // spec H2-2.5: Hexen II's settings are Quake's four and `randomclass`, `registered`,
    // `oem` and the effect settings, 0; its table has 114 builtins under either profile
    #[test]
    fn hexen2_settings_and_builtin_table() {
        let game = qc_progs::Game::Hexen2;
        let cvars = Cvars::of(GameProfile::own(game));
        for (name, text) in [
            ("skill", "1"),
            ("deathmatch", "0"),
            ("coop", "0"),
            ("teamplay", "0"),
            ("randomclass", "0"),
            ("sv_ce_scale", "0"),
            ("sv_ce_max_size", "0"),
            ("registered", "0"),
            ("oem", "0"),
        ] {
            assert_eq!(cvars.text(name), Some(text), "{name}");
        }
        assert_eq!(cvars.sets("randomclass"), Some(0));
        assert_eq!(cvars.sets("oem"), Some(0));
        assert_eq!(
            Cvars::of(GameProfile::own(qc_progs::Game::Quake)).text("randomclass"),
            None
        );
    }

    // spec QW-9.4: each set of a setting counts, whatever its text; QuakeWorld's settings start
    // empty and each serverinfo setting copies its sets into the serverinfo, another does not
    #[test]
    fn quake_world_settings_count_their_sets() {
        use crate::info::InfoTable;
        let mut cvars = Cvars::of(GameProfile::own(qc_progs::Game::QuakeWorld));
        assert_eq!(cvars.text("skill"), None);
        cvars.create_server_info("hostname", "a");
        cvars.create("password", "");
        assert_eq!(cvars.sets("hostname"), Some(1));
        assert_eq!(cvars.sets("password"), Some(0));
        assert!(cvars.set("password", ""));
        assert!(cvars.set("password", ""));
        assert_eq!(cvars.sets("password"), Some(2));
        assert_eq!(cvars.sets("nope"), None);
        let server = |cvars: &mut Cvars, key: &[u8]| {
            cvars
                .info_mut()
                .value_for_key(InfoTable::Server, key)
                .text()
                .to_vec()
        };
        assert!(cvars.set("hostname", "b"));
        assert_eq!(server(&mut cvars, b"hostname"), b"b");
        assert!(cvars.set("password", "pw"));
        assert_eq!(server(&mut cvars, b"password"), b"");
    }

    // spec QW-3.10: the datagram empties for a write that does not fit, and fails only for one
    // longer than the whole buffer; the other buffers fail when full
    #[test]
    fn quake_worlds_datagram_empties_when_full() {
        use crate::engine_state::{QW_MAX_MSGLEN, QuakeWorldOverflow};
        let mut engine = EngineState::new(GameProfile::default(), "test", 0, 1);
        engine.buffers.unreliable = 10;
        assert_eq!(
            engine.append_quake_world_message(MessageDest::Broadcast, 10),
            Ok(())
        );
        assert!(!engine.buffers.unreliable_overflowed, "20 bytes fit");
        assert_eq!(
            engine.append_quake_world_message(MessageDest::Broadcast, QW_MAX_MSGLEN),
            Ok(())
        );
        assert_eq!(engine.buffers.unreliable, QW_MAX_MSGLEN);
        assert!(engine.buffers.unreliable_overflowed);
        assert_eq!(
            engine.append_quake_world_message(MessageDest::Broadcast, QW_MAX_MSGLEN + 1),
            Err(QuakeWorldOverflow::Larger)
        );
        engine.buffers.reliable = 10;
        assert_eq!(
            engine.append_quake_world_message(MessageDest::All, QW_MAX_MSGLEN - 10),
            Ok(())
        );
        assert_eq!(
            engine.append_quake_world_message(MessageDest::All, 1),
            Err(QuakeWorldOverflow::Full)
        );
    }

    // spec QW-9.9: a serverinfo setting's set sends `svc_serverinfo`, its key and the value
    // given to the reliable datagram once a level has begun, and fails when they do not fit;
    // another setting, an unknown one, or a set before the level sends nothing
    #[test]
    fn a_serverinfo_setting_tells_the_clients() {
        use crate::engine_state::{Cvars, LevelState, QW_MAX_MSGLEN};
        use crate::error::FatalError;
        let mut engine = EngineState::new(GameProfile::default(), "test", 0, 1);
        engine.cvars = Cvars::of(GameProfile::own(qc_progs::Game::QuakeWorld));
        engine.cvars.create_server_info("teamplay", "0");
        engine.cvars.create("password", "");
        assert_eq!(engine.cvar_set("teamplay", "1"), Ok(true));
        assert_eq!(engine.buffers.reliable, 0, "no level yet");
        engine.level = LevelState::Begun;
        assert_eq!(engine.cvar_set("teamplay", "12"), Ok(true));
        // svc_serverinfo, "teamplay" and its NUL, "12" and its NUL.
        assert_eq!(engine.buffers.reliable, 1 + 9 + 3);
        assert_eq!(engine.cvar_set("password", "x"), Ok(true));
        assert_eq!(engine.cvar_set("nope", "x"), Ok(false));
        assert_eq!(engine.buffers.reliable, 13, "nothing for the others");
        engine.buffers.reliable = QW_MAX_MSGLEN - 12;
        assert_eq!(engine.cvar_set("teamplay", "3"), Ok(true), "exactly full");
        assert_eq!(engine.buffers.reliable, QW_MAX_MSGLEN);
        assert_eq!(
            engine.cvar_set("teamplay", "4"),
            Err(FatalError::QuakeWorldOverflow)
        );
        assert_eq!(engine.cvars.text("teamplay"), Some("4"), "set all the same");
    }

    // spec QW-3.10: the signon buffer moves on once it holds the flush size or more, its size
    // kept, and the eighth is an error
    #[test]
    fn quake_worlds_signon_moves_on_near_full() {
        use crate::engine_state::{QW_MAX_SIGNON_BUFFERS, QW_SIGNON_FLUSH};
        let mut engine = EngineState::new(GameProfile::default(), "test", 0, 1);
        engine.buffers.signon = QW_SIGNON_FLUSH - 1;
        assert_eq!(engine.flush_quake_world_signon(), Ok(()));
        assert_eq!(
            engine.buffers.extra_signon_buffers, 0,
            "below the flush size"
        );
        engine.buffers.signon = QW_SIGNON_FLUSH;
        assert_eq!(engine.flush_quake_world_signon(), Ok(()));
        assert_eq!(engine.buffers.extra_signon_buffers, 1);
        assert_eq!(engine.buffers.signon, 0);
        assert_eq!(engine.buffers.quake_world_signon_sizes[0], QW_SIGNON_FLUSH);
        for _ in 2..QW_MAX_SIGNON_BUFFERS - 1 {
            engine.buffers.signon = QW_SIGNON_FLUSH + 1;
            assert_eq!(engine.flush_quake_world_signon(), Ok(()));
        }
        assert_eq!(
            engine.buffers.extra_signon_buffers,
            QW_MAX_SIGNON_BUFFERS - 2
        );
        engine.buffers.signon = QW_SIGNON_FLUSH;
        assert!(engine.flush_quake_world_signon().is_err());
    }

    // spec QW-13.6: the precache lists' names, entry 0 empty, as SV_FindModelNumbers reads them
    #[test]
    fn precache_names_list_each_kind() {
        use crate::engine_state::Precache;
        let mut engine = EngineState::new(GameProfile::default(), "test", 0, 1);
        engine
            .precache(Precache::Model, "progs/player.mdl")
            .unwrap();
        engine.precache(Precache::Sound, "a.wav").unwrap();
        for (kind, name) in [
            (Precache::Model, "progs/player.mdl"),
            (Precache::Sound, "a.wav"),
        ] {
            let names = engine.precache_names(kind);
            assert_eq!(names[0], "");
            assert_eq!(names.last().map(String::as_str), Some(name));
            assert_eq!(engine.precache_index(kind, name), Some(names.len() - 1));
        }
    }

    // spec QW-9.3: a new info pair keeps high characters only while sv_highchars is not 0, and
    // is filtered before the setting exists
    #[test]
    fn high_characters_follow_sv_highchars() {
        use crate::info::HighChars;
        let mut cvars = Cvars::of(GameProfile::own(qc_progs::Game::QuakeWorld));
        assert_eq!(cvars.high_chars(), HighChars::Filtered);
        cvars.create("sv_highchars", "0");
        assert_eq!(cvars.high_chars(), HighChars::Filtered);
        assert!(cvars.set("sv_highchars", "1"));
        assert_eq!(cvars.high_chars(), HighChars::Kept);
    }

    // spec DIFF-6.2: the random source advances state = state*mult + inc, returning
    // (state >> 16) & 0x7fff; the shift and mask are pinned by a seeded draw.
    #[test]
    fn rng_is_the_diff_sequence() {
        let mut rng = Rng::new(1);
        // state = 1*1103515245 + 12345 = 1103527590; (>>16)&0x7fff = 0x41c1 & 0x7fff.
        let first = rng.next_rand();
        assert_eq!(first, (1_103_527_590u32 >> 16) & 0x7fff);
        // A second draw advances again and differs from the first.
        let second = rng.next_rand();
        assert_ne!(first, second);
        // A mask keeps the result in 0..=0x7fff.
        assert!(second <= 0x7fff);
    }

    // spec EDICT-13.1, EDICT-13.3: make allocates a fresh negative value per string and text
    // returns each one's bytes; next_value counts down from -1.
    #[test]
    fn engine_strings_make_and_text() {
        let mut strings = EngineStrings::default();
        let a = strings.make(b"one".to_vec());
        let b = strings.make(b"two".to_vec());
        assert_eq!(a, -1);
        assert_eq!(b, -2);
        assert_eq!(strings.text(a), Some(b"one".as_slice()));
        assert_eq!(strings.text(b), Some(b"two".as_slice()));
        assert_eq!(strings.text(-3), None);
        assert_eq!(strings.text(5), None);
    }

    // spec BUILTIN-7.4: the ftos/vtos temp buffer is one value; a second set overwrites its
    // text and returns the same value, so an earlier result's text changes.
    #[test]
    fn engine_strings_temp_is_one_value() {
        let mut strings = EngineStrings::default();
        let first = strings.set_temp(b"1".to_vec());
        let second = strings.set_temp(b"2".to_vec());
        assert_eq!(first, second);
        assert_eq!(first, -1);
        assert_eq!(strings.text(first), Some(b"2".as_slice()));
    }

    // spec FTEVM-5.1: with FTE's opcodes the engine's strings are temporary or its own, by the top
    // two bits of the value, and each reads up to its first 0
    // spec FTEVM-11.3, FTEVM-12.4: a temporary string's bytes are the text and zeros up to a
    // multiple of 4, which a pointer may write to; no other string has any
    #[test]
    fn engine_strings_have_ftes_values() {
        let mut strings = EngineStrings::new(fteqw());
        let map = strings.make(b"start".to_vec());
        let temp = strings.set_temp(b"1234".to_vec());
        let zoned = strings.zone(b"abc".to_vec());
        let values = [map, temp, zoned].map(i32::cast_unsigned);
        assert_eq!(values, [0xC000_0000, 0x8000_0000, 0x8000_0001]);
        assert_eq!(strings.text(map), Some(b"start".as_slice()));
        assert_eq!(strings.text(temp), Some(b"1234".as_slice()));
        assert_eq!(strings.text(zoned), Some(b"abc".as_slice()));
        assert_eq!(strings.text(-1), None, "id's first value");
        assert_eq!(strings.text(0), None);
        assert_eq!(strings.buffer(map), None);
        assert_eq!(strings.buffer(temp), Some(&mut b"1234\0\0\0\0".to_vec()));
        strings.buffer(zoned).unwrap()[1] = 0;
        assert_eq!(strings.text(zoned), Some(b"a".as_slice()));

        let mut ids = EngineStrings::default();
        let temp = ids.set_temp(b"1".to_vec());
        assert_eq!(ids.buffer(temp), None);
        assert_eq!(ids.buffer(i32::MIN), None);
    }

    // spec FTEVM-20.1: with FTE's opcodes each text that a builtin gives is a string of its own,
    // which a later one does not change
    #[test]
    fn each_text_is_a_new_string_with_ftes_opcodes() {
        let mut strings = EngineStrings::new(fteqw());
        let first = strings.set_temp(b"1".to_vec());
        let second = strings.set_temp(b"2".to_vec());
        assert_eq!(strings.text(first), Some(b"1".as_slice()));
        assert_eq!(strings.text(second), Some(b"2".as_slice()));
    }

    // spec QW-4.2: `PR_SetString` finds a buffer's entry again, but misses the newest, which
    // takes a second entry
    // spec QW-4.3: `num_prstr` counts the entries given
    #[test]
    fn pr_set_string_misses_the_newest_entry() {
        use crate::engine_state::{SetString, StaticBuffer};
        let mut strings = EngineStrings::default();
        assert_eq!(strings.num_prstr(), 0);
        strings.pr_set_string(SetString::MapName);
        assert_eq!(strings.num_prstr(), 1);
        strings.pr_set_string(SetString::MapName);
        assert_eq!(strings.num_prstr(), 2, "the newest is missed");
        strings.pr_set_string(SetString::MapName);
        assert_eq!(strings.num_prstr(), 2, "the first entry is found");
        strings.pr_set_string(SetString::Static(StaticBuffer::Empty));
        strings.pr_set_string(SetString::WorldModel);
        strings.pr_set_string(SetString::Static(StaticBuffer::Empty));
        assert_eq!(strings.num_prstr(), 4, "found while not the newest");
        let _ = strings.set_temp(b"1".to_vec());
        let _ = strings.set_temp(b"2".to_vec());
        let _ = strings.set_temp(b"3".to_vec());
        assert_eq!(
            strings.num_prstr(),
            6,
            "ftos sets the temp buffer each call"
        );
    }

    // spec DIFF-3.9: the temp buffer's change is reported once with its current text when it is
    // allocated or given a different text; the same text again, or a made string, is none.
    #[test]
    fn engine_strings_take_temp_change() {
        let mut strings = EngineStrings::default();
        assert_eq!(strings.take_temp_change(), None);
        strings.make(b"map".to_vec());
        assert_eq!(strings.take_temp_change(), None);
        let temp = strings.set_temp(b"1".to_vec());
        strings.set_temp(b"2".to_vec());
        assert_eq!(strings.take_temp_change(), Some((temp, b"2".to_vec())));
        assert_eq!(strings.take_temp_change(), None);
        strings.set_temp(b"2".to_vec());
        assert_eq!(strings.take_temp_change(), None);
        strings.set_temp(b"1".to_vec());
        assert_eq!(strings.take_temp_change(), Some((temp, b"1".to_vec())));
    }

    // spec EDICT-13.3: a made string and the temp buffer take distinct values whichever comes
    // first, and changing the buffer's text never changes a made string's (BUILTIN-7.4)
    #[test]
    fn reviewer_made_strings_survive_the_temp_buffer() {
        let mut strings = EngineStrings::default();
        let map = strings.make(b"start".to_vec());
        let temp = strings.set_temp(b"1".to_vec());
        let name = strings.make(b"player".to_vec());
        assert_eq!((map, temp, name), (-1, -2, -3));
        for text in ["2", "  0.5", "'  1.0   2.0   3.0'"] {
            assert_eq!(strings.set_temp(text.as_bytes().to_vec()), temp);
        }
        assert_eq!(strings.text(map), Some(b"start".as_slice()));
        assert_eq!(strings.text(name), Some(b"player".as_slice()));
        assert_eq!(
            strings.take_temp_change(),
            Some((temp, b"'  1.0   2.0   3.0'".to_vec()))
        );
    }

    // spec DIFF-4.2: client_active is true only for a slot 1..=len with a player; slot 0 and a
    // slot past the end are never active.
    #[test]
    fn client_active_bounds() {
        let mut engine = EngineState::new(GameProfile::default(), "start", 0, 1);
        engine.clients_active = vec![true, false];
        assert!(!engine.client_active(0));
        assert!(engine.client_active(1));
        assert!(!engine.client_active(2));
        assert!(!engine.client_active(3));
    }

    // spec BUILTIN-10.3, BUILTIN-12.2: precache adds a name once and sound_index/model_index
    // find it from entry 0; a missing name is None.
    #[test]
    fn precache_and_index() {
        let mut engine = EngineState::new(GameProfile::default(), "start", 0, 1);
        assert_eq!(engine.precache_index(Precache::Sound, "x.wav"), None);
        assert_eq!(engine.precache(Precache::Sound, "x.wav"), Ok(()));
        assert_eq!(engine.precache_index(Precache::Sound, "x.wav"), Some(1));
        // A second precache of the same name does not add a second entry.
        assert_eq!(engine.precache(Precache::Sound, "x.wav"), Ok(()));
        assert_eq!(engine.precache_index(Precache::Sound, "x.wav"), Some(1));
        assert_eq!(engine.precache_index(Precache::Sound, ""), Some(0));
        // model_precache starts with "", "maps/start.bsp".
        assert_eq!(
            engine.precache_index(Precache::Model, "maps/start.bsp"),
            Some(1)
        );
        assert_eq!(engine.precache(Precache::Model, "progs/x.mdl"), Ok(()));
        assert_eq!(
            engine.precache_index(Precache::Model, "progs/x.mdl"),
            Some(2)
        );
    }

    // spec LIMIT-6.3: given more room, a precache list takes names past id's 256 entries and
    // overflows at the room's; without room it overflows at id's
    #[test]
    fn precache_room() {
        let mut engine = EngineState::new(GameProfile::default(), "start", 0, 1);
        let fill = |engine: &mut EngineState, kind, count: usize| {
            (0..count)
                .map(|n| engine.precache(kind, &format!("x{n}")))
                .filter(Result::is_err)
                .count()
        };
        // Entry 0 is empty: 255 more sounds fit id's list.
        assert_eq!(fill(&mut engine, Precache::Sound, 255), 0);
        assert_eq!(engine.precache(Precache::Sound, "one more"), Err(Overflow));
        let mut roomy = EngineState::new(GameProfile::default(), "start", 0, 1);
        roomy.precache_room = Some(crate::PrecacheRoom {
            models: 300,
            sounds: 400,
        });
        assert_eq!(fill(&mut roomy, Precache::Sound, 399), 0);
        assert_eq!(roomy.sound_precache.len(), 400);
        assert_eq!(roomy.precache(Precache::Sound, "one more"), Err(Overflow));
        // The model list holds entry 0 and the world already.
        assert_eq!(fill(&mut roomy, Precache::Model, 298), 0);
        assert_eq!(roomy.precache(Precache::Model, "one more"), Err(Overflow));
        assert_eq!(roomy.sound_precache.first().map(String::as_str), Some(""));
    }

    // spec LIMIT-6.4: given more room, the light style array holds styles past id's 64; less
    // than id's keeps id's 64
    #[test]
    fn lightstyle_room() {
        let mut engine = EngineState::new(GameProfile::default(), "start", 0, 1);
        assert_eq!(engine.lightstyles.len(), 64);
        engine.set_lightstyle_room(10);
        assert_eq!(engine.lightstyles.len(), 64);
        engine.set_lightstyle_room(257);
        assert_eq!(engine.lightstyles.len(), 257);
        engine.set_lightstyle(256, b"m");
        assert_eq!(engine.lightstyles[256].as_deref(), Some("m"));
    }

    // spec BUILTIN-13.3: append_message adds to the buffer up to its limit; an append that
    // would exceed the limit leaves the size unchanged and reports overflow. MSG_ONE is never
    // kept and never overflows.
    #[test]
    fn append_message_limit() {
        let mut engine = EngineState::new(GameProfile::default(), "start", 0, 1);
        assert_eq!(engine.append_message(MessageDest::Broadcast, 10), Ok(()));
        assert_eq!(engine.buffers.unreliable, 10);
        // Exactly at the limit fits.
        assert_eq!(
            engine.append_message(MessageDest::Broadcast, LIMIT_MAX_DATAGRAM - 10),
            Ok(())
        );
        assert_eq!(engine.buffers.unreliable, LIMIT_MAX_DATAGRAM);
        // One more byte overflows and does not change the size.
        assert_eq!(
            engine.append_message(MessageDest::Broadcast, 1),
            Err(Overflow)
        );
        assert_eq!(engine.buffers.unreliable, LIMIT_MAX_DATAGRAM);
        // MSG_ONE is not kept and never overflows.
        assert_eq!(engine.append_message(MessageDest::One, 1_000_000), Ok(()));
        // The signon buffer has its own larger limit.
        assert_eq!(
            engine.append_message(MessageDest::Init, BUILTIN_SIGNON_SIZE),
            Ok(())
        );
        assert_eq!(engine.append_message(MessageDest::Init, 1), Err(Overflow));
    }

    // spec BUILTIN-11.5: append_command appends while the total stays below the buffer size;
    // a fill that would reach it drops the text and prints a console message.
    #[test]
    fn append_command_limit() {
        let mut engine = EngineState::new(GameProfile::default(), "start", 0, 1);
        engine.append_command(b"quit\n");
        assert_eq!(engine.command_buffer, b"quit\n");
        // A text that would reach the size overflows and changes nothing.
        let big = vec![b'x'; 8192];
        engine.append_command(&big);
        assert_eq!(engine.console, b"Cbuf_AddText: overflow\n");
        assert_eq!(engine.command_buffer, b"quit\n");
        // Exactly 8192 bytes into a fresh buffer reaches the size, so it is
        // dropped (the bound is strictly less-than); pins the `<` of the size.
        let mut fresh = EngineState::new(GameProfile::default(), "start", 0, 1);
        let exact = vec![b'y'; 8192];
        fresh.append_command(&exact);
        assert_eq!(fresh.console, b"Cbuf_AddText: overflow\n");
        assert!(fresh.command_buffer.is_empty());
        // One byte under the size fits.
        let mut fresh2 = EngineState::new(GameProfile::default(), "start", 0, 1);
        let under = vec![b'z'; 8191];
        fresh2.append_command(&under);
        assert_eq!(fresh2.console, b"");
        assert_eq!(fresh2.command_buffer.len(), 8191);
    }

    // spec BUILTIN-9.4, DIFF-6.3: model_bounds_for gives empty bounds for the empty name, the
    // directive's bounds for a named model, the .mdl default for a .mdl name, and empty bounds
    // for anything else.
    #[test]
    fn model_bounds_rule() {
        let mut engine = EngineState::new(GameProfile::default(), "start", 0, 1);
        let zero = ModelBounds {
            mins: [0.0; 3],
            maxs: [0.0; 3],
        };
        assert_eq!(engine.model_bounds_for(""), zero);
        assert_eq!(
            engine.model_bounds_for("progs/x.mdl"),
            ModelBounds {
                mins: [-16.0; 3],
                maxs: [16.0; 3],
            }
        );
        assert_eq!(engine.model_bounds_for("*1"), zero);
        // A directive's bounds win over the .mdl default.
        let bounds = ModelBounds {
            mins: [-1.0; 3],
            maxs: [2.0; 3],
        };
        engine
            .model_bounds
            .push(("progs/y.mdl".to_string(), bounds));
        assert_eq!(engine.model_bounds_for("progs/y.mdl"), bounds);
    }

    // spec BUILTIN-12.6: set_lightstyle stores the value at its index.
    #[test]
    fn set_lightstyle_stores() {
        let mut engine = EngineState::new(GameProfile::default(), "start", 0, 1);
        engine.set_lightstyle(5, b"abc");
        assert_eq!(engine.lightstyles[5].as_deref(), Some("abc"));
        // An index past the array does nothing (no panic).
        engine.set_lightstyle(1000, b"z");
    }

    // spec DIFF-6.1: the random source is the DIFF-6.2 one, seeded as given
    #[test]
    fn draws_come_from_the_seeded_source() {
        let mut engine = EngineState::new(GameProfile::default(), "start", 0, 7);
        let first = engine.rng.next_rand();
        // Same as a fresh Rng seeded with 7.
        let mut rng = Rng::new(7);
        assert_eq!(first, rng.next_rand());
    }

    // spec BUILTIN-4.4: the default Buffers start empty.
    #[test]
    fn buffers_default_empty() {
        let buffers = Buffers::default();
        assert_eq!(buffers.unreliable, 0);
        assert_eq!(buffers.reliable, 0);
        assert_eq!(buffers.signon, 0);
    }

    // spec BUILTIN-3.1, BUILTIN-3.2, BUILTIN-3.3: each BuiltinError kind reports its message
    #[test]
    fn builtin_error_messages() {
        assert_eq!(
            BuiltinError::from(RuntimeError::InvalidEntity).message(),
            "invalid entity"
        );
        assert_eq!(BuiltinError::Host("h".to_string()).message(), "h");
        assert_eq!(
            BuiltinError::from(FatalError::BreakStatement).message(),
            "break statement"
        );
        assert_eq!(BuiltinError::Host("h".to_string()).to_string(), "h");
    }

    // spec DIFF-8.2: every runtime error's message, byte for byte, as the trace records it
    // spec BUILTIN-1.2: a PF_Fixme number's message keeps id's spelling
    // spec LIMIT-6.2: a full precache list is PF_precache_sound or PF_precache_model: overflow
    #[test]
    fn runtime_error_messages() {
        let cases = [
            (RuntimeError::Unimplemented, "unimplemented bulitin"),
            (RuntimeError::InvalidEntity, "invalid entity"),
            (RuntimeError::InvalidString, "invalid string"),
            (RuntimeError::InvalidField, "invalid field"),
            (RuntimeError::InvalidLightstyle, "invalid lightstyle"),
            (RuntimeError::BackwardsBounds, "backwards mins/maxs"),
            (
                RuntimeError::NoPrecache {
                    name: "progs/x.mdl".to_string(),
                },
                "no precache: progs/x.mdl\n",
            ),
            (
                RuntimeError::PrecacheOutsideSpawn,
                "PF_Precache_*: Precache can only be done in spawn functions",
            ),
            (RuntimeError::BadString, "Bad string"),
            (
                RuntimeError::SoundPrecacheOverflow,
                "PF_precache_sound: overflow",
            ),
            (
                RuntimeError::ModelPrecacheOverflow,
                "PF_precache_model: overflow",
            ),
            (RuntimeError::EntityNotClient, "Entity is not a client"),
            (RuntimeError::ParmNotClient, "Parm 0 not a client"),
            (RuntimeError::WriteDestNotClient, "WriteDest: not a client"),
            (RuntimeError::WriteDestBad, "WriteDest: bad destination"),
            (RuntimeError::NoParameter { number: 8 }, "no parameter 8"),
            (
                RuntimeError::ParameterOutOfRange,
                "builtin parameter out of range",
            ),
            (RuntimeError::ReturnOutOfRange, "return slot out of range"),
            (
                RuntimeError::NoSystemGlobal(SysGlobal::VForward),
                "no system global v_forward",
            ),
            (RuntimeError::NoField(SysField::Health), "no field health"),
            (
                RuntimeError::NoVectorField(SysField::Origin),
                "no vector field origin",
            ),
        ];
        for (error, text) in cases {
            assert_eq!(BuiltinError::from(error).to_string(), text);
        }
    }

    // spec DIFF-8.2: every fatal error's message, byte for byte, as Sys_Error formats it
    // spec BUILTIN-12.1: the sound errors print the volume and channel as %i and the
    // attenuation as %f
    #[test]
    fn fatal_error_messages() {
        let cases = [
            (FatalError::BreakStatement, "break statement"),
            (FatalError::BadPointer, "NUM_FOR_EDICT: bad pointer"),
            (FatalError::NoFreeEdicts, "ED_Alloc: no free edicts"),
            (
                FatalError::ModelNotPrecached {
                    name: "progs/x.mdl".to_string(),
                },
                "SV_ModelIndex: model progs/x.mdl not precached",
            ),
            (
                FatalError::SoundVolume { volume: 256 },
                "SV_StartSound: volume = 256",
            ),
            (
                FatalError::SoundAttenuation { atten: 4.5 },
                "SV_StartSound: attenuation = 4.500000",
            ),
            (
                FatalError::SoundAttenuation {
                    atten: f32::INFINITY,
                },
                "SV_StartSound: attenuation = inf",
            ),
            (
                FatalError::SoundChannel { channel: -1 },
                "SV_StartSound: channel = -1",
            ),
            (
                FatalError::MessageOverflow,
                "SZ_GetSpace: overflow without allowoverflow set",
            ),
        ];
        for (error, text) in cases {
            assert_eq!(BuiltinError::from(error).to_string(), text);
        }
    }

    // spec BUILTIN-5.1, BUILTIN-5.2: lookup finds a present number with its class and name, and
    // is None for a PF_Fixme gap.
    #[test]
    fn lookup_present_and_gap() {
        let makevectors = table::BuiltinNumber::new(1).builtin().unwrap();
        assert_eq!(makevectors.name, "makevectors");
        assert_eq!(makevectors.class, Class::Pure);
        assert!(table::BuiltinNumber::new(5).builtin().is_none());
    }
}

// ===== the state, output and world builtin bodies (BUILTIN-8 to BUILTIN-16, DIFF-7) =====

mod bodies {
    //! Tests of the class state, output and world builtins, the last with no map.
    //!
    //! Each builds a progs whose entry function calls one builtin, runs it through a
    //! [`qc_vm::Machine`] with [`MockBuiltins`] over a [`EngineState`], and checks the result,
    //! the edicts and the engine fixture. Each test cites the `builtins.md` or `differential.md`
    //! statement it pins.

    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::expect_used,
        clippy::arithmetic_side_effects,
        clippy::unwrap_in_result,
        reason = "test code: a failed unwrap, index, expect or overflow is a failed test"
    )]

    use super::vkquake;
    use crate::engine_state::{
        EngineState, MessageDest, Overflow, PlayedProtocol, PlayedServer, Precache, Unimplemented,
    };
    use crate::fte::parse::Words;
    use crate::system::tests::Given;
    use crate::system::{Host, MemorySystem};
    use crate::tokenize::TokenIndex;
    use crate::userinfo::{ClientInfo, ClientSlot};
    use crate::{BaseBuiltins, MockBuiltins, math};
    use qc_edict::system::{SYSTEM_GLOBALS, SystemDefs};
    use qc_edict::{EDICT_SYS_GLOBALS_END, EdictCapacity, EdictNumber};
    use qc_progs::opcode::Opcode;
    use qc_progs::{Function, Game, GameProfile, Progs, ProgsFile, Statement, write};
    use qc_types::{
        DefType, Etype, PROGS_OFS_PARM0, PROGS_OFS_RETURN, PROGS_PARM_SLOTS, Slot, ValueType,
    };
    use qc_vm::{
        Builtins as _, ErrorKind, Machine, NoObserver, RunError, ServerState, WatchChange,
        WatchType, WatchedBy,
    };

    /// A global slot holding the function value the entry's `CALL` calls: the first slot past
    /// the system globals (EDICT-2.1), so no builtin that writes one, such as `makevectors`
    /// writing `v_forward` (slots 59 to 61), overwrites it.
    const CALL_TARGET_SLOT: i32 = 92;
    /// The entity field slots the progs has (EDICT-3.3 minimum).
    const ENTITY_FIELDS: i32 = 105;

    /// A fixture that runs one builtin and gives access to the machine and engine after.
    struct Fixture {
        machine: Machine,
        builtins: MockBuiltins,
        progs_bytes: Vec<u8>,
    }

    /// Builds a progs whose entry (function 1) calls builtin `number` with `argc` arguments,
    /// then is done. Function 2 is the builtin (`first_statement = -number`). `strings` is the
    /// string table bytes (a leading NUL for the empty string); `numglobals` is at least 92.
    fn build_progs(number: u32, argc: u16, strings: Vec<u8>) -> Vec<u8> {
        build_named_progs(number, argc, strings, 0)
    }

    /// [`build_progs`] with the builtin's function named by the string at `s_name`.
    fn build_named_progs(number: u32, argc: u16, strings: Vec<u8>, s_name: i32) -> Vec<u8> {
        let mut globals = vec![Slot::ZERO; 128];
        globals[usize::try_from(CALL_TARGET_SLOT).unwrap()] = Slot::from_i32(2);

        let call_number = 51_u32.saturating_add(u32::from(argc));
        let call_op = u32::from(Opcode::from_number(call_number).unwrap().number());
        let statements = vec![
            Statement {
                op: call_op,
                a: CALL_TARGET_SLOT,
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
        let builtin_first = i32::try_from(number).unwrap().checked_neg().unwrap();
        let functions = vec![
            Function::default(),
            Function {
                first_statement: 0,
                ..Function::default()
            },
            Function {
                first_statement: builtin_first,
                s_name,
                ..Function::default()
            },
        ];
        let file = ProgsFile {
            entityfields: ENTITY_FIELDS,
            statements,
            functions,
            globals,
            strings,
            ..ProgsFile::default()
        };
        write(&file).unwrap()
    }

    // No spec statement: this pins the fixture, whose call target must lie outside every
    // system global (EDICT-2.1 lists them) so that a builtin's writes cannot redirect the call.
    #[test]
    fn the_call_target_slot_is_past_the_system_globals() {
        let slot = usize::try_from(CALL_TARGET_SLOT).unwrap();
        assert!(slot >= EDICT_SYS_GLOBALS_END, "{slot}");
        for var in SYSTEM_GLOBALS {
            let size = if var.etype == Etype::Vector { 3 } else { 1 };
            assert!(slot < var.slot || slot >= var.slot + size, "{}", var.name);
        }
    }

    /// A string table from a list of strings; returns the bytes and the offset of each.
    fn string_table(items: &[&str]) -> (Vec<u8>, Vec<i32>) {
        let mut bytes = vec![0_u8];
        let mut offsets = Vec::new();
        for item in items {
            offsets.push(i32::try_from(bytes.len()).unwrap());
            bytes.extend_from_slice(item.as_bytes());
            bytes.push(0);
        }
        while !bytes.len().is_multiple_of(4) {
            bytes.push(0);
        }
        (bytes, offsets)
    }

    impl Fixture {
        /// A fixture for builtin `number`, `argc` args, a string table, and `maxclients`.
        fn new(number: u32, argc: u16, strings: Vec<u8>, maxclients: usize) -> Self {
            Self::under(GameProfile::default(), number, argc, strings, maxclients)
        }

        /// [`Self::new`] for a program that `profile` runs.
        fn under(
            profile: GameProfile,
            number: u32,
            argc: u16,
            strings: Vec<u8>,
            maxclients: usize,
        ) -> Self {
            let progs_bytes = build_progs(number, argc, strings);
            let progs = Progs::read(&progs_bytes).unwrap();
            let capacity = EdictCapacity::ID;
            let machine = Machine::with_profile(&progs, maxclients, capacity, profile).unwrap();
            let mut engine = EngineState::new(profile, "test", 0, 1);
            engine.clients_active = vec![true; maxclients];
            Self {
                machine,
                builtins: MockBuiltins::with_engine(engine),
                progs_bytes,
            }
        }

        /// Sets the `n`th parameter slot (`OFS_PARM0 + 3n`) to `value`.
        fn set_parm(&mut self, n: u16, value: Slot) {
            let slot = i32::from(PROGS_OFS_PARM0) + i32::from(PROGS_PARM_SLOTS) * i32::from(n);
            self.machine.set_global(slot, value).unwrap();
        }

        /// Sets the `n`th parameter to a float.
        fn set_parm_f(&mut self, n: u16, value: f32) {
            self.set_parm(n, Slot::from_f32(value));
        }

        /// Sets the `n`th parameter to a vector (three slots).
        fn set_parm_v(&mut self, n: u16, value: [f32; 3]) {
            let base = i32::from(PROGS_OFS_PARM0) + i32::from(PROGS_PARM_SLOTS) * i32::from(n);
            for (i, c) in value.into_iter().enumerate() {
                self.machine
                    .set_global(base + i32::try_from(i).unwrap(), Slot::from_f32(c))
                    .unwrap();
            }
        }

        /// Sets the `n`th parameter to a raw i32 (a string, entity or field value).
        fn set_parm_i(&mut self, n: u16, value: i32) {
            self.set_parm(n, Slot::from_i32(value));
        }

        /// Sets an entity-value system global (`self`, `msg_entity`) to edict `number`.
        fn set_global_entity(&mut self, name: &str, number: i32) {
            let value = self.machine.edicts().edict_num(number).unwrap();
            let slot = i32::try_from(SystemDefs::QUAKE.global_by_name(name).unwrap().slot).unwrap();
            self.machine.set_global(slot, Slot::from(value)).unwrap();
        }

        /// Sets a scalar field of edict `number` to a float.
        fn set_field_f(&mut self, number: usize, name: &str, value: f32) {
            let slot = SystemDefs::QUAKE.field_by_name(name).unwrap().slot;
            self.machine
                .edicts_mut()
                .set_field(EdictNumber::new(number), slot, Slot::from_f32(value))
                .unwrap();
        }

        /// Sets a vector field of edict `number`.
        fn set_field_v(&mut self, number: usize, name: &str, value: [f32; 3]) {
            let slot = SystemDefs::QUAKE.field_by_name(name).unwrap().slot;
            for (i, c) in value.into_iter().enumerate() {
                self.machine
                    .edicts_mut()
                    .set_field(EdictNumber::new(number), slot + i, Slot::from_f32(c))
                    .unwrap();
            }
        }

        /// Reads a scalar field of edict `number` as a float.
        fn field_f(&self, number: usize, name: &str) -> f32 {
            let slot = SystemDefs::QUAKE.field_by_name(name).unwrap().slot;
            self.machine
                .edicts()
                .field(EdictNumber::new(number), slot)
                .unwrap()
                .as_f32()
        }

        /// Reads a scalar field of edict `number` as an i32.
        fn field_i(&self, number: usize, name: &str) -> i32 {
            let slot = SystemDefs::QUAKE.field_by_name(name).unwrap().slot;
            self.machine
                .edicts()
                .field(EdictNumber::new(number), slot)
                .unwrap()
                .as_i32()
        }

        /// Reads a vector field of edict `number`.
        fn field_v(&self, number: usize, name: &str) -> [f32; 3] {
            let slot = SystemDefs::QUAKE.field_by_name(name).unwrap().slot;
            [
                self.machine
                    .edicts()
                    .field(EdictNumber::new(number), slot)
                    .unwrap()
                    .as_f32(),
                self.machine
                    .edicts()
                    .field(EdictNumber::new(number), slot + 1)
                    .unwrap()
                    .as_f32(),
                self.machine
                    .edicts()
                    .field(EdictNumber::new(number), slot + 2)
                    .unwrap()
                    .as_f32(),
            ]
        }

        /// The return slot as a float.
        fn return_f(&self) -> f32 {
            self.machine
                .global(i32::from(PROGS_OFS_RETURN))
                .unwrap()
                .as_f32()
        }

        /// The return slot as an i32.
        fn return_i(&self) -> i32 {
            self.machine
                .global(i32::from(PROGS_OFS_RETURN))
                .unwrap()
                .as_i32()
        }

        /// Runs the builtin; returns `Ok` or the run error.
        fn run(&mut self, server: ServerState) -> Result<(), RunError> {
            let progs = Progs::read(&self.progs_bytes).unwrap();
            self.machine
                .execute_program(&progs, server, &mut self.builtins, &mut NoObserver, 1)
        }

        /// Runs the builtin, expecting success.
        fn run_ok(&mut self, server: ServerState) {
            self.run(server).expect("builtin succeeded");
        }

        /// Runs the builtin, expecting a failure with this message.
        fn run_err(&mut self, server: ServerState, message: &str) {
            let error = self.run(server).expect_err("builtin failed");
            assert_eq!(error.message(), message);
        }

        /// The engine state after the run.
        fn engine(&self) -> &EngineState {
            self.builtins.engine()
        }

        /// What the builtin printed on the console.
        fn printed(&self) -> String {
            String::from_utf8_lossy(&self.engine().console).into_owned()
        }

        /// The return slot as a vector (three slots).
        fn return_v(&self) -> [f32; 3] {
            let base = i32::from(PROGS_OFS_RETURN);
            [
                self.machine.global(base).unwrap().as_f32(),
                self.machine.global(base + 1).unwrap().as_f32(),
                self.machine.global(base + 2).unwrap().as_f32(),
            ]
        }

        /// A scalar system global by name, as a float.
        fn global_f(&self, name: &str) -> f32 {
            let slot = i32::try_from(SystemDefs::QUAKE.global_by_name(name).unwrap().slot).unwrap();
            self.machine.global(slot).unwrap().as_f32()
        }

        /// Sets an entity-value system global to raw bits.
        fn set_global_entity_raw(&mut self, name: &str, value: i32) {
            let slot = i32::try_from(SystemDefs::QUAKE.global_by_name(name).unwrap().slot).unwrap();
            self.machine
                .set_global(slot, Slot::from_i32(value))
                .unwrap();
        }

        /// Vector parameter `n` (`OFS_PARM0 + 3n`).
        fn parm_v(&self, n: u16) -> [f32; 3] {
            let slot = i32::from(PROGS_OFS_PARM0) + i32::from(PROGS_PARM_SLOTS) * i32::from(n);
            [0, 1, 2].map(|i| self.machine.global(slot + i).unwrap().as_f32())
        }

        /// A vector system global by name.
        fn sysglobal_v(&self, name: &str) -> [f32; 3] {
            let slot = i32::try_from(SystemDefs::QUAKE.global_by_name(name).unwrap().slot).unwrap();
            [
                self.machine.global(slot).unwrap().as_f32(),
                self.machine.global(slot + 1).unwrap().as_f32(),
                self.machine.global(slot + 2).unwrap().as_f32(),
            ]
        }

        /// Sets an integer field of edict `number`.
        fn set_field_i(&mut self, number: usize, name: &str, value: i32) {
            let slot = SystemDefs::QUAKE.field_by_name(name).unwrap().slot;
            self.machine
                .edicts_mut()
                .set_field(EdictNumber::new(number), slot, Slot::from_i32(value))
                .unwrap();
        }
    }

    /// Spawns edict `number` (clears its free flag) so field access and links work.
    fn in_use(fixture: &mut Fixture, number: usize) {
        fixture
            .machine
            .edicts_mut()
            .clear_edict(EdictNumber::new(number));
    }

    // ----- FTEBI: a program that FTEQW runs -----

    // spec FTEBI-4.7: `random` never gives 0 or 1, and its numbers say from where to where it goes
    #[test]
    fn ftes_random_gives_neither_end() {
        // Enough draws for each of the 32768 numbers of `rand` that the result is made from.
        const DRAWS: usize = 500_000;
        let drawn = |numbers: &[f32], draws: usize| {
            let argc = u16::try_from(numbers.len()).unwrap();
            let mut f = Fixture::under(super::fteqw(), 7, argc, vec![0], 0);
            for (n, number) in (0..).zip(numbers) {
                f.set_parm_f(n, *number);
            }
            let mut ends = [f32::INFINITY, f32::NEG_INFINITY];
            for _ in 0..draws {
                f.run_ok(ServerState::Active);
                let value = f.return_f();
                ends = [ends[0].min(value), ends[1].max(value)];
            }
            ends
        };
        let [least, most] = drawn(&[], DRAWS);
        assert!(least > 0.0 && least < 0.0001, "{least}");
        assert!(most < 1.0 && most > 0.9999, "{most}");
        let [least, most] = drawn(&[10.0], 1000);
        assert!(least > 0.0 && least < 1.0 && most > 9.0 && most < 10.0);
        let [least, most] = drawn(&[10.0, 20.0], 1000);
        assert!(least > 10.0 && least < 11.0 && most > 19.0 && most < 20.0);
    }

    // spec FTEBI-4.7: one number is the most that `random` goes to
    #[test]
    fn ftes_random_goes_up_to_a_number() {
        let mut part = Fixture::under(super::fteqw(), 7, 0, vec![0], 0);
        let mut whole = Fixture::under(super::fteqw(), 7, 1, vec![0], 0);
        whole.set_parm_f(0, 8.0);
        for _ in 0..10 {
            part.run_ok(ServerState::Active);
            whole.run_ok(ServerState::Active);
            assert!(super::same_bits(part.return_f() * 8.0, whole.return_f()));
        }
    }

    /// FTE's builtin that a program names `name`.
    fn named(name: &str, argc: u16, strings: Vec<u8>) -> Fixture {
        named_for(name, argc, strings, 0)
    }

    /// [`named`] in a game of `maxclients` players.
    fn named_for(name: &str, argc: u16, strings: Vec<u8>, maxclients: usize) -> Fixture {
        const NUMBER: u32 = 900;
        let mut f = Fixture::under(super::fteqw(), NUMBER, argc, strings, maxclients);
        let numbers = f.builtins.engine_mut().fte_numbers.as_mut().unwrap();
        assert!(numbers.remap(i32::try_from(NUMBER).unwrap(), name.as_bytes()));
        f
    }

    // spec FTEBI-5.2: an angle too large for 360 to change is given as it is, where FTE's never ends
    #[test]
    fn ftes_anglesub_ends_for_a_huge_angle() {
        for angle in [1e20, -1e20] {
            let mut f = named("anglesub", 2, vec![0]);
            f.set_parm_f(0, angle);
            f.run_ok(ServerState::Active);
            assert!(super::same_bits(f.return_f(), angle));
        }
    }

    // spec FTEBI-14.1: the time of the player's place, or UTC
    // spec FTEBI-14.2: clock 1 is the host's, in thousandths of a second
    #[test]
    fn a_program_reads_the_hosts_clocks() {
        let host = || Host::Given(std::rc::Rc::new(Given(MemorySystem::new(b"mod", &[]))));
        // 2001-09-09 01:46:40 UTC, in a place that is an hour ahead.
        for (is_local, time) in [(0.0, "01:46"), (1.0, "02:46")] {
            let mut f = named("strftime", 2, b"\0%H:%M\0".to_vec());
            f.builtins.engine_mut().host = host();
            f.set_parm_f(0, is_local);
            f.set_parm_i(1, 1);
            f.run_ok(ServerState::Active);
            let text = f.engine().strings.text(f.return_i());
            assert_eq!(text, Some(time.as_bytes()));
        }
        let mut f = named("gettime", 1, vec![0]);
        f.builtins.engine_mut().host = host();
        f.set_parm_f(0, 1.0);
        f.run_ok(ServerState::Active);
        assert!(super::same_bits(f.return_f(), 2.5));
    }

    // spec FTEBI-36.2: with no map, each client reads messages
    #[test]
    fn a_client_of_no_map_reads_messages() {
        let strings = b"\0DP_ENT_ALPHA\0".to_vec();
        let mut f = named_for("checkextension", 2, strings, 1);
        let client = Slot::from(f.machine.edicts().edict_num(1).unwrap());
        f.set_parm_i(0, 1);
        f.set_parm(1, client);
        f.run_ok(ServerState::Active);
        assert!(super::same_bits(f.return_f(), 1.0));
    }

    // spec FTEVM-22.2: with no map, a change of a watched word is a line on the console too
    #[test]
    fn a_change_is_told_of_with_no_map() {
        let mut f = named("setwatchpoint", 3, vec![0]);
        let progs = Progs::read(&f.progs_bytes).unwrap();
        let change = WatchChange {
            name: b"score".to_vec(),
            is: WatchType::Float,
            from: Slot::from_f32(1.0),
            to: Slot::from_f32(2.0),
            by: WatchedBy::Engine,
        };
        f.builtins.watched(&mut f.machine, &progs, &change);
        let console = String::from_utf8_lossy(&f.builtins.engine().console).into_owned();
        assert!(
            console.contains("\"score\" changed by engine from 1 to 2."),
            "{console}"
        );
    }

    // spec FTEBI-10.3: an empty separator is never found, and the others are
    #[test]
    fn ftes_empty_separator_cuts_nothing() {
        let mut f = named("tokenizebyseparator", 3, b"\0a,b\0,\0".to_vec());
        for (n, at) in [(0, 1), (1, 0), (2, 5)] {
            f.set_parm_i(n, at);
        }
        f.run_ok(ServerState::Active);
        assert!(super::same_bits(f.return_f(), 2.0));
    }

    // spec FTEBI-10.4: `argc` is the number of words the last text was cut into
    #[test]
    fn ftes_argc_counts_the_words() {
        let mut f = named("mvdargc", 0, vec![0]);
        f.builtins.engine_mut().keep_words(b"a b c", Words::Console);
        f.run_ok(ServerState::Active);
        assert!(super::same_bits(f.return_f(), 3.0));
    }

    // Not a statement: a buffer has zeros, and one of no bytes is the null string.
    #[test]
    fn ftes_createbuffer_gives_a_string() {
        for (size, is_given) in [(5, true), (0, false), (-1, false)] {
            let mut f = named("createbuffer", 1, vec![0]);
            f.set_parm_i(0, size);
            f.run_ok(ServerState::Active);
            assert_eq!(f.return_i() != 0, is_given, "{size}");
        }
    }

    // spec FTEBI-4.8: `min` and `max` of one number end the program
    #[test]
    fn ftes_min_and_max_take_two_numbers() {
        for number in [94, 95] {
            let mut f = Fixture::under(super::fteqw(), number, 1, vec![0], 0);
            let error = f.run(ServerState::Active).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("PF_min: must supply at least 2 floats"),
                "{error}"
            );
        }
    }

    // ----- BUILTIN-8: entities -----

    // spec BUILTIN-8.1: spawn allocates an edict and returns it.
    #[test]
    fn spawn_allocates_an_edict() {
        let mut f = Fixture::new(14, 0, vec![0], 0);
        let before = f.machine.edicts().num_edicts();
        f.run_ok(ServerState::Active);
        assert_eq!(f.machine.edicts().num_edicts(), before + 1);
        // The returned value names the new edict (number `before`).
        let value = f
            .machine
            .edicts()
            .edict_num(i32::try_from(before).unwrap())
            .unwrap();
        assert_eq!(f.return_i(), value.bits());
        assert_eq!(
            f.machine.edicts().is_free(EdictNumber::new(before)),
            Some(false)
        );
    }

    // spec BUILTIN-8.2: remove frees the edict, refusing nothing.
    #[test]
    fn remove_frees_the_edict() {
        let mut f = Fixture::new(15, 1, vec![0], 0);
        // num_edicts starts at 1 (world); grow it so edict 1 is in use.
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        in_use(&mut f, 1);
        let value = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, value.bits());
        f.run_ok(ServerState::Active);
        assert_eq!(f.machine.edicts().is_free(EdictNumber::new(1)), Some(true));
    }

    // spec BUILTIN-8.4: nextent returns the first non-free edict after e, else the world.
    #[test]
    fn nextent_skips_free_edicts() {
        let mut f = Fixture::new(47, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1, in use
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2, in use
        f.machine.edicts_mut().free(EdictNumber::new(1), 1.0); // free edict 1
        // nextent(world) starts at edict 1, which is free, so it reaches edict 2.
        f.set_parm_i(0, 0);
        f.run_ok(ServerState::Active);
        let e2 = f.machine.edicts().edict_num(2).unwrap();
        assert_eq!(f.return_i(), e2.bits());
    }

    // spec BUILTIN-8.3: find returns the first edict whose string field equals match.
    #[test]
    fn find_matches_a_string_field() {
        let (strings, offsets) = string_table(&["ab"]);
        let mut f = Fixture::new(18, 3, strings, 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2
        // classname (field slot 28) of edict 2 is "ab".
        let classname = SystemDefs::QUAKE.field_by_name("classname").unwrap().slot;
        f.machine
            .edicts_mut()
            .set_field(EdictNumber::new(2), classname, Slot::from_i32(offsets[0]))
            .unwrap();
        let world = f.machine.edicts().edict_num(0).unwrap();
        f.set_parm_i(0, world.bits()); // start
        f.set_parm_i(1, i32::try_from(classname).unwrap()); // field
        f.set_parm_i(2, offsets[0]); // match "ab"
        f.run_ok(ServerState::Active);
        let e2 = f.machine.edicts().edict_num(2).unwrap();
        assert_eq!(f.return_i(), e2.bits());
    }

    // spec BUILTIN-8.6: findradius chains the included edicts, newest first.
    #[test]
    fn findradius_chains_included_edicts() {
        let mut f = Fixture::new(22, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2
        for n in [1_usize, 2] {
            f.set_field_f(n, "solid", 1.0);
            f.set_field_v(n, "origin", [0.0, 0.0, 0.0]);
        }
        f.set_parm_v(0, [0.0, 0.0, 0.0]);
        f.set_parm_f(1, 100.0);
        f.run_ok(ServerState::Active);
        // The head is edict 2 (last included); its chain is edict 1; edict 1's chain is world.
        let e2 = f.machine.edicts().edict_num(2).unwrap();
        assert_eq!(f.return_i(), e2.bits());
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        let chain = SystemDefs::QUAKE.field_by_name("chain").unwrap().slot;
        assert_eq!(
            f.machine
                .edicts()
                .field(EdictNumber::new(2), chain)
                .unwrap()
                .as_i32(),
            e1.bits()
        );
        assert_eq!(
            f.machine
                .edicts()
                .field(EdictNumber::new(1), chain)
                .unwrap()
                .as_i32(),
            0
        );
    }

    // spec BUILTIN-8.7: setspawnparms of an edict outside 1..maxclients is a runtime error.
    #[test]
    fn setspawnparms_non_client_errors() {
        let mut f = Fixture::new(78, 1, vec![0], 1);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2, not a client slot
        in_use(&mut f, 2);
        let e2 = f.machine.edicts().edict_num(2).unwrap();
        f.set_parm_i(0, e2.bits());
        f.run_err(ServerState::Active, "Entity is not a client");
    }

    // ----- BUILTIN-9: placing -----

    // spec BUILTIN-9.1: setorigin sets origin and links (absmin = origin + mins - 1).
    #[test]
    fn setorigin_sets_and_links() {
        let mut f = Fixture::new(2, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_v(1, [1.0, 2.0, 3.0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.field_v(1, "origin"), [1.0, 2.0, 3.0]);
        // mins are 0, widen 1: absmin = origin - 1.
        assert_eq!(f.field_v(1, "absmin"), [0.0, 1.0, 2.0]);
    }

    // spec BUILTIN-9.2: setsize of backwards mins/maxs is a runtime error before writing.
    #[test]
    fn setsize_backwards_errors() {
        let mut f = Fixture::new(4, 3, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_v(1, [1.0, 0.0, 0.0]); // min
        f.set_parm_v(2, [0.0, 0.0, 0.0]); // max, backwards on x
        f.run_err(ServerState::Active, "backwards mins/maxs");
        assert_eq!(f.field_v(1, "mins"), [0.0, 0.0, 0.0]);
    }

    // spec BUILTIN-9.2: setsize sets mins, maxs, size and links.
    #[test]
    fn setsize_sets_fields() {
        let mut f = Fixture::new(4, 3, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_v(1, [-16.0, -16.0, -24.0]);
        f.set_parm_v(2, [16.0, 16.0, 32.0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.field_v(1, "mins"), [-16.0, -16.0, -24.0]);
        assert_eq!(f.field_v(1, "size"), [32.0, 32.0, 56.0]);
    }

    // spec BUILTIN-9.3: setmodel of a name not precached is a runtime error.
    #[test]
    fn setmodel_not_precached_errors() {
        let (strings, offsets) = string_table(&["progs/x.mdl"]);
        let mut f = Fixture::new(3, 2, strings, 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_i(1, offsets[0]);
        f.run_err(ServerState::Active, "no precache: progs/x.mdl\n");
    }

    // spec BUILTIN-9.4: setmodel sets model, modelindex and the .mdl bounds.
    #[test]
    fn setmodel_sets_bounds() {
        let (strings, offsets) = string_table(&["progs/x.mdl"]);
        let mut f = Fixture::new(3, 2, strings, 0);
        f.builtins
            .engine_mut()
            .precache(Precache::Model, "progs/x.mdl")
            .unwrap();
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_i(1, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.field_i(1, "model"), offsets[0]);
        assert_eq!(f.field_v(1, "mins"), [-16.0, -16.0, -16.0]);
        assert_eq!(f.field_v(1, "maxs"), [16.0, 16.0, 16.0]);
    }

    // ----- BUILTIN-10: precaching -----

    // spec BUILTIN-10.1: precache outside a spawn function (server active) is a runtime error.
    #[test]
    fn precache_sound_not_loading_errors() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        let mut f = Fixture::new(19, 1, strings, 0);
        f.set_parm_i(0, offsets[0]);
        f.run_err(
            ServerState::Active,
            "PF_Precache_*: Precache can only be done in spawn functions",
        );
    }

    // spec BUILTIN-10.2, BUILTIN-10.3: precache_sound returns s and adds it to the list.
    #[test]
    fn precache_sound_adds_and_returns() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        let mut f = Fixture::new(19, 1, strings, 0);
        f.set_parm_i(0, offsets[0]);
        f.run_ok(ServerState::Loading);
        assert_eq!(f.return_i(), offsets[0]);
        assert_eq!(
            f.engine().precache_index(Precache::Sound, "misc/x.wav"),
            Some(1)
        );
    }

    // spec BUILTIN-10.2: an empty string precache is the runtime error Bad string.
    #[test]
    fn precache_sound_bad_string() {
        let mut f = Fixture::new(19, 1, vec![0], 0);
        f.set_parm_i(0, 0); // the empty string at offset 0
        f.run_err(ServerState::Loading, "Bad string");
    }

    // spec LIMIT-6.2: precaching a new name into a full list is the runtime error
    // PF_precache_sound: overflow or PF_precache_model: overflow, id's PR_RunError
    #[test]
    fn a_full_precache_list_is_a_runtime_error() {
        for (number, message) in [
            (19, "PF_precache_sound: overflow"),
            (20, "PF_precache_model: overflow"),
        ] {
            let (strings, offsets) = string_table(&["misc/new"]);
            let mut f = Fixture::new(number, 1, strings, 0);
            let engine = f.builtins.engine_mut();
            let list = if number == 19 {
                &mut engine.sound_precache
            } else {
                &mut engine.model_precache
            };
            list.resize_with(256, || "taken".to_string());
            f.set_parm_i(0, offsets[0]);
            let error = f.run(ServerState::Loading).unwrap_err();
            assert_eq!(error.message(), message);
            assert!(matches!(error.kind, ErrorKind::Builtin { .. }), "{error:?}");
        }
    }

    // spec BUILTIN-10.5: precache_file returns s and does nothing, at any time.
    #[test]
    fn precache_file_returns_s() {
        let (strings, offsets) = string_table(&["maps/x.bsp"]);
        let mut f = Fixture::new(68, 1, strings, 0);
        f.set_parm_i(0, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_i(), offsets[0]);
    }

    // spec BUILTIN-10.6: precache_model2 behaves exactly as precache_model.
    #[test]
    fn precache_model2_adds() {
        let (strings, offsets) = string_table(&["progs/x.mdl"]);
        let mut f = Fixture::new(75, 1, strings, 0);
        f.set_parm_i(0, offsets[0]);
        f.run_ok(ServerState::Loading);
        assert_eq!(
            f.engine().precache_index(Precache::Model, "progs/x.mdl"),
            Some(2)
        );
    }

    // ----- BUILTIN-11: printing, commands, settings -----

    // spec BUILTIN-11.4: stuffcmd to a non-client is the runtime error Parm 0 not a client.
    #[test]
    fn stuffcmd_non_client_errors() {
        let (strings, offsets) = string_table(&["cmd\n"]);
        let mut f = Fixture::new(21, 2, strings, 1);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2, not a client
        in_use(&mut f, 2);
        let e2 = f.machine.edicts().edict_num(2).unwrap();
        f.set_parm_i(0, e2.bits());
        f.set_parm_i(1, offsets[0]);
        f.run_err(ServerState::Active, "Parm 0 not a client");
    }

    // spec BUILTIN-11.5: localcmd appends s to the command buffer.
    #[test]
    fn localcmd_appends() {
        let (strings, offsets) = string_table(&["quit\n"]);
        let mut f = Fixture::new(46, 1, strings, 0);
        f.set_parm_i(0, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().command_buffer, b"quit\n");
    }

    // spec FTEVM-20.2: when the program returns to the engine, a text it no longer names is freed
    #[test]
    fn a_text_is_freed_when_the_program_returns() {
        let mut f = Fixture::under(super::fteqw(), 26, 1, vec![0; 4], 1);
        let mut values = Vec::new();
        for _ in 0..600 {
            f.run_ok(ServerState::Active);
            values.push(f.return_i());
        }
        assert_eq!(f.engine().strings.text(values[0]), None);
        assert_eq!(f.engine().strings.text(values[599]), Some(&b"0"[..]));
    }

    // spec FTEBI-9.1: `memrealloc` of address 0 is `memalloc`
    #[test]
    fn a_resize_of_no_block_is_a_new_block() {
        let mut f = Fixture::under(super::fteqw(), 500, 2, vec![0; 4], 1);
        let numbers = f.builtins.engine_mut().fte_numbers.as_mut().unwrap();
        assert!(numbers.remap(500, b"memrealloc"));
        f.set_parm_i(1, 8);
        f.run_ok(ServerState::Active);
        assert_eq!(f.printed(), "");
        let first = f.return_i();
        assert!(first > 0);
        f.set_parm_i(0, first);
        f.run_ok(ServerState::Active);
        assert_ne!(f.return_i(), first, "a new block takes the old one's bytes");
    }

    // spec FTEBI-9.1: what `memfree` prints for an address that is not a block's
    // spec FTEVM-25.3: the 8 bytes before the address are in memory or not
    #[test]
    fn memfree_says_what_is_wrong_with_an_address() {
        let mut f = Fixture::under(super::fteqw(), 385, 1, b"\0ab\0\0\0\0\0".to_vec(), 1);
        let used = f.machine.memory_end(0);
        let double = "PR_memfree: pointer lacks marker - double-freed?\n".to_owned();
        let outside = |address, end| {
            format!("PF_memfree: pointer invalid - out of range ({address:x} >= {end:x})\n")
        };
        let empty = "PF_memfree: unable to free the non-null empty string constant at 4\n";
        let mut free = |address: u32| {
            f.set_parm_i(0, address.cast_signed());
            f.run_ok(ServerState::Active);
            f.printed()
        };
        assert_eq!(free(0), "");
        assert_eq!(free(1), outside(1, used));
        assert_eq!(free(4), empty);
        assert_eq!(free(used + 7), double);
        assert_eq!(free(used + 8), outside(used + 8, used));
        assert_eq!(free(0x4000_0010), outside(0x4000_0010, used), "no heap yet");
        f.machine.allocate(1).unwrap();
        assert_eq!(f.machine.memory_end(0), used);
        assert_eq!(f.machine.memory_end(0x4000_0010), 0x4000_0000 + 64 + 4);
    }

    // spec BUILTIN-16.5: `eprint` of a freed edict prints that it is free
    #[test]
    fn eprint_of_a_free_edict() {
        let mut f = Fixture::new(31, 1, vec![0; 4], 1);
        let edict = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm(0, Slot::from(edict));
        f.run_ok(ServerState::Active);
        assert_eq!(f.printed(), "\nEDICT 1:\n");
        f.machine.edicts_mut().free(EdictNumber::new(1), 1.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.printed(), "FREE\n");
    }

    // spec FTEVM-19.1: FTE's number types are types to FTE alone
    #[test]
    fn a_number_type_of_ftes_is_no_type_of_ids() {
        for (profile, wanted) in [
            (GameProfile::default(), ValueType::Other(8)),
            (super::fteqw(), ValueType::from(DefType::Unknown(8))),
        ] {
            let f = Fixture::under(profile, 31, 1, vec![0; 4], 1);
            let progs = Progs::read(&f.progs_bytes).unwrap();
            let printer = crate::EdictPrinter {
                machine: &f.machine,
                progs: &progs,
                strings: &f.engine().strings,
            };
            assert_eq!(printer.value_type(DefType::Unknown(8)), wanted);
        }
        assert_ne!(ValueType::from(DefType::Unknown(8)), ValueType::Other(8));
    }

    // spec QW-3.9: QuakeWorld's changelevel adds a `map` command, once a level
    #[test]
    fn quakeworlds_changelevel_is_a_map_command() {
        let (strings, offsets) = string_table(&["e1m2"]);
        let mut f = Fixture::new(70, 1, strings, 1);
        let quakeworld = GameProfile::own(Game::QuakeWorld);
        f.builtins = MockBuiltins::with_engine(EngineState::new(quakeworld, "test", 0, 1));
        f.set_parm_i(0, offsets[0]);
        f.run_ok(ServerState::Active);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().command_buffer, b"map e1m2\n");
    }

    // spec BUILTIN-11.6: changelevel records it and appends; a second one does nothing.
    #[test]
    fn changelevel_once() {
        let (strings, offsets) = string_table(&["e1m2"]);
        let mut f = Fixture::new(70, 1, strings, 0);
        f.set_parm_i(0, offsets[0]);
        f.run_ok(ServerState::Active);
        assert!(f.engine().changelevel_issued);
        assert_eq!(f.engine().command_buffer, b"changelevel e1m2\n");
    }

    // spec BUILTIN-11.7: cvar returns the setting's value, or 0 for an unknown name.
    #[test]
    fn cvar_reads_a_setting() {
        let (strings, offsets) = string_table(&["skill", "nope"]);
        let mut f = Fixture::new(45, 1, strings, 0);
        f.builtins.engine_mut().cvars.set("skill", "2.5");
        f.set_parm_i(0, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 2.5);
        // An unknown name reads 0.
        let mut f2 = Fixture::new(45, 1, string_table(&["nope"]).0, 0);
        f2.set_parm_i(0, string_table(&["nope"]).1[0]);
        f2.run_ok(ServerState::Active);
        assert_eq!(f2.return_f(), 0.0);
    }

    // spec BUILTIN-11.8: cvar_set sets a known setting and leaves an unknown one unchanged.
    #[test]
    fn cvar_set_sets_a_setting() {
        let (strings, offsets) = string_table(&["skill", "3"]);
        let mut f = Fixture::new(72, 2, strings, 0);
        f.set_parm_i(0, offsets[0]);
        f.set_parm_i(1, offsets[1]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().cvars.text("skill"), Some("3"));
    }

    // ----- BUILTIN-12: sounds, particles, lightstyles, statics -----

    // spec BUILTIN-12.1: a volume outside 0..255 is a fatal error.
    #[test]
    fn sound_bad_volume() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        let mut f = Fixture::new(8, 5, strings, 0);
        f.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        f.set_parm_f(1, 0.0); // channel
        f.set_parm_i(2, offsets[0]); // sample
        f.set_parm_f(3, 2.0); // volume * 255 = 510, out of range
        f.set_parm_f(4, 1.0); // attenuation
        f.run_err(ServerState::Active, "SV_StartSound: volume = 510");
    }

    // spec BUILTIN-12.3: a valid sound appends bytes to the unreliable datagram.
    #[test]
    fn sound_appends_to_datagram() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        let mut f = Fixture::new(8, 5, strings, 0);
        f.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_f(1, 0.0);
        f.set_parm_i(2, offsets[0]);
        f.set_parm_f(3, 1.0);
        f.set_parm_f(4, 1.0);
        f.run_ok(ServerState::Active);
        assert!(f.engine().buffers.unreliable > 0);
    }

    // spec BUILTIN-12.6: lightstyle of a style outside 0..63 is invalid lightstyle.
    #[test]
    fn lightstyle_out_of_range() {
        let (strings, offsets) = string_table(&["a"]);
        let mut f = Fixture::new(35, 2, strings, 0);
        f.set_parm_f(0, 64.0);
        f.set_parm_i(1, offsets[0]);
        f.run_err(ServerState::Active, "invalid lightstyle");
    }

    // spec BUILTIN-12.6: lightstyle stores the value.
    #[test]
    fn lightstyle_stores() {
        let (strings, offsets) = string_table(&["mmnn"]);
        let mut f = Fixture::new(35, 2, strings, 0);
        f.set_parm_f(0, 3.0);
        f.set_parm_i(1, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().lightstyles[3].as_deref(), Some("mmnn"));
    }

    // spec BUILTIN-12.8: makestatic appends to the signon buffer and frees e.
    #[test]
    fn makestatic_frees_e() {
        let mut f = Fixture::new(69, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        // model field 0 means the empty model (index 0), which is allowed.
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.run_ok(ServerState::Active);
        assert!(f.engine().buffers.signon > 0);
        assert_eq!(f.machine.edicts().is_free(EdictNumber::new(1)), Some(true));
    }

    // ----- BUILTIN-13: network messages -----

    // spec BUILTIN-13.1: a bad destination is WriteDest: bad destination.
    #[test]
    fn write_bad_destination() {
        let mut f = Fixture::new(52, 2, vec![0], 0);
        f.set_parm_f(0, 5.0); // no such destination
        f.set_parm_f(1, 1.0);
        f.run_err(ServerState::Active, "WriteDest: bad destination");
    }

    // spec BUILTIN-13.2: WriteLong appends four bytes to the chosen buffer.
    #[test]
    fn write_long_four_bytes() {
        let mut f = Fixture::new(55, 2, vec![0], 0);
        f.set_parm_f(0, 0.0); // MSG_BROADCAST
        f.set_parm_f(1, 1.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.unreliable, 4);
    }

    // spec BUILTIN-13.1: MSG_ONE to a non-client is WriteDest: not a client.
    #[test]
    fn write_one_non_client() {
        let mut f = Fixture::new(52, 2, vec![0], 1);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2
        in_use(&mut f, 2);
        f.set_global_entity("msg_entity", 2); // not a client slot
        f.set_parm_f(0, 1.0); // MSG_ONE
        f.set_parm_f(1, 1.0);
        f.run_err(ServerState::Active, "WriteDest: not a client");
    }

    // spec BUILTIN-2.10: WriteString reads the destination before the string.
    #[test]
    fn write_string_bad_destination_first() {
        let mut f = Fixture::new(58, 2, vec![0], 0);
        f.set_parm_f(0, 5.0); // bad destination
        f.set_parm_i(1, 0x0100_0000); // also a bad string
        f.run_err(ServerState::Active, "WriteDest: bad destination");
    }

    // ----- BUILTIN-16: errors -----

    // spec BUILTIN-16.1: error raises a failure carrying the joined text.
    #[test]
    fn error_carries_text() {
        let (strings, offsets) = string_table(&["boom"]);
        let mut f = Fixture::new(10, 1, strings, 0);
        f.set_parm_i(0, offsets[0]);
        f.run_err(ServerState::Active, "boom");
    }

    // spec RRE-1.9: with a localization loaded, error carries the localized and formatted
    // text, and WriteString counts the localized string's bytes
    // spec RRE-1.6: with none, it carries the key as it is
    #[test]
    fn error_and_write_string_are_localized_with_a_file_loaded() {
        use crate::localization::Localization;
        let (strings, offsets) = string_table(&["$qc_boom", "x"]);
        let table = Localization::loc_load_file(b"qc_boom = \"It went {}\"\n");
        let mut f = Fixture::new(10, 2, strings.clone(), 0);
        f.set_parm_i(0, offsets[0]);
        f.set_parm_i(1, offsets[1]);
        f.run_err(ServerState::Active, "$qc_boomx");
        let mut f = Fixture::new(10, 2, strings.clone(), 0);
        f.builtins.engine_mut().localization = table.clone();
        f.set_parm_i(0, offsets[0]);
        f.set_parm_i(1, offsets[1]);
        f.run_err(ServerState::Active, "It went x");
        let mut f = Fixture::new(58, 2, strings, 0);
        f.builtins.engine_mut().localization = table;
        f.set_parm_f(0, 0.0); // MSG_BROADCAST
        f.set_parm_i(1, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.unreliable, 11); // "It went {}" + NUL
    }

    // spec BUILTIN-16.2: objerror frees self and carries the joined text.
    #[test]
    fn objerror_frees_self() {
        let (strings, offsets) = string_table(&["oops"]);
        let mut f = Fixture::new(11, 1, strings, 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        f.set_global_entity("self", 1);
        f.set_parm_i(0, offsets[0]);
        f.run_err(ServerState::Active, "oops");
        assert_eq!(f.machine.edicts().is_free(EdictNumber::new(1)), Some(true));
    }

    // spec BUILTIN-3.2: error and objerror are host errors: they reach the VM as one and leave
    // the call depth where they raised it, here the entry function's 1.
    #[test]
    fn error_and_objerror_are_host_errors_that_keep_the_depth() {
        for number in [10_u32, 11] {
            let (strings, offsets) = string_table(&["deep"]);
            let mut f = Fixture::new(number, 1, strings, 0);
            f.set_parm_i(0, offsets[0]);
            let error = f.run(ServerState::Active).expect_err("host error");
            assert_eq!(
                error.kind,
                qc_vm::ErrorKind::Host {
                    message: "deep".to_owned()
                }
            );
            assert_eq!(f.machine.depth(), 1, "builtin {number}");
        }
    }

    // spec BUILTIN-3.3: break is a fatal error, which reaches the VM as one and leaves the depth.
    // spec BUILTIN-3.1: a builtin's runtime error resets the depth to 0, as PR_RunError does.
    #[test]
    fn fatal_and_runtime_builtin_errors_keep_their_class() {
        let mut fatal = Fixture::new(6, 0, vec![0], 0);
        let error = fatal.run(ServerState::Active).expect_err("fatal error");
        assert!(error.kind.is_fatal());
        assert_eq!(fatal.machine.depth(), 1);

        let mut runtime = Fixture::new(5, 0, vec![0], 0);
        let error = runtime.run(ServerState::Active).expect_err("runtime error");
        assert_eq!(
            error.kind,
            qc_vm::ErrorKind::Builtin {
                message: "unimplemented bulitin".to_owned()
            }
        );
        assert_eq!(runtime.machine.depth(), 0);
    }

    // ----- BUILTIN-2: argument checks (the DIFF-6.6 messages) -----

    // spec BUILTIN-2.7: an entity value that names no edict is invalid entity.
    #[test]
    fn invalid_entity_message() {
        let mut f = Fixture::new(47, 1, vec![0], 0); // nextent
        f.set_parm_i(0, 3); // 3 is not a whole edict (edict_size is 516), names no edict
        f.run_err(ServerState::Active, "invalid entity");
    }

    // spec BUILTIN-2.5: a string value neither in the table nor an engine string is invalid
    // string.
    #[test]
    fn invalid_string_message() {
        let mut f = Fixture::new(23, 1, vec![0], 0); // bprint
        f.set_parm_i(0, 0x0100_0000); // far outside the one-byte string table
        f.run_err(ServerState::Active, "invalid string");
    }

    // spec BUILTIN-8.3: a field index outside the progs' fields is invalid field.
    #[test]
    fn invalid_field_message() {
        let (strings, offsets) = string_table(&["x"]);
        let mut f = Fixture::new(18, 3, strings, 0); // find
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1, so find examines it
        let world = f.machine.edicts().edict_num(0).unwrap();
        f.set_parm_i(0, world.bits());
        f.set_parm_i(1, 500); // 500 >= entityfields (105): invalid field
        f.set_parm_i(2, offsets[0]);
        f.run_err(ServerState::Active, "invalid field");
    }

    // spec BUILTIN-2.4: an entity at or above num_edicts is NUM_FOR_EDICT: bad pointer.
    #[test]
    fn num_for_edict_bad_pointer() {
        let mut f = Fixture::new(47, 1, vec![0], 0); // nextent reads with G_EDICTNUM
        // edict 10 is a whole edict but at/above num_edicts (1): the fatal error.
        let value = 10 * f.machine.edicts().layout().edict_size();
        f.set_parm_i(0, value);
        f.run_err(ServerState::Active, "NUM_FOR_EDICT: bad pointer");
    }

    // ----- DIFF-7: world builtins -----

    // spec DIFF-7.1: traceline hits nothing; trace_endpos is a copy of PARM1.
    #[test]
    fn traceline_writes_trace_globals() {
        let mut f = Fixture::new(16, 4, vec![0], 0);
        f.set_parm_v(0, [1.0, 2.0, 3.0]);
        f.set_parm_v(1, [4.0, 5.0, 6.0]);
        f.set_parm_f(2, 0.0);
        f.set_parm_i(3, 0); // forent: the world
        f.run_ok(ServerState::Active);
        let endpos = SystemDefs::QUAKE
            .global_by_name("trace_endpos")
            .unwrap()
            .slot;
        let slot = i32::try_from(endpos).unwrap();
        assert_eq!(f.machine.global(slot).unwrap().as_f32(), 4.0);
        assert_eq!(f.machine.global(slot + 1).unwrap().as_f32(), 5.0);
        let frac = SystemDefs::QUAKE
            .global_by_name("trace_fraction")
            .unwrap()
            .slot;
        assert_eq!(
            f.machine
                .global(i32::try_from(frac).unwrap())
                .unwrap()
                .as_f32(),
            1.0
        );
    }

    // spec DIFF-7.2: pointcontents returns -1.
    #[test]
    fn pointcontents_returns_empty() {
        let mut f = Fixture::new(41, 1, vec![0], 0);
        f.set_parm_v(0, [0.0, 0.0, -1.0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), -1.0);
    }

    // spec DIFF-7.4: checkbottom returns 1; aim returns a copy of v_forward.
    #[test]
    fn checkbottom_returns_one() {
        let mut f = Fixture::new(40, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 1.0);
    }

    // spec DIFF-7.5: droptofloor links self, sets FL_ONGROUND and groundentity, returns 1.
    #[test]
    fn droptofloor_sets_onground() {
        let mut f = Fixture::new(34, 0, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        f.set_field_f(1, "flags", 1.0);
        f.set_field_v(1, "origin", [0.0, 0.0, 100.0]);
        f.set_global_entity("self", 1);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 1.0);
        // flags 1 | FL_ONGROUND (512) = 513.
        assert_eq!(f.field_f(1, "flags"), 513.0);
        assert_eq!(f.field_i(1, "groundentity"), 0);
        // origin unchanged; absmin z = 100 + 0 - 1 = 99.
        assert_eq!(f.field_v(1, "origin")[2], 100.0);
        assert_eq!(f.field_v(1, "absmin")[2], 99.0);
    }

    // spec DIFF-7.7: walkmove without a movement flag returns 0 and moves nothing.
    #[test]
    fn walkmove_without_flags() {
        let mut f = Fixture::new(32, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 4096.0); // no FL_ONGROUND/FL_FLY/FL_SWIM
        f.set_field_v(1, "origin", [10.0, 20.0, 30.0]);
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 0.0);
        f.set_parm_f(1, 10.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 0.0);
        assert_eq!(f.field_v(1, "origin"), [10.0, 20.0, 30.0]);
    }

    // spec DIFF-7.6, DIFF-7.7: walkmove on the ground steps in x and y and returns 1.
    #[test]
    fn walkmove_steps() {
        let mut f = Fixture::new(32, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 512.0); // FL_ONGROUND
        f.set_field_v(1, "origin", [10.0, 20.0, 30.0]);
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 180.0); // yaw
        f.set_parm_f(1, 10.0); // dist
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 1.0);
        // yaw 180 by 10 moves x by -10: from 10 to 0 (the sine's residue is below a float
        // step at y=20).
        assert_eq!(f.field_v(1, "origin")[0], 0.0);
        assert_eq!(f.field_v(1, "origin")[1], 20.0);
    }

    // spec DIFF-7.6: the walkmove step rounds its angle to f32 before cosine and sine, as id's
    // PF_walkmove keeps the yaw in a float. A 360-degree yaw by 10 gives id's f32-rounded
    // move_y, bits 0x35eaac7a (about 1.748e-6), not the f64 path's 0xa7307d7e (about -2.449e-15);
    // with origin_y 0 the new origin_y carries that residue bit for bit.
    #[test]
    fn walkmove_full_yaw_rounds_to_f32() {
        let mut f = Fixture::new(32, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 512.0); // FL_ONGROUND
        f.set_field_v(1, "origin", [10.0, 0.0, 30.0]);
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 360.0); // yaw
        f.set_parm_f(1, 10.0); // dist
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 1.0);
        let origin = f.field_v(1, "origin");
        // move_x = (f32)(cos(f32-radians) * 10) = 10; origin_x 10 + 10 = 20.
        assert_eq!(origin[0].to_bits(), 0x41a0_0000); // 20.0
        // move_y = (f32)(sin(f32-radians) * 10), bits 0x35eaac7a; origin_y 0 + that.
        assert_eq!(origin[1].to_bits(), 0x35ea_ac7a);
        assert_eq!(origin[2], 30.0); // origin_z is not written.
    }

    // spec DIFF-7.8: movetogoal without a movement flag writes 0 to RETURN.
    #[test]
    fn movetogoal_without_flags() {
        let mut f = Fixture::new(67, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 0.0);
        f.set_field_v(1, "origin", [10.0, 20.0, 30.0]);
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 8.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 0.0);
        assert_eq!(f.field_v(1, "origin"), [10.0, 20.0, 30.0]);
    }

    // spec BUILTIN-13.1, DIFF-6.5: each message destination counts into its own buffer:
    // MSG_BROADCAST the unreliable datagram, MSG_ALL the reliable one, MSG_INIT the signon
    // buffer, and MSG_ONE into none of them.
    // spec BUILTIN-4.4: a typed engine-only error reports its builtin's number and name.
    #[test]
    fn message_dest_variants() {
        let sizes = |dest: MessageDest| {
            let mut engine = EngineState::new(GameProfile::default(), "start", 0, 1);
            assert_eq!(engine.append_message(dest, 3), Ok(()));
            let b = &engine.buffers;
            (b.unreliable, b.reliable, b.signon)
        };
        assert_eq!(sizes(MessageDest::Broadcast), (3, 0, 0));
        assert_eq!(sizes(MessageDest::All), (0, 3, 0));
        assert_eq!(sizes(MessageDest::Init), (0, 0, 3));
        assert_eq!(sizes(MessageDest::One), (0, 0, 0));
    }

    // ----- BUILTIN-6, BUILTIN-7: the pure math and string builtins through dispatch -----

    // spec BUILTIN-6.1: makevectors writes v_forward, v_right and v_up; zero angles give
    // forward '1 0 -0'. Driving it through the dispatcher pins the body against a no-op.
    #[test]
    fn makevectors_writes_system_vectors() {
        let mut f = Fixture::new(1, 1, vec![0], 0);
        f.set_parm_v(0, [0.0, 0.0, 0.0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.sysglobal_v("v_forward"), [1.0, 0.0, -0.0]);
        assert_eq!(f.sysglobal_v("v_right"), [0.0, -1.0, -0.0]);
        assert_eq!(f.sysglobal_v("v_up"), [0.0, 0.0, 1.0]);
    }

    // spec BUILTIN-6.6: random draws from the random source and returns (r & 0x7fff)/0x7fff; the
    // returned value is the first draw of the seeded source, in 0..=1.
    #[test]
    fn random_returns_a_draw() {
        let mut f = Fixture::new(7, 0, vec![0], 0);
        f.run_ok(ServerState::Active);
        let r = f.return_f();
        assert!((0.0..=1.0).contains(&r));
        // A second machine with the same seed draws the same first value.
        let mut f2 = Fixture::new(7, 0, vec![0], 0);
        f2.run_ok(ServerState::Active);
        assert_eq!(r, f2.return_f());
    }

    // spec BUILTIN-6.2, BUILTIN-6.3: vlen returns the length; normalize returns the unit vector.
    #[test]
    fn vlen_and_normalize_through_dispatch() {
        let mut f = Fixture::new(12, 1, vec![0], 0);
        f.set_parm_v(0, [3.0, 4.0, 0.0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 5.0);

        let mut g = Fixture::new(9, 1, vec![0], 0);
        g.set_parm_v(0, [3.0, 4.0, 0.0]);
        g.run_ok(ServerState::Active);
        assert_eq!(g.return_v(), [0.6, 0.8, 0.0]);
    }

    // spec BUILTIN-6.4, BUILTIN-6.5: vectoyaw returns the yaw; vectoangles returns 'pitch yaw 0'.
    #[test]
    fn vectoyaw_and_vectoangles_through_dispatch() {
        let mut f = Fixture::new(13, 1, vec![0], 0);
        f.set_parm_v(0, [0.0, 1.0, 0.0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 90.0);

        let mut g = Fixture::new(51, 1, vec![0], 0);
        g.set_parm_v(0, [0.0, 0.0, 1.0]);
        g.run_ok(ServerState::Active);
        assert_eq!(g.return_v(), [90.0, 0.0, 0.0]);
    }

    // spec BUILTIN-6.7, BUILTIN-6.8: rint, floor, ceil and fabs each return their value, so a
    // body replaced with Ok(()) (leaving RETURN unchanged) is caught.
    #[test]
    fn rint_floor_ceil_fabs_through_dispatch() {
        let cases = [
            (36u32, 2.5f32, 3.0f32),
            (37, 2.7, 2.0),
            (38, 2.2, 3.0),
            (43, -4.5, 4.5),
        ];
        for (number, input, expected) in cases {
            let mut f = Fixture::new(number, 1, vec![0], 0);
            // Poison RETURN with a different value so an untouched slot fails the assertion.
            f.machine
                .set_global(i32::from(PROGS_OFS_RETURN), Slot::from_f32(-123.0))
                .unwrap();
            f.set_parm_f(0, input);
            f.run_ok(ServerState::Active);
            assert_eq!(f.return_f(), expected, "builtin {number}");
        }
    }

    // spec BUILTIN-7.1, BUILTIN-7.4: ftos writes its text to the engine temp buffer and returns
    // the buffer value; the resolved text is the decimal form. vtos does the same for a vector.
    #[test]
    fn ftos_and_vtos_through_dispatch() {
        let mut f = Fixture::new(26, 1, vec![0], 0);
        f.set_parm_f(0, 5.0);
        f.run_ok(ServerState::Active);
        let value = f.return_i();
        assert!(value < 0, "ftos returns an engine-string value");
        assert_eq!(f.engine().strings.text(value), Some(b"5".as_slice()));

        let mut g = Fixture::new(27, 1, vec![0], 0);
        g.set_parm_v(0, [1.0, 2.0, 3.5]);
        g.run_ok(ServerState::Active);
        let gv = g.return_i();
        assert_eq!(
            g.engine().strings.text(gv),
            Some("'  1.0   2.0   3.5'".as_bytes())
        );
    }

    // spec BUILTIN-16.4: traceon sets the VM's trace flag and traceoff clears it; the run
    // clears it only when it starts (VM-2.3), so it is still set after a traceon run
    #[test]
    fn traceon_sets_and_traceoff_clears_the_trace_flag() {
        let mut on = Fixture::new(29, 0, vec![0], 0);
        on.run_ok(ServerState::Active);
        assert!(on.machine.tracing());
        let mut off = Fixture::new(30, 0, vec![0], 0);
        off.machine.set_tracing(true);
        off.run_ok(ServerState::Active);
        assert!(!off.machine.tracing());
    }

    // spec BUILTIN-16.4: traceoff clears the flag traceon set earlier in the same run
    #[test]
    fn traceoff_clears_a_flag_traceon_set_in_the_run() {
        let mut globals = vec![Slot::ZERO; 128];
        globals[usize::try_from(CALL_TARGET_SLOT).unwrap()] = Slot::from_i32(2);
        globals[usize::try_from(CALL_TARGET_SLOT + 1).unwrap()] = Slot::from_i32(3);
        let call = |slot: i32| Statement {
            op: u32::from(Opcode::Call0.number()),
            a: slot,
            b: 0,
            c: 0,
        };
        let done = Statement {
            op: u32::from(Opcode::Done.number()),
            a: 0,
            b: 0,
            c: 0,
        };
        let builtin = |number: i32| Function {
            first_statement: -number,
            ..Function::default()
        };
        let file = ProgsFile {
            entityfields: ENTITY_FIELDS,
            statements: vec![call(CALL_TARGET_SLOT), call(CALL_TARGET_SLOT + 1), done],
            functions: vec![
                Function::default(),
                Function::default(),
                builtin(29),
                builtin(30),
            ],
            globals,
            strings: vec![0],
            ..ProgsFile::default()
        };
        let bytes = write(&file).unwrap();
        let progs = Progs::read(&bytes).unwrap();
        let mut machine = Machine::new(&progs, 1).unwrap();
        let mut builtins = MockBuiltins::default();
        machine
            .execute_program(
                &progs,
                ServerState::Active,
                &mut builtins,
                &mut NoObserver,
                1,
            )
            .unwrap();
        assert!(!machine.tracing());
    }

    // spec BUILTIN-2.7: G_EDICT accepts any whole edict value, so setorigin of edict 600, past
    // the edict array (EDICT-1.4), reaches the origin write, which has no edict to write
    #[test]
    fn a_vector_write_past_the_edicts_is_an_error() {
        let mut f = Fixture::new(2, 2, vec![0], 0);
        let past = 600 * f.machine.edicts().layout().edict_size();
        f.set_parm_i(0, past);
        f.set_parm_v(1, [1.0, 2.0, 3.0]);
        f.run_err(ServerState::Active, "no vector field origin");
    }

    // spec BUILTIN-16.5: coredump prints every edict and eprint one, and eprint's e goes
    // through NUM_FOR_EDICT, so an edict at or above num_edicts is the fatal bad pointer
    #[test]
    fn coredump_and_eprint_print_edicts() {
        let world = "\nEDICT 0:\n";
        let mut dump = Fixture::new(28, 0, vec![0], 0);
        dump.run_ok(ServerState::Active);
        assert_eq!(dump.printed(), format!("1 entities\n{world}"));
        let mut print = Fixture::new(31, 1, vec![0], 0);
        print.set_parm_i(0, 0);
        print.run_ok(ServerState::Active);
        assert_eq!(print.printed(), world);
        let mut past = Fixture::new(31, 1, vec![0], 0);
        let value = 10 * past.machine.edicts().layout().edict_size();
        past.set_parm_i(0, value);
        past.run_err(ServerState::Active, "NUM_FOR_EDICT: bad pointer");
    }

    /// A run of builtin `number`, called through a function named `name`, under
    /// `profile`.
    fn run_profiled(number: u32, name: &str, profile: GameProfile) -> Result<(), RunError> {
        let (strings, offsets) = string_table(&[name]);
        let bytes = build_named_progs(number, 0, strings, offsets[0]);
        let progs = Progs::read(&bytes).unwrap();
        let mut machine = Machine::new(&progs, 0).unwrap();
        let engine = EngineState::new(profile, "test", 0, 1);
        let mut builtins = MockBuiltins::with_engine(engine);
        machine.execute_program(
            &progs,
            ServerState::Active,
            &mut builtins,
            &mut NoObserver,
            1,
        )
    }

    // spec BUILTIN-4.4: a builtin that needs the map is unimplemented in `BaseBuiltins`, so a
    // server that forgets one fails instead of answering for an empty map
    #[test]
    fn the_mocked_builtins_are_not_in_the_base() {
        let quake = [16, 17, 32, 34, 40, 41, 44, 67].map(|n| (n, GameProfile::default()));
        let extensions = [90, 478].map(|n| (n, vkquake()));
        for (number, profile) in quake.into_iter().chain(extensions) {
            let (strings, offsets) = string_table(&["mocked"]);
            let bytes = build_named_progs(number, 0, strings, offsets[0]);
            let progs = Progs::read(&bytes).unwrap();
            let engine = EngineState::new(profile, "test", 0, 1);
            let error = Machine::new(&progs, 0)
                .unwrap()
                .execute_program(
                    &progs,
                    ServerState::Active,
                    &mut BaseBuiltins::with_engine(engine),
                    &mut NoObserver,
                    1,
                )
                .unwrap_err();
            let message = if profile == vkquake() {
                format!("unimplemented builtin #{number} - mocked")
            } else {
                "unimplemented bulitin".to_owned()
            };
            assert_eq!(error.message(), message, "{number}");
        }
    }

    // spec BUILTIN-18.1: under vkQuake's profile every number of a Quake progs reaches the
    // dispatch; under id's Quake's table ends at LIMIT_NUM_BUILTINS
    #[test]
    fn the_profile_decides_which_numbers_exist() {
        let mut id = MockBuiltins::default();
        assert_eq!(id.limit(), Some(qc_vm::LIMIT_NUM_BUILTINS));
        id.engine_mut().profile = vkquake();
        assert_eq!(id.limit(), None);
        let bad = run_profiled(500, "ext", GameProfile::default()).unwrap_err();
        assert_eq!(bad.kind, ErrorKind::BadBuiltin);
        // An id builtin keeps id's behaviour: `random` returns a value in [0, 1).
        assert!(run_profiled(7, "random", vkquake()).is_ok());
    }

    // spec QW-3.4: QuakeWorld's table of 83 is QuakeWorld's under each engine that plays it, but
    // FTEQW, which has a table of its own
    #[test]
    fn quake_worlds_table_holds_under_every_engine() {
        let mut builtins = MockBuiltins::default();
        for profile in GameProfile::of_game(Game::QuakeWorld) {
            builtins.engine_mut().profile = profile;
            let limit = if profile.runs_fte_vm() {
                qc_progs::FTE_NUM_BUILTINS
            } else {
                qc_progs::QW_LIMIT_NUM_BUILTINS
            };
            assert_eq!(builtins.limit(), Some(limit), "{profile:?}");
        }
    }

    // spec DIFF-12.26: with `Unimplemented::ReturnsZero` a number past id's table stays the
    // VM's error under id's profile; under vkQuake's it returns 0
    #[test]
    fn a_number_past_ids_table_stays_the_vms_error() {
        for (profile, ok) in [(GameProfile::default(), false), (vkquake(), true)] {
            let (strings, offsets) = string_table(&["ext"]);
            let bytes = build_named_progs(500, 0, strings, offsets[0]);
            let progs = Progs::read(&bytes).unwrap();
            let mut machine = Machine::new(&progs, 0).unwrap();
            let mut engine = EngineState::new(profile, "test", 0, 1);
            engine.unimplemented = Unimplemented::ReturnsZero;
            let mut builtins = MockBuiltins::with_engine(engine);
            let result = machine.execute_program(
                &progs,
                ServerState::Active,
                &mut builtins,
                &mut NoObserver,
                1,
            );
            assert_eq!(result.is_ok(), ok, "{profile:?}: {result:?}");
            if !ok {
                assert_eq!(result.unwrap_err().kind, ErrorKind::BadBuiltin);
            }
        }
    }

    // spec DIFF-12.26: with `Unimplemented::ReturnsZero` a number with no builtin does nothing
    // and returns 0, under either profile
    #[test]
    fn an_unimplemented_builtin_may_return_zero() {
        for profile in [GameProfile::default(), vkquake()] {
            let (strings, offsets) = string_table(&["gap"]);
            let bytes = build_named_progs(5, 0, strings, offsets[0]);
            let progs = Progs::read(&bytes).unwrap();
            let mut machine = Machine::new(&progs, 0).unwrap();
            let mut engine = EngineState::new(profile, "test", 0, 1);
            engine.unimplemented = Unimplemented::ReturnsZero;
            let mut builtins = MockBuiltins::with_engine(engine);
            machine
                .execute_program(
                    &progs,
                    ServerState::Active,
                    &mut builtins,
                    &mut NoObserver,
                    1,
                )
                .unwrap();
            assert_eq!(machine.global(1).unwrap().as_i32(), 0, "OFS_RETURN is 0");
        }
    }

    // spec BUILTIN-18.2: a number with no builtin is PF_Fixme's error, naming the number and
    // the function called, id's gaps included
    #[test]
    fn vkquake_names_an_unimplemented_builtin() {
        let far = run_profiled(500, "frobnicate", vkquake()).unwrap_err();
        assert_eq!(far.message(), "unimplemented builtin #500 - frobnicate");
        let gap = run_profiled(5, "gap", vkquake()).unwrap_err();
        assert_eq!(gap.message(), "unimplemented builtin #5 - gap");
        let id = run_profiled(5, "gap", GameProfile::default()).unwrap_err();
        assert_eq!(id.message(), "unimplemented bulitin");
    }

    // spec BUILTIN-18.29: forceinfokey on the world sets a serverinfo cvar and no other, a player's
    // key sets no cvar, and a bad player is NUM_FOR_EDICT's error
    #[test]
    fn forceinfokey_sets_serverinfo_cvars_on_the_world() {
        let (strings, offsets) = string_table(&["teamplay", "3", "skill"]);
        let run = |player: i32, key: i32| {
            let mut f = Fixture::new(213, 3, strings.clone(), 1);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, player);
            f.set_parm_i(1, key);
            f.set_parm_i(2, offsets[1]);
            let result = f.run(ServerState::Active);
            (result, f)
        };
        let (result, world) = run(0, offsets[0]);
        result.unwrap();
        assert_eq!(world.engine().cvars.text("teamplay"), Some("3"));
        let (result, other) = run(0, offsets[2]);
        result.unwrap();
        assert_eq!(other.engine().cvars.text("skill"), Some("1"));
        let edict = other.machine.edicts().layout().edict_size();
        let (result, player) = run(edict, offsets[0]);
        result.unwrap();
        assert_eq!(player.engine().cvars.text("teamplay"), Some("0"));
        let (result, _) = run(edict * 1000, offsets[0]);
        assert_eq!(result.unwrap_err().message(), "NUM_FOR_EDICT: bad pointer");
    }

    // spec BUILTIN-18.28: clientcommand runs an active client's setinfo, which sets its team
    // and infokey's answers; a non-client or an inactive slot changes nothing, and a bad
    // entity is NUM_FOR_EDICT's error
    // spec BUILTIN-18.30: infokey reads the client's name and colours
    #[test]
    fn clientcommand_runs_setinfo_for_an_active_client() {
        let (strings, offsets) = string_table(&[
            "setinfo bottomcolor 4",
            "setinfo name other",
            "color 4",
            "bottomcolor",
            "team",
            "name",
        ]);
        let mut engine = EngineState::new(vkquake(), "test", 0, 1);
        engine.clients_active = vec![true, false];
        let run = |engine: &mut EngineState, number: u32, parms: &[i32], edict: usize| {
            let mut f = Fixture::new(number, 2, strings.clone(), 2);
            *f.builtins.engine_mut() = engine.clone();
            let size = f.machine.edicts().layout().edict_size();
            let entity = i32::try_from(edict).unwrap() * size;
            f.set_parm_i(0, entity);
            for (n, parm) in (1_u16..).zip(parms) {
                f.set_parm_i(n, *parm);
            }
            let result = f.run(ServerState::Active);
            *engine = f.builtins.engine().clone();
            (result, f)
        };
        let infokey = |engine: &mut EngineState, key: i32| {
            let (result, f) = run(engine, 80, &[key], 1);
            result.unwrap();
            f.engine().strings.text(f.return_i()).map(<[u8]>::to_vec)
        };
        let (result, f) = run(&mut engine, 440, &[offsets[2]], 1);
        result.unwrap();
        assert_eq!(f.field_f(1, "team"), 0.0, "color is no client command");
        let (result, f) = run(&mut engine, 440, &[offsets[0]], 1);
        result.unwrap();
        assert_eq!(f.field_f(1, "team"), 5.0);
        assert_eq!(infokey(&mut engine, offsets[3]), Some(b"4".to_vec()));
        assert_eq!(infokey(&mut engine, offsets[4]), Some(b"t5".to_vec()));
        let (result, f) = run(&mut engine, 440, &[offsets[1]], 1);
        result.unwrap();
        let netname = f.field_i(1, "netname");
        assert_eq!(f.engine().strings.text(netname), Some(b"other".as_slice()));
        assert_eq!(infokey(&mut engine, offsets[5]), Some(b"other".to_vec()));
        for edict in [0, 2] {
            let before = engine.clients.clone();
            let (result, f) = run(&mut engine, 440, &[offsets[0]], edict);
            result.unwrap();
            assert_eq!(engine.clients, before, "edict {edict}");
            assert_eq!(f.field_f(edict, "team"), 0.0);
        }
        let (result, _) = run(&mut engine, 440, &[offsets[0]], 1000);
        assert_eq!(result.unwrap_err().message(), "NUM_FOR_EDICT: bad pointer");
    }

    // spec BUILTIN-18.31: sin (#60), pow (#97) and mod (#245) under vkQuake's profile
    // spec BUILTIN-18.32: str2chr (#222) reads its offset only when the call passed one, and
    // chr2str (#223) each argument passed
    // spec BUILTIN-18.33: strpad (#225) joins the strings after the width; strreplace (#484)
    // spec BUILTIN-18.34: uri_escape (#510) and uri_unescape (#511)
    #[test]
    fn vkquake_string_and_math_builtins_dispatch() {
        let (strings, offsets) = string_table(&["abc", "b", "XY", "a b", "a%20b"]);
        let run = |number: u32, argc: u16, parms: &[Result<i32, f32>]| {
            let mut f = Fixture::new(number, argc, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            for (n, parm) in (0_u16..).zip(parms) {
                match parm {
                    Ok(string) => f.set_parm_i(n, *string),
                    Err(float) => f.set_parm_f(n, *float),
                }
            }
            f.run_ok(ServerState::Active);
            f
        };
        let text = |f: &Fixture| f.engine().strings.text(f.return_i()).map(<[u8]>::to_vec);
        assert_eq!(run(60, 1, &[Err(0.0)]).return_f(), 0.0);
        assert_eq!(run(97, 2, &[Err(3.0), Err(2.0)]).return_f(), 9.0);
        assert_eq!(run(245, 2, &[Err(7.0), Err(4.0)]).return_f(), 3.0);
        let one = run(222, 1, &[Ok(offsets[0]), Err(2.0)]);
        assert_eq!(one.return_f(), f32::from(b'a'), "one argument: offset 0");
        let two = run(222, 2, &[Ok(offsets[0]), Err(2.0)]);
        assert_eq!(two.return_f(), f32::from(b'c'));
        let chars = run(223, 2, &[Err(72.0), Err(105.0), Err(33.0)]);
        assert_eq!(text(&chars), Some(b"Hi".to_vec()), "two of three passed");
        let padded = run(225, 3, &[Err(-6.0), Ok(offsets[0]), Ok(offsets[1])]);
        assert_eq!(text(&padded), Some(b"  abcb".to_vec()));
        let replaced = run(484, 3, &[Ok(offsets[1]), Ok(offsets[2]), Ok(offsets[0])]);
        assert_eq!(text(&replaced), Some(b"aXYc".to_vec()));
        assert_eq!(
            text(&run(510, 1, &[Ok(offsets[3])])),
            Some(b"a%20b".to_vec())
        );
        assert_eq!(text(&run(511, 1, &[Ok(offsets[4])])), Some(b"a b".to_vec()));
    }

    // spec BUILTIN-18.39: buf_create (#460) defaults to the type string, bufstr_add (#468) and
    // bufstr_get (#466) store and read, buf_getsize (#462) counts and leaves the return value
    // as it was for a buffer not in use, and buf_del (#461) frees the buffer
    #[test]
    fn string_buffers_dispatch() {
        let (strings, offsets) = string_table(&["string", "hello"]);
        let mut engine = EngineState::new(vkquake(), "test", 0, 1);
        let call = |engine: &mut EngineState, number: u32, parms: &[Result<i32, f32>]| {
            let argc = u16::try_from(parms.len()).unwrap();
            let mut f = Fixture::new(number, argc, strings.clone(), 0);
            *f.builtins.engine_mut() = engine.clone();
            f.machine
                .set_global(i32::from(PROGS_OFS_RETURN), Slot::from_f32(42.0))
                .unwrap();
            for (n, parm) in (0_u16..).zip(parms) {
                match parm {
                    Ok(string) => f.set_parm_i(n, *string),
                    Err(float) => f.set_parm_f(n, *float),
                }
            }
            f.run_ok(ServerState::Active);
            *engine = f.builtins.engine().clone();
            f
        };
        assert_eq!(call(&mut engine, 460, &[]).return_f(), 1.0);
        assert_eq!(call(&mut engine, 460, &[Ok(offsets[0])]).return_f(), 2.0);
        assert_eq!(
            call(&mut engine, 468, &[Err(1.0), Ok(offsets[1]), Err(0.5)]).return_f(),
            0.0
        );
        assert_eq!(call(&mut engine, 462, &[Err(1.0)]).return_f(), 1.0);
        let got = call(&mut engine, 466, &[Err(1.0), Err(0.0)]);
        assert_eq!(
            got.engine().strings.text(got.return_i()),
            Some(b"hello".as_slice())
        );
        assert_eq!(call(&mut engine, 466, &[Err(1.0), Err(1.0)]).return_i(), 0);
        call(&mut engine, 461, &[Err(1.0)]);
        assert_eq!(
            call(&mut engine, 462, &[Err(1.0)]).return_f(),
            42.0,
            "left as it was"
        );
        assert_eq!(
            call(&mut engine, 468, &[Err(1.0), Ok(offsets[1]), Err(1.0)]).return_f(),
            42.0
        );
    }

    // spec BUILTIN-18.40: under vkQuake's profile the datagrams hold 64000 bytes, a signon
    // buffer 31500, WriteAngle writes 2 bytes and WriteCoord 4, and MSG_MULTICAST and
    // MSG_ENTITY write the multicast buffer
    #[test]
    fn vkquake_message_sizes() {
        use crate::engine_state::Overflow;
        let write = |number: u32, dest: f32, profile: GameProfile| {
            let mut f = Fixture::new(number, 2, vec![0], 0);
            f.builtins.engine_mut().profile = profile;
            f.set_parm_f(0, dest);
            f.set_parm_f(1, 1.0);
            let result = f.run(ServerState::Active);
            (result, f.engine().buffers)
        };
        assert_eq!(write(57, 0.0, vkquake()).1.unreliable, 2);
        assert_eq!(write(56, 0.0, vkquake()).1.unreliable, 4);
        assert_eq!(write(57, 0.0, GameProfile::default()).1.unreliable, 1);
        assert_eq!(write(56, 0.0, GameProfile::default()).1.unreliable, 2);
        assert_eq!(write(52, 4.0, vkquake()).1.multicast, 1);
        assert_eq!(write(52, 5.0, vkquake()).1.multicast, 1);
        let (result, _) = write(52, 4.0, GameProfile::default());
        assert_eq!(result.unwrap_err().message(), "WriteDest: bad destination");
        let (result, _) = write(52, 6.0, vkquake());
        assert_eq!(result.unwrap_err().message(), "WriteDest: bad destination");
        let mut engine = EngineState::new(vkquake(), "test", 0, 1);
        assert_eq!(
            engine.append_message(MessageDest::Broadcast, 64_000),
            Ok(())
        );
        assert_eq!(
            engine.append_message(MessageDest::Broadcast, 1),
            Err(Overflow)
        );
        assert_eq!(
            engine.append_message(MessageDest::All, 64_001),
            Err(Overflow)
        );
        assert_eq!(
            engine.append_message(MessageDest::Multicast, 64_000),
            Ok(())
        );
        assert_eq!(engine.append_message(MessageDest::Init, 31_500), Ok(()));
        assert_eq!(engine.append_message(MessageDest::Init, 1), Err(Overflow));
    }

    // spec BUILTIN-18.47: a played server's buffers are the smaller of the protocol's and the
    // engine's, and it has one signon buffer
    // spec BUILTIN-18.48: a multicast to everyone counts in the server's datagrams
    #[test]
    fn a_played_servers_messages_are_its_own_size() {
        let played = |datagram, signon| {
            let mut engine = EngineState::new(vkquake(), "test", 0, 1);
            engine.played = Some(PlayedServer {
                datagram,
                signon,
                protocol: PlayedProtocol::NetQuake,
                game_names: Vec::new(),
            });
            engine
        };
        let mut engine = played(1024, 8192);
        for (dest, size) in [
            (MessageDest::Broadcast, 1024),
            (MessageDest::All, 1024),
            (MessageDest::Multicast, 1024),
            (MessageDest::Init, 8192),
        ] {
            assert_eq!(engine.append_message(dest, size), Ok(()));
            assert_eq!(engine.append_message(dest, 1), Err(Overflow));
        }
        assert_eq!(engine.reserve_signon(1), Ok(()));
        assert_eq!(engine.buffers.extra_signon_buffers, 0, "one buffer");
        let large = played(100_000, 100_000);
        assert_eq!(
            (large.datagram_size(), large.signon_size()),
            (64_000, 31_500)
        );

        let sent = |to: f32, state| {
            let mut f = Fixture::new(82, 2, vec![0], 0);
            let engine = f.builtins.engine_mut();
            *engine = played(1024, 8192);
            engine.server_active = state;
            engine.buffers.multicast = 7;
            f.set_parm_f(1, to);
            f.run(ServerState::Active).unwrap();
            let buffers = &f.builtins.engine().buffers;
            (
                buffers.unreliable,
                buffers.reliable,
                buffers.signon,
                buffers.multicast,
            )
        };
        assert_eq!(sent(0.0, true), (7, 0, 0, 0));
        assert_eq!(sent(2.0, true), (0, 0, 0, 0), "in the clients' own");
        assert_eq!(sent(3.0, true), (0, 7, 0, 0));
        assert_eq!(sent(7.0, true), (0, 0, 0, 0));
        assert_eq!(sent(8.0, true), (0, 7, 7, 0));
        assert_eq!(sent(8.0, false), (0, 0, 7, 0), "while the map loads");
    }

    // spec BUILTIN-18.40: multicast reads msg_entity through NUM_FOR_EDICT; MULTICAST_INIT puts
    // the multicast buffer in the signon buffers, a new one when it does not fit and at most
    // 256; every kind empties the multicast buffer
    #[test]
    fn multicast_flushes_the_buffer() {
        let run = |engine: &mut EngineState, to: f32| {
            let mut f = Fixture::new(82, 2, vec![0], 0);
            *f.builtins.engine_mut() = engine.clone();
            f.set_parm_f(1, to);
            let result = f.run(ServerState::Active);
            *engine = f.builtins.engine().clone();
            result
        };
        let mut engine = EngineState::new(vkquake(), "test", 0, 1);
        engine.buffers.multicast = 100;
        run(&mut engine, 0.0).unwrap();
        assert_eq!(engine.buffers.multicast, 0);
        assert_eq!(engine.buffers.signon, 0, "MULTICAST_ALL_U writes no signon");
        engine.buffers.multicast = 100;
        engine.buffers.signon = 31_450;
        run(&mut engine, 8.0).unwrap();
        assert_eq!(engine.buffers.signon, 100, "a new signon buffer");
        assert_eq!(engine.reserve_signon(31_400), Ok(()), "it fills the last");
        assert_eq!(engine.buffers.extra_signon_buffers, 1);
        assert_eq!(engine.buffers.multicast, 0);
        engine.buffers.multicast = 100;
        run(&mut engine, 8.0).unwrap();
        assert_eq!(engine.buffers.signon, 200, "it fits in the last");
        engine.buffers.multicast = 31_400;
        engine.buffers.extra_signon_buffers = 255;
        assert_eq!(
            run(&mut engine, 8.0).unwrap_err().message(),
            "SV_AddSignonBuffer overflow"
        );
        engine.buffers.multicast = 40_000;
        engine.buffers.extra_signon_buffers = 0;
        engine.buffers.signon = 0;
        assert_eq!(
            run(&mut engine, 8.0).unwrap_err().message(),
            "SZ_GetSpace: overflow without allowoverflow set",
            "more than one signon buffer holds"
        );
        let mut f = Fixture::new(82, 2, vec![0], 0);
        f.builtins.engine_mut().profile = vkquake();
        let size = f.machine.edicts().layout().edict_size();
        f.set_global_entity_raw("msg_entity", size * 1000);
        assert_eq!(
            f.run(ServerState::Active).unwrap_err().message(),
            "NUM_FOR_EDICT: bad pointer"
        );
    }

    // spec BUILTIN-18.41: vkQuake's sound reads its entity with G_EDICT and its sample first,
    // does nothing for an empty or unprecached sample, takes channels up to 255 and clamps a
    // volume over 255, and keeps no message
    #[test]
    fn vkquake_sound_checks() {
        let (strings, offsets) = string_table(&["", "s.wav", "other.wav"]);
        let run = |entity: i32, chan: f32, sample: i32, vol: f32, atten: f32| {
            let mut f = Fixture::new(8, 5, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.builtins
                .engine_mut()
                .precache(Precache::Sound, "s.wav")
                .unwrap();
            f.set_parm_i(0, entity);
            f.set_parm_f(1, chan);
            f.set_parm_i(2, sample);
            f.set_parm_f(3, vol);
            f.set_parm_f(4, atten);
            let result = f.run(ServerState::Active).map_err(|e| e.message());
            (result, f.engine().buffers.unreliable)
        };
        assert_eq!(run(0, 200.0, offsets[1], 2.0, 1.0), (Ok(()), 0));
        assert_eq!(
            run(0, 0.0, offsets[0], -1.0, 9.0).0,
            Ok(()),
            "empty: nothing"
        );
        assert_eq!(run(0, 0.0, offsets[2], 1.0, 1.0).0, Ok(()), "not precached");
        assert_eq!(
            run(0, 0.0, offsets[1], -1.0, 1.0).0,
            Err("SV_StartSound: volume = -255".to_owned())
        );
        assert!(
            run(0, 0.0, offsets[1], 1.0, 5.0)
                .0
                .unwrap_err()
                .contains("attenuation")
        );
        assert_eq!(
            run(0, 256.0, offsets[1], 1.0, 1.0).0,
            Err("SV_StartSound: channel = 256".to_owned())
        );
        assert_eq!(
            run(0, 0.0, 999_999, 1.0, 1.0).0.unwrap_err(),
            "invalid string",
            "the sample before the checks"
        );
    }

    // spec BUILTIN-18.41: vkQuake's particle drops a message when the datagram holds more than
    // 64000 - 18 bytes, else writes 18; ambientsound and makestatic write no signon buffer and
    // makestatic frees its entity
    #[test]
    fn vkquake_particle_ambient_and_static() {
        let mut f = Fixture::new(48, 4, vec![0], 0);
        f.builtins.engine_mut().profile = vkquake();
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.unreliable, 18);
        let mut full = Fixture::new(48, 4, vec![0], 0);
        full.builtins.engine_mut().profile = vkquake();
        full.builtins.engine_mut().buffers.unreliable = 64_000 - 17;
        full.run_ok(ServerState::Active);
        assert_eq!(full.engine().buffers.unreliable, 64_000 - 17, "dropped");
        let mut edge = Fixture::new(48, 4, vec![0], 0);
        edge.builtins.engine_mut().profile = vkquake();
        edge.builtins.engine_mut().buffers.unreliable = 64_000 - 18;
        edge.run_ok(ServerState::Active);
        assert_eq!(edge.engine().buffers.unreliable, 64_000);
        let (strings, offsets) = string_table(&["missing.wav"]);
        let mut ambient = Fixture::new(74, 4, strings, 0);
        ambient.builtins.engine_mut().profile = vkquake();
        ambient.set_parm_i(1, offsets[0]);
        ambient.run_ok(ServerState::Active);
        assert_eq!(ambient.engine().buffers.signon, 0);
        let mut statics = Fixture::new(69, 1, vec![0], 0);
        statics.builtins.engine_mut().profile = vkquake();
        _ = statics.machine.edicts_mut().alloc(1.0).unwrap();
        let value = statics.machine.edicts().edict_num(1).unwrap();
        statics.set_parm_i(0, value.bits());
        statics.run_ok(ServerState::Active);
        assert_eq!(statics.engine().buffers.signon, 0);
        assert_eq!(
            statics.machine.edicts().is_free(EdictNumber::new(1)),
            Some(true)
        );
    }

    // spec BUILTIN-18.47: on a played server an ambient sound counts 17 bytes of the signon buffer
    // and a static entity 28, the most either sends; a sample not precached counts none
    #[test]
    fn a_played_servers_signon_counts_ambient_sounds_and_statics() {
        let played = |number, parms, strings| {
            let mut f = Fixture::new(number, parms, strings, 0);
            let engine = f.builtins.engine_mut();
            engine.profile = vkquake();
            engine.played = Some(PlayedServer {
                datagram: 1024,
                signon: 8192,
                protocol: PlayedProtocol::NetQuake,
                game_names: Vec::new(),
            });
            f
        };
        let ambient = |precached: &str| {
            let (strings, offsets) = string_table(&["a.wav"]);
            let mut f = played(74, 4, strings);
            f.builtins
                .engine_mut()
                .sound_precache
                .push(precached.to_owned());
            f.set_parm_i(1, offsets[0]);
            f.run_ok(ServerState::Active);
            f.engine().buffers.signon
        };
        assert_eq!(ambient("a.wav"), 17);
        assert_eq!(ambient("b.wav"), 0);
        let mut statics = played(69, 1, vec![0]);
        _ = statics.machine.edicts_mut().alloc(1.0).unwrap();
        let value = statics.machine.edicts().edict_num(1).unwrap();
        statics.set_parm_i(0, value.bits());
        statics.run_ok(ServerState::Active);
        assert_eq!(statics.engine().buffers.signon, 28);
    }

    // spec BUILTIN-18.50: the server's name and colours take the place of the info's; the same
    // ones again leave what else the info holds alone
    #[test]
    fn a_players_name_and_colours_are_the_servers() {
        let mut info = ClientInfo::default();
        info.set_played(b"ranger", 0x4d, 0.25);
        assert_eq!(
            (info.name(), info.colors(), info.ping()),
            (&b"ranger"[..], 0x4d, 0.25)
        );
        let set = b"\\name\\ranger\\topcolor\\4\\bottomcolor\\13";
        assert_eq!(info.userinfo(), set);
        info.set_played(b"ranger", 0x4e, 0.0);
        assert!(info.userinfo().ends_with(b"\\bottomcolor\\14"));
        info.set_played(b"grunt", 0x4e, 0.0);
        assert_eq!(info.name(), b"grunt");
        _ = info.update(b"topcolor", b"99").unwrap();
        let (kept, colors) = (info.userinfo().to_vec(), info.colors());
        info.set_played(b"grunt", colors, 0.5);
        assert_eq!(info.userinfo(), kept, "topcolor stays 99");
        assert_eq!(info.ping(), 0.5);
    }

    // spec BUILTIN-18.42: tracebox sets a start or end holding a NaN to 0 0 0 in its parameter
    // and traces as traceline does, hitting nothing
    #[test]
    fn tracebox_clears_nan_ends() {
        let mut f = Fixture::new(90, 6, vec![0], 0);
        f.builtins.engine_mut().profile = vkquake();
        f.set_parm_v(0, [f32::NAN, 1.0, 2.0]);
        f.set_parm_v(3, [4.0, 5.0, 6.0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.parm_v(0), [0.0; 3], "the start is cleared");
        assert_eq!(f.sysglobal_v("trace_endpos"), [4.0, 5.0, 6.0]);
        assert_eq!(f.global_f("trace_fraction"), 1.0);
        assert_eq!(f.global_f("trace_inopen"), 1.0);
        let mut g = Fixture::new(90, 6, vec![0], 0);
        g.builtins.engine_mut().profile = vkquake();
        g.set_parm_v(3, [1.0, f32::NAN, 1.0]);
        g.run_ok(ServerState::Active);
        assert_eq!(g.parm_v(3), [0.0; 3]);
        assert_eq!(g.sysglobal_v("trace_endpos"), [0.0; 3]);
    }

    // spec BUILTIN-18.43: dropclient of an edict that is no active client does nothing; of an
    // active one it runs ClientDisconnect, whose error ends the call
    // spec BUILTIN-18.44: uri_get returns 0 0 0
    #[test]
    fn dropclient_and_uri_get() {
        let mut f = Fixture::new(453, 1, vec![0], 2);
        f.builtins.engine_mut().profile = vkquake();
        f.builtins.engine_mut().clients_active = vec![false, true];
        let size = f.machine.edicts().layout().edict_size();
        f.set_parm_i(0, size);
        f.run_ok(ServerState::Active);
        f.set_parm_i(0, 2 * size);
        let error = f.run(ServerState::Active).unwrap_err();
        assert_eq!(error.message(), "PR_ExecuteProgram: NULL function");
        assert_eq!(
            f.engine().clients_active,
            [false, true],
            "the run failed before the slot was freed"
        );
        let mut uri = Fixture::new(513, 0, vec![0], 0);
        uri.builtins.engine_mut().profile = vkquake();
        uri.machine
            .set_global3(i32::from(PROGS_OFS_RETURN), [Slot::from_f32(9.0); 3])
            .unwrap();
        uri.run_ok(ServerState::Active);
        assert_eq!(uri.return_v(), [0.0; 3]);
    }

    // spec BUILTIN-18.35: wasfreed (#353) is 1 for a free edict and 0 for one in use
    #[test]
    fn wasfreed_reads_the_free_flag() {
        let run = |free: bool| {
            let mut f = Fixture::new(353, 1, vec![0], 0);
            f.builtins.engine_mut().profile = vkquake();
            _ = f.machine.edicts_mut().alloc(1.0).unwrap();
            if free {
                f.machine.edicts_mut().free(EdictNumber::new(1), 1.0);
            }
            let value = f.machine.edicts().edict_num(1).unwrap();
            f.set_parm_i(0, value.bits());
            f.run_ok(ServerState::Active);
            f.return_f()
        };
        assert_eq!(run(true), 1.0);
        assert_eq!(run(false), 0.0);
    }

    // spec BUILTIN-18.29: forceinfokey on a player slot sets its userinfo as SV_UpdateInfo
    // does, active or not, and a `*` key with it
    #[test]
    fn forceinfokey_sets_a_players_userinfo() {
        let (strings, offsets) = string_table(&["bottomcolor", "6", "*spectator", "1"]);
        let mut f = Fixture::new(213, 3, strings, 2);
        f.builtins.engine_mut().profile = vkquake();
        f.builtins.engine_mut().clients_active = vec![true, false];
        let size = f.machine.edicts().layout().edict_size();
        f.set_parm_i(0, 2 * size);
        f.set_parm_i(1, offsets[0]);
        f.set_parm_i(2, offsets[1]);
        f.run(ServerState::Active).unwrap();
        assert_eq!(f.field_f(2, "team"), 7.0);
        assert_eq!(f.engine().clients.get(ClientSlot::new(1)).colors(), 6);
        f.set_parm_i(1, offsets[2]);
        f.set_parm_i(2, offsets[3]);
        f.run(ServerState::Active).unwrap();
        assert!(
            f.engine()
                .clients
                .get(ClientSlot::new(1))
                .userinfo()
                .ends_with(b"\\*spectator\\1"),
            "{:?}",
            f.engine().clients.get(ClientSlot::new(1))
        );
    }

    // spec BUILTIN-18.23: tokenize counts the words, argv returns each as an engine string and
    // 0 past the end, and argv_start_index and argv_end_index their bytes or -1
    #[test]
    fn tokenize_and_argv_through_the_dispatch() {
        let (strings, offsets) = string_table(&["vote map \"e1m1\""]);
        // Each call runs in a fixture of its own number, on the engine the last one left.
        let call = |engine: &mut EngineState, number: u32, parm: Result<i32, f32>| {
            let mut f = Fixture::new(number, 1, strings.clone(), 0);
            *f.builtins.engine_mut() = engine.clone();
            match parm {
                Ok(string) => f.set_parm_i(0, string),
                Err(float) => f.set_parm_f(0, float),
            }
            f.run_ok(ServerState::Active);
            *engine = f.builtins.engine().clone();
            (f.return_f(), f.return_i())
        };
        let mut engine = EngineState::new(vkquake(), "test", 0, 1);
        assert_eq!(call(&mut engine, 441, Ok(offsets[0])).0, 3.0);
        let value = call(&mut engine, 442, Err(2.0)).1;
        assert_eq!(engine.strings.text(value), Some(&b"e1m1"[..]));
        assert_eq!(call(&mut engine, 442, Err(3.0)).1, 0);
        assert_eq!(call(&mut engine, 515, Err(-1.0)).0, 9.0);
        assert_eq!(call(&mut engine, 516, Err(-1.0)).0, 15.0);
        assert_eq!(call(&mut engine, 515, Err(5.0)).0, -1.0);
        assert_eq!(call(&mut engine, 514, Ok(offsets[0])).0, 3.0);
    }

    // spec BUILTIN-18.24: tokenizebyseparator reads the separators from the arguments after
    // the text
    #[test]
    fn tokenizebyseparator_through_the_dispatch() {
        let (strings, offsets) = string_table(&["a;b,c", ";", ","]);
        let mut f = Fixture::new(479, 3, strings, 0);
        f.builtins.engine_mut().profile = vkquake();
        f.set_parm_i(0, offsets[0]);
        f.set_parm_i(1, offsets[1]);
        f.set_parm_i(2, offsets[2]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 3.0);
        assert_eq!(
            f.builtins.engine().tokens.argv(TokenIndex::new(2)),
            Some(b"c".to_vec())
        );
    }

    // spec BUILTIN-18.24: tokenizebyseparator reads a separator from each of the seven
    // parameters after the text, the eighth parameter slot being the last; with none the text
    // is one token (P2-R1B review)
    #[test]
    fn reviewer_tokenizebyseparator_reads_seven_separators() {
        let (strings, offsets) =
            string_table(&["a1b2c3d4e5f6g7h8i", "1", "2", "3", "4", "5", "6", "7"]);
        let mut f = Fixture::new(479, 8, strings.clone(), 0);
        f.builtins.engine_mut().profile = vkquake();
        for (n, offset) in offsets.iter().enumerate() {
            f.set_parm_i(u16::try_from(n).unwrap(), *offset);
        }
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 8.0);
        assert_eq!(
            f.builtins.engine().tokens.argv(TokenIndex::new(7)),
            Some(b"h8i".to_vec())
        );
        let mut f = Fixture::new(479, 1, strings, 0);
        f.builtins.engine_mut().profile = vkquake();
        f.set_parm_i(0, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 1.0);
    }

    // spec BUILTIN-18.23: argv and its index builtins take the index as C's `(int)` of the
    // float: -0.5 truncates to 0, -1.5 to -1 (the last token), and NaN or a value past the int
    // range is out of the list (P2-R1B review)
    #[test]
    fn reviewer_argv_truncates_its_float_index() {
        let (strings, offsets) = string_table(&["one two three"]);
        let call = |engine: &mut EngineState, number: u32, parm: Result<i32, f32>| {
            let mut f = Fixture::new(number, 1, strings.clone(), 0);
            *f.builtins.engine_mut() = engine.clone();
            match parm {
                Ok(string) => f.set_parm_i(0, string),
                Err(float) => f.set_parm_f(0, float),
            }
            f.run_ok(ServerState::Active);
            *engine = f.builtins.engine().clone();
            (f.return_f(), f.return_i())
        };
        let mut engine = EngineState::new(vkquake(), "test", 0, 1);
        assert_eq!(call(&mut engine, 441, Ok(offsets[0])).0, 3.0);
        let value = call(&mut engine, 442, Err(-0.5)).1;
        assert_eq!(engine.strings.text(value), Some(&b"one"[..]));
        let value = call(&mut engine, 442, Err(-1.5)).1;
        assert_eq!(engine.strings.text(value), Some(&b"three"[..]));
        assert_eq!(call(&mut engine, 442, Err(f32::NAN)).1, 0);
        assert_eq!(call(&mut engine, 442, Err(3e9)).1, 0);
        let value = call(&mut engine, 442, Err(-3.0)).1;
        assert_eq!(engine.strings.text(value), Some(&b"one"[..]));
        assert_eq!(call(&mut engine, 515, Err(-0.9)).0, 0.0);
        assert_eq!(call(&mut engine, 516, Err(f32::NAN)).0, -1.0);
        assert_eq!(call(&mut engine, 515, Err(-4.0)).0, -1.0);
    }

    // spec BUILTIN-18.22: strncmp and strcasecmp answer C's differences; strstrofs finds an
    // offset from firstofs
    #[test]
    fn string_comparisons() {
        let (strings, offsets) = string_table(&["Hello", "help", "hello", "é", "a", "l", ""]);
        let run = |number: u32, args: &[(bool, usize, f32)]| {
            let argc = u16::try_from(args.len()).unwrap();
            let mut f = Fixture::new(number, argc, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            for (n, (is_string, index, value)) in args.iter().enumerate() {
                let n = u16::try_from(n).unwrap();
                if *is_string {
                    f.set_parm_i(n, offsets[*index]);
                } else {
                    f.set_parm_f(n, *value);
                }
            }
            f.run_ok(ServerState::Active);
            f.return_f()
        };
        let s = |i: usize| (true, i, 0.0);
        let n = |v: f32| (false, 0, v);
        assert_eq!(run(228, &[s(0), s(2)]), f32::from(b'H') - f32::from(b'h'));
        assert_eq!(run(228, &[s(1), s(2), n(3.0)]), 0.0);
        assert_eq!(
            run(228, &[s(1), s(2), n(4.0)]),
            f32::from(b'p') - f32::from(b'l')
        );
        assert_eq!(run(228, &[s(2), s(5), n(1.0), n(2.0)]), 0.0);
        assert_eq!(run(228, &[s(2), s(5), n(1.0), n(99.0)]), -f32::from(b'l'));
        assert_eq!(run(229, &[s(0), s(2)]), 0.0);
        assert_eq!(run(230, &[s(0), s(1), n(3.0)]), 0.0);
        assert_eq!(run(230, &[s(0), s(1), n(0.0)]), 0.0);
        assert!(run(229, &[s(3), s(4)]) < 0.0);
        assert!(run(228, &[s(3), s(4)]) > 0.0);
        assert_eq!(run(221, &[s(2), s(5)]), 2.0);
        assert_eq!(run(221, &[s(2), s(5), n(3.0)]), 3.0);
        assert_eq!(run(221, &[s(2), s(5), n(4.0)]), -1.0);
        assert_eq!(run(221, &[s(2), s(5), n(9.0)]), -1.0);
        assert_eq!(run(221, &[s(2), s(4)]), -1.0);
        assert_eq!(run(221, &[s(2), s(5), n(-1.0)]), -1.0);
        // An empty needle is found at the offset itself, the string's length included, and
        // an offset past the end finds nothing.
        assert_eq!(run(221, &[s(2), s(6), n(5.0)]), 5.0);
        assert_eq!(run(221, &[s(2), s(6), n(9.0)]), -1.0);
        assert_eq!(run(221, &[s(2), s(6)]), 0.0);
        assert_eq!(run(228, &[s(2), s(5), n(1.0), n(-1.0)]), -f32::from(b'l'));
        // Only the parameters the call passed are read: a stale offset after argc is not.
        let stale = |number: u32, argc: u16, parm: u16| {
            let mut f = Fixture::new(number, argc, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, offsets[2]);
            f.set_parm_i(1, offsets[5]);
            f.set_parm_f(2, 5.0);
            f.set_parm_f(parm, 3.0);
            f.run_ok(ServerState::Active);
            f.return_f()
        };
        assert_eq!(stale(228, 3, 3), f32::from(b'h') - f32::from(b'l'));
        assert_eq!(stale(221, 2, 2), 2.0);
    }

    // spec BUILTIN-18.21: strlen counts bytes; strcat joins up to 1023 bytes and reads no
    // argument after the one that fills it; substring counts negative start and length from
    // the end
    #[test]
    fn strlen_strcat_and_substring() {
        let long = "x".repeat(1020);
        let (strings, offsets) = string_table(&["hello", "ab", &long]);
        let text = |f: &Fixture| f.engine().strings.text(f.return_i()).unwrap().to_vec();
        let mut f = Fixture::new(114, 1, strings.clone(), 0);
        f.builtins.engine_mut().profile = vkquake();
        f.set_parm_i(0, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 5.0);

        let mut f = Fixture::new(115, 3, strings.clone(), 0);
        f.builtins.engine_mut().profile = vkquake();
        f.set_parm_i(0, offsets[0]);
        f.set_parm_i(1, offsets[1]);
        f.set_parm_i(2, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(text(&f), b"helloabhello");
        let mut f = Fixture::new(115, 3, strings.clone(), 0);
        f.builtins.engine_mut().profile = vkquake();
        f.set_parm_i(0, offsets[2]);
        f.set_parm_i(1, offsets[0]);
        f.set_parm_i(2, 999_999);
        f.run_ok(ServerState::Active);
        assert_eq!(text(&f).len(), 1023);

        for (start, length, expected) in [
            (1.0, 3.0, &b"ell"[..]),
            (0.0, 3.0, b"hel"),
            (-3.0, 2.0, b"ll"),
            (1.0, -2.0, b"ell"),
            (-10.0, 2.0, b"he"),
            (5.0, 1.0, b""),
            (0.0, 0.0, b""),
            (2.0, 100.0, b"llo"),
        ] {
            let mut f = Fixture::new(116, 3, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, offsets[0]);
            f.set_parm_f(1, start);
            f.set_parm_f(2, length);
            f.run_ok(ServerState::Active);
            assert_eq!(text(&f), expected, "{start} {length}");
        }
    }

    // spec BUILTIN-18.20: clienttype is 3 for no client slot, 1 for an active client, 0 for an
    // empty slot
    #[test]
    fn clienttype_of_slots() {
        for (n, active, expected) in [
            (0, true, 3.0),
            (1, true, 1.0),
            (1, false, 0.0),
            // The second client edict exists, but there is one client slot.
            (2, true, 3.0),
        ] {
            let mut f = Fixture::new(455, 1, vec![0], 2);
            f.builtins.engine_mut().profile = vkquake();
            f.builtins.engine_mut().clients_active = vec![active];
            let value = n * f.machine.edicts().layout().edict_size();
            f.set_parm_i(0, value);
            f.run_ok(ServerState::Active);
            assert_eq!(f.return_f(), expected, "{n} {active}");
        }
    }

    // spec BUILTIN-18.25: stof is C's atof of the longest numeric prefix
    #[test]
    fn stof_is_c_atof() {
        let texts = [
            "  1.5e2xyz",
            "-0x1Fp1",
            ".5",
            "e5",
            "1e",
            "INF",
            "abc",
            "1.2.3",
            "+.e1",
            "0x",
            "-nan",
            "1e-2",
        ];
        let (strings, offsets) = string_table(&texts);
        for (text, expected) in [
            (0, 150.0),
            (1, -62.0),
            (2, 0.5),
            (3, 0.0),
            (4, 1.0),
            (5, f32::INFINITY),
            (6, 0.0),
            (7, 1.2),
            (8, 0.0),
            (9, 0.0),
            (11, 0.01),
        ] {
            let mut f = Fixture::new(81, 1, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, offsets[text]);
            f.run_ok(ServerState::Active);
            assert_eq!(
                f.return_f().to_bits(),
                f32::to_bits(expected),
                "{}",
                texts[text]
            );
        }
        let mut f = Fixture::new(81, 1, strings, 0);
        f.builtins.engine_mut().profile = vkquake();
        f.set_parm_i(0, offsets[10]);
        f.run_ok(ServerState::Active);
        assert!(f.return_f().is_nan());
    }

    // spec BUILTIN-18.25: stof's float is the correctly rounded double rounded again to a
    // float: #717's long hexadecimal number lies past a float tie and rounds up, an exact
    // float tie rounds to even, and below the floats half the least subnormal is 0 and a hair
    // more is that subnormal (P2-R1B re-review)
    #[test]
    fn rereview_stof_rounds_a_long_hexadecimal_number_to_the_right_float() {
        let texts = [
            "0x1.000001000000081",
            "0x1.000001p0",
            "0x1p-150",
            "0x1.000001p-150",
        ];
        let (strings, offsets) = string_table(&texts);
        for (text, expected) in [(0, 0x3F80_0001), (1, 0x3F80_0000), (2, 0), (3, 1)] {
            let mut f = Fixture::new(81, 1, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, offsets[text]);
            f.run_ok(ServerState::Active);
            assert_eq!(f.return_f().to_bits(), expected, "{}", texts[text]);
        }
    }

    // spec BUILTIN-18.18: num_for_edict is an edict's number; a bad value is NUM_FOR_EDICT's
    // error
    #[test]
    fn num_for_edict_is_the_number() {
        for (n, ok) in [(0, true), (1, true), (5000, false)] {
            let mut f = Fixture::new(512, 1, vec![0], 1);
            f.builtins.engine_mut().profile = vkquake();
            let value = n * f.machine.edicts().layout().edict_size();
            f.set_parm_i(0, value);
            let result = f.run(ServerState::Active);
            if ok {
                result.unwrap();
                assert_eq!(f.return_f(), f32::from(u16::try_from(n).unwrap()));
            } else {
                assert_eq!(result.unwrap_err().message(), "NUM_FOR_EDICT: bad pointer");
            }
        }
    }

    // spec BUILTIN-18.17: strconv moves digits, letters and punctuation between Quake's white
    // and red rows and changes case
    #[test]
    fn strconv_converts_case_and_colour() {
        let (strings, offsets) = string_table(&["Ab1!", "x"]);
        for (args, expected) in [
            (
                [0.0, 2.0, 2.0],
                vec![b'A' + 128, b'b' + 128, b'1' + 128, b'!' + 128, b'x' + 128],
            ),
            ([1.0, 0.0, 0.0], b"ab1!x".to_vec()),
            ([2.0, 1.0, 1.0], b"AB1!X".to_vec()),
            (
                [0.0, 5.0, 0.0],
                vec![b'A' + 128, b'b', b'1', b'!', b'x' + 128],
            ),
            (
                [0.0, 6.0, 3.0],
                vec![b'A', b'b' + 128, b'1' - 30, b'!', b'x'],
            ),
        ] {
            let mut f = Fixture::new(224, 5, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            for (n, value) in args.iter().enumerate() {
                f.set_parm_f(u16::try_from(n).unwrap(), *value);
            }
            f.set_parm_i(3, offsets[0]);
            f.set_parm_i(4, offsets[1]);
            f.run_ok(ServerState::Active);
            let value = f.return_i();
            assert_eq!(
                f.engine().strings.text(value),
                Some(expected.as_slice()),
                "{args:?}"
            );
        }
    }

    // spec BUILTIN-18.16: strtolower and strtoupper change ASCII letters only, cut to 1023
    // bytes
    #[test]
    fn string_case() {
        let long = "a".repeat(1100);
        let (strings, offsets) = string_table(&["MiXeD 1é", &long]);
        for (number, text, expected) in [
            (480, 0, "mixed 1é".as_bytes().to_vec()),
            (481, 0, "MIXED 1é".as_bytes().to_vec()),
            (481, 1, vec![b'A'; 1023]),
        ] {
            let mut f = Fixture::new(number, 1, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, offsets[text]);
            f.run_ok(ServerState::Active);
            let value = f.return_i();
            assert_eq!(f.engine().strings.text(value), Some(expected.as_slice()));
        }
    }

    // spec BUILTIN-18.15: min and max over every argument passed, a NaN kept only when first;
    // bound lowers to max then raises to min
    #[test]
    fn min_max_and_bound() {
        let run = |number: u32, args: &[f32]| {
            let mut f = Fixture::new(number, u16::try_from(args.len()).unwrap(), vec![0], 0);
            f.builtins.engine_mut().profile = vkquake();
            for (n, value) in args.iter().enumerate() {
                f.set_parm_f(u16::try_from(n).unwrap(), *value);
            }
            f.run_ok(ServerState::Active);
            f.return_f()
        };
        assert_eq!(run(94, &[3.0, 1.0, 2.0]), 1.0);
        assert_eq!(run(95, &[3.0, 1.0, 7.0]), 7.0);
        assert_eq!(run(95, &[3.0]), 3.0);
        assert!(run(94, &[f32::NAN, 1.0]).is_nan());
        assert_eq!(run(94, &[1.0, f32::NAN]), 1.0);
        assert_eq!(run(96, &[0.0, 5.0, 10.0]), 5.0);
        assert_eq!(run(96, &[0.0, 15.0, 10.0]), 10.0);
        assert_eq!(run(96, &[0.0, -5.0, 10.0]), 0.0);
        assert_eq!(run(96, &[10.0, 5.0, 0.0]), 10.0);
        // An equal value does not replace: the signed zeros tell the two apart.
        assert_eq!(run(94, &[0.0, -0.0]).to_bits(), 0.0_f32.to_bits());
        assert_eq!(run(95, &[-0.0, 0.0]).to_bits(), (-0.0_f32).to_bits());
        assert_eq!(run(96, &[0.0, -0.0, 0.0]).to_bits(), (-0.0_f32).to_bits());
    }

    // spec BUILTIN-18.8: sprintf (#627) reads its format from parameter 0 and each later
    // parameter as the directives ask, a string by its offset, a float and a vector from their
    // slots, counting only the parameters the call passed; a string parameter that is no string
    // is the string error
    #[test]
    fn sprintf_reads_its_parameters() {
        let (strings, offsets) = string_table(&["%s|%d|%v|%s", "ab"]);
        let run = |argc: u16, second: i32| {
            let mut f = Fixture::new(627, argc, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, offsets[0]);
            f.set_parm_i(1, second);
            f.set_parm_f(2, 7.0);
            f.set_parm_v(3, [1.0, 2.5, -3.0]);
            f.set_parm_i(4, offsets[1]);
            let result = f.run(ServerState::Active);
            (result, f)
        };
        let (result, f) = run(5, offsets[1]);
        result.unwrap();
        assert_eq!(
            f.engine().strings.text(f.return_i()),
            Some(&b"ab|7|1 2.5 -3|ab"[..])
        );
        let (result, f) = run(3, offsets[1]);
        result.unwrap();
        assert_eq!(
            f.engine().strings.text(f.return_i()),
            Some(&b"ab|7|0 0 0|"[..]),
            "parameters past argc are missing"
        );
        let (result, _) = run(5, 999_999);
        assert!(result.is_err(), "a bad string is an error");
    }

    // spec BUILTIN-18.14: checkextension is 1 for a listed extension, making its pr_ext_
    // setting, 0 when that setting is 0, and 0 for any other name
    #[test]
    fn checkextension_answers_vkquake_s_list() {
        let (strings, offsets) = string_table(&["FRIK_FILE", "DP_QC_SPRINTF", "NOT_A_THING"]);
        let run = |name: i32, blocked: bool| {
            let mut f = Fixture::new(99, 1, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            if blocked {
                f.builtins
                    .engine_mut()
                    .cvars
                    .create("pr_ext_dp_qc_sprintf", "0");
            }
            f.set_parm_i(0, name);
            f.run_ok(ServerState::Active);
            (f.return_f(), f)
        };
        let (found, f) = run(offsets[0], false);
        assert_eq!(found, 1.0);
        assert_eq!(f.engine().cvars.text("pr_ext_frik_file"), Some("1"));
        assert_eq!(run(offsets[1], true).0, 0.0);
        let (missing, f) = run(offsets[2], false);
        assert_eq!(missing, 0.0);
        assert_eq!(f.engine().cvars.text("pr_ext_not_a_thing"), None);
    }

    // spec BUILTIN-18.13: print reads every string it is passed and changes nothing
    #[test]
    fn print_reads_its_strings() {
        let (strings, offsets) = string_table(&["a", "b"]);
        for (second, ok) in [(offsets[1], true), (999_999, false)] {
            let mut f = Fixture::new(339, 2, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            let before = f.engine().clone();
            f.set_parm_i(0, offsets[0]);
            f.set_parm_i(1, second);
            assert_eq!(f.run(ServerState::Active).is_ok(), ok);
            assert_eq!(f.engine(), &before);
        }
    }

    // spec BUILTIN-18.30: infokey answers the world's *version and an active client's fixed
    // keys, and 0 for anything else
    #[test]
    fn infokey_answers_fixed_keys() {
        let keys = [
            "*version",
            "name",
            "team",
            "ping",
            "ip",
            "*spectator",
            "hostname",
            "protocol",
            "topcolor",
            "bottomcolor",
            "csqcactive",
            "*VIP",
        ];
        let (strings, offsets) = string_table(&keys);
        let client = |f: &Fixture| f.machine.edicts().layout().edict_size();
        for (on_client, key, expected) in [
            (false, 0, Some(&b"vkQuake 1.37.1"[..])),
            (false, 6, None),
            (true, 1, Some(&b"player"[..])),
            (true, 2, Some(&b"t1"[..])),
            (true, 3, Some(&b"0.000000"[..])),
            (true, 4, Some(&b"LOCAL"[..])),
            (true, 5, Some(&b""[..])),
            (true, 6, None),
            (true, 0, None),
            (true, 7, Some(&b"rmq999"[..])),
            (true, 8, Some(&b"0"[..])),
            (true, 9, Some(&b"0"[..])),
            (true, 10, Some(&b"0"[..])),
            (true, 11, Some(&b""[..])),
        ] {
            let mut f = Fixture::new(80, 2, strings.clone(), 1);
            f.builtins.engine_mut().profile = vkquake();
            let e = if on_client { client(&f) } else { 0 };
            f.set_parm_i(0, e);
            f.set_parm_i(1, offsets[key]);
            f.run_ok(ServerState::Active);
            let value = f.return_i();
            match expected {
                Some(text) => assert_eq!(f.engine().strings.text(value), Some(text), "{key}"),
                None => assert_eq!(value, 0, "{key}"),
            }
        }
        let mut inactive = Fixture::new(80, 2, strings, 1);
        inactive.builtins.engine_mut().profile = vkquake();
        inactive.builtins.engine_mut().clients_active = vec![false];
        let e = client(&inactive);
        inactive.set_parm_i(0, e);
        inactive.set_parm_i(1, offsets[1]);
        inactive.run_ok(ServerState::Active);
        assert_eq!(inactive.return_i(), 0);
    }

    // spec BUILTIN-18.11: cvar_string is a setting's text, `id1` for game, and 0 for an unknown
    // name
    #[test]
    fn cvar_string_reads_a_setting() {
        let (strings, offsets) = string_table(&["skill", "game", "nothing"]);
        for (name, expected) in [(0, Some(&b"1"[..])), (1, Some(&b"id1"[..])), (2, None)] {
            let mut f = Fixture::new(448, 1, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, offsets[name]);
            f.run_ok(ServerState::Active);
            let value = f.return_i();
            match expected {
                Some(text) => assert_eq!(f.engine().strings.text(value), Some(text)),
                None => assert_eq!(value, 0),
            }
        }
    }

    // spec BUILTIN-18.52: fopen reads its name as a string and its mode as an integer; a file
    // to read that nothing wrote opens nothing, and one to write is made
    // spec BUILTIN-18.53: fputs joins its strings and fgets reads the line back once the file
    // is closed, 0 at the end
    // spec BUILTIN-18.54: whichpack names the game directory of a written file, and 0 for none
    #[test]
    fn files_write_and_read_back() {
        let (strings, offsets) =
            string_table(&["configs/levels.cfg", "a", "b", "data/configs/levels.cfg"]);
        let mut engine = EngineState::new(vkquake(), "test", 0, 1);
        let call = |engine: &mut EngineState, number: u32, parms: &[Result<i32, f32>]| {
            let argc = u16::try_from(parms.len()).unwrap();
            let mut f = Fixture::new(number, argc, strings.clone(), 0);
            *f.builtins.engine_mut() = engine.clone();
            for (n, parm) in (0_u16..).zip(parms) {
                match parm {
                    Ok(string) => f.set_parm_i(n, *string),
                    Err(float) => f.set_parm_f(n, *float),
                }
            }
            let result = f.run(ServerState::Active);
            *engine = f.builtins.engine().clone();
            (result, f)
        };
        let (result, f) = call(&mut engine, 110, &[Ok(offsets[0]), Err(0.0)]);
        result.unwrap();
        assert_eq!(f.return_f(), -1.0);
        let (result, _) = call(&mut engine, 110, &[Ok(999_999), Err(0.0)]);
        assert!(result.is_err(), "a bad name is the string error");
        let (_, f) = call(&mut engine, 503, &[Ok(offsets[3])]);
        assert_eq!(f.return_i(), 0);
        let (_, f) = call(&mut engine, 110, &[Ok(offsets[0]), Err(2.9)]);
        assert_eq!(f.return_f(), 1.0, "mode (int)2.9, write");
        call(
            &mut engine,
            113,
            &[Err(1.0), Ok(offsets[1]), Ok(offsets[2])],
        )
        .0
        .unwrap();
        let (result, _) = call(&mut engine, 113, &[Err(1.0), Ok(999_999)]);
        assert!(result.is_err(), "each string is checked");
        call(&mut engine, 111, &[Err(1.0)]).0.unwrap();
        let (_, f) = call(&mut engine, 503, &[Ok(offsets[3])]);
        assert_eq!(
            f.engine().strings.text(f.return_i()),
            Some(b"id1".as_slice())
        );
        let (_, f) = call(&mut engine, 110, &[Ok(offsets[0]), Err(0.0)]);
        assert_eq!(f.return_f(), 1.0);
        let (_, f) = call(&mut engine, 112, &[Err(1.0)]);
        assert_eq!(
            f.engine().strings.text(f.return_i()),
            Some(b"ab".as_slice())
        );
        let (_, f) = call(&mut engine, 112, &[Err(1.0)]);
        assert_eq!(f.return_i(), 0);
    }

    // spec BUILTIN-18.56: stov reads a number from each of the first three words, a quote being a
    // word, and gives 0 for a word that is no number or is missing
    #[test]
    fn stov_reads_three_words() {
        for (text, expected) in [
            ("1 -2.5 3e1 4", [1.0, -2.5, 30.0]),
            ("  7\t8 // 9", [7.0, 8.0, 0.0]),
            ("'1 2 3'", [0.0, 1.0, 2.0]),
            ("x 5 6y", [0.0, 5.0, 6.0]),
            ("", [0.0; 3]),
        ] {
            let (strings, offsets) = string_table(&[text]);
            let mut f = Fixture::new(117, 1, strings, 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, offsets[0]);
            f.run_ok(ServerState::Active);
            assert_eq!(f.return_v(), expected, "{text}");
        }
    }

    // spec BUILTIN-18.9: strzone joins its arguments into a new string that strunzone frees,
    // after which it is no string; strunzone of 0 or of another string changes nothing
    #[test]
    fn strzone_and_strunzone() {
        let (strings, offsets) = string_table(&["ab", "cd"]);
        let mut f = Fixture::new(118, 2, strings.clone(), 0);
        f.builtins.engine_mut().profile = vkquake();
        f.set_parm_i(0, offsets[0]);
        f.set_parm_i(1, offsets[1]);
        f.run_ok(ServerState::Active);
        let zoned = f.return_i();
        assert_eq!(f.engine().strings.text(zoned), Some(&b"abcd"[..]));
        let mut engine = f.engine().clone();
        let made = engine.strings.make(b"kept".to_vec());
        for (value, freed) in [(0, false), (made, false), (zoned, true), (zoned, false)] {
            let mut u = Fixture::new(119, 1, strings.clone(), 0);
            u.builtins = MockBuiltins::with_engine(engine.clone());
            u.builtins.engine_mut().profile = vkquake();
            u.set_parm_i(0, value);
            let result = u.run(ServerState::Active);
            if value == zoned && !freed {
                assert_eq!(result.unwrap_err().message(), "invalid string");
                continue;
            }
            result.unwrap();
            assert_eq!(u.engine().strings.text(zoned).is_none(), freed, "{value}");
            assert_eq!(u.engine().strings.text(made), Some(&b"kept"[..]));
            engine = u.engine().clone();
        }
    }

    // spec BUILTIN-18.7: strftime writes the mocked instant, keeps an unknown conversion,
    // and gives an empty string for a text past STRINGTEMP_LENGTH
    #[test]
    fn strftime_writes_the_fixed_instant() {
        let long = "x".repeat(1100);
        let formats = ["%Y-%m-%dT%H:%M:%S%z", "%a %b %e %% %Q %", &long];
        let (strings, offsets) = string_table(&formats);
        for (format, expected) in [
            (0, "1970-01-01T00:00:00+0000"),
            (1, "Thu Jan  1 % %Q %"),
            (2, ""),
        ] {
            let mut f = Fixture::new(478, 2, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_f(0, 1.0);
            f.set_parm_i(1, offsets[format]);
            f.run_ok(ServerState::Active);
            let value = f.return_i();
            assert_eq!(f.engine().strings.text(value), Some(expected.as_bytes()));
        }
    }

    // spec BUILTIN-18.6: registercvar makes a setting whose text is its name again (vkQuake
    // reads OFS_PARM0 twice), empty with one argument, and leaves an existing one
    #[test]
    fn registercvar_makes_a_setting_once() {
        let (strings, offsets) = string_table(&["mine", "5", "skill"]);
        for (argc, name, expected) in [(2, 0, "mine"), (1, 0, ""), (2, 2, "1")] {
            let mut f = Fixture::new(93, argc, strings.clone(), 0);
            f.builtins.engine_mut().profile = vkquake();
            f.set_parm_i(0, offsets[name]);
            f.set_parm_i(1, offsets[1]);
            f.run_ok(ServerState::Active);
            let key = ["mine", "5", "skill"][name];
            assert_eq!(f.engine().cvars.text(key), Some(expected), "{argc} {key}");
        }
    }

    // spec BUILTIN-18.5: clientstat and globalstat change nothing; globalstat's name must be a
    // string
    #[test]
    fn stats_change_nothing() {
        let (strings, offsets) = string_table(&["frags"]);
        for (number, name, ok) in [
            (232, 7, true),
            (233, offsets[0], true),
            (233, 999_999, false),
        ] {
            let mut f = Fixture::new(number, 3, strings.clone(), 1);
            f.builtins.engine_mut().profile = vkquake();
            let before = f.engine().clone();
            f.set_parm_f(0, 40.0);
            f.set_parm_f(1, 2.0);
            f.set_parm_i(2, name);
            let result = f.run(ServerState::Active);
            assert_eq!(result.is_ok(), ok, "{number}: {result:?}");
            assert_eq!(f.engine(), &before, "{number}");
        }
    }

    // spec BUILTIN-18.26: vkQuake's runs execute at most 0x1000000 statements, a counter from
    // 0x1000001; id's from LIMIT_RUNAWAY
    #[test]
    fn vkquake_runs_longer() {
        assert_eq!(vkquake().runaway(), 0x0100_0001);
        assert_eq!(GameProfile::default().runaway(), qc_vm::LIMIT_RUNAWAY);
    }

    // spec BUILTIN-18.3: vkQuake's precache lists hold 2048 sounds and 8192 models, id's 256
    // each
    #[test]
    fn vkquake_precaches_more() {
        assert_eq!(Precache::Sound.limit(vkquake()), 2048);
        assert_eq!(Precache::Model.limit(vkquake()), 8192);
        assert_eq!(Precache::Sound.limit(GameProfile::default()), 256);
        assert_eq!(Precache::Model.limit(GameProfile::default()), 256);
        for (profile, limit) in [(GameProfile::default(), 256), (vkquake(), 2048)] {
            let mut engine = EngineState::new(profile, "test", 0, 1);
            for n in 1..limit {
                engine
                    .precache(Precache::Sound, &format!("s{n}.wav"))
                    .unwrap();
            }
            assert_eq!(engine.sound_precache.len(), limit);
            assert!(engine.precache(Precache::Sound, "full.wav").is_err());
        }
    }

    // spec BUILTIN-1.2: a PF_Fixme gap number is the runtime error with id's spelling.
    #[test]
    fn fixme_gap_errors() {
        let mut f = Fixture::new(5, 0, vec![0], 0);
        f.run_err(ServerState::Active, "unimplemented bulitin");
    }

    // spec BUILTIN-16.1: break is a fatal error carrying id's message.
    #[test]
    fn break_statement_errors() {
        let mut f = Fixture::new(6, 0, vec![0], 0);
        f.run_err(ServerState::Active, "break statement");
        assert_eq!(f.printed(), "break statement\n");
    }

    // spec BUILTIN-3.4: a builtin that does nothing for what it was given says so on the console
    // spec BUILTIN-11.2, BUILTIN-11.5, BUILTIN-11.8, BUILTIN-12.2, BUILTIN-12.4: what each prints
    #[test]
    fn a_builtin_says_what_is_wrong_on_the_console() {
        let (strings, offsets) = string_table(&["x.wav"]);
        let name = offsets[0];
        // Each builtin, the parameter that has the name, how many it has, and its message.
        let cases = [
            (24, 1, 2, "tried to sprint to a non-client\n"),
            (73, 1, 2, "tried to sprint to a non-client\n"),
            (72, 0, 2, "Cvar_Set: variable x.wav not found\n"),
            (8, 2, 5, "SV_StartSound: x.wav not precacheed\n"),
            (74, 1, 4, "no precache: x.wav\n"),
        ];
        for (number, parm, argc, message) in cases {
            let mut f = Fixture::new(number, argc, strings.clone(), 1);
            f.set_parm_i(parm, name);
            f.run_ok(ServerState::Active);
            assert_eq!(f.printed(), message, "builtin {number}");
        }
        for number in [46, 70] {
            let mut f = Fixture::new(number, 1, strings.clone(), 1);
            f.set_parm_i(0, name);
            f.builtins.engine_mut().command_buffer = vec![b' '; 8190];
            f.run_ok(ServerState::Active);
            assert_eq!(f.printed(), "Cbuf_AddText: overflow\n", "builtin {number}");
        }
    }

    // spec BUILTIN-16.1, BUILTIN-16.2: `error` and `objerror` print which function raised them, the
    // text, and `self` as it was
    #[test]
    fn a_programs_error_prints_self() {
        for (number, kind) in [(10, "SERVER"), (11, "OBJECT")] {
            let (strings, offsets) = string_table(&["oops"]);
            let mut f = Fixture::new(number, 1, strings, 0);
            f.set_parm_i(0, offsets[0]);
            let _me = f.machine.edicts_mut().alloc(0.0).unwrap();
            f.set_global_entity("self", 1);
            f.set_field_f(1, "health", 7.0);
            f.run_err(ServerState::Active, "oops");
            let printed = f.printed();
            let wanted = format!("======{kind} ERROR in :\noops\n\nEDICT 1:\n");
            assert!(printed.starts_with(&wanted), "{printed}");
        }
    }

    // ----- BUILTIN-9.4: setmodel sets modelindex and size from the bounds -----

    // spec BUILTIN-9.4: setmodel of a precached .mdl sets modelindex to its list entry and the
    // size to maxs - mins; pins the size subtraction in b_setmodel.
    #[test]
    fn setmodel_sets_modelindex_and_size() {
        let (strings, offsets) = string_table(&["progs/x.mdl"]);
        let mut f = Fixture::new(3, 2, strings, 0);
        f.builtins
            .engine_mut()
            .precache(Precache::Model, "progs/x.mdl")
            .unwrap();
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_i(1, offsets[0]);
        f.run_ok(ServerState::Active);
        // model_precache is "", "maps/<map>.bsp", then "progs/x.mdl" at index 2.
        assert_eq!(f.field_f(1, "modelindex"), 2.0);
        // size = maxs - mins = 16 - (-16) = 32 on every axis.
        assert_eq!(f.field_v(1, "size"), [32.0, 32.0, 32.0]);
    }

    // ----- BUILTIN-8.6: findradius delta and inclusion -----

    // spec BUILTIN-8.6: findradius includes an edict whose centre is within the radius and
    // excludes one outside it; pins the radius_delta arithmetic and the comparison.
    #[test]
    fn findradius_excludes_far_edicts() {
        let mut f = Fixture::new(22, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1, near
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2, far
        f.set_field_f(1, "solid", 1.0);
        f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
        f.set_field_f(2, "solid", 1.0);
        f.set_field_v(2, "origin", [1000.0, 0.0, 0.0]);
        f.set_parm_v(0, [0.0, 0.0, 0.0]);
        f.set_parm_f(1, 100.0);
        f.run_ok(ServerState::Active);
        // Only edict 1 is within 100 units; it is the chain head, its chain is the world.
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        assert_eq!(f.return_i(), e1.bits());
        let chain = SystemDefs::QUAKE.field_by_name("chain").unwrap().slot;
        assert_eq!(
            f.machine
                .edicts()
                .field(EdictNumber::new(1), chain)
                .unwrap()
                .as_i32(),
            0
        );
    }

    // ----- BUILTIN-13: the remaining Write* builtins and their byte counts -----

    // spec BUILTIN-13.2: WriteChar, WriteByte and WriteAngle append one byte; WriteShort and
    // WriteCoord append two; WriteLong four; to the unreliable datagram (MSG_BROADCAST).
    #[test]
    fn write_builtins_byte_counts() {
        let cases = [(52u32, 1usize), (53, 1), (57, 1), (54, 2), (56, 2), (55, 4)];
        for (number, bytes) in cases {
            let mut f = Fixture::new(number, 2, vec![0], 0);
            f.set_parm_f(0, 0.0); // MSG_BROADCAST
            f.set_parm_f(1, 1.0);
            f.run_ok(ServerState::Active);
            assert_eq!(f.engine().buffers.unreliable, bytes, "builtin {number}");
        }
    }

    // spec BUILTIN-13.2: WriteString appends the string bytes plus a NUL to the datagram.
    #[test]
    fn write_string_appends_text_and_nul() {
        let (strings, offsets) = string_table(&["abc"]);
        let mut f = Fixture::new(58, 2, strings, 0);
        f.set_parm_f(0, 0.0); // MSG_BROADCAST
        f.set_parm_i(1, offsets[0]);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.unreliable, 4); // "abc" + NUL
    }

    // spec BUILTIN-13.2: WriteEntity reads the destination, then the entity, and appends two
    // bytes; a bad entity value is the fatal NUM_FOR_EDICT error.
    #[test]
    fn write_entity_appends_two_bytes() {
        let mut f = Fixture::new(59, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_f(0, 2.0); // MSG_ALL, the reliable datagram
        f.set_parm_i(1, e1.bits());
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.reliable, 2);
    }

    // spec BUILTIN-13.1: WriteByte to MSG_ALL uses the reliable datagram and to MSG_INIT the
    // signon buffer, so the write_dest match arms for 2 and 3 are pinned.
    #[test]
    fn write_dest_all_and_init() {
        let mut f = Fixture::new(52, 2, vec![0], 0);
        f.set_parm_f(0, 2.0); // MSG_ALL
        f.set_parm_f(1, 1.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.reliable, 1);
        assert_eq!(f.engine().buffers.unreliable, 0);

        let mut g = Fixture::new(52, 2, vec![0], 0);
        g.set_parm_f(0, 3.0); // MSG_INIT
        g.set_parm_f(1, 1.0);
        g.run_ok(ServerState::Active);
        assert_eq!(g.engine().buffers.signon, 1);
    }

    // spec BUILTIN-13.1: WriteByte to MSG_ONE of a valid client slot keeps nothing (DIFF-6.5)
    // and succeeds, so the MSG_ONE in-range branch of write_dest is pinned.
    #[test]
    fn write_one_valid_client_succeeds() {
        let mut f = Fixture::new(52, 2, vec![0], 1);
        f.set_global_entity("msg_entity", 1); // client slot 1
        f.set_parm_f(0, 1.0); // MSG_ONE
        f.set_parm_f(1, 1.0);
        f.run_ok(ServerState::Active);
        // Nothing is kept for a client's reliable message.
        assert_eq!(f.engine().buffers.unreliable, 0);
        assert_eq!(f.engine().buffers.reliable, 0);
    }

    // ----- BUILTIN-12: ambientsound, particle success paths -----

    // spec BUILTIN-12.4: ambientsound of a precached sound appends to the signon buffer.
    #[test]
    fn ambientsound_appends_to_signon() {
        let (strings, offsets) = string_table(&["ambient/x.wav"]);
        let mut f = Fixture::new(74, 4, strings, 0);
        f.builtins
            .engine_mut()
            .precache(Precache::Sound, "ambient/x.wav")
            .unwrap();
        f.set_parm_v(0, [1.0, 2.0, 3.0]);
        f.set_parm_i(1, offsets[0]);
        f.set_parm_f(2, 1.0);
        f.set_parm_f(3, 1.0);
        f.run_ok(ServerState::Active);
        assert!(f.engine().buffers.signon > 0);
    }

    // spec BUILTIN-12.4: ambientsound of a name not precached is a console message, no bytes.
    #[test]
    fn ambientsound_not_precached_is_silent() {
        let (strings, offsets) = string_table(&["none.wav"]);
        let mut f = Fixture::new(74, 4, strings, 0);
        f.set_parm_v(0, [1.0, 2.0, 3.0]);
        f.set_parm_i(1, offsets[0]);
        f.set_parm_f(2, 1.0);
        f.set_parm_f(3, 1.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.signon, 0);
    }

    // spec BUILTIN-12.5: particle appends its bytes to the unreliable datagram.
    #[test]
    fn particle_appends_to_datagram() {
        let mut f = Fixture::new(48, 4, vec![0], 0);
        f.set_parm_v(0, [0.0, 0.0, 0.0]);
        f.set_parm_v(1, [0.0, 0.0, 0.0]);
        f.set_parm_f(2, 7.0);
        f.set_parm_f(3, 10.0);
        f.run_ok(ServerState::Active);
        assert!(f.engine().buffers.unreliable > 0);
    }

    // spec BUILTIN-12.3: a sound with the default volume and attenuation 1 omits two bytes
    // (sound_flag_savings), so the datagram grows by fewer bytes than a non-default sound.
    #[test]
    fn sound_flag_savings_shrink_the_message() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        // Default volume (1.0 * 255 = 255) and attenuation 1.0: both flags saved.
        let mut f = Fixture::new(8, 5, strings.clone(), 0);
        f.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_f(1, 0.0);
        f.set_parm_i(2, offsets[0]);
        f.set_parm_f(3, 1.0); // default volume
        f.set_parm_f(4, 1.0); // attenuation 1
        f.run_ok(ServerState::Active);
        let saved_bytes = f.engine().buffers.unreliable;

        // A non-default volume and attenuation keep both bytes.
        let mut g = Fixture::new(8, 5, strings, 0);
        g.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        _ = g.machine.edicts_mut().alloc(1.0).unwrap();
        let ge1 = g.machine.edicts().edict_num(1).unwrap();
        g.set_parm_i(0, ge1.bits());
        g.set_parm_f(1, 0.0);
        g.set_parm_i(2, offsets[0]);
        g.set_parm_f(3, 0.5); // non-default volume
        g.set_parm_f(4, 2.0); // non-default attenuation
        g.run_ok(ServerState::Active);
        let full_bytes = g.engine().buffers.unreliable;
        assert_eq!(full_bytes, saved_bytes + 2);
    }

    // ----- BUILTIN-11: sprint, centerprint and dprint success -----

    // spec BUILTIN-11.2, BUILTIN-11.3: sprint, centerprint to a valid client and dprint read
    // and check their text and succeed; a non-client sprint is a console message, not an error.
    #[test]
    fn print_builtins_succeed() {
        let (strings, offsets) = string_table(&["hi"]);
        // sprint (24) to client slot 1.
        let mut f = Fixture::new(24, 2, strings.clone(), 1);
        f.set_parm_i(0, f.machine.edicts().edict_num(1).unwrap().bits());
        f.set_parm_i(1, offsets[0]);
        f.run_ok(ServerState::Active);

        // sprint to a non-client (slot 0, the world): a console message, still Ok.
        let mut g = Fixture::new(24, 2, strings.clone(), 1);
        g.set_parm_i(0, g.machine.edicts().edict_num(0).unwrap().bits());
        g.set_parm_i(1, offsets[0]);
        g.run_ok(ServerState::Active);

        // dprint (25) reads and checks the text.
        let mut h = Fixture::new(25, 1, strings, 1);
        h.set_parm_i(0, offsets[0]);
        h.run_ok(ServerState::Active);
    }

    // spec BUILTIN-11.2: sprint of a bad string to a valid client is the invalid string error,
    // proving the client-in-range branch reads the text (not an early Ok).
    #[test]
    fn sprint_valid_client_checks_string() {
        let mut f = Fixture::new(24, 2, vec![0], 1);
        f.set_parm_i(0, f.machine.edicts().edict_num(1).unwrap().bits());
        f.set_parm_i(1, 0x0100_0000); // bad string value
        f.run_err(ServerState::Active, "invalid string");
    }

    // ----- DIFF-7: aim, checkclient, changeyaw, movetogoal -----

    // spec DIFF-7.4: aim returns a copy of v_forward.
    #[test]
    fn aim_returns_v_forward() {
        let mut f = Fixture::new(44, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        // Poison RETURN so a no-op body (leaving RETURN unchanged) is caught.
        f.set_parm_i(0, e1.bits());
        f.set_parm_f(1, 100.0);
        f.machine
            .set_global3(i32::from(PROGS_OFS_RETURN), [Slot::from_f32(-9.0); 3])
            .unwrap();
        let v_forward = SystemDefs::QUAKE.global_by_name("v_forward").unwrap().slot;
        f.machine
            .set_global3(
                i32::try_from(v_forward).unwrap(),
                [0.5, -0.25, 1.0].map(Slot::from_f32),
            )
            .unwrap();
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_v(), [0.5, -0.25, 1.0]);
        // aim copies v_forward into RETURN, so the two agree whatever v_forward holds.
        assert_eq!(f.return_v(), f.sysglobal_v("v_forward"));
        // And it is not the poison value.
        assert_ne!(f.return_v(), [-9.0, -9.0, -9.0]);
    }

    // spec DIFF-7.3: checkclient with no clients returns the world (edict 0).
    #[test]
    fn checkclient_without_clients_returns_world() {
        let mut f = Fixture::new(17, 0, vec![0], 0);
        f.run_ok(ServerState::Active);
        let world = f.machine.edicts().edict_num(0).unwrap();
        assert_eq!(f.return_i(), world.bits());
    }

    // spec DIFF-7.3: checkclient chooses a healthy, non-notarget client in a slot and returns
    // it; pins pick_client's qualifying branch.
    #[test]
    fn checkclient_chooses_a_healthy_client() {
        let mut f = Fixture::new(17, 0, vec![0], 1);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1 is client slot 1
        in_use(&mut f, 1);
        f.set_field_f(1, "health", 100.0);
        f.set_field_f(1, "flags", 0.0);
        f.run_ok(ServerState::Active);
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        assert_eq!(f.return_i(), e1.bits());
    }

    // spec DIFF-7.3: a client with FL_NOTARGET does not qualify, so checkclient's search skips
    // it and chooses the next healthy client; pins pick_client's flag mask.
    #[test]
    fn checkclient_skips_notarget() {
        let mut f = Fixture::new(17, 0, vec![0], 2);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1 is client slot 1
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2 is client slot 2
        in_use(&mut f, 1);
        in_use(&mut f, 2);
        // The search starts from check+1 = 1; slot 1 has FL_NOTARGET, slot 2 qualifies.
        f.set_field_f(1, "health", 100.0);
        f.set_field_f(1, "flags", 128.0); // FL_NOTARGET
        f.set_field_f(2, "health", 100.0);
        f.set_field_f(2, "flags", 0.0);
        f.run_ok(ServerState::Active);
        let e2 = f.machine.edicts().edict_num(2).unwrap();
        assert_eq!(f.return_i(), e2.bits());
    }

    // spec BUILTIN-15.4: ChangeYaw turns self's yaw toward ideal_yaw by at most yaw_speed; a
    // 90-degree target with yaw_speed 20 moves angles_y to anglemod(20).
    #[test]
    fn changeyaw_turns_toward_ideal() {
        let mut f = Fixture::new(49, 0, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_v(1, "angles", [0.0, 0.0, 0.0]);
        f.set_field_f(1, "ideal_yaw", 90.0);
        f.set_field_f(1, "yaw_speed", 20.0);
        f.set_global_entity("self", 1);
        f.run_ok(ServerState::Active);
        // anglemod(20) is 19.995117.
        assert_eq!(f.field_v(1, "angles")[1], 19.995_117);
    }

    // spec BUILTIN-15.4: ChangeYaw of a yaw already at ideal does not move; pins the early
    // return.
    #[test]
    fn changeyaw_at_ideal_does_not_move() {
        let mut f = Fixture::new(49, 0, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_v(1, "angles", [0.0, 45.0, 0.0]);
        f.set_field_f(1, "ideal_yaw", 45.0);
        f.set_field_f(1, "yaw_speed", 20.0);
        f.set_global_entity("self", 1);
        f.run_ok(ServerState::Active);
        assert_eq!(f.field_v(1, "angles")[1], 45.0);
    }

    /// BUILTIN-15.4 as its text gives it: the yaw ChangeYaw leaves for `angles_y`, `ideal` and
    /// `speed`.
    #[expect(
        clippy::float_cmp,
        reason = "spec BUILTIN-15.4: the reference compares exactly, as id's ChangeYaw does"
    )]
    fn spec_change_yaw(angles_y: f32, ideal: f32, speed: f32) -> f32 {
        let current = math::anglemod(angles_y);
        if current == ideal {
            return angles_y;
        }
        let mut mv = ideal - current;
        if ideal > current {
            if mv >= 180.0 {
                mv -= 360.0;
            }
        } else if mv <= -180.0 {
            mv += 360.0;
        }
        if mv > 0.0 {
            if mv > speed {
                mv = speed;
            }
        } else if mv < -speed {
            mv = -speed;
        }
        math::anglemod(current + mv)
    }

    // spec BUILTIN-15.4: ChangeYaw wraps a turn of 180 or more the short way and clamps it to
    // yaw_speed either way, exactly as the statement's text, at each boundary: a turn of
    // exactly +180 and -180, a turn equal to the speed, a 360-degree target from 0 that wraps
    // to no turn, a negative speed, and a NaN target, which id's comparisons leave as NaN
    #[test]
    fn changeyaw_matches_the_statement_at_its_boundaries() {
        let cases = [
            (0.0, 180.0, 10.0),
            (180.0, 0.0, 10.0),
            (0.0, 90.0, 90.0),
            (90.0, 0.0, 90.0),
            (0.0, 360.0, -5.0),
            (0.0, 360.0, 5.0),
            (10.0, 0.0, -5.0),
            (0.0, 200.0, 30.0),
            (200.0, 0.0, 30.0),
            (0.0, 30.0, f32::NAN),
            (30.0, f32::NAN, 10.0),
        ];
        for (angles_y, ideal, speed) in cases {
            let mut f = Fixture::new(49, 0, vec![0], 0);
            _ = f.machine.edicts_mut().alloc(1.0).unwrap();
            f.set_field_v(1, "angles", [0.0, angles_y, 0.0]);
            f.set_field_f(1, "ideal_yaw", ideal);
            f.set_field_f(1, "yaw_speed", speed);
            f.set_global_entity("self", 1);
            f.run_ok(ServerState::Active);
            let want = spec_change_yaw(angles_y, ideal, speed);
            assert_eq!(
                f.field_v(1, "angles")[1].to_bits(),
                want.to_bits(),
                "angles_y {angles_y}, ideal {ideal}, speed {speed}: want {want}"
            );
        }
    }

    // spec DIFF-7.3: a client with health 0 does not qualify, so checkclient's search, which
    // starts at check + 1 (slot 2 here), skips it and wraps round to the healthy slot 1
    #[test]
    fn checkclient_skips_a_client_without_health() {
        let mut f = Fixture::new(17, 0, vec![0], 2);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        in_use(&mut f, 1);
        in_use(&mut f, 2);
        f.set_field_f(1, "health", 100.0);
        f.set_field_f(1, "flags", 0.0);
        f.set_field_f(2, "health", 0.0);
        f.set_field_f(2, "flags", 0.0);
        f.run_ok(ServerState::Active);
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        assert_eq!(f.return_i(), e1.bits());
        assert_eq!(f.engine().checkclient.last_check, 1);
    }

    // spec DIFF-7.8: movetogoal on the ground turns toward ideal_yaw and steps when within 45
    // degrees of it; aligned (ideal 0) it moves origin_x by the step distance.
    #[test]
    fn movetogoal_steps_when_aligned() {
        let mut f = Fixture::new(67, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 512.0); // FL_ONGROUND
        f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
        f.set_field_v(1, "angles", [0.0, 0.0, 0.0]);
        f.set_field_f(1, "ideal_yaw", 0.0);
        f.set_field_f(1, "yaw_speed", 20.0);
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 10.0); // step
        f.run_ok(ServerState::Active);
        // yaw 0 by 10 moves origin_x to 10.
        assert_eq!(f.field_v(1, "origin")[0], 10.0);
    }

    // spec DIFF-7.5: droptofloor sets groundentity to the world (0) and FL_ONGROUND; pins the
    // groundentity write and the flag or.
    #[test]
    fn droptofloor_sets_groundentity_world() {
        let mut f = Fixture::new(34, 0, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 0.0);
        f.set_field_v(1, "origin", [0.0, 0.0, 50.0]);
        f.set_field_i(1, "groundentity", 99); // a wrong value to be overwritten
        f.set_global_entity("self", 1);
        f.run_ok(ServerState::Active);
        assert_eq!(f.field_f(1, "flags"), 512.0); // FL_ONGROUND
        assert_eq!(f.field_i(1, "groundentity"), 0);
        assert_eq!(f.return_f(), 1.0);
    }

    // ----- link_edict: absmin/absmax from origin, mins, maxs and the widen (EDICT-12.2) -----

    // spec BUILTIN-9.1, EDICT-12.2: setorigin links the edict, writing absmin = origin + mins
    // - widen and absmax = origin + maxs + widen; with non-zero origin, mins and maxs every
    // sum in link_edict is distinguishable. A non-item edict widens by 1.
    #[test]
    fn link_edict_absmin_absmax_non_item() {
        let mut f = Fixture::new(2, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_v(1, "mins", [-2.0, -3.0, -4.0]);
        f.set_field_v(1, "maxs", [5.0, 6.0, 7.0]);
        f.set_field_f(1, "flags", 0.0); // not an item: widen 1
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_v(1, [10.0, 20.0, 30.0]); // origin
        f.run_ok(ServerState::Active);
        // absmin = origin + mins - 1.
        assert_eq!(f.field_v(1, "absmin"), [7.0, 16.0, 25.0]);
        // absmax = origin + maxs + 1.
        assert_eq!(f.field_v(1, "absmax"), [16.0, 27.0, 38.0]);
    }

    // spec EDICT-12.2: an item edict (FL_ITEM) widens x and y by 15 and z by 0, so absmin and
    // absmax differ from the non-item widen; pins the widen selection.
    #[test]
    fn link_edict_item_widen() {
        let mut f = Fixture::new(2, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_v(1, "mins", [0.0, 0.0, 0.0]);
        f.set_field_v(1, "maxs", [0.0, 0.0, 0.0]);
        f.set_field_f(1, "flags", 256.0); // FL_ITEM
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_v(1, [100.0, 100.0, 100.0]);
        f.run_ok(ServerState::Active);
        // widen (15, 15, 0): absmin = origin - (15,15,0), absmax = origin + (15,15,0).
        assert_eq!(f.field_v(1, "absmin"), [85.0, 85.0, 100.0]);
        assert_eq!(f.field_v(1, "absmax"), [115.0, 115.0, 100.0]);
    }

    // ----- findradius radius_delta and inclusion boundary (BUILTIN-8.5) -----

    // spec BUILTIN-8.5: findradius measures org to the edict's centre, origin + (mins+maxs)/2;
    // an edict just inside the radius is included and one just outside is excluded, with
    // non-zero origin, mins and maxs so radius_delta's sums are pinned.
    #[test]
    fn findradius_centre_and_boundary() {
        // Edict centre at origin + (mins+maxs)/2 = (10,0,0) + ((-2+4)/2, 0, 0) = (11, 0, 0).
        // Distance from org (0,0,0) is 11.
        let mut inc = Fixture::new(22, 2, vec![0], 0);
        _ = inc.machine.edicts_mut().alloc(1.0).unwrap();
        inc.set_field_f(1, "solid", 1.0);
        inc.set_field_v(1, "origin", [10.0, 0.0, 0.0]);
        inc.set_field_v(1, "mins", [-2.0, 0.0, 0.0]);
        inc.set_field_v(1, "maxs", [4.0, 0.0, 0.0]);
        inc.set_parm_v(0, [0.0, 0.0, 0.0]);
        inc.set_parm_f(1, 11.5); // radius 11.5 > 11: included
        inc.run_ok(ServerState::Active);
        let e1 = inc.machine.edicts().edict_num(1).unwrap();
        assert_eq!(inc.return_i(), e1.bits());

        let mut exc = Fixture::new(22, 2, vec![0], 0);
        _ = exc.machine.edicts_mut().alloc(1.0).unwrap();
        exc.set_field_f(1, "solid", 1.0);
        exc.set_field_v(1, "origin", [10.0, 0.0, 0.0]);
        exc.set_field_v(1, "mins", [-2.0, 0.0, 0.0]);
        exc.set_field_v(1, "maxs", [4.0, 0.0, 0.0]);
        exc.set_parm_v(0, [0.0, 0.0, 0.0]);
        exc.set_parm_f(1, 10.5); // radius 10.5 < 11: excluded, chain stays world
        exc.run_ok(ServerState::Active);
        assert_eq!(exc.return_i(), 0);
    }

    // spec BUILTIN-8.5: a solid-but-SOLID_NOT (0) edict is skipped; pins the `!exact_eq(solid,
    // 0)` guard (an edict with solid 0 is never included even when within the radius).
    #[test]
    fn findradius_skips_solid_not() {
        let mut f = Fixture::new(22, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "solid", 0.0); // SOLID_NOT
        f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
        f.set_parm_v(0, [0.0, 0.0, 0.0]);
        f.set_parm_f(1, 100.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_i(), 0);
    }

    // ----- loop bounds: find, nextent do not examine edict num_edicts (BUILTIN-8.4, 8.8) -----

    // spec BUILTIN-8.4: nextent of the last in-use edict returns the world, not an edict at
    // num_edicts; pins the `number < num_edicts` loop bound.
    #[test]
    fn nextent_past_the_last_is_world() {
        let mut f = Fixture::new(47, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1, num_edicts now 2
        f.machine.edicts_mut().free(EdictNumber::new(1), 1.0); // free edict 1
        // nextent(world): slot 1 is free, so none qualifies below num_edicts (2) -> world.
        f.set_parm_i(0, 0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_i(), 0);
    }

    // spec BUILTIN-8.8: find that matches nothing below num_edicts returns the world; pins the
    // find loop bound and the string comparison.
    #[test]
    fn find_no_match_returns_world() {
        let (strings, offsets) = string_table(&["zzz", "classname_value"]);
        let mut f = Fixture::new(18, 3, strings, 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        let classname = SystemDefs::QUAKE.field_by_name("classname").unwrap().slot;
        f.machine
            .edicts_mut()
            .set_field(EdictNumber::new(1), classname, Slot::from_i32(offsets[1]))
            .unwrap();
        let world = f.machine.edicts().edict_num(0).unwrap();
        f.set_parm_i(0, world.bits());
        f.set_parm_i(1, i32::try_from(classname).unwrap());
        f.set_parm_i(2, offsets[0]); // "zzz" matches nothing
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_i(), 0);
    }

    // ----- setspawnparms, stuffcmd, print_to_client client-range checks -----

    // spec BUILTIN-8.7: setspawnparms of a client slot succeeds; of the world (0) or a slot
    // above maxclients is the range error. Pins the `number < 1 || number > maxclients` test.
    #[test]
    fn setspawnparms_client_range() {
        // Slot 1 with maxclients 2 succeeds.
        let mut ok = Fixture::new(78, 1, vec![0], 2);
        ok.set_parm_i(0, ok.machine.edicts().edict_num(1).unwrap().bits());
        ok.run_ok(ServerState::Active);
        // The world (slot 0) is below 1: the error.
        let mut world = Fixture::new(78, 1, vec![0], 2);
        world.set_parm_i(0, world.machine.edicts().edict_num(0).unwrap().bits());
        world.run_err(ServerState::Active, "Entity is not a client");
    }

    // spec BUILTIN-11.4: stuffcmd to client slot 1 (in range) succeeds; pins the lower bound of
    // the client-range test (slot exactly 1 is valid).
    #[test]
    fn stuffcmd_valid_client_succeeds() {
        let (strings, offsets) = string_table(&["cmd\n"]);
        let mut f = Fixture::new(21, 2, strings, 1);
        f.set_parm_i(0, f.machine.edicts().edict_num(1).unwrap().bits());
        f.set_parm_i(1, offsets[0]);
        f.run_ok(ServerState::Active);
    }

    // spec BUILTIN-11.2: centerprint to a valid client reads and checks its text; a bad string
    // is the invalid string error (pins b_centerprint and print_to_client's in-range branch).
    #[test]
    fn centerprint_valid_client_checks_string() {
        let mut f = Fixture::new(73, 2, vec![0], 1);
        f.set_parm_i(0, f.machine.edicts().edict_num(1).unwrap().bits());
        f.set_parm_i(1, 0x0100_0000); // bad string
        f.run_err(ServerState::Active, "invalid string");
    }

    // spec BUILTIN-11.3: dprint reads and checks its text; a bad string is the invalid string
    // error, proving the body is not a no-op.
    #[test]
    fn dprint_checks_string() {
        let mut f = Fixture::new(25, 1, vec![0], 0);
        f.set_parm_i(0, 0x0100_0000); // bad string
        f.run_err(ServerState::Active, "invalid string");
    }

    // ----- exact message byte counts (BUILTIN-12) -----

    // spec BUILTIN-12.3: a sound with both flags omitted (non-default volume, non-1 attenuation)
    // occupies 13 bytes: svc, flags, volume, attenuation, a short channel, the sound byte and
    // three coordinates. Pins the BUILTIN_SOUND_MAX_BYTES sum.
    #[test]
    fn sound_full_message_is_thirteen_bytes() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        let mut f = Fixture::new(8, 5, strings, 0);
        f.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_f(1, 0.0);
        f.set_parm_i(2, offsets[0]);
        f.set_parm_f(3, 0.5); // non-default volume keeps the volume byte
        f.set_parm_f(4, 2.0); // non-1 attenuation keeps the attenuation byte
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.unreliable, 13);
    }

    // spec BUILTIN-12.5: a particle message occupies 12 bytes: svc, three coords, three
    // direction chars, count and color. Pins BUILTIN_PARTICLE_BYTES.
    #[test]
    fn particle_message_is_twelve_bytes() {
        let mut f = Fixture::new(48, 4, vec![0], 0);
        f.set_parm_v(0, [0.0, 0.0, 0.0]);
        f.set_parm_v(1, [0.0, 0.0, 0.0]);
        f.set_parm_f(2, 7.0);
        f.set_parm_f(3, 10.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.unreliable, 12);
    }

    // spec BUILTIN-12.4: an ambientsound message occupies 10 bytes. Pins
    // BUILTIN_AMBIENTSOUND_BYTES.
    #[test]
    fn ambientsound_message_is_ten_bytes() {
        let (strings, offsets) = string_table(&["ambient/x.wav"]);
        let mut f = Fixture::new(74, 4, strings, 0);
        f.builtins
            .engine_mut()
            .precache(Precache::Sound, "ambient/x.wav")
            .unwrap();
        f.set_parm_v(0, [1.0, 2.0, 3.0]);
        f.set_parm_i(1, offsets[0]);
        f.set_parm_f(2, 1.0);
        f.set_parm_f(3, 1.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.signon, 10);
    }

    // spec BUILTIN-12.8: a makestatic message occupies 14 bytes and frees the edict. Pins
    // BUILTIN_MAKESTATIC_BYTES.
    #[test]
    fn makestatic_message_is_fourteen_bytes() {
        let mut f = Fixture::new(69, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.run_ok(ServerState::Active);
        assert_eq!(f.engine().buffers.signon, 14);
    }

    // spec BUILTIN-12.1: sound checks volume, then attenuation, then channel, in that order; a
    // bad attenuation after a valid volume is the attenuation error, and a bad channel after a
    // valid volume and attenuation is the channel error. Pins the order of the three checks.
    #[test]
    fn sound_checks_attenuation_then_channel() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        let mut atten = Fixture::new(8, 5, strings.clone(), 0);
        atten
            .builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        atten.set_parm_f(1, 0.0); // channel ok
        atten.set_parm_i(2, offsets[0]);
        atten.set_parm_f(3, 1.0); // volume 255 ok
        atten.set_parm_f(4, 5.0); // attenuation > 4: the attenuation error
        atten.run_err(ServerState::Active, "SV_StartSound: attenuation = 5.000000");

        let mut chan = Fixture::new(8, 5, strings, 0);
        chan.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        chan.set_parm_f(1, 9.0); // channel > 7: the channel error
        chan.set_parm_i(2, offsets[0]);
        chan.set_parm_f(3, 1.0); // volume ok
        chan.set_parm_f(4, 1.0); // attenuation ok
        chan.run_err(ServerState::Active, "SV_StartSound: channel = 9");
    }

    // ----- checkclient reconsider interval and the walkmove/movetogoal flag masks -----

    // spec DIFF-7.3: checkclient reconsiders only when the clock has advanced at least 0.1s
    // since the last choice; with the clock at the default 1.0 and last_check_time 1.0 it does
    // not reconsider, keeping last_check (world). Pins the interval test.
    #[test]
    fn checkclient_keeps_choice_within_interval() {
        let mut f = Fixture::new(17, 0, vec![0], 1);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        in_use(&mut f, 1);
        f.set_field_f(1, "health", 100.0);
        // The last check was already made at the current clock, so no reconsider; last_check
        // starts at 0 (world), which is returned.
        f.builtins.engine_mut().checkclient.last_check_time = 1.0;
        f.builtins.engine_mut().checkclient.last_check = 0;
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_i(), 0);
    }

    // spec DIFF-7.7: walkmove with only FL_FLY set (not FL_ONGROUND or FL_SWIM) still moves,
    // returning 1; pins the FL_ONGROUND|FL_FLY|FL_SWIM mask (a single flag passes).
    #[test]
    fn walkmove_with_fly_flag() {
        let mut f = Fixture::new(32, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 1.0); // FL_FLY
        f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 0.0);
        f.set_parm_f(1, 10.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_f(), 1.0);
        assert_eq!(f.field_v(1, "origin")[0], 10.0);
    }

    // spec DIFF-7.8: movetogoal with only FL_SWIM set moves; pins the movetogoal flag mask.
    #[test]
    fn movetogoal_with_swim_flag() {
        let mut f = Fixture::new(67, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 2.0); // FL_SWIM
        f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
        f.set_field_v(1, "angles", [0.0, 0.0, 0.0]);
        f.set_field_f(1, "ideal_yaw", 0.0);
        f.set_field_f(1, "yaw_speed", 20.0);
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 10.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.field_v(1, "origin")[0], 10.0);
    }

    // spec DIFF-7.8: movetogoal does not step when the yaw is more than 45 degrees from
    // ideal_yaw; with angles_y 0 and ideal_yaw 90 the delta is -90 (315 excluded range), so it
    // steps, but with ideal_yaw turned far it holds. Pins the 45/315 step window.
    #[test]
    fn movetogoal_holds_when_far_from_ideal() {
        let mut f = Fixture::new(67, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 512.0); // FL_ONGROUND
        f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
        f.set_field_v(1, "angles", [0.0, 100.0, 0.0]); // angles_y 100
        f.set_field_f(1, "ideal_yaw", 0.0); // delta = 100 - 0 = 100, in (45, 315): no step
        f.set_field_f(1, "yaw_speed", 0.0); // do not turn, so angles_y stays ~100
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 10.0);
        f.run_ok(ServerState::Active);
        // No step taken: origin_x unchanged.
        assert_eq!(f.field_v(1, "origin")[0], 0.0);
    }

    // ----- change_yaw: positive and negative turns, clamping and wrap-around (BUILTIN-15.4) -----

    // spec BUILTIN-15.4: a turn larger than yaw_speed is clamped to yaw_speed in both
    // directions, and a turn smaller than yaw_speed is taken in full; a target across the
    // 0/360 seam takes the short way. Each case pins a branch of the turn logic.
    #[test]
    fn changeyaw_cases() {
        let cases = [
            // (angles_y, ideal, yaw_speed, expected_angles_y)
            (0.0f32, 90.0f32, 20.0f32, 19.995_117f32), // positive, clamped
            (90.0, 0.0, 20.0, 69.999_39),              // negative, clamped
            (0.0, 10.0, 20.0, 9.997_559),              // positive, not clamped
            (10.0, 350.0, 30.0, 350.002_44),           // wrap down the short way
            (350.0, 10.0, 30.0, 9.997_559),            // wrap up the short way
            (20.0, 10.0, 30.0, 9.997_559),             // negative, not clamped
        ];
        for (angles_y, ideal, speed, expected) in cases {
            let mut f = Fixture::new(49, 0, vec![0], 0);
            _ = f.machine.edicts_mut().alloc(1.0).unwrap();
            f.set_field_v(1, "angles", [0.0, angles_y, 0.0]);
            f.set_field_f(1, "ideal_yaw", ideal);
            f.set_field_f(1, "yaw_speed", speed);
            f.set_global_entity("self", 1);
            f.run_ok(ServerState::Active);
            assert_eq!(
                f.field_v(1, "angles")[1],
                expected,
                "angles_y {angles_y} ideal {ideal} speed {speed}"
            );
        }
    }

    // ----- field and argument helpers and guards -----

    // spec BUILTIN-8.3: a field slot exactly at entityfields is out of range (invalid field),
    // and one just below is valid; pins checked_field's `slot < fields` bound.
    #[test]
    fn checked_field_boundary() {
        // entityfields is 105 (ENTITY_FIELDS); slot 105 is invalid, 104 is valid.
        let (strings, offsets) = string_table(&["x"]);
        let mut bad = Fixture::new(18, 3, strings.clone(), 0); // find
        _ = bad.machine.edicts_mut().alloc(1.0).unwrap();
        bad.set_parm_i(0, bad.machine.edicts().edict_num(0).unwrap().bits());
        bad.set_parm_i(1, 105); // == entityfields: invalid field
        bad.set_parm_i(2, offsets[0]);
        bad.run_err(ServerState::Active, "invalid field");

        // Slot 104 is a valid field; find examines edict 1 and finds no match, returns world.
        let mut ok = Fixture::new(18, 3, strings, 0);
        _ = ok.machine.edicts_mut().alloc(1.0).unwrap();
        ok.set_parm_i(0, ok.machine.edicts().edict_num(0).unwrap().bits());
        ok.set_parm_i(1, 104);
        ok.set_parm_i(2, offsets[0]);
        ok.run_ok(ServerState::Active);
        assert_eq!(ok.return_i(), 0);
    }

    // spec BUILTIN-2.9: setorigin reads its edict with the G_EDICT check; a negative entity
    // value (names no edict) is invalid entity, pinning checked_edict's `number >= 0` guard
    // and read_parm_edict.
    #[test]
    fn setorigin_negative_entity_is_invalid() {
        let mut f = Fixture::new(2, 2, vec![0], 0);
        f.set_parm_i(0, -4); // a negative entity value
        f.set_parm_v(1, [1.0, 2.0, 3.0]);
        f.run_err(ServerState::Active, "invalid entity");
    }

    // spec BUILTIN-12.8: makestatic of an edict whose model field names an engine string that
    // is not a precached model is the fatal not-precached error, exercising the model field's
    // read and resolve_string on an engine-made value.
    #[test]
    fn makestatic_unprecached_model_errors() {
        let mut f = Fixture::new(69, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        // Make an engine string "progs/none.mdl" and store its value in the model field.
        let value = f
            .builtins
            .engine_mut()
            .strings
            .make(b"progs/none.mdl".to_vec());
        f.set_field_i(1, "model", value);
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.run_err(
            ServerState::Active,
            "SV_ModelIndex: model progs/none.mdl not precached",
        );
    }

    // spec BUILTIN-10.2: a precache string whose first byte is a space or below is Bad string;
    // a high-bit first byte is also Bad string. Pins bad_precache_string's `|| byte <= b' '`.
    #[test]
    fn precache_bad_string_variants() {
        // A leading space.
        let (strings, offsets) = string_table(&[" x.wav"]);
        let mut space = Fixture::new(19, 1, strings, 0);
        space.set_parm_i(0, offsets[0]);
        space.run_err(ServerState::Loading, "Bad string");

        // A high-bit first byte (0x80).
        let mut bytes = vec![0_u8];
        let off = i32::try_from(bytes.len()).unwrap();
        bytes.extend_from_slice(&[0x80, b'a', 0]);
        while !bytes.len().is_multiple_of(4) {
            bytes.push(0);
        }
        let mut high = Fixture::new(19, 1, bytes, 0);
        high.set_parm_i(0, off);
        high.run_err(ServerState::Loading, "Bad string");
    }

    // spec VM-7.3, EDICT-13.1: engine_string resolves an engine-allocated string value the
    // state holds, so a setmodel of a model named by an engine string (e.g. the world's model)
    // resolves and finds the precached entry; pins MockBuiltins::engine_string.
    #[test]
    fn engine_string_resolves_in_setmodel() {
        let mut f = Fixture::new(3, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        // Precache a model and make an engine string naming it.
        f.builtins
            .engine_mut()
            .precache(Precache::Model, "progs/e.mdl")
            .unwrap();
        let value = f
            .builtins
            .engine_mut()
            .strings
            .make(b"progs/e.mdl".to_vec());
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_i(1, value); // the engine-string value
        f.run_ok(ServerState::Active);
        // model is the engine-string value itself; modelindex is the list entry.
        assert_eq!(f.field_i(1, "model"), value);
        assert!(f.field_f(1, "modelindex") > 0.0);
    }

    // spec VM-7.3, EDICT-13.1, EDICT-13.3: the engine_string trait method returns the text of
    // an engine-allocated string the state holds and None for a value it does not, so the VM's
    // string opcodes can resolve one. Pins MockBuiltins::engine_string's bytes.
    #[test]
    fn engine_string_returns_the_held_text() {
        let mut builtins = MockBuiltins::default();
        let value = builtins.engine_mut().strings.make(b"netname".to_vec());
        assert_eq!(
            qc_vm::Builtins::engine_string(&builtins, value),
            Some(b"netname".as_slice())
        );
        // A value no engine string holds is None.
        assert_eq!(qc_vm::Builtins::engine_string(&builtins, -999), None);
        assert_eq!(qc_vm::Builtins::engine_string(&builtins, 5), None);
    }

    // spec BUILTIN-6.6: b_random writes a value to RETURN; poisoning RETURN first proves the
    // body writes it (a no-op body would leave the poison).
    #[test]
    fn random_writes_the_return_slot() {
        let mut f = Fixture::new(7, 0, vec![0], 0);
        f.machine
            .set_global(i32::from(PROGS_OFS_RETURN), Slot::from_f32(-42.0))
            .unwrap();
        f.run_ok(ServerState::Active);
        assert_ne!(f.return_f(), -42.0);
        assert!((0.0..=1.0).contains(&f.return_f()));
    }

    // spec BUILTIN-9.2: setsize of equal mins and maxs on an axis is not backwards and
    // succeeds (a flat box); pins the `a > b` test against `>=`/`==` (equal must pass).
    #[test]
    fn setsize_equal_bounds_succeed() {
        let mut f = Fixture::new(4, 3, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        f.set_parm_i(0, e1.bits());
        f.set_parm_v(1, [5.0, 0.0, -3.0]); // min
        f.set_parm_v(2, [5.0, 0.0, -3.0]); // max equal on every axis
        f.run_ok(ServerState::Active);
        assert_eq!(f.field_v(1, "size"), [0.0, 0.0, 0.0]);
    }

    // spec BUILTIN-12.1: a sound volume of exactly 0 or 255 is in range and succeeds; 256 (vol
    // > 1) is the fatal volume error. Pins the 0..=255 range boundaries.
    #[test]
    fn sound_volume_boundaries() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        for vol in [0.0f32, 1.0] {
            let mut f = Fixture::new(8, 5, strings.clone(), 0);
            f.builtins
                .engine_mut()
                .precache(Precache::Sound, "misc/x.wav")
                .unwrap();
            _ = f.machine.edicts_mut().alloc(1.0).unwrap();
            let e1 = f.machine.edicts().edict_num(1).unwrap();
            f.set_parm_i(0, e1.bits());
            f.set_parm_f(1, 0.0);
            f.set_parm_i(2, offsets[0]);
            f.set_parm_f(3, vol); // 0 -> 0, 1.0 -> 255: both in range
            f.set_parm_f(4, 1.0);
            f.run_ok(ServerState::Active);
        }
        // Just above 255 (vol slightly over 1) is out of range.
        let mut over = Fixture::new(8, 5, strings, 0);
        over.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        over.set_parm_f(1, 0.0);
        over.set_parm_i(2, offsets[0]);
        over.set_parm_f(3, 256.0 / 255.0); // 256
        over.set_parm_f(4, 1.0);
        over.run_err(ServerState::Active, "SV_StartSound: volume = 256");
    }

    // spec BUILTIN-12.2: a sound or particle is dropped only when the datagram is strictly past
    // MAX_DATAGRAM - 16 (1008); at exactly 1008 it still appends. Pins the `> 1008` boundary.
    #[test]
    fn sound_datagram_boundary() {
        use crate::engine_state::MessageDest;
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        // Exactly 1008 bytes used: a sound still appends (1008 > 1008 is false).
        let mut at = Fixture::new(8, 5, strings.clone(), 0);
        at.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        at.builtins
            .engine_mut()
            .append_message(MessageDest::Broadcast, 1008)
            .unwrap();
        _ = at.machine.edicts_mut().alloc(1.0).unwrap();
        let e1 = at.machine.edicts().edict_num(1).unwrap();
        at.set_parm_i(0, e1.bits());
        at.set_parm_f(1, 0.0);
        at.set_parm_i(2, offsets[0]);
        at.set_parm_f(3, 0.5);
        at.set_parm_f(4, 2.0);
        at.run_ok(ServerState::Active);
        assert!(at.engine().buffers.unreliable > 1008);

        // One past the threshold (1009): the sound is dropped, size unchanged.
        let mut past = Fixture::new(8, 5, strings, 0);
        past.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        past.builtins
            .engine_mut()
            .append_message(MessageDest::Broadcast, 1009)
            .unwrap();
        past.set_parm_i(0, past.machine.edicts().edict_num(0).unwrap().bits());
        past.set_parm_f(1, 0.0);
        past.set_parm_i(2, offsets[0]);
        past.set_parm_f(3, 0.5);
        past.set_parm_f(4, 2.0);
        past.run_ok(ServerState::Active);
        assert_eq!(past.engine().buffers.unreliable, 1009);
    }

    // spec BUILTIN-12.5: particle is dropped only when the datagram is strictly past 1008; at
    // exactly 1008 it still appends. Pins b_particle's `> 1008` boundary.
    #[test]
    fn particle_datagram_boundary() {
        use crate::engine_state::MessageDest;
        let mut at = Fixture::new(48, 4, vec![0], 0);
        at.builtins
            .engine_mut()
            .append_message(MessageDest::Broadcast, 1008)
            .unwrap();
        at.set_parm_v(0, [0.0, 0.0, 0.0]);
        at.set_parm_v(1, [0.0, 0.0, 0.0]);
        at.set_parm_f(2, 1.0);
        at.set_parm_f(3, 1.0);
        at.run_ok(ServerState::Active);
        assert!(at.engine().buffers.unreliable > 1008);

        let mut past = Fixture::new(48, 4, vec![0], 0);
        past.builtins
            .engine_mut()
            .append_message(MessageDest::Broadcast, 1009)
            .unwrap();
        past.set_parm_v(0, [0.0, 0.0, 0.0]);
        past.set_parm_v(1, [0.0, 0.0, 0.0]);
        past.set_parm_f(2, 1.0);
        past.set_parm_f(3, 1.0);
        past.run_ok(ServerState::Active);
        assert_eq!(past.engine().buffers.unreliable, 1009);
    }

    // spec BUILTIN-11.4: stuffcmd to the client slot exactly at maxclients succeeds (the upper
    // bound is inclusive); a slot one past it is the non-client error. Pins the `> maxclients`
    // upper bound.
    #[test]
    fn stuffcmd_upper_bound() {
        let (strings, offsets) = string_table(&["cmd\n"]);
        // maxclients 2, slot 2 is valid (exactly at the bound).
        let mut ok = Fixture::new(21, 2, strings.clone(), 2);
        ok.set_parm_i(0, ok.machine.edicts().edict_num(2).unwrap().bits());
        ok.set_parm_i(1, offsets[0]);
        ok.run_ok(ServerState::Active);
        // Slot 3 with maxclients 2 is one past the bound: the non-client error.
        let mut fail = Fixture::new(21, 2, strings, 2);
        _ = fail.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2
        _ = fail.machine.edicts_mut().alloc(1.0).unwrap(); // edict 3 (not a client slot)
        fail.set_parm_i(0, fail.machine.edicts().edict_num(3).unwrap().bits());
        fail.set_parm_i(1, offsets[0]);
        fail.run_err(ServerState::Active, "Parm 0 not a client");
    }

    // spec BUILTIN-11.2: sprint to the client slot exactly at maxclients reads its text (so a
    // bad string errors), proving the upper bound is inclusive; pins print_to_client's
    // `client > maxclients`.
    #[test]
    fn sprint_upper_bound_reads_text() {
        let mut f = Fixture::new(24, 2, vec![0], 2);
        f.set_parm_i(0, f.machine.edicts().edict_num(2).unwrap().bits()); // slot 2 == maxclients
        f.set_parm_i(1, 0x0100_0000); // bad string
        f.run_err(ServerState::Active, "invalid string");
    }

    // spec BUILTIN-13.1: a negative Write destination is a bad destination (the match's
    // default arm), pinning write_dest against a `to < 0` becoming `to > 0`.
    #[test]
    fn write_dest_negative_is_bad() {
        let mut f = Fixture::new(52, 2, vec![0], 0);
        f.set_parm_f(0, -1.0); // a negative destination
        f.set_parm_f(1, 1.0);
        f.run_err(ServerState::Active, "WriteDest: bad destination");
    }

    // spec BUILTIN-13.1: MSG_ONE whose msg_entity is the world (slot 0, below 1) is the
    // not-a-client error; pins write_dest's `number < 1` lower bound (the world is not a
    // client).
    #[test]
    fn write_one_to_world_is_not_a_client() {
        let mut f = Fixture::new(52, 2, vec![0], 2);
        f.set_global_entity("msg_entity", 0); // the world
        f.set_parm_f(0, 1.0); // MSG_ONE
        f.set_parm_f(1, 1.0);
        f.run_err(ServerState::Active, "WriteDest: not a client");
    }

    // spec DIFF-7.8: movetogoal steps when the yaw delta is exactly 45 (the window is strictly
    // greater than 45), so at angles_y 45, ideal 0 it still steps; pins the `> 45.0` bound.
    #[test]
    fn movetogoal_steps_at_exactly_45() {
        let mut f = Fixture::new(67, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 512.0); // FL_ONGROUND
        f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
        f.set_field_v(1, "angles", [0.0, 45.0, 0.0]); // delta = 45 - 0 = 45, not > 45: steps
        f.set_field_f(1, "ideal_yaw", 0.0);
        f.set_field_f(1, "yaw_speed", 0.0); // do not turn, keep angles_y 45
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 10.0);
        f.run_ok(ServerState::Active);
        // yaw 0 step 10 moves origin_x to 10.
        assert_eq!(f.field_v(1, "origin")[0], 10.0);
    }

    // spec BUILTIN-12.1: a sound attenuation of exactly 0 or 4 is in range and succeeds; a
    // value below 0 or above 4 is the fatal attenuation error. Pins the 0..=4 bounds.
    #[test]
    fn sound_attenuation_boundaries() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        for atten in [0.0f32, 4.0] {
            let mut f = Fixture::new(8, 5, strings.clone(), 0);
            f.builtins
                .engine_mut()
                .precache(Precache::Sound, "misc/x.wav")
                .unwrap();
            _ = f.machine.edicts_mut().alloc(1.0).unwrap();
            let e1 = f.machine.edicts().edict_num(1).unwrap();
            f.set_parm_i(0, e1.bits());
            f.set_parm_f(1, 0.0);
            f.set_parm_i(2, offsets[0]);
            f.set_parm_f(3, 0.5);
            f.set_parm_f(4, atten);
            f.run_ok(ServerState::Active);
        }
        // Just below 0 is out of range.
        let mut low = Fixture::new(8, 5, strings, 0);
        low.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        low.set_parm_f(1, 0.0);
        low.set_parm_i(2, offsets[0]);
        low.set_parm_f(3, 0.5);
        low.set_parm_f(4, -0.5); // below 0
        low.run_err(
            ServerState::Active,
            "SV_StartSound: attenuation = -0.500000",
        );
    }

    // spec BUILTIN-12.1: a sound channel of exactly 0 or 7 is in range and succeeds; 8 is the
    // fatal channel error. Pins the 0..=7 bounds.
    #[test]
    fn sound_channel_boundaries() {
        let (strings, offsets) = string_table(&["misc/x.wav"]);
        for chan in [0.0f32, 7.0] {
            let mut f = Fixture::new(8, 5, strings.clone(), 0);
            f.builtins
                .engine_mut()
                .precache(Precache::Sound, "misc/x.wav")
                .unwrap();
            _ = f.machine.edicts_mut().alloc(1.0).unwrap();
            let e1 = f.machine.edicts().edict_num(1).unwrap();
            f.set_parm_i(0, e1.bits());
            f.set_parm_f(1, chan);
            f.set_parm_i(2, offsets[0]);
            f.set_parm_f(3, 0.5);
            f.set_parm_f(4, 1.0);
            f.run_ok(ServerState::Active);
        }
        let mut over = Fixture::new(8, 5, strings, 0);
        over.builtins
            .engine_mut()
            .precache(Precache::Sound, "misc/x.wav")
            .unwrap();
        over.set_parm_f(1, 8.0); // channel 8 > 7
        over.set_parm_i(2, offsets[0]);
        over.set_parm_f(3, 0.5);
        over.set_parm_f(4, 1.0);
        over.run_err(ServerState::Active, "SV_StartSound: channel = 8");
    }

    // spec DIFF-7.5: droptofloor ORs FL_ONGROUND into the existing flags; an edict already on
    // the ground keeps the bit (OR, not XOR). Pins the `flags | FL_ONGROUND` against `^`.
    #[test]
    fn droptofloor_keeps_onground_when_set() {
        let mut f = Fixture::new(34, 0, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 512.0); // FL_ONGROUND already set
        f.set_field_v(1, "origin", [0.0, 0.0, 50.0]);
        f.set_global_entity("self", 1);
        f.run_ok(ServerState::Active);
        // 512 | 512 = 512; XOR would clear it to 0.
        assert_eq!(f.field_f(1, "flags"), 512.0);
    }

    // spec BUILTIN-8.5: findradius measures the signed delta org - centre; with a non-zero org
    // the sign matters, so an edict is included for the true delta but excluded if the
    // subtraction became an addition. Pins `o - centre` in radius_delta.
    #[test]
    fn findradius_delta_sign() {
        // org_x = 5, centre_x = origin 10 + (mins+maxs)/2 = 10 + 0 = 10; delta = 5 - 10 = -5,
        // distance 5. The addition 5 + 10 = 15 would be distance 15.
        let mut f = Fixture::new(22, 2, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "solid", 1.0);
        f.set_field_v(1, "origin", [10.0, 0.0, 0.0]);
        f.set_field_v(1, "mins", [0.0, 0.0, 0.0]);
        f.set_field_v(1, "maxs", [0.0, 0.0, 0.0]);
        f.set_parm_v(0, [5.0, 0.0, 0.0]); // org
        f.set_parm_f(1, 8.0); // radius 8: includes distance 5, excludes 15
        f.run_ok(ServerState::Active);
        let e1 = f.machine.edicts().edict_num(1).unwrap();
        assert_eq!(f.return_i(), e1.bits());
    }

    // spec BUILTIN-11.2: sprint to the world (slot 0, below 1) prints a console message and
    // returns without reading the text, so a bad string there is not an error; pins
    // print_to_client's `client < 1` lower bound (and its `||`).
    #[test]
    fn sprint_world_does_not_read_text() {
        let mut f = Fixture::new(24, 2, vec![0], 2);
        f.set_parm_i(0, f.machine.edicts().edict_num(0).unwrap().bits()); // the world
        f.set_parm_i(1, 0x0100_0000); // a bad string, which must not be read
        f.run_ok(ServerState::Active);
    }

    // spec BUILTIN-11.2: sprint to a client slot below maxclients reads its text, so a bad
    // string there is an error; pins print_to_client's `client > maxclients` upper bound
    // (slot 1 with maxclients 2 is valid and must read the text).
    #[test]
    fn sprint_slot_below_max_reads_text() {
        let mut f = Fixture::new(24, 2, vec![0], 2);
        f.set_parm_i(0, f.machine.edicts().edict_num(1).unwrap().bits()); // slot 1 < maxclients 2
        f.set_parm_i(1, 0x0100_0000); // bad string
        f.run_err(ServerState::Active, "invalid string");
    }

    // spec BUILTIN-8.7: setspawnparms of a slot exactly at maxclients succeeds; pins the upper
    // bound `number > maxclients` (slot maxclients is valid).
    #[test]
    fn setspawnparms_upper_bound() {
        let mut f = Fixture::new(78, 1, vec![0], 3);
        f.set_parm_i(0, f.machine.edicts().edict_num(3).unwrap().bits()); // slot 3 == maxclients
        f.run_ok(ServerState::Active);
    }

    // spec DIFF-7.8: movetogoal steps only when `angles_y - ideal_yaw` is not strictly between
    // 45 and 315, so at the window's upper edge a delta of exactly 315 steps and 314, just
    // inside, holds.
    #[test]
    fn movetogoal_steps_at_delta_315_and_holds_at_314() {
        let origin_x_after = |angles_y: f32| {
            let mut f = Fixture::new(67, 1, vec![0], 0);
            _ = f.machine.edicts_mut().alloc(1.0).unwrap();
            f.set_field_f(1, "flags", 512.0); // FL_ONGROUND
            f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
            f.set_field_v(1, "angles", [0.0, angles_y, 0.0]); // delta = angles_y - 0
            f.set_field_f(1, "ideal_yaw", 0.0);
            f.set_field_f(1, "yaw_speed", 0.0); // keep angles_y
            f.set_global_entity("self", 1);
            f.set_parm_f(0, 10.0);
            f.run_ok(ServerState::Active);
            f.field_v(1, "origin")[0]
        };
        // 315 is not strictly less than 315: outside the window, so a step of 10 along yaw 0.
        assert_eq!(origin_x_after(315.0), 10.0);
        // 314 is inside the window: no step.
        assert_eq!(origin_x_after(314.0), 0.0);
    }

    // spec DIFF-7.8: movetogoal with angles_y 100 and ideal_yaw 10 has delta 90 (in the 45..315
    // window, no step); the subtraction becoming an addition would give delta 110 (also in the
    // window), so distinguish with angles_y 10, ideal_yaw 100: delta -90 (not in window,
    // steps), addition 110 (in window, no step). Pins `angles_y - yaw` in b_movetogoal.
    #[test]
    fn movetogoal_delta_is_a_difference() {
        let mut f = Fixture::new(67, 1, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        f.set_field_f(1, "flags", 512.0); // FL_ONGROUND
        f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
        f.set_field_v(1, "angles", [0.0, 10.0, 0.0]);
        f.set_field_f(1, "ideal_yaw", 100.0); // delta = 10 - 100 = -90: not in (45,315), steps
        f.set_field_f(1, "yaw_speed", 0.0); // no turn
        f.set_global_entity("self", 1);
        f.set_parm_f(0, 10.0);
        f.run_ok(ServerState::Active);
        // ideal_yaw 100 step 10: moves along yaw 100. With the addition (delta 110) it would be
        // in the window and not step, leaving origin at 0; the difference steps, so origin
        // moves off 0 on some axis.
        let origin = f.field_v(1, "origin");
        assert!(
            origin[0] != 0.0 || origin[1] != 0.0,
            "a step along yaw 100 moves the origin"
        );
    }

    // spec DIFF-7.3: pick_client does not choose a client whose health is 0 or less; a single
    // client with health exactly 0 leaves checkclient returning the world. Pins pick_client's
    // `health > 0.0` against `>=`.
    #[test]
    fn checkclient_skips_zero_health() {
        let mut f = Fixture::new(17, 0, vec![0], 1);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap();
        in_use(&mut f, 1);
        f.set_field_f(1, "health", 0.0); // exactly 0: does not qualify
        f.set_field_f(1, "flags", 0.0);
        f.run_ok(ServerState::Active);
        let world = f.machine.edicts().edict_num(0).unwrap();
        assert_eq!(f.return_i(), world.bits());
    }

    // spec BUILTIN-2.9: ChangeYaw reads `self` with the G_EDICT check and turns that edict, not
    // a fixed one; with self set to edict 2, edict 2's angles change and edict 1's do not. Pins
    // checked_self against a constant edict.
    #[test]
    fn changeyaw_uses_self_edict() {
        let mut f = Fixture::new(49, 0, vec![0], 0);
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 1
        _ = f.machine.edicts_mut().alloc(1.0).unwrap(); // edict 2
        f.set_field_v(1, "angles", [0.0, 0.0, 0.0]);
        f.set_field_f(1, "ideal_yaw", 90.0);
        f.set_field_f(1, "yaw_speed", 20.0);
        f.set_field_v(2, "angles", [0.0, 0.0, 0.0]);
        f.set_field_f(2, "ideal_yaw", 90.0);
        f.set_field_f(2, "yaw_speed", 20.0);
        f.set_global_entity("self", 2); // turn edict 2
        f.run_ok(ServerState::Active);
        // Edict 2 turned; edict 1 (the constant a mutant would use) did not.
        assert_eq!(f.field_v(2, "angles")[1], 19.995_117);
        assert_eq!(f.field_v(1, "angles")[1], 0.0);
    }

    // spec BUILTIN-8.8: find examines only edicts below num_edicts; with no edict allocated
    // (num_edicts 1) a find whose target is the empty string must not match the in-use,
    // zero-filled edict at index num_edicts. Pins the `number < num_edicts` loop bound against
    // `<=` (which would examine edict 1 and match its empty classname).
    #[test]
    fn find_does_not_examine_edict_at_num_edicts() {
        let mut f = Fixture::new(18, 3, vec![0], 0); // num_edicts starts at 1 (maxclients 0)
        let classname = SystemDefs::QUAKE.field_by_name("classname").unwrap().slot;
        let world = f.machine.edicts().edict_num(0).unwrap();
        f.set_parm_i(0, world.bits()); // start at the world; loop begins at edict 1
        f.set_parm_i(1, i32::try_from(classname).unwrap());
        f.set_parm_i(2, 0); // the empty string, which edict 1's zeroed classname would equal
        f.run_ok(ServerState::Active);
        // Under `<`, edict 1 (== num_edicts) is not examined, so no match: the world.
        assert_eq!(f.return_i(), 0);
    }

    // spec BUILTIN-8.5: findradius links only edicts below num_edicts; with no edict allocated
    // (num_edicts 1) it never examines the in-use, zero-filled edict at index num_edicts, so
    // the chain stays the world. Pins the `number < num_edicts` loop bound against `<=`.
    #[test]
    fn findradius_does_not_examine_edict_at_num_edicts() {
        let mut f = Fixture::new(22, 2, vec![0], 0); // num_edicts 1
        // Make edict 1 (the one at num_edicts) solid and at the origin, so a `<=` bound would
        // include it; a `<` bound never reaches it.
        f.set_field_f(1, "solid", 1.0);
        f.set_field_v(1, "origin", [0.0, 0.0, 0.0]);
        f.set_parm_v(0, [0.0, 0.0, 0.0]);
        f.set_parm_f(1, 100.0);
        f.run_ok(ServerState::Active);
        assert_eq!(f.return_i(), 0);
    }

    // spec BUILTIN-7.4: ftos and then vtos over one engine write the one buffer: vtos returns
    // the value ftos returned, the earlier result's text becomes vtos's, and the change is
    // reported once with vtos's text (DIFF-3.9)
    #[test]
    fn reviewer_ftos_then_vtos_share_one_buffer() {
        let mut f = Fixture::new(26, 1, vec![0], 0);
        f.set_parm_f(0, 5.0);
        f.run_ok(ServerState::Active);
        let value = f.return_i();
        assert_eq!(
            f.builtins.engine_mut().strings.take_temp_change(),
            Some((value, b"5".to_vec()))
        );

        let mut g = Fixture::new(27, 1, vec![0], 0);
        g.builtins = f.builtins;
        g.set_parm_v(0, [1.0, 2.0, 3.0]);
        g.run_ok(ServerState::Active);
        assert_eq!(g.return_i(), value);
        let text = b"'  1.0   2.0   3.0'".to_vec();
        assert_eq!(g.engine().strings.text(value), Some(text.as_slice()));
        assert_eq!(
            g.builtins.engine_mut().strings.take_temp_change(),
            Some((value, text))
        );
        assert_eq!(g.builtins.engine_mut().strings.take_temp_change(), None);
    }

    // spec DIFF-3.9: through dispatch, ftos of a value whose text the buffer already holds
    // reports no change, and a different text reports one
    #[test]
    fn reviewer_repeated_ftos_reports_a_change_only_for_new_text() {
        let mut f = Fixture::new(26, 1, vec![0], 0);
        let mut changes = Vec::new();
        for input in [5.0, 5.0, 6.0, 6.0, 5.0] {
            f.set_parm_f(0, input);
            f.run_ok(ServerState::Active);
            let change = f.builtins.engine_mut().strings.take_temp_change();
            changes.push(change.map(|(_, text)| text));
        }
        assert_eq!(
            changes,
            [
                Some(b"5".to_vec()),
                None,
                Some(b"6".to_vec()),
                None,
                Some(b"5".to_vec())
            ]
        );
    }
}
