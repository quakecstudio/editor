// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test code: a failed unwrap or index is a failed test, and the moves compared are \
              exact"
)]

use qs_bsp::ClipNode;
use qs_units::{Bounds, Vec3};

use super::{
    BUTTON_JUMP, Fit, Kind, MoveCmd, MoveRules, MoveSettings, MoveVars, PhysEnt, PhysEnts,
    PlayerMove, PmoveGlobals, PointContents, Shape, Surroundings, Wish, clip_velocity,
};
use crate::collision::{CONTENTS_EMPTY, CONTENTS_SOLID, CONTENTS_WATER, Collision, HULL1};
use crate::fixtures::{MapSpec, bsp, node, plane};
use crate::pmove::{EdgeLook, WallJump};

mod fteqw;

/// QuakeWorld's default movement settings (`sv_phys.c`), with the client's gravity scale 1.
fn vars() -> MoveVars {
    MoveVars {
        gravity: 800.0,
        stopspeed: 100.0,
        maxspeed: 320.0,
        spectatormaxspeed: 500.0,
        accelerate: 10.0,
        airaccelerate: 0.7,
        wateraccelerate: 10.0,
        friction: 4.0,
        waterfriction: 4.0,
        entgravity: 1.0,
        rules: MoveRules::QuakeWorld,
        settings: MoveSettings::default(),
    }
}

/// Where a player stands on the default map's floor: its hull 1 floor is at z = 24.
const STANDING: Vec3 = Vec3::new(0.0, 0.0, 24.0);

const CONTENTS_SLIME: i32 = -4;
const CONTENTS_LAVA: i32 = -5;

/// No wish to go anywhere.
const NO_WISH: Wish = Wish {
    way: Vec3::ZERO,
    speed: 0.0,
};

/// The wish to go along x.
fn ahead(speed: f32) -> Wish {
    Wish {
        way: Vec3::new(1.0, 0.0, 0.0),
        speed,
    }
}

/// The places among the physents of what the move touched.
fn touched(pm: &PlayerMove<PhysEnts<'_>>) -> Vec<usize> {
    pm.touches.iter().map(|touch| touch.physent).collect()
}

/// A move through the map `spec` with QuakeWorld's settings, off the ground and out of water,
/// set up by `setup`, then `run` on it; what `run` returns.
fn with_move<T>(
    spec: &MapSpec,
    setup: impl FnOnce(&mut PlayerMove<PhysEnts<'_>>),
    run: impl FnOnce(&mut PlayerMove<PhysEnts<'_>>) -> T,
) -> T {
    let collision = Collision::new(&bsp(spec));
    let world = *collision.model(1.0).unwrap();
    let mut pm = PlayerMove::new(
        PhysEnts::new(&collision, world),
        &PmoveGlobals {
            onground: None,
            watertype: CONTENTS_EMPTY,
            ..PmoveGlobals::default()
        },
    );
    pm.vars = vars();
    setup(&mut pm);
    run(&mut pm)
}

/// The default map with water in hull 0 from the floor up to `top`.
fn water_to(top: f32) -> MapSpec {
    let mut spec = MapSpec::default();
    spec.planes.push(plane([0.0, 0.0, 1.0], top, 2));
    spec.nodes = vec![node(0, [1, -1]), node(2, [-2, -3])];
    spec.leafs = vec![CONTENTS_SOLID, CONTENTS_EMPTY, CONTENTS_WATER];
    spec
}

/// Water in hull 0 up to z = 40 for x below 20, and from x = 20 a wall up to z = 40 with
/// air above it.
fn ledge() -> MapSpec {
    let mut spec = MapSpec::default();
    spec.planes.push(plane([0.0, 0.0, 1.0], 40.0, 2));
    spec.planes.push(plane([1.0, 0.0, 0.0], 20.0, 0));
    spec.nodes = vec![node(0, [1, -1]), node(3, [2, -3]), node(2, [-2, -1])];
    spec.leafs = vec![CONTENTS_SOLID, CONTENTS_EMPTY, CONTENTS_WATER];
    spec
}

/// A floor in hull 1 only for x below 0, and a pit beyond it.
fn drop_off() -> MapSpec {
    let mut spec = MapSpec::default();
    spec.planes.push(plane([1.0, 0.0, 0.0], 0.0, 0));
    spec.clipnodes = vec![
        ClipNode {
            planenum: 1,
            children: [CONTENTS_EMPTY, 1],
        },
        ClipNode {
            planenum: 2,
            children: [CONTENTS_EMPTY, CONTENTS_SOLID],
        },
    ];
    spec
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn box_ent(origin: Vec3, mins: Vec3, maxs: Vec3, info: usize) -> PhysEnt {
    PhysEnt {
        origin,
        shape: Shape::Box(Bounds::new(mins, maxs)),
        info,
    }
}

// spec QW-10.1: a player at rest on the ground takes the command's angles and stays where it
// stands, on the ground
// spec PRULE-1.9: QuakeWorld's moves the player by its command
#[test]
fn a_player_takes_the_commands_angles() {
    let pm = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = STANDING;
            pm.angles = [1.0, 2.0, 3.0];
            pm.cmd = MoveCmd {
                msec: 13,
                angles: [10.0, 20.0, 0.0],
                ..MoveCmd::default()
            };
        },
        |pm| {
            pm.player_move().unwrap();
            (pm.origin, pm.velocity, pm.angles, pm.onground)
        },
    );
    assert_eq!(pm, (STANDING, Vec3::ZERO, [10.0, 20.0, 0.0], Some(0)));
}

// spec QW-10.1: the move lasts the command's milliseconds; a player walking forward moves that
// long, and with no milliseconds does not move
#[test]
fn a_move_lasts_the_commands_milliseconds() {
    let walk = |msec| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.origin = STANDING;
                pm.velocity = Vec3::new(100.0, 0.0, 0.0);
                pm.cmd = MoveCmd {
                    msec,
                    moves: [100, 0, 0],
                    ..MoveCmd::default()
                };
            },
            |pm| {
                pm.player_move().unwrap();
                pm.origin
            },
        )
    };
    assert_eq!(walk(0), STANDING);
    // friction takes 100 * 4 * 0.1 = 40 off and the command adds 40 back: 100 a second
    let moved = walk(100);
    assert!(close(moved.x(), 10.0), "{moved:?}");
    assert_eq!(moved.z(), 24.0);
}

