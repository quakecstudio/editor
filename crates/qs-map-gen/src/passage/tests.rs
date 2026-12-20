// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_map::Brush;
use qs_units::DVec3;

use super::{CORNER_HALF_WIDTH, HALF_WIDTH, HEIGHT, Passage, Passed};
use crate::layout::{Climb, Corner, Doorway, Form, Heading, Lean, Side, Span};
use crate::mass::Mass;
use crate::rooms::STAND;
use crate::theme::{self, Paints};

/// The rock a passage alone is taken out of, the sides and top of its shell this thick.
const WALL: f64 = 64.0;

fn paints() -> Paints {
    let wall = theme::surface("wall");
    Paints::named(
        wall,
        theme::surface("floor"),
        theme::surface("ceiling"),
        theme::surface("trim"),
        theme::surface("door"),
        None,
        None,
    )
}

/// The passage of `form` leaving by `heading`, `length` long, from the floor `floors[0]` to
/// `floors[1]`, with `doorway` in it.
fn passage(
    heading: Heading,
    form: Form,
    length: f64,
    floors: [f64; 2],
    doorway: Doorway,
) -> Passage {
    let half_width = match heading {
        Heading::Wall(_) => HALF_WIDTH,
        Heading::Corner(_) => CORNER_HALF_WIDTH,
    };
    Passage {
        start: [176.0, 176.0],
        heading,
        length,
        floors,
        doorway,
        climb: Climb::Stairs,
        half_width,
        height: HEIGHT,
        span: Span::Corridor,
        form,
        over: [0.0, 0.0],
    }
}

/// Every brush of `passage` taken out of its own shell of rock: the rock left, its steps and
/// its door.
fn built(passage: &Passage) -> (Vec<Brush>, Passed) {
    let paints = paints();
    let mut mass = Mass::of_blocks(&[passage.shell(WALL).unwrap()], &paints.wall).unwrap();
    let passed = passage.build(&mut mass, &paints).unwrap();
    let mut brushes = mass.into_brushes();
    brushes.extend(passed.solids.iter().cloned());
    brushes.extend(passed.door.iter().map(|(door, _)| door.clone()));
    (brushes, passed)
}

/// Whether a face's normal is level, upright along an axis or at half a right angle, or at
/// half a right angle from upright: scaled to its largest part, each part is 0 or 1 either
/// way, and at most two are not 0.
fn allowed(normal: DVec3) -> bool {
    let largest = normal
        .get()
        .iter()
        .fold(0.0_f64, |most, part| most.max(part.abs()));
    let parts = normal.map(|part| part.abs() / largest);
    let whole = parts
        .get()
        .iter()
        .all(|part| part.abs() < 1e-9 || (part - 1.0).abs() < 1e-9);
    let ones = parts
        .get()
        .iter()
        .filter(|part| (*part - 1.0).abs() < 1e-9)
        .count();
    whole && ones <= 2
}

/// Checks every brush of `passage`: valid, every corner on whole units, every face level,
/// upright or at half a right angle.
fn check(passage: &Passage, what: &str) -> Passed {
    let (brushes, passed) = built(passage);
    assert!(!brushes.is_empty(), "{what}");
    for brush in &brushes {
        assert!(brush.is_valid(), "{what}: {brush:?}");
        for corner in brush.vertices() {
            for at in corner.get() {
                assert!(
                    (at - at.round()).abs() < 1e-6,
                    "{what}: a corner at {corner:?}"
                );
            }
        }
        for face in &brush.faces {
            for point in face.points() {
                for at in point.get() {
                    assert!(
                        (at - at.round()).abs() < 1e-6,
                        "{what}: a point at {point:?}"
                    );
                }
            }
            let plane = face.plane().unwrap();
            assert!(
                allowed(plane.normal),
                "{what}: a face facing {:?}",
                plane.normal
            );
        }
    }
    passed
}

/// Each form through a wall, either way, level and climbing either way, with each doorway.
fn wall_cases() -> Vec<(Form, [f64; 2], Doorway)> {
    let mut cases = Vec::new();
    for form in [
        Form::Straight,
        Form::Jog(Lean::Left),
        Form::Jog(Lean::Right),
        Form::Elbow(Lean::Left),
        Form::Elbow(Lean::Right),
    ] {
        for floors in [[0.0, 0.0], [0.0, 64.0], [128.0, 0.0]] {
            for doorway in [Doorway::Open, Doorway::Arch, Doorway::Door, Doorway::Secret] {
                cases.push((form, floors, doorway));
            }
        }
    }
    cases
}

// No spec statement: L-242, a passage of each form, and climbing either way, leaves rock and
// steps whose corners are on whole units (MAP-3.3) and whose faces are level, upright or at half
// a right angle, every brush valid
#[test]
fn every_form_is_on_the_grid() {
    for side in Side::ALL {
        for (form, floors, doorway) in wall_cases() {
            let climb = (floors[1] - floors[0]).abs();
            let length = form.least_length(climb, [0.0, 0.0]) + 32.0;
            let what = format!("{side:?} {form:?} {floors:?} {doorway:?}");
            check(
                &passage(Heading::Wall(side), form, length, floors, doorway),
                &what,
            );
        }
    }
}

