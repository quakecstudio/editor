// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::float_cmp_const,
    reason = "test code: the numbers are the spec's, exact in binary"
)]

use qc_builtins::math::vector_normalize;
use qs_units::{Axis, Vec3};

use super::super::{
    Body, CSHIFT_BONUS, CSHIFT_DAMAGE, CSHIFT_POWERUP, CrossPixmap, Crosshair, CrosshairSettings,
    Dialect, Drift, DriftRules, Footing, Hit, Shift, ViewGame, ViewInput, ViewSettings, ViewState,
};
use super::{Camera, Hexen2View, Motion};
use crate::particles::hexen2::normalize_fast;

/// The eye's height above the entity, and the frame's length.
const VIEWHEIGHT: f32 = 50.0;
const FRAMETIME: f32 = 0.1;

/// A player standing still on the ground in `game`'s view, at the origin, looking level.
fn still(game: ViewGame) -> ViewInput {
    ViewInput {
        time: 1.0,
        frametime: FRAMETIME,
        steptime: FRAMETIME,
        origin: Vec3::ZERO,
        entity_angles: [0.0; 3],
        viewangles: [0.0; 3],
        velocity: Vec3::ZERO,
        viewheight: VIEWHEIGHT,
        punchangle: [0.0; 3],
        onground: Footing::OnGround,
        body: Body::Alive,
        intermission: false,
        weapon: (1, 0),
        game,
    }
}

fn hexen2(motion: Motion) -> ViewGame {
    ViewGame::Hexen2(Hexen2View { motion })
}

/// A frame's pitch drift on the ground toward 30 by Hexen II's rules.
fn drift(motion: Motion, forwardmove: f32, hasted: f32) -> Drift {
    Drift {
        time: 1.0,
        frametime: FRAMETIME,
        footing: Footing::OnGround,
        forwardmove,
        rules: DriftRules::Hexen2 {
            idealpitch: 30.0,
            motion,
            hasted,
        },
    }
}

// spec H2-25.1: a dead player's view rolls to 80
#[test]
fn a_dead_players_view_rolls_over() {
    let settings = ViewSettings::default();
    let mut view = ViewState::default();
    let alive = view.render(&still(hexen2(Motion::Other)), &settings);
    assert_eq!(alive.angles[2], 0.0);
    let dead = ViewInput {
        body: Body::Dead,
        ..still(hexen2(Motion::Other))
    };
    assert_eq!(view.render(&dead, &settings).angles[2], 80.0);
}

// spec H2-25.3: flying or passing through walls forgets the pitch drift, and a move counts
// from the haste times the forward speed, less 10
#[test]
fn the_pitch_drift_holds_while_flying_and_counts_the_haste() {
    let settings = ViewSettings::default();
    for motion in [Motion::Flying, Motion::Noclip] {
        let mut view = ViewState {
            pitchvel: 100.0,
            driftmove: 1.0,
            ..ViewState::default()
        };
        let mut angles = [0.0; 3];
        view.drift_pitch(&drift(motion, 0.0, 1.0), &mut angles, &settings);
        assert_eq!(angles[0], 0.0, "{motion:?}");
        assert_eq!((view.pitchvel, view.driftmove), (0.0, 0.0), "{motion:?}");
    }
    let mut view = ViewState {
        pitchvel: 100.0,
        ..ViewState::default()
    };
    let mut angles = [0.0; 3];
    view.drift_pitch(&drift(Motion::Other, 0.0, 1.0), &mut angles, &settings);
    assert_eq!(
        angles[0], 10.0,
        "walking drifts by pitchvel times the frame"
    );
    // 195 is under Quake's 200 but at least 1 * 200 - 10.
    let mut moving = ViewState {
        nodrift: true,
        ..ViewState::default()
    };
    moving.drift_pitch(&drift(Motion::Other, 195.0, 1.0), &mut [0.0; 3], &settings);
    assert_eq!(moving.driftmove, FRAMETIME);
    let mut slow = ViewState {
        nodrift: true,
        driftmove: 0.05,
        ..ViewState::default()
    };
    slow.drift_pitch(&drift(Motion::Other, 189.0, 1.0), &mut [0.0; 3], &settings);
    assert_eq!(slow.driftmove, 0.0, "under 190 is no move");
    let mut hasted = ViewState {
        nodrift: true,
        driftmove: 0.05,
        ..ViewState::default()
    };
    hasted.drift_pitch(&drift(Motion::Other, 300.0, 2.0), &mut [0.0; 3], &settings);
    assert_eq!(hasted.driftmove, 0.0, "hasted twice, 390 is needed");
}