// spec QW-10.1: a spectator keeps the angles it had and moves by SpectatorMove alone, through
// solid, never nudged
#[test]
fn a_spectator_keeps_its_angles() {
    let (origin, angles) = with_move(
        &MapSpec::default(),
        |pm| {
            pm.kind = Kind::OldSpectator;
            pm.origin = Vec3::new(0.0, 0.0, -100.0);
            pm.cmd = MoveCmd {
                msec: 100,
                angles: [30.0, 40.0, 0.0],
                moves: [100, 0, 0],
                ..MoveCmd::default()
            };
        },
        |pm| {
            pm.player_move().unwrap();
            (pm.origin, pm.angles)
        },
    );
    assert_eq!(angles, [0.0; 3]);
    assert!(close(origin.x(), 10.0), "{origin:?}");
    assert_eq!(origin.z(), -100.0);
}

// spec QW-10.2: a trace keeps the physent that stopped it first, a box grown by the player's
#[test]
fn a_trace_keeps_the_nearest_physent() {
    let trace = with_move(
        &MapSpec::default(),
        |pm| {
            pm.around.list.push(box_ent(
                Vec3::new(64.0, 0.0, 24.0),
                Vec3::splat(-8.0),
                Vec3::splat(8.0),
                7,
            ));
        },
        |pm| {
            pm.around
                .player_trace(STANDING, Vec3::new(100.0, 0.0, 24.0))
                .unwrap()
        },
    );
    assert_eq!(trace.ent, Some(1));
    assert!(
        trace.fraction < 0.4 && trace.fraction > 0.39,
        "{}",
        trace.fraction
    );
    assert!(
        close(trace.endpos.x(), 40.0 - 0.03125),
        "{:?}",
        trace.endpos
    );
    let clear = with_move(
        &MapSpec::default(),
        |_| {},
        |pm| {
            pm.around
                .player_trace(STANDING, Vec3::new(100.0, 0.0, 24.0))
                .unwrap()
        },
    );
    assert_eq!(
        (clear.ent, clear.fraction, clear.endpos),
        (None, 1.0, Vec3::new(100.0, 0.0, 24.0))
    );
}

// spec QW-10.2: a trace starting in solid goes nowhere and is all in solid
#[test]
fn a_trace_from_solid_goes_nowhere() {
    let trace = with_move(
        &MapSpec::default(),
        |_| {},
        |pm| {
            pm.around
                .player_trace(Vec3::new(0.0, 0.0, 10.0), Vec3::new(0.0, 0.0, 12.0))
                .unwrap()
        },
    );
    assert!(trace.startsolid && trace.allsolid);
    assert_eq!((trace.fraction, trace.ent), (0.0, Some(0)));
}

// spec QW-10.2: the player fits where no physent's hull is solid
#[test]
fn the_player_fits_outside_every_physent() {
    let fits = |at| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.around.list.push(box_ent(
                    Vec3::new(64.0, 0.0, 24.0),
                    Vec3::splat(-8.0),
                    Vec3::splat(8.0),
                    7,
                ));
            },
            |pm| pm.around.fit(at, HULL1).unwrap() == Fit::Free,
        )
    };
    assert!(fits(STANDING));
    assert!(!fits(Vec3::new(64.0, 0.0, 24.0)));
    assert!(!fits(Vec3::new(0.0, 0.0, 10.0)));
}

// spec QW-10.2: point contents are the world's hull 0, with a current kept as itself
#[test]
fn point_contents_read_hull_0_and_keep_currents() {
    let mut spec = water_to(40.0);
    spec.leafs[2] = -9;
    let contents = with_move(
        &spec,
        |_| {},
        |pm| {
            (
                pm.around
                    .point_contents(Vec3::new(0.0, 0.0, 1.0))
                    .unwrap()
                    .contents,
                pm.around
                    .point_contents(Vec3::new(0.0, 0.0, 41.0))
                    .unwrap()
                    .contents,
                pm.around
                    .point_contents(Vec3::new(0.0, 0.0, -1.0))
                    .unwrap()
                    .contents,
            )
        },
    );
    assert_eq!(contents, (-9, CONTENTS_EMPTY, CONTENTS_SOLID));
}