// No spec statement: L-243, a passage between doorways off the middles of their walls, the
// same way off or not, is on the grid with whole corners and valid brushes, as one between the
// middles is
#[test]
fn an_off_middle_doorway_is_on_the_grid() {
    for side in Side::ALL {
        for (form, floors, doorway) in wall_cases() {
            for over in [
                [64.0_f64, 64.0],
                [-128.0, -128.0],
                [128.0, -64.0],
                [0.0, 128.0],
            ] {
                let [first, second] = over;
                if form == Form::Straight && (first - second).abs() > 0.0 {
                    continue;
                }
                let climb = (floors[1] - floors[0]).abs();
                let length = form.least_length(climb, over) + 32.0;
                let what = format!("{side:?} {form:?} {floors:?} {doorway:?} {over:?}");
                let mut off = passage(Heading::Wall(side), form, length, floors, doorway);
                off.over = over;
                check(&off, &what);
            }
        }
    }
}

// No spec statement: L-242, a passage on the diagonal, from each cut corner, level and climbing,
// is on the grid as a straight one is
#[test]
fn a_diagonal_passage_is_on_the_grid() {
    for corner in Corner::ALL {
        for floors in [[0.0, 0.0], [0.0, 128.0], [64.0, 0.0]] {
            for doorway in [Doorway::Arch, Doorway::Door] {
                let what = format!("{corner:?} {floors:?} {doorway:?}");
                let length = 416.0;
                check(
                    &passage(
                        Heading::Corner(corner),
                        Form::Straight,
                        length,
                        floors,
                        doorway,
                    ),
                    &what,
                );
            }
        }
    }
}

// No spec statement: L-242, a passage on the diagonal leaves its cut corner at half a right
// angle: its middle line runs one unit in y for each in x
#[test]
fn a_diagonal_passage_runs_at_half_a_right_angle() {
    let level = passage(
        Heading::Corner(Corner::NorthEast),
        Form::Straight,
        416.0,
        [0.0, 0.0],
        Doorway::Open,
    );
    let [x, y, _] = check(&level, "diagonal").bend.get();
    assert_eq!([x - 176.0, y - 176.0], [208.0, 208.0]);
}

// No spec statement: L-242, a jog's and an elbow's bend is off the middle line by its step
// aside, to the side it leans, and its light hangs there
#[test]
fn a_bent_passage_bends_to_its_side() {
    for (form, aside) in [
        (Form::Jog(Lean::Left), 96.0),
        (Form::Jog(Lean::Right), -96.0),
        (Form::Elbow(Lean::Left), 64.0),
        (Form::Elbow(Lean::Right), -64.0),
    ] {
        let east = passage(
            Heading::Wall(Side::East),
            form,
            form.least_length(0.0, [0.0, 0.0]),
            [0.0, 0.0],
            Doorway::Open,
        );
        let passed = check(&east, "bent");
        let [_, y, _] = passed.bend.get();
        assert!((y - (176.0 + aside)).abs() < 1e-9, "{form:?}: {y}");
        let light_y = passed.lights.first().unwrap().0.y();
        assert!((light_y - y).abs() < 1e-9, "{form:?}");
    }
}

// No spec statement: L-242, a bent passage's stairs are on its run between its bends, and the
// bend at its higher end stands on the higher floor
#[test]
fn a_bent_passage_climbs_between_its_bends() {
    for form in [Form::Jog(Lean::Left), Form::Elbow(Lean::Right)] {
        let floors = [0.0, 96.0];
        let length = form.least_length(96.0, [0.0, 0.0]);
        let east = passage(
            Heading::Wall(Side::East),
            form,
            length,
            floors,
            Doorway::Open,
        );
        let run = east.stair_run();
        let (_, passed) = built(&east);
        assert_eq!(passed.solids.len(), 6, "{form:?}: a step every 16");
        for step in &passed.solids {
            for x in step.vertices().into_iter().map(DVec3::x) {
                let along = x - 176.0;
                assert!(
                    along >= run.along[0] - 1e-9 && along <= run.along[1] + 1e-9,
                    "{form:?}: a step at {along}, off the run {:?}",
                    run.along
                );
            }
        }
        // The first bend is at the lower end, before the stairs.
        let [_, _, z] = passed.bend.get();
        assert!((z - STAND).abs() < 1e-9, "{form:?}: {z}");
    }
}

// No spec statement: L-242, a passage too short for its bends is no shorter than its form's
// least: a jog needs its two ends and two steps aside, an elbow its ends, four half widths and a
// run, and either the stairs of its climb besides
#[test]
fn each_form_has_its_least_length() {
    assert!((Form::Straight.least_length(0.0, [0.0, 0.0]) - 64.0).abs() < 1e-9);
    assert!((Form::Jog(Lean::Left).least_length(0.0, [0.0, 0.0]) - 256.0).abs() < 1e-9);
    assert!((Form::Elbow(Lean::Left).least_length(0.0, [0.0, 0.0]) - 320.0).abs() < 1e-9);
    assert!((Form::Jog(Lean::Right).least_length(64.0, [0.0, 0.0]) - 384.0).abs() < 1e-9);
    assert!((Form::Elbow(Lean::Right).least_length(-64.0, [0.0, 0.0]) - 416.0).abs() < 1e-9);
}