// spec H2-25.4: the roll moves toward the ideal roll at a speed growing by
// v_centerrollspeed, stops on it, and rests at none
#[test]
fn the_roll_drifts_to_the_ideal_roll() {
    let settings = ViewSettings::default();
    assert_eq!(settings.centerrollspeed, 125.0);
    let mut view = ViewState::default();
    let mut angles = [0.0; 3];
    view.drift_roll(FRAMETIME, 5.0, &mut angles, &settings);
    assert_eq!(
        (angles[2], view.rollvel),
        (0.0, 12.5),
        "the first frame starts it"
    );
    view.drift_roll(FRAMETIME, 5.0, &mut angles, &settings);
    assert_eq!((angles[2], view.rollvel), (1.25, 25.0));
    let mut over = ViewState {
        rollvel: 100.0,
        ..ViewState::default()
    };
    let mut angles = [0.0, 0.0, 3.0];
    over.drift_roll(FRAMETIME, -2.0, &mut angles, &settings);
    assert_eq!((angles[2], over.rollvel), (-2.0, 0.0), "cut to the gap");
    let mut on = ViewState {
        rollvel: 40.0,
        ..ViewState::default()
    };
    on.drift_roll(FRAMETIME, -2.0, &mut angles, &settings);
    assert_eq!((angles[2], on.rollvel), (-2.0, 0.0), "on it");
}

// spec H2-25.4: cameramode 0 is the player's own camera, anything else a remote one
#[test]
fn a_camera_of_anything_but_none_is_remote() {
    assert_eq!(Camera::of(0.0), Camera::Own);
    assert_eq!(Camera::of(12.0), Camera::Remote);
    assert_eq!(Motion::of(5.0), Motion::Flying);
    assert_eq!(Motion::of(8.0), Motion::Noclip);
    assert_eq!(Motion::of(3.0), Motion::Other);
}

// spec H2-25.5: flying the eye and the weapon are raised 1, with no bob
#[test]
fn no_bob_while_flying() {
    let settings = ViewSettings::default();
    let running = |motion| ViewInput {
        velocity: Vec3::new(300.0, 0.0, 0.0),
        time: 0.2,
        ..still(hexen2(motion))
    };
    let flying = ViewState::default().render(&running(Motion::Flying), &settings);
    assert_eq!(flying.origin[Axis::Z], VIEWHEIGHT + 1.0 + 1.0 / 32.0);
    assert_eq!(flying.weapon.origin[Axis::Z], VIEWHEIGHT + 1.0 + 2.0);
    let walking = ViewState::default().render(&running(Motion::Other), &settings);
    let bob = settings.calc_bob(0.2, Vec3::new(300.0, 0.0, 0.0));
    assert_ne!(bob, 1.0);
    assert_eq!(walking.origin[Axis::Z], VIEWHEIGHT + bob + 1.0 / 32.0);
}

// spec H2-25.6: the intermission's eye is at the view height; Quake's is at the entity
#[test]
fn the_intermission_eye_is_at_the_view_height() {
    let settings = ViewSettings::default();
    let at = |game| {
        ViewState::default()
            .render(
                &ViewInput {
                    intermission: true,
                    ..still(game)
                },
                &settings,
            )
            .origin[Axis::Z]
    };
    assert_eq!(at(hexen2(Motion::Other)), VIEWHEIGHT);
    assert_eq!(at(ViewGame::Quake), 0.0);
}

// spec H2-25.7: the eye is kept from 0 to 86 above the entity, and the weapon lifted 1 from
// viewsize 110 up
#[test]
fn the_eye_bounds_and_the_weapon_lift() {
    let settings = ViewSettings::default();
    let eye = |game, viewheight| {
        ViewState::default()
            .render(
                &ViewInput {
                    viewheight,
                    ..still(game)
                },
                &settings,
            )
            .origin[Axis::Z]
    };
    assert_eq!(eye(hexen2(Motion::Other), 100.0), 86.0);
    assert_eq!(eye(hexen2(Motion::Other), -10.0), 0.0);
    assert_eq!(eye(ViewGame::Quake, 50.0), 30.0, "Quake's bound");
    let lift = |viewsize| {
        let sized = ViewSettings {
            viewsize,
            ..ViewSettings::default()
        };
        ViewState::default()
            .render(&still(hexen2(Motion::Other)), &sized)
            .weapon
            .origin[Axis::Z]
            - VIEWHEIGHT
    };
    assert_eq!(lift(120.0), 1.0, "past 110");
    assert_eq!(lift(110.0), 1.0);
    assert_eq!(lift(100.0), 2.0);
    assert_eq!(lift(100.5), 2.0, "the size's integer");
    assert_eq!(lift(90.0), 1.0);
    assert_eq!(lift(80.0), 0.5);
    assert_eq!(lift(70.0), 0.0);
}

