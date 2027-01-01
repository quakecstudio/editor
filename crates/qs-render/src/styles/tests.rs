// SPDX-License-Identifier: GPL-3.0-or-later

use qs_client::{Scene, StyleRates};
use qs_units::Vec3;

use super::{LightStyles, MAX_LIGHTSTYLES, StyleLerp};

/// Style `style`'s string is `string`; the others have none.
fn one(style: usize, string: &'static [u8]) -> impl Fn(usize) -> Option<&'static [u8]> {
    move |s| (s == style).then_some(string)
}

// spec REND-5.1: there are 64 styles; a style number past them reads as 0, which no face
// lists, since 255 ends a face's styles
#[test]
fn there_are_64_styles() {
    assert_eq!(MAX_LIGHTSTYLES, 64);
    let styles = LightStyles::at(|_| Some(b"z".as_slice()), 0.0, StyleLerp::Off);
    assert_eq!(styles.value(63), 550);
    assert_eq!(styles.value(64), 0);
    assert_eq!(styles.value(255), 0);
}

// spec REND-5.2: a style with no string, or an empty one, is 256
#[test]
fn a_style_with_no_string_is_256() {
    assert_eq!(LightStyles::unset().value(0), 256);
    assert_eq!(LightStyles::default(), LightStyles::unset());
    assert_eq!(LightStyles::at(|_| None, 3.0, StyleLerp::Off).value(7), 256);
    assert_eq!(
        LightStyles::at(one(7, b""), 3.0, StyleLerp::Off).value(7),
        256
    );
}

// spec REND-5.3: a style is (letter - 'a') * 22 for the letter of frame (int)(time*10) mod
// its length: a is 0, m 264, z 550; a letter before a is negative; a negative time reads the
// first letter
#[test]
fn a_style_is_its_letter_at_ten_a_second() {
    let flicker = one(1, b"amz");
    assert_eq!(LightStyles::at(&flicker, 0.0, StyleLerp::Off).value(1), 0);
    assert_eq!(
        LightStyles::at(&flicker, 0.15, StyleLerp::Off).value(1),
        264,
        "frame 1"
    );
    assert_eq!(
        LightStyles::at(&flicker, 0.29, StyleLerp::Off).value(1),
        550,
        "frame 2, truncated"
    );
    assert_eq!(
        LightStyles::at(&flicker, 0.31, StyleLerp::Off).value(1),
        0,
        "frame 3 wraps to 0"
    );
    assert_eq!(
        LightStyles::at(&flicker, 12.0, StyleLerp::Off).value(1),
        0,
        "frame 120, a multiple of 3"
    );
    assert_eq!(
        LightStyles::at(&flicker, 0.0, StyleLerp::Off).value(0),
        256,
        "another style"
    );
    assert_eq!(
        LightStyles::at(one(2, b"0"), 0.0, StyleLerp::Off).value(2),
        -1078,
        "'0' - 'a' is -49"
    );
    assert_eq!(
        LightStyles::at(&flicker, -0.15, StyleLerp::Off).value(1),
        0,
        "a negative time"
    );
    assert_eq!(
        LightStyles::at(one(1, b"zm"), -0.15, StyleLerp::Off).value(1),
        550,
        "the first letter"
    );
}

// spec REND-5.4: R_BuildLightMap multiplies by the value as an unsigned
#[test]
fn the_scale_is_the_value_as_unsigned() {
    let styles = LightStyles::at(one(2, b"0"), 0.0, StyleLerp::Off);
    assert_eq!(styles.scale(2), (-1078_i32).cast_unsigned());
    assert_eq!(styles.scale(0), 256);
}

// spec REND-5.8: Ironwail's r_lerplightstyles 1, the default, blends toward the next letter by
// the fraction of the tenth of a second gone, wrapping to the first letter, truncated (times
// whose tenths are exact in a float)
#[test]
fn a_style_blends_toward_its_next_letter() {
    let ramp = one(1, b"mn");
    assert_eq!(
        LightStyles::at(&ramp, 0.0, StyleLerp::default()).value(1),
        264
    );
    // m is 12, n 13: 12*22 + 1*22*0.5 = 275.
    assert_eq!(
        LightStyles::at(&ramp, 0.25, StyleLerp::SkipAbrupt).value(1),
        275
    );
    // Frame 1 is n, blending to m again: 286 - 22*0.25 = 280.5, truncated.
    assert_eq!(
        LightStyles::at(&ramp, 0.125, StyleLerp::SkipAbrupt).value(1),
        280
    );
    // A style with no string stays 256.
    assert_eq!(
        LightStyles::at(&ramp, 0.25, StyleLerp::SkipAbrupt).value(0),
        256
    );
    // id's: the letter held for its tenth.
    assert_eq!(LightStyles::at(&ramp, 0.25, StyleLerp::Off).value(1), 264);
    assert_eq!(LightStyles::at(&ramp, 0.125, StyleLerp::Off).value(1), 286);
}

// spec REND-5.8: r_lerplightstyles 1 holds a change of ('m' - 'a') / 2, 6 letters, or more,
// as id does; 2 blends it too
#[test]
fn an_abrupt_change_is_held_unless_always() {
    // a to g is 6: held; a to f is 5: blended.
    let six = one(1, b"ag");
    let five = one(1, b"af");
    assert_eq!(
        LightStyles::at(&six, 0.25, StyleLerp::SkipAbrupt).value(1),
        0
    );
    assert_eq!(
        LightStyles::at(&five, 0.25, StyleLerp::SkipAbrupt).value(1),
        55
    );
    assert_eq!(LightStyles::at(&six, 0.25, StyleLerp::Always).value(1), 66);
    // Downward too: g to a.
    let down = one(1, b"ga");
    assert_eq!(
        LightStyles::at(&down, 0.25, StyleLerp::SkipAbrupt).value(1),
        132
    );
    assert_eq!(LightStyles::at(&down, 0.25, StyleLerp::Always).value(1), 66);
}

// spec REND-5.8: the frame is floor(time*10); a negative time reads the first letter, as
// REND-5.3's id path does
#[test]
fn a_blended_style_at_a_negative_time() {
    let ramp = one(1, b"mn");
    // floor(-2.5) is -3: k = -3 % 2 = -1 reads the first letter, m; n = 0 is m too.
    assert_eq!(
        LightStyles::at(&ramp, -0.25, StyleLerp::Always).value(1),
        264
    );
    let one_letter = one(1, b"z");
    assert_eq!(
        LightStyles::at(&one_letter, 7.33, StyleLerp::Always).value(1),
        550
    );
}

/// A scene of `rates` at `time` whose style 0 is `string`.
fn scene(rates: StyleRates, string: &[u8], time: f32) -> Scene {
    Scene {
        time,
        lightstyles: vec![string.to_vec()],
        style_rates: rates,
        ..Scene::default()
    }
}

// spec H2-22.12: Hexen II's renderer steps a style starting 1, 2 or 3 through the letters after
// it 10, 20 or 30 times a second, unblended, and one with no letters after the rate is 256
#[test]
fn hexen2_styles_take_their_rate() {
    let at = |string: &[u8], time: f32, lerp: StyleLerp| {
        LightStyles::of_scene(&scene(StyleRates::Hexen2, string, time), lerp).value(0)
    };
    // (int)(0.05*20) = 1: 1 % 2 picks map[2], 'z'.
    assert_eq!(at(b"2az", 0.05, StyleLerp::Off), 25 * 22);
    assert_eq!(at(b"2az", 0.0, StyleLerp::Always), 0, "never blended");
    // (int)(0.04*30) = 1, (int)(0.04*10) = 0.
    assert_eq!(at(b"3az", 0.04, StyleLerp::Off), 25 * 22);
    assert_eq!(at(b"1az", 0.04, StyleLerp::Off), 0);
    assert_eq!(at(b"2", 0.5, StyleLerp::Off), 256);
    assert_eq!(
        at(b"mz", 0.1, StyleLerp::Off),
        25 * 22,
        "10 a second without a rate"
    );
    // Quake's reads the digit as a letter.
    let quake = LightStyles::of_scene(&scene(StyleRates::Quake, b"2az", 0.0), StyleLerp::Off);
    assert_eq!(quake.value(0), (i32::from(b'2') - i32::from(b'a')) * 22);
}

/// The styles of a scene of FTE's at 0.25 seconds.
fn ftes(strings: &[&[u8]], colors: Vec<(usize, Vec3)>) -> LightStyles {
    let scene = Scene {
        lightstyles: strings.iter().map(|string| string.to_vec()).collect(),
        style_rates: StyleRates::Fteqw,
        style_colors: colors,
        time: 0.25,
        ..Scene::default()
    };
    LightStyles::of_scene(&scene, StyleLerp::Always)
}

// spec FTEBI-32.8: a letter for each tenth of a second, which does not blend with the next, or a
// brightness, and 264 without a text
#[test]
fn ftes_styles_run() {
    let styles = ftes(&[b"aceza", b"=0.5", b"=2", b"", b"b"], Vec::new());
    let values = [0, 1, 2, 3, 4].map(|style| styles.value(style));
    assert_eq!(values, [88, 128, 512, 264, 22]);
    let many = vec![&b"b"[..]; 300];
    assert_eq!(ftes(&many, Vec::new()).value(254), 22, "past id's 64");
}

// spec FTEBI-32.8: a style's colour is a share of its brightness
#[test]
fn a_style_has_a_scale_for_each_color() {
    let color = Vec3::from([1.0, 0.5, -1.0]);
    let styles = ftes(&[b"=1", b"=1"], vec![(1, color)]);
    assert_eq!(styles.scales(0), [256; 3]);
    assert_eq!(styles.scales(1), [256, 128, 0]);
}