// spec QW-10.2: a node outside its hull is an error named after the player move's own walks
#[test]
fn a_bad_node_names_the_player_move() {
    let trace_spec = MapSpec {
        clipnodes: vec![ClipNode {
            planenum: 1,
            children: [5, CONTENTS_SOLID],
        }],
        ..MapSpec::default()
    };
    let error = with_move(
        &trace_spec,
        |_| {},
        |pm| {
            pm.around
                .player_trace(Vec3::new(0.0, 0.0, 30.0), Vec3::new(0.0, 0.0, 40.0))
                .unwrap_err()
        },
    );
    assert_eq!(error.to_string(), "PM_RecursiveHullCheck: bad node number");
    let point_spec = MapSpec {
        nodes: vec![node(0, [5, -1])],
        ..MapSpec::default()
    };
    let error = with_move(
        &point_spec,
        |_| {},
        |pm| {
            pm.around
                .point_contents(Vec3::new(0.0, 0.0, 1.0))
                .unwrap_err()
        },
    );
    assert_eq!(error.to_string(), "PM_HullPointContents: bad node number");
}

// spec QW-10.3: a player in solid is nudged to the first place it fits an eighth of a unit
// away, z slowest; deep in solid it stays
#[test]
fn a_player_in_solid_is_nudged() {
    let nudged = |from| {
        with_move(
            &MapSpec::default(),
            |pm| pm.origin = from,
            |pm| {
                pm.nudge_position().unwrap();
                pm.origin
            },
        )
    };
    assert_eq!(
        nudged(Vec3::new(5.0, 5.0, 23.9)),
        Vec3::new(5.0, 5.0, 23.9 + 0.125)
    );
    assert_eq!(nudged(Vec3::new(5.0, 5.0, 10.0)), Vec3::new(5.0, 5.0, 10.0));
    // a player that fits keeps its origin, untruncated
    assert_eq!(
        nudged(Vec3::new(5.03, 5.0, 30.0)),
        Vec3::new(5.03, 5.0, 30.0)
    );
}

// spec QW-10.4: a fly move slides along the plane it hits, touching it
#[test]
fn a_fly_move_slides_along_the_floor() {
    let (origin, velocity, touches) = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = Vec3::new(0.0, 0.0, 40.0);
            pm.velocity = Vec3::new(100.0, 0.0, -200.0);
            pm.frametime = 0.1;
        },
        |pm| {
            pm.slide().unwrap();
            (pm.origin, pm.velocity, touched(pm))
        },
    );
    assert_eq!(velocity, Vec3::new(100.0, 0.0, 0.0));
    assert!(
        close(origin.x(), 10.0) && (origin.z() - 24.0).abs() < 0.1,
        "{origin:?}"
    );
    assert_eq!(touches, [0]);
}

// spec QW-10.4: a fly move starting in solid stops the player dead where it is
#[test]
fn a_fly_move_from_solid_stops_dead() {
    let moved = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = Vec3::new(0.0, 0.0, 10.0);
            pm.velocity = Vec3::new(100.0, 0.0, 0.0);
            pm.frametime = 0.1;
        },
        |pm| {
            pm.slide().unwrap();
            (pm.origin, pm.velocity)
        },
    );
    assert_eq!(moved, (Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO));
}

// spec QW-10.4: during a water jump a fly move keeps the velocity it started with
#[test]
fn a_water_jump_keeps_its_velocity() {
    let velocity = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = Vec3::new(0.0, 0.0, 40.0);
            pm.velocity = Vec3::new(100.0, 0.0, -200.0);
            pm.waterjumptime = 1.0;
            pm.frametime = 0.1;
        },
        |pm| {
            pm.slide().unwrap();
            pm.velocity
        },
    );
    assert_eq!(velocity, Vec3::new(100.0, 0.0, -200.0));
}

// spec QW-10.4: clipping takes the part into the plane off and zeroes what is left within 0.1
#[test]
fn clipping_zeroes_small_components() {
    assert_eq!(
        clip_velocity(Vec3::new(1.0, 0.05, -5.0), Vec3::new(0.0, 0.0, 1.0), 1.0),
        Vec3::new(1.0, 0.0, 0.0)
    );
    assert_eq!(
        clip_velocity(Vec3::new(1.0, -0.1, -5.0), Vec3::new(0.0, 0.0, 1.0), 1.0),
        Vec3::new(1.0, -0.1, 0.0)
    );
}

// spec QW-10.5: a ground move drops the vertical speed and moves straight on when clear
#[test]
fn a_clear_ground_move_goes_straight() {
    let run = |velocity| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.origin = STANDING;
                pm.velocity = velocity;
                pm.frametime = 0.1;
            },
            |pm| {
                pm.run(NO_WISH, 0.0).unwrap();
                (pm.origin, pm.velocity)
            },
        )
    };
    assert_eq!(
        run(Vec3::new(100.0, 0.0, -50.0)),
        (Vec3::new(10.0, 0.0, 24.0), Vec3::new(100.0, 0.0, 0.0))
    );
    assert_eq!(run(Vec3::new(0.0, 0.0, -50.0)), (STANDING, Vec3::ZERO));
}