// spec H2-25.10: the powerup tint is the first of frozen, stoned, invisible and invincible,
// divine intervention flashes the bonus shift white at 256, and none clears the percent
#[test]
fn the_artifacts_tint_the_view() {
    let tint = |active: f32| {
        let mut view = ViewState::default();
        view.powerup_shift_hexen2(active);
        (view.shifts[CSHIFT_POWERUP], view.shifts[CSHIFT_BONUS])
    };
    let none = Shift::default();
    let frozen = Shift::new([20, 70, 255], 65);
    assert_eq!(
        tint(128.0 + 256.0 + 8.0 + 2.0),
        (frozen, none),
        "frozen first"
    );
    let stoned = Shift::new([205, 205, 205], 11_000);
    assert_eq!(tint(256.0 + 8.0 + 2.0), (stoned, none), "then stoned");
    let invisible = Shift::new([100, 100, 100], 100);
    assert_eq!(tint(8.0 + 2.0), (invisible, none), "then invisible");
    assert_eq!(tint(2.0), (Shift::new([255, 255, 0], 30), none));
    let white = Shift::new([255, 255, 255], 256);
    assert_eq!(tint(512.0), (none, white), "divine intervention");
    assert_eq!(tint(512.0 + 2.5).0.percent, 30, "the float's int");
    let mut view = ViewState::default();
    view.shifts[CSHIFT_POWERUP] = frozen;
    view.powerup_shift_hexen2(1.0);
    assert_eq!(
        view.shifts[CSHIFT_POWERUP],
        Shift {
            percent: 0,
            ..frozen
        }
    );
}

// spec H2-25.11: a shift over 10000 is set to 80 for good, then folded as Quake's with no
// gl_cshiftpercent
#[test]
fn the_blend_takes_the_grayscale_mark_and_no_cshiftpercent() {
    let mut view = ViewState::default();
    view.shifts[CSHIFT_POWERUP] = Shift::new([205, 205, 205], 11_000);
    let blend = view.blend_hexen2();
    assert_eq!(view.shifts[CSHIFT_POWERUP].percent, 80, "kept at 80");
    assert_eq!(blend, view.blend(100.0));
    assert_eq!(blend[3], 80.0 / 255.0);
    let mut mark = ViewState::default();
    mark.shifts[CSHIFT_POWERUP] = Shift::new([0, 0, 0], 10_000);
    mark.blend_hexen2();
    assert_eq!(
        mark.shifts[CSHIFT_POWERUP].percent, 10_000,
        "10000 is not over"
    );
}

// spec H2-25.12: df flashes the bonus shift black at 255, wf white at 255
#[test]
fn the_dark_and_white_flashes() {
    let mut view = ViewState::default();
    view.dark_flash();
    assert_eq!(view.shifts[CSHIFT_BONUS], Shift::new([0, 0, 0], 255));
    view.white_flash();
    assert_eq!(view.shifts[CSHIFT_BONUS], Shift::new([255, 255, 255], 255));
}

// spec H2-25.13: the damage's direction is VectorNormalizeFast's
#[test]
fn damage_normalizes_fast() {
    let settings = ViewSettings::default();
    let hit = Hit {
        armor: 0,
        blood: 0,
        from: Vec3::new(3.0, 4.0, 0.0),
        origin: Vec3::ZERO,
        angles: [0.0; 3],
    };
    let kick = |dialect| {
        let mut view = ViewState::default();
        view.damage(1.0, &hit, dialect, &settings);
        assert_eq!(view.shifts[CSHIFT_DAMAGE].percent, 30);
        view.dmg_pitch
    };
    let fast = normalize_fast(Vec3::new(3.0, 4.0, 0.0)).0[Axis::X];
    let exact = vector_normalize([3.0, 4.0, 0.0]).0[0];
    assert_ne!(fast, exact);
    assert_eq!(kick(Dialect::Hexen2), 10.0 * fast * settings.kickpitch);
    assert_eq!(kick(Dialect::Quake), 10.0 * exact * settings.kickpitch);
}

// spec H2-25.14: the crosshair is decided by its integer: none at 0, the cross at 2 from 7
// back of the moved centre, else '+' from 4 back
#[test]
fn the_crosshair_by_its_integer() {
    let place = |crosshair, offset| {
        CrosshairSettings {
            crosshair,
            offset,
            color: 300.0,
        }
        .place([0, 0, 320, 200], Dialect::Hexen2)
    };
    assert_eq!(place(0.0, [0.0; 2]), None);
    assert_eq!(place(0.5, [0.0; 2]), None, "0.5's integer is 0");
    let cross = Crosshair::Cross {
        pixmap: CrossPixmap::Hexen2,
        x: 160 + 2 - 3,
        y: 100 - 3,
        color: 44,
    };
    assert_eq!(place(2.5, [2.5, 0.0]), Some(cross), "2.5's integer is 2");
    let ch = Crosshair::Char {
        x: 156,
        y: 96,
        ch: b'+',
    };
    assert_eq!(place(1.0, [0.0; 2]), Some(ch));
    assert_eq!(place(3.0, [0.0; 2]), Some(ch));
}
