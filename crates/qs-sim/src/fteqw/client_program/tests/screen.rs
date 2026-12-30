// SPDX-License-Identifier: GPL-3.0-or-later

//! How large the screen is to a program (CSM-32).

use qc_builtins::engine_state::Cvars;

use crate::client_program::Screen;

/// The size that a screen of 1280 by 800 pixels has with `settings`.
fn sized(settings: &[(&str, &str)]) -> [f32; 2] {
    let mut cvars = Cvars::default();
    for (name, value) in settings {
        cvars.create(name, value);
    }
    Screen::of([1280.0, 800.0], &cvars).size
}

// spec CSM-32.1: a screen with no setting is 480 units high
// spec CSM-32.2: one number gives the other, by the shape of the screen
#[test]
fn a_screen_has_units_of_its_own() {
    assert_eq!(sized(&[]), [768.0, 480.0]);
    assert_eq!(sized(&[("vid_conheight", "400")]), [640.0, 400.0]);
    assert_eq!(sized(&[("vid_conwidth", "640")]), [640.0, 400.0]);
    let both = [("vid_conwidth", "640"), ("vid_conheight", "480")];
    assert_eq!(sized(&both), [640.0, 480.0]);
}

// spec CSM-32.3: a scale is how many pixels a unit has, whatever the size says
#[test]
fn a_screen_is_scaled() {
    let width = ("vid_conwidth", "640");
    assert_eq!(sized(&[("vid_conautoscale", "2"), width]), [640.0, 400.0]);
    assert_eq!(sized(&[("vid_conautoscale", "2 1.6")]), [640.0, 500.0]);
    assert_eq!(sized(&[("vid_conautoscale", "2 0")]), [640.0, 400.0]);
}

// spec CSM-32.4: the pictures of a game say how high the screen is, in halves of its pixels
#[test]
fn a_screen_fits_the_pictures() {
    let of = |heights: &str| sized(&[("vid_baseheight", heights)]);
    assert_eq!(of("240"), [640.0, 400.0]);
    assert_eq!(of("400"), [640.0, 400.0]);
    assert_eq!(of("401"), [1280.0, 800.0]);
    assert_eq!(of("240 480 1080"), [1280.0, 800.0]);
    // None is less than the pixels, or one is less than the least height.
    assert_eq!(of("800"), [768.0, 480.0]);
    assert_eq!(of("100"), [768.0, 480.0]);
}

// spec CSM-32.5: there is a least size, which a game may raise
#[test]
fn a_screen_has_a_least_size() {
    assert_eq!(sized(&[("vid_conautoscale", "10")]), [320.0, 200.0]);
    let raised = [("vid_minsize", "1000 700"), ("vid_conwidth", "640")];
    assert_eq!(sized(&raised), [1000.0, 700.0]);
    let lowered = [("vid_minsize", "10 10"), ("vid_conautoscale", "10")];
    assert_eq!(sized(&lowered), [320.0, 200.0]);
}