// spec QW-10.5: a ground move steps up a stair when that goes farther than the slide
#[test]
fn a_ground_move_steps_up_a_stair() {
    let (origin, velocity) = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = STANDING;
            pm.velocity = Vec3::new(320.0, 0.0, 0.0);
            pm.frametime = 0.1;
            pm.onground = Some(0);
            pm.around.list.push(box_ent(
                Vec3::new(100.0, 0.0, 0.0),
                Vec3::new(-60.0, -60.0, 0.0),
                Vec3::new(60.0, 60.0, 10.0),
                3,
            ));
        },
        |pm| {
            pm.run(NO_WISH, 0.0).unwrap();
            (pm.origin, pm.velocity)
        },
    );
    assert!(
        close(origin.x(), 32.0) && close(origin.z(), 34.0 + 0.03125),
        "{origin:?}"
    );
    assert_eq!(velocity, Vec3::new(320.0, 0.0, 0.0));
}

// spec QW-10.5: a step too high to climb leaves the player against it
#[test]
fn a_ground_move_stops_at_a_wall() {
    let origin = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = STANDING;
            pm.velocity = Vec3::new(320.0, 0.0, 0.0);
            pm.frametime = 0.1;
            pm.onground = Some(0);
            pm.around.list.push(box_ent(
                Vec3::new(100.0, 0.0, 0.0),
                Vec3::new(-60.0, -60.0, 0.0),
                Vec3::new(60.0, 60.0, 100.0),
                3,
            ));
        },
        |pm| {
            pm.run(NO_WISH, 0.0).unwrap();
            pm.origin
        },
    );
    assert!(
        (origin.x() - 24.0).abs() < 0.1 && origin.z() == 24.0,
        "{origin:?}"
    );
}

// spec QW-10.6: the ground is found a unit below, unless moving up faster than 180
#[test]
fn the_ground_is_a_unit_below() {
    let ground = |velocity_z: f32| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.origin = STANDING;
                pm.velocity = Vec3::new(0.0, 0.0, velocity_z);
                pm.waterjumptime = 1.0;
            },
            |pm| {
                pm.categorize_position().unwrap();
                (pm.onground, pm.waterjumptime, touched(pm))
            },
        )
    };
    assert_eq!(ground(0.0), (Some(0), 0.0, Vec::new()));
    assert_eq!(ground(180.0), (Some(0), 0.0, Vec::new()));
    assert_eq!(ground(181.0), (None, 1.0, Vec::new()));
}

// spec QW-10.6: ground that is not the world is touched
#[test]
fn ground_on_an_entity_is_touched() {
    let ground = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = Vec3::new(0.0, 0.0, 74.0);
            pm.around.list.push(box_ent(
                Vec3::ZERO,
                Vec3::new(-32.0, -32.0, 0.0),
                Vec3::new(32.0, 32.0, 50.0),
                9,
            ));
        },
        |pm| {
            pm.categorize_position().unwrap();
            (pm.onground, touched(pm))
        },
    );
    assert_eq!(ground, (Some(1), vec![1]));
}

// spec QW-10.6: the water level is 1 at the feet, 2 at the middle and 3 at 22 above the origin
#[test]
fn the_water_level_is_measured_at_three_heights() {
    let level = |top| {
        with_move(
            &water_to(top),
            |pm| pm.origin = STANDING,
            |pm| {
                pm.categorize_position().unwrap();
                (pm.waterlevel, pm.watertype)
            },
        )
    };
    assert_eq!(level(0.5), (0, CONTENTS_EMPTY));
    assert_eq!(level(10.0), (1, CONTENTS_WATER));
    assert_eq!(level(40.0), (2, CONTENTS_WATER));
    assert_eq!(level(50.0), (3, CONTENTS_WATER));
}

// spec QW-10.7: a jump from the ground once a press; the dead and the airborne do not jump
#[test]
fn a_jump_is_once_a_press() {
    let jump = |onground, oldbuttons, kind| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.onground = onground;
                pm.oldbuttons = oldbuttons;
                pm.kind = kind;
            },
            |pm| {
                pm.cmd.buttons = BUTTON_JUMP;
                pm.check_jump();
                (pm.velocity.z(), pm.oldbuttons, pm.onground)
            },
        )
    };
    assert_eq!(jump(Some(0), 0, Kind::Normal), (270.0, BUTTON_JUMP, None));
    assert_eq!(
        jump(Some(0), BUTTON_JUMP, Kind::Normal),
        (0.0, BUTTON_JUMP, Some(0))
    );
    assert_eq!(jump(None, 0, Kind::Normal), (0.0, 0, None));
    assert_eq!(jump(Some(0), 0, Kind::Dead), (0.0, BUTTON_JUMP, Some(0)));
}

// spec PRULE-2.27: `pm_ktjump` gives a player that falls a share of the speed of a jump
#[test]
fn a_falling_player_jumps_as_high_by_a_setting() {
    let jump = |kt_jump, falls: f32| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.vars.rules = MoveRules::Fteqw;
                pm.vars.settings.kt_jump = kt_jump;
                // The ground does not take the speed into it away.
                pm.vars.settings.keeps_ground = true;
                pm.onground = Some(0);
                pm.velocity = Vec3::new(0.0, 0.0, falls);
            },
            |pm| {
                pm.cmd.buttons = BUTTON_JUMP;
                pm.check_jump();
                pm.velocity.z()
            },
        )
    };
    assert_eq!(jump(0.0, -100.0), 170.0);
    assert_eq!(jump(0.5, -100.0), 220.0);
    assert_eq!(jump(1.0, -100.0), 270.0);
    assert_eq!(
        jump(1.0, 30.0),
        300.0,
        "a player that rises keeps its speed"
    );
}

// spec PRULE-2.27: with `pm_slidyslopes` a player that stands on a slope slides down it
#[test]
fn a_player_slides_down_a_slope_by_a_setting() {
    let goes = |slidy_slopes| {
        let mut slope = MapSpec::default();
        slope.planes[1] = plane([0.6, 0.0, 0.8], STANDING.z() * 0.8, 3);
        with_move(
            &slope,
            |pm| {
                pm.vars.rules = MoveRules::Fteqw;
                pm.vars.settings.slide_fix = true;
                pm.vars.settings.slidy_slopes = slidy_slopes;
                pm.origin = STANDING.with_z(STANDING.z() + 0.1);
                pm.cmd.msec = 50;
            },
            |pm| {
                pm.player_move().unwrap();
                assert!(!pm.on_ladder, "no map of Quake's has a ladder");
                pm.origin.x()
            },
        )
    };
    assert_eq!(goes(false), 0.0);
    assert!(goes(true) > 0.1, "{}", goes(true));
}

// spec PRULE-2.27: which setting is which, and what each is when it is empty
#[test]
fn each_setting_is_read_by_its_name() {
    let only = |name: &'static str, value: f32| {
        let read = move |asked: &str| (asked == name).then_some(value);
        (
            MoveSettings::of_level(read),
            MoveSettings::default().with(read),
        )
    };
    let usual = MoveSettings::default();
    assert_eq!(only("pm_other", 1.0), (usual, usual));
    // The level has these, and each command reads them again.
    for (name, wanted) in [
        (
            "pm_watersinkspeed",
            MoveSettings {
                sink_speed: 7.0,
                ..usual
            },
        ),
        (
            "pm_flyfriction",
            MoveSettings {
                fly_friction: 7.0,
                ..usual
            },
        ),
        (
            "pm_edgefriction",
            MoveSettings {
                edge_friction: 7.0,
                edge_look: EdgeLook::Line,
                ..usual
            },
        ),
    ] {
        assert_eq!(only(name, 7.0), (wanted, wanted), "{name}");
    }
    let steps = MoveSettings {
        step_height: 7.0,
        ..usual
    };
    assert_eq!(only("pm_stepheight", 7.5), (steps, usual));
    // The level has none of these.
    for (name, wanted) in [
        (
            "pm_bunnyspeedcap",
            MoveSettings {
                bunny_speed_cap: 3.0,
                ..usual
            },
        ),
        (
            "pm_ktjump",
            MoveSettings {
                kt_jump: 1.0,
                ..usual
            },
        ),
        (
            "pm_walljump",
            MoveSettings {
                wall_jump: WallJump::Jumps,
                ..usual
            },
        ),
        (
            "pm_slidefix",
            MoveSettings {
                slide_fix: true,
                ..usual
            },
        ),
        (
            "pm_airstep",
            MoveSettings {
                air_step: true,
                ..usual
            },
        ),
        (
            "pm_pground",
            MoveSettings {
                keeps_ground: true,
                ..usual
            },
        ),
        (
            "pm_stepdown",
            MoveSettings {
                step_down: true,
                ..usual
            },
        ),
        (
            "pm_slidyslopes",
            MoveSettings {
                slidy_slopes: true,
                ..usual
            },
        ),
        (
            "pm_bunnyfriction",
            MoveSettings {
                bunny_friction: true,
                ..usual
            },
        ),
        (
            "pm_autobunny",
            MoveSettings {
                auto_bunny: true,
                ..usual
            },
        ),
    ] {
        assert_eq!(only(name, 3.0), (usual, wanted), "{name}");
    }
    assert_eq!(only("pm_ktjump", 0.25).1.kt_jump, 0.25);
}

// spec QW-10.7: in deep liquid the button swims up, by the liquid
#[test]
fn the_jump_button_swims_up() {
    let swim = |watertype| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.onground = Some(0);
                pm.waterlevel = 2;
                pm.swim_up = PointContents::swim_up(watertype);
            },
            |pm| {
                pm.cmd.buttons = BUTTON_JUMP;
                pm.check_jump();
                (pm.velocity.z(), pm.onground)
            },
        )
    };
    assert_eq!(swim(CONTENTS_WATER), (100.0, None));
    assert_eq!(swim(CONTENTS_SLIME), (80.0, None));
    assert_eq!(swim(CONTENTS_LAVA), (50.0, None));
}

// spec QW-10.7: during a water jump the button counts its time down, to no less than 0
#[test]
fn the_jump_button_counts_a_water_jump_down() {
    let count = |time| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.onground = Some(0);
                pm.waterjumptime = time;
                pm.frametime = 0.1;
            },
            |pm| {
                pm.cmd.buttons = BUTTON_JUMP;
                pm.check_jump();
                (pm.waterjumptime, pm.velocity.z())
            },
        )
    };
    assert_eq!(count(0.05), (0.0, 0.0));
    assert!(close(count(1.0).0, 0.9));
}

// spec QW-10.7: a command without the button releases it
#[test]
fn no_button_releases_the_jump() {
    let oldbuttons = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = STANDING;
            pm.oldbuttons = BUTTON_JUMP | 1;
            pm.cmd.msec = 10;
        },
        |pm| {
            pm.player_move().unwrap();
            pm.oldbuttons
        },
    );
    assert_eq!(oldbuttons, 1);
}

// spec QW-10.8: acceleration adds up to accel * frametime * wishspeed toward the wished speed,
// and nothing for the dead or in a water jump
#[test]
fn acceleration_reaches_the_wished_speed() {
    let accelerate = |speed, kind, waterjumptime| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.velocity = Vec3::new(speed, 0.0, 0.0);
                pm.kind = kind;
                pm.waterjumptime = waterjumptime;
                pm.frametime = 0.01;
            },
            |pm| {
                pm.accelerate(ahead(320.0), 10.0);
                pm.velocity.x()
            },
        )
    };
    assert!(close(accelerate(0.0, Kind::Normal, 0.0), 32.0));
    assert_eq!(accelerate(300.0, Kind::Normal, 0.0), 320.0);
    assert_eq!(accelerate(400.0, Kind::Normal, 0.0), 400.0);
    assert_eq!(accelerate(0.0, Kind::Dead, 0.0), 0.0);
    assert_eq!(accelerate(0.0, Kind::Normal, 1.0), 0.0);
}

// spec QW-10.8: air acceleration aims at 30 but adds by the whole wished speed
#[test]
fn air_acceleration_aims_at_30() {
    let accelerate = |speed, wishspeed| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.velocity = Vec3::new(speed, 0.0, 0.0);
                pm.frametime = 0.001;
            },
            |pm| {
                pm.air_accelerate(ahead(wishspeed));
                pm.velocity.x()
            },
        )
    };
    assert!(close(accelerate(0.0, 320.0), 3.2));
    assert_eq!(accelerate(29.0, 320.0), 30.0);
    assert_eq!(accelerate(31.0, 320.0), 31.0);
    assert!(close(accelerate(0.0, 20.0), 0.2));
}

// spec QW-10.8: off the ground the player falls by its gravity scale and fly-moves
#[test]
fn off_the_ground_the_player_falls() {
    let fall = |entgravity| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.origin = Vec3::new(0.0, 0.0, 100.0);
                pm.vars.entgravity = entgravity;
                pm.frametime = 0.1;
            },
            |pm| {
                pm.air_move().unwrap();
                (pm.origin.z(), pm.velocity.z())
            },
        )
    };
    let (z, speed) = fall(1.0);
    assert!(close(z, 92.0) && close(speed, -80.0), "{z} {speed}");
    let (z, speed) = fall(0.5);
    assert!(close(z, 96.0) && close(speed, -40.0), "{z} {speed}");
}

// spec QW-10.8: a walk is level, whatever the pitch, and cut to the top speed
#[test]
fn a_walk_is_level_and_cut_to_the_top_speed() {
    let velocity = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = STANDING;
            pm.onground = Some(0);
            pm.cmd.moves = [508, 0, 0];
            pm.vars.maxspeed = 200.0;
            pm.frametime = 1.0;
            pm.forward = Vec3::new(0.6, 0.0, -0.8);
            pm.right = Vec3::new(0.0, -1.0, 0.0);
        },
        |pm| {
            pm.air_move().unwrap();
            pm.velocity
        },
    );
    assert_eq!(velocity, Vec3::new(200.0, 0.0, 0.0));
}

// spec QW-10.9: a swimmer with no move drifts down at seven tenths of 60
#[test]
fn a_still_swimmer_drifts_down() {
    let (origin, velocity) = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = Vec3::new(0.0, 0.0, 100.0);
            pm.frametime = 0.1;
            pm.forward = Vec3::new(1.0, 0.0, 0.0);
            pm.right = Vec3::new(0.0, -1.0, 0.0);
        },
        |pm| {
            pm.water_move().unwrap();
            (pm.origin, pm.velocity)
        },
    );
    assert!(close(velocity.z(), -42.0), "{velocity:?}");
    assert!(close(origin.z(), 95.8), "{origin:?}");
}

// spec QW-10.9: a swim is cut to the top speed, then to seven tenths, and accelerates by
// wateraccelerate
#[test]
fn a_swim_is_cut_to_seven_tenths() {
    let velocity = with_move(
        &MapSpec::default(),
        |pm| {
            pm.origin = Vec3::new(0.0, 0.0, 100.0);
            pm.cmd.moves = [508, 0, 0];
            pm.vars.wateraccelerate = 100.0;
            pm.frametime = 1.0;
            pm.forward = Vec3::new(1.0, 0.0, 0.0);
            pm.right = Vec3::new(0.0, -1.0, 0.0);
        },
        |pm| {
            pm.water_move().unwrap();
            pm.velocity
        },
    );
    assert!(
        close(velocity.x(), 224.0) && velocity.z() == 0.0,
        "{velocity:?}"
    );
}

// spec QW-10.10: below a speed of 1 the player stops level; a water jump has no friction
#[test]
fn slow_players_stop_level() {
    let friction = |velocity, waterjumptime| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.velocity = velocity;
                pm.waterjumptime = waterjumptime;
                pm.onground = Some(0);
                pm.frametime = 0.1;
            },
            |pm| {
                pm.friction().unwrap();
                pm.velocity
            },
        )
    };
    assert_eq!(friction(Vec3::splat(0.5), 0.0), Vec3::new(0.0, 0.0, 0.5));
    assert_eq!(
        friction(Vec3::new(100.0, 0.0, 0.0), 1.0),
        Vec3::new(100.0, 0.0, 0.0)
    );
}

// spec QW-10.10: ground friction is doubled at a drop-off ahead, and the speed it works on is at
// least stopspeed
#[test]
fn friction_doubles_at_a_drop_off() {
    let friction = |x, speed| {
        with_move(
            &drop_off(),
            |pm| {
                pm.origin = Vec3::new(x, 0.0, 24.0);
                pm.velocity = Vec3::new(speed, 0.0, 0.0);
                pm.onground = Some(0);
                pm.frametime = 0.1;
            },
            |pm| {
                pm.friction().unwrap();
                pm.velocity.x()
            },
        )
    };
    assert!(close(friction(-30.0, 100.0), 60.0));
    assert!(close(friction(-1.0, 100.0), 20.0));
    assert!(close(friction(-30.0, 200.0), 120.0));
    assert_eq!(friction(-30.0, 30.0), 0.0);
}

// spec QW-10.10: in deep liquid friction is by the water level, on the ground or off it
#[test]
fn water_friction_is_by_the_level() {
    let friction = |waterlevel| {
        with_move(
            &MapSpec::default(),
            |pm| {
                pm.origin = Vec3::new(0.0, 0.0, 100.0);
                pm.velocity = Vec3::new(100.0, 0.0, 0.0);
                pm.waterlevel = waterlevel;
                pm.frametime = 0.1;
            },
            |pm| {
                pm.friction().unwrap();
                pm.velocity.x()
            },
        )
    };
    assert!(close(friction(2), 20.0));
    assert_eq!(friction(3), 0.0);
    assert_eq!(friction(1), 100.0);
}

// spec QW-10.11: at a wall with air above it the player jumps out of the water
#[test]
fn a_water_jump_climbs_a_ledge() {
    let jump = |spec: &MapSpec, velocity_z, waterjumptime| {
        with_move(
            spec,
            |pm| {
                pm.origin = STANDING;
                pm.velocity = Vec3::new(0.0, 0.0, velocity_z);
                pm.waterjumptime = waterjumptime;
                pm.forward = Vec3::new(1.0, 0.0, 0.0);
            },
            |pm| {
                pm.check_water_jump().unwrap();
                (pm.velocity, pm.waterjumptime, pm.oldbuttons)
            },
        )
    };
    assert_eq!(
        jump(&ledge(), 0.0, 0.0),
        (Vec3::new(50.0, 0.0, 310.0), 2.0, BUTTON_JUMP)
    );
    assert_eq!(
        jump(&ledge(), -181.0, 0.0),
        (Vec3::new(0.0, 0.0, -181.0), 0.0, 0)
    );
    assert_eq!(jump(&ledge(), 0.0, 0.5), (Vec3::ZERO, 0.5, 0));
    assert_eq!(jump(&water_to(40.0), 0.0, 0.0), (Vec3::ZERO, 0.0, 0));
    // a wall with no air above it
    assert_eq!(jump(&water_to(100.0), 0.0, 0.0), (Vec3::ZERO, 0.0, 0));
    let mut higher = ledge();
    higher.planes[2].dist = 60.0;
    assert_eq!(jump(&higher, 0.0, 0.0), (Vec3::ZERO, 0.0, 0));
}

// spec QW-10.12: a spectator's friction is half again the ground's, and with nothing to add it
// does not move
#[test]
fn a_spectator_coasts_to_a_stop_in_place() {
    let (origin, velocity) = with_move(
        &MapSpec::default(),
        |pm| {
            pm.kind = Kind::OldSpectator;
            pm.velocity = Vec3::new(1000.0, 0.0, 0.0);
            pm.cmd.msec = 100;
        },
        |pm| {
            pm.player_move().unwrap();
            (pm.origin, pm.velocity)
        },
    );
    assert_eq!(origin, Vec3::ZERO);
    assert!(close(velocity.x(), 400.0), "{velocity:?}");
}

// spec QW-10.12: friction takes no more than the speed that a spectator has
#[test]
fn a_slow_spectator_stops() {
    let velocity = with_move(
        &MapSpec::default(),
        |pm| {
            pm.kind = Kind::OldSpectator;
            pm.velocity = Vec3::new(10.0, 0.0, 0.0);
            pm.cmd.msec = 100;
        },
        |pm| {
            pm.player_move().unwrap();
            pm.velocity
        },
    );
    assert_eq!(velocity, Vec3::ZERO);
}

// spec QW-10.6: what is too steep to stand on is no ground
#[test]
fn a_steep_slope_is_no_ground() {
    let mut spec = MapSpec::default();
    spec.planes[1] = plane([-0.8, 0.0, 0.6], 0.0, 3);
    let onground = with_move(
        &spec,
        |pm| pm.origin = Vec3::new(0.0, 0.0, 0.5),
        |pm| {
            pm.categorize_position().unwrap();
            pm.onground
        },
    );
    assert_eq!(onground, None);
}

// spec FTEBI-21.55: a wall right in front of a player is no ladder where the map has none
#[test]
fn a_wall_is_no_ladder() {
    let mut spec = MapSpec::default();
    spec.planes[1] = plane([-1.0, 0.0, 0.0], -1.0, 3);
    let on_ladder = with_move(
        &spec,
        |pm| {
            pm.origin = Vec3::ZERO;
            pm.forward = Vec3::new(1.0, 0.0, 0.0);
        },
        |pm| {
            pm.categorize_position().unwrap();
            pm.on_ladder
        },
    );
    assert!(!on_ladder);
}

// spec QW-10.4: a wall that is met twice is one that the player goes along
#[test]
fn a_wall_met_twice_is_gone_along() {
    let wall = Vec3::new(-1.0, 0.0, 0.0);
    let velocity = with_move(
        &MapSpec::default(),
        |_| {},
        |pm| {
            pm.slide_along(&[wall, wall], Vec3::new(100.0, 50.0, 0.0));
            pm.velocity
        },
    );
    assert_eq!(velocity, Vec3::new(0.0, 50.0, 0.0));
}

// spec QW-10.12: a spectator flies along its view and the up move, cut to
// spectatormaxspeed
#[test]
fn a_spectator_flies_up_to_its_top_speed() {
    let velocity = with_move(
        &MapSpec::default(),
        |pm| {
            pm.kind = Kind::OldSpectator;
            pm.cmd = MoveCmd {
                msec: 100,
                moves: [508, 0, 508],
                ..MoveCmd::default()
            };
            pm.vars.accelerate = 100.0;
        },
        |pm| {
            pm.player_move().unwrap();
            pm.velocity
        },
    );
    let speed = velocity.get().iter().map(|c| c * c).sum::<f32>().sqrt();
    assert!(
        close(speed, 500.0) && close(velocity.x(), velocity.z()),
        "{velocity:?}"
    );
}

// spec QW-10.13: a spectator's move leaves onground, waterlevel and watertype as the last move
// did, and they start as zero: on physent 0, waterlevel 0, watertype 0
#[test]
fn a_spectator_keeps_the_last_moves_ground_and_water() {
    let collision = Collision::new(&bsp(&MapSpec::default()));
    let world = *collision.model(1.0).unwrap();
    let start = PmoveGlobals::default();
    assert_eq!(
        (start.onground, start.waterlevel, start.watertype),
        (Some(0), 0, 0)
    );
    let left = PmoveGlobals {
        onground: Some(3),
        waterlevel: 2,
        watertype: CONTENTS_SLIME,
        ..start
    };
    let mut pm = PlayerMove::new(PhysEnts::new(&collision, world), &left);
    pm.vars = vars();
    pm.kind = Kind::OldSpectator;
    pm.cmd.msec = 13;
    pm.cmd.moves = [200, 0, 0];
    pm.player_move().unwrap();
    assert!(pm.velocity.x() > 0.0, "the spectator moved");
    let after = left.after(&pm);
    assert_eq!(
        (after.onground, after.waterlevel, after.watertype),
        (Some(3), 2, CONTENTS_SLIME)
    );
    let mut pm = PlayerMove::new(PhysEnts::new(&collision, world), &left);
    pm.vars = vars();
    pm.origin = STANDING;
    pm.player_move().unwrap();
    let after = left.after(&pm);
    assert_eq!(
        (after.onground, after.waterlevel, after.watertype),
        (Some(0), 0, CONTENTS_EMPTY),
        "a player's move finds its own"
    );
}

// spec QW-10.13: the ground is the edict of the physent place onground names, one an earlier
// move filled when this move has fewer physents
#[test]
fn the_ground_is_read_from_the_place_onground_names() {
    let collision = Collision::new(&bsp(&MapSpec::default()));
    let world = *collision.model(1.0).unwrap();
    let start = PmoveGlobals::default();
    assert_eq!(start.ground(), Some(0));
    let mut pm = PlayerMove::new(PhysEnts::new(&collision, world), &start);
    for info in [5, 9] {
        pm.around.list.push(PhysEnt {
            origin: Vec3::ZERO,
            shape: Shape::Box(Bounds::new(Vec3::splat(-1.0), Vec3::splat(1.0))),
            info,
        });
    }
    pm.onground = Some(2);
    let earlier = start.after(&pm);
    assert_eq!(earlier.ground(), Some(9));
    let mut pm = PlayerMove::new(PhysEnts::new(&collision, world), &earlier);
    pm.kind = Kind::OldSpectator;
    pm.around.list.push(PhysEnt {
        origin: Vec3::ZERO,
        shape: Shape::Brush(world),
        info: 7,
    });
    let later = earlier.after(&pm);
    assert_eq!(
        later.ground(),
        Some(9),
        "place 2 kept from the earlier move"
    );
    assert_eq!(later.infos[1], 7);
    assert_eq!(
        later.boxes[1],
        Bounds::new(Vec3::splat(-1.0), Vec3::splat(1.0)),
        "a brush keeps the box"
    );
    let off = PmoveGlobals {
        onground: None,
        ..later
    };
    assert_eq!(off.ground(), None);
}
