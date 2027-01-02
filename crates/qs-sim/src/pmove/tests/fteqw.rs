// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of FTEQW's own move, each among a few blocks.

use core::convert::Infallible;

use qs_units::{Bounds, Vec3};

use super::{MoveCmd, MoveRules, PlayerMove, PmoveGlobals, close, vars};
use crate::collision::{CONTENTS_EMPTY, CONTENTS_WATER, Trace, TracePlane};
use crate::pmove::{
    BUTTON_JUMP, Crossing, EdgeLook, Fit, Footing, Kind, PointContents, Surroundings, WallJump,
    Wish,
};

/// How far a trace stops before what it meets, as id's `DIST_EPSILON`.
const GAP: f32 = 1.0 / 32.0;
/// How far a player's origin is above its feet, and from its sides.
const FEET: f32 = 24.0;
const SIDE: f32 = 16.0;

/// A block: the normals of its sides and how far each is out.
type Block = Vec<(Vec3, f32)>;

/// What is beyond a portal.
#[derive(Clone, Copy)]
struct Portal {
    /// The block that it is.
    block: usize,
    /// Where it comes out.
    exit: Vec3,
}

/// Blocks, and water up to a height.
#[derive(Default)]
struct Blocks {
    blocks: Vec<Block>,
    water: Option<f32>,
    has_ladder: bool,
    portal: Option<Portal>,
    /// What fits in place of what is free.
    hole: bool,
}

/// A block between two corners.
fn block(mins: [f32; 3], maxs: [f32; 3]) -> Block {
    let [x, y, z] = [
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ];
    vec![
        (x, maxs[0]),
        (y, maxs[1]),
        (z, maxs[2]),
        (-x, -mins[0]),
        (-y, -mins[1]),
        (-z, -mins[2]),
    ]
}

/// Ground whose top is at `z`, as far as one can see.
fn ground(z: f32) -> Block {
    vec![(Vec3::new(0.0, 0.0, 1.0), z)]
}

/// A step that begins at `x`, whose top is at `z`.
fn step(x: f32, z: f32) -> Block {
    vec![
        (Vec3::new(-1.0, 0.0, 0.0), -x),
        (Vec3::new(0.0, 0.0, 1.0), z),
    ]
}

/// How far side `(normal, out)` of a block is out for the middle of a box of `size`.
fn grown((normal, out): (Vec3, f32), size: Bounds) -> f32 {
    let corner = |part: f32, min: f32, max: f32| if part > 0.0 { min } else { max };
    let (mins, maxs) = (size.mins(), size.maxs());
    let corner = Vec3::new(
        corner(normal.x(), mins.x(), maxs.x()),
        corner(normal.y(), mins.y(), maxs.y()),
        corner(normal.z(), mins.z(), maxs.z()),
    );
    out - normal.dot(corner)
}

impl Surroundings for Blocks {
    type Error = Infallible;

    fn trace(&self, (start, end): (Vec3, Vec3), size: Bounds) -> Result<Trace, Infallible> {
        let mut total = Trace {
            allsolid: false,
            ..Trace::new(end)
        };
        for (ent, sides) in self.blocks.iter().enumerate() {
            let (mut enter, mut leave, mut met) = (-1.0_f32, 1.0_f32, None);
            let (mut starts_in, mut ends_in) = (true, true);
            for &side in sides {
                let out = grown(side, size);
                let from = side.0.dot(start) - out;
                let to = side.0.dot(end) - out;
                starts_in &= from <= 0.0;
                ends_in &= to <= 0.0;
                if from > 0.0 && to >= from {
                    leave = -1.0;
                } else if from > to && from > 0.0 {
                    let at = ((from - GAP) / (from - to)).max(0.0);
                    if at > enter {
                        enter = at;
                        met = Some(side);
                    }
                } else if to > 0.0 {
                    leave = leave.min((from - GAP) / (from - to));
                }
            }
            if starts_in {
                return Ok(Trace {
                    startsolid: true,
                    allsolid: ends_in,
                    fraction: 0.0,
                    endpos: start,
                    ent: Some(ent),
                    ..total
                });
            }
            if let Some((normal, dist)) = met
                && enter < leave
                && enter < total.fraction
            {
                total.fraction = enter;
                total.endpos = start.scaled_add(enter, end - start);
                total.plane = TracePlane { normal, dist };
                total.ent = Some(ent);
            }
        }
        Ok(total)
    }

    fn fit(&self, place: Vec3, size: Bounds) -> Result<Fit, Infallible> {
        let is_in = |sides: &Block| {
            sides
                .iter()
                .all(|&side| side.0.dot(place) - grown(side, size) < 0.0)
        };
        Ok(if self.blocks.iter().any(is_in) {
            Fit::Blocked
        } else if self.hole {
            Fit::InPortal
        } else {
            Fit::Free
        })
    }

    fn point_contents(&self, point: Vec3) -> Result<PointContents, Infallible> {
        let is_wet = self.water.is_some_and(|top| point.z() < top);
        Ok(PointContents {
            contents: if is_wet {
                CONTENTS_WATER
            } else {
                CONTENTS_EMPTY
            },
            swim_up: is_wet.then_some(100.0),
        })
    }

    fn has_ladder(&self, _place: Vec3, _size: Bounds) -> Result<bool, Infallible> {
        Ok(self.has_ladder)
    }

    /// A portal turns what goes along x to go along y.
    fn cross(
        &mut self,
        ent: usize,
        crossing: Crossing,
        _size: Bounds,
    ) -> Result<Option<Crossing>, Infallible> {
        let turned = |v: Vec3| Vec3::new(-v.y(), v.x(), v.z());
        Ok(self
            .portal
            .filter(|portal| portal.block == ent)
            .map(|portal| Crossing {
                from: portal.exit,
                rest: turned(crossing.rest),
                velocity: turned(crossing.velocity),
                angles: [0.0, 90.0, 0.0],
                down: crossing.down,
            }))
    }
}

/// A player of FTEQW's off the ground among `blocks`, whose move lasts a tenth of a second.
fn among(blocks: Vec<Block>) -> PlayerMove<Blocks> {
    let around = Blocks {
        blocks,
        ..Blocks::default()
    };
    let globals = PmoveGlobals {
        onground: None,
        watertype: CONTENTS_EMPTY,
        ..PmoveGlobals::default()
    };
    let mut pm = PlayerMove::new(around, &globals);
    pm.vars = vars();
    pm.vars.rules = MoveRules::Fteqw;
    pm.frametime = 0.1;
    pm.cmd.msec = 100;
    pm.up = Vec3::new(0.0, 0.0, 1.0);
    pm.forward = Vec3::new(1.0, 0.0, 0.0);
    pm.right = Vec3::new(0.0, -1.0, 0.0);
    pm
}

fn same(a: Vec3, b: [f32; 3]) -> bool {
    a.get().into_iter().zip(b).all(|(a, b)| close(a, b))
}

/// Ground that rises by 3 in 4 along x, and too steep a one, each through the origin.
const SLOPE: Vec3 = Vec3::new(-0.6, 0.0, 0.8);
const STEEP: Vec3 = Vec3::new(-0.8, 0.0, 0.6);

// spec FTEBI-21.53: a dead player's jump out of the water is over, and so is that of one that falls
#[test]
fn a_water_jump_ends() {
    let left = |kind, z| {
        let mut pm = among(Vec::new());
        pm.kind = kind;
        pm.velocity = Vec3::new(0.0, 0.0, z);
        pm.waterjumptime = 1.0;
        pm.time_jumps();
        pm.waterjumptime
    };
    assert!(close(left(Kind::Normal, 0.0), 0.9));
    assert!(close(left(Kind::Normal, 1.0), 0.9));
    assert_eq!(left(Kind::Normal, -1.0), 0.0);
    assert_eq!(left(Kind::Dead, 1.0), 0.0);
}

// spec FTEBI-21.53: 50 milliseconds after a jump it no longer matters
#[test]
fn a_jump_is_forgotten() {
    let after = |msec| {
        let mut pm = among(Vec::new());
        pm.jump_msec = 30;
        pm.cmd.msec = msec;
        pm.time_jumps();
        pm.jump_msec
    };
    assert_eq!(after(20), 50);
    assert_eq!(after(21), 0);
}

// spec FTEBI-21.55: a fall faster than 300 turns along the ground where it ends
#[test]
fn a_hard_fall_turns_along_the_ground() {
    let lands_at = |fall: f32| {
        let mut pm = among(vec![vec![(SLOPE, 0.0)]]);
        pm.cmd.msec = 0;
        pm.vars.settings.slide_fix = true;
        pm.vars.settings.slidy_slopes = true;
        // The side of the box that touches first is 16 ahead.
        pm.origin = Vec3::new(0.0, 0.0, FEET + SIDE * 0.75 + 0.5);
        pm.velocity = Vec3::new(0.0, 0.0, fall);
        pm.player_move().unwrap();
        assert_eq!(pm.onground, Some(0));
        pm.velocity
    };
    assert_eq!(lands_at(-300.0), Vec3::new(0.0, 0.0, -300.0));
    assert!(same(lands_at(-310.0), [-148.8, 0.0, -111.6]));
}

// spec FTEBI-21.53: only a player that goes into the ground turns along it, unless being on it lasts
#[test]
fn a_player_turns_along_the_ground_it_goes_into() {
    let turned = |velocity, keeps_ground| {
        let mut pm = among(Vec::new());
        pm.ground_normal = SLOPE;
        pm.velocity = velocity;
        pm.vars.settings.keeps_ground = keeps_ground;
        pm.turn_along_ground();
        pm.velocity
    };
    let along = Vec3::new(40.0, 0.0, 30.05);
    assert_eq!(turned(along, false), along);
    let into = Vec3::new(100.0, 0.0, 0.0);
    assert!(same(turned(into, false), [64.0, 0.0, 48.0]));
    assert_eq!(turned(into, true), into);
}

// spec FTEBI-21.48: a place with nothing in it is remembered, and a hole of a portal's is not
#[test]
fn a_free_place_is_safe() {
    let mut pm = among(vec![ground(0.0)]);
    let place = Vec3::new(1.0, 2.0, 100.0);
    pm.origin = place;
    pm.around.hole = true;
    assert!(pm.fits(place).unwrap());
    assert_eq!(pm.safe, None);
    pm.around.hole = false;
    assert!(!pm.fits(Vec3::ZERO).unwrap());
    assert_eq!(pm.safe, None);
    assert!(pm.fits(place).unwrap());
    assert_eq!(pm.safe, Some(place));
}

/// A portal at x = 100, which comes out at x = 1000 along y.
fn by_a_portal(more: Vec<Block>) -> PlayerMove<Blocks> {
    let wall = block([100.0, -500.0, -500.0], [110.0, 500.0, 500.0]);
    let mut pm = among([vec![wall], more].concat());
    pm.around.portal = Some(Portal {
        block: 0,
        exit: Vec3::new(1000.0, 0.0, 0.0),
    });
    pm
}

// spec FTEBI-21.49: a player that goes into a portal comes out at an eighth of a unit, and stays in
// front when it does not fit there
#[test]
fn a_portal_takes_a_player_on() {
    let start = Vec3::ZERO;
    let end = Vec3::new(168.0, 0.0, 0.0);
    let mut pm = by_a_portal(Vec::new());
    pm.velocity = Vec3::new(300.0, 0.0, 0.0);
    let (trace, portal) = pm.trace_through(start, end).unwrap();
    assert_eq!(trace.endpos, Vec3::new(1000.0, 84.0, 0.0));
    assert!(close(portal.unwrap(), 0.4998), "{portal:?}");
    assert_eq!(pm.velocity, Vec3::new(0.0, 300.0, 0.0));
    assert_eq!(pm.angles, [0.0, 90.0, 0.0]);

    // It starts at the portal, so that no part of the move was in front of it.
    let at = Vec3::new(84.0 - GAP, 0.0, 0.0);
    let (trace, portal) = pm.trace_through(at, end).unwrap();
    assert_eq!(trace.endpos.x(), 1000.0);
    assert_eq!(portal, None);

    let mut pm = by_a_portal(vec![block([900.0; 3].map(|_| -2000.0), [2000.0; 3])]);
    pm.around.blocks[1] = block([900.0, -100.0, -100.0], [1100.0, 100.0, 100.0]);
    pm.velocity = Vec3::new(300.0, 0.0, 0.0);
    let (trace, portal) = pm.trace_through(start, end).unwrap();
    assert_eq!(trace.endpos, Vec3::new(84.0 - GAP, 0.0, 0.0));
    assert_eq!(portal, None);
    assert_eq!(pm.velocity, Vec3::new(300.0, 0.0, 0.0));
}

// spec FTEBI-21.49: what is left of the move's time goes on beyond a portal
#[test]
fn a_slide_goes_on_beyond_a_portal() {
    // Half the time is gone at the portal, and half of the rest at the slanted wall beyond it.
    let half = core::f32::consts::FRAC_1_SQRT_2;
    let normal = Vec3::new(half, -half, 0.0);
    // The corner of the box that meets the wall is its left one ahead. It meets it just before an
    // eighth, which is then clear of it.
    let out = normal.dot(Vec3::new(1000.0 - SIDE, 42.1 + SIDE, 0.0));
    let slanted = vec![(normal, out), (Vec3::new(-1.0, 0.0, 0.0), -900.0)];
    let mut pm = by_a_portal(vec![slanted]);
    pm.velocity = Vec3::new(1680.0, 0.0, 0.0);
    pm.slide().unwrap();
    // It was to go 42 more along y, and goes half of that along each.
    assert!((pm.origin.x() - 1021.0).abs() < 0.2, "{:?}", pm.origin);
    assert!((pm.origin.y() - 63.0).abs() < 0.2, "{:?}", pm.origin);
    assert!(same(pm.velocity, [840.0, 840.0, 0.0]), "{:?}", pm.velocity);
}

// spec QW-10.4: a slide that starts in something solid stops, wherever it was to end
#[test]
fn a_slide_out_of_a_block_stops() {
    let mut pm = among(vec![block([-20.0; 3], [20.0; 3])]);
    pm.velocity = Vec3::new(2000.0, 0.0, 0.0);
    assert_eq!(pm.slide().unwrap(), 3);
    assert_eq!((pm.origin, pm.velocity), (Vec3::ZERO, Vec3::ZERO));
}

// spec FTEBI-21.50: a player jumps off a wall that it meets at more than 200
#[test]
fn a_wall_is_jumped_off_at_speed() {
    let jumps_at = |speed| {
        let mut pm = among(Vec::new());
        pm.vars.settings.wall_jump = WallJump::Jumps;
        pm.cmd.buttons = BUTTON_JUMP;
        pm.velocity = Vec3::new(speed, 0.0, 0.0);
        pm.jumps_off(Vec3::new(-1.0, 0.0, 0.0), pm.velocity)
    };
    assert!(!jumps_at(200.0));
    assert!(jumps_at(201.0));
}

/// Where a player at `origin` with `velocity` gets by a step in the air among `blocks`.
fn airborne(blocks: Vec<Block>, origin: Vec3, velocity: Vec3) -> PlayerMove<Blocks> {
    let mut pm = among(blocks);
    pm.vars.settings.air_step = true;
    (pm.origin, pm.velocity) = (origin, velocity);
    pm.step_slide(Footing::Air).unwrap();
    pm
}

// spec FTEBI-21.51: in the air a step is measured from the ground below: where the player gets to
// when it falls, and where it was when it does not
#[test]
fn a_step_in_the_air_is_from_the_ground_below() {
    let from = Vec3::new(-100.0, 0.0, FEET + 10.0);
    let climbs = |rise: f32, height: f32| {
        let blocks = vec![ground(0.0), step(-60.0, height)];
        let pm = airborne(blocks, from, Vec3::new(600.0, 0.0, rise));
        pm.origin.x() > -76.0
    };
    // It falls by 2, to where the ground is 8 below, so it goes up by 10. It falls by nearly 1 again
    // on its way to the step.
    assert!(climbs(-20.0, 18.5));
    assert!(!climbs(-20.0, 20.5));
    // The ground is 10 below where it was, so it goes up by 8, and by nearly 1 on its way.
    assert!(climbs(20.0, 17.5));
    assert!(!climbs(20.0, 19.5));
    assert!(!climbs(-20.0, 25.0), "higher than a step from the ground");

    // Level flight past the end of the ground is still from where it was.
    let ledge = block([-300.0, -100.0, -100.0], [-110.0, 100.0, 0.0]);
    let blocks = vec![ledge, step(-60.0, 17.0)];
    let pm = airborne(blocks, from, Vec3::new(600.0, 0.0, 0.0));
    assert!(pm.origin.x() > -76.0);
}

// spec FTEBI-21.51: no step is made from what is too steep to stand on
#[test]
fn a_steep_slope_is_no_ground_to_step_from() {
    let side = Vec3::new(0.0, 0.8, 0.6);
    // The side of the box 16 back touches it first.
    let out = side.dot(Vec3::new(0.0, -SIDE, 0.0));
    let blocks = |normal, out| vec![vec![(normal, out)], step(-60.0, 15.0)];
    let from = Vec3::new(-100.0, 0.0, FEET + 10.0);
    let level = Vec3::new(600.0, 0.0, 0.0);
    let pm = airborne(blocks(side, out), from, level);
    assert!(pm.origin.x() < -76.0);
    let pm = airborne(blocks(Vec3::new(0.0, 0.0, 1.0), 0.0), from, level);
    assert!(pm.origin.x() > -76.0);
}

// spec FTEBI-21.51: a player in the air that meets only the ground makes no step
#[test]
fn landing_on_a_slope_is_no_step() {
    let from = Vec3::new(-100.0, 0.0, FEET - 75.0 + SIDE * 0.75 + 5.0);
    let velocity = Vec3::new(600.0, 0.0, -100.0);
    let landed = airborne(vec![vec![(SLOPE, 0.0)]], from, velocity);
    let mut slid = among(vec![vec![(SLOPE, 0.0)]]);
    (slid.origin, slid.velocity) = (from, velocity);
    assert_eq!(slid.slide().unwrap(), 1);
    assert_eq!(landed.origin, slid.origin);
}

// spec FTEBI-21.51: FTE takes the fall off a step in the air by where the player was, below 0
#[test]
fn a_step_in_the_air_is_level_below_the_middle_of_the_map() {
    let passes = |z: f32, from| {
        let wall = block([-60.0, -500.0, z - 500.0], [-56.0, 500.0, z - FEET + 4.0]);
        let floor = block([-400.0, -500.0, z - 500.0], [-60.0, 500.0, z - FEET - 10.0]);
        let mut pm = among(vec![floor, wall]);
        pm.origin = Vec3::new(-100.0, 0.0, z);
        pm.velocity = Vec3::new(1000.0, 0.0, -20.0);
        pm.step_slide(from).unwrap();
        pm.origin.x() > -70.0
    };
    assert!(passes(-5.0, Footing::Air));
    assert!(!passes(0.0, Footing::Air));
    assert!(!passes(5.0, Footing::Air));
    assert!(!passes(-5.0, Footing::Ground));
}

// spec FTEBI-21.51: a step off the ground costs a hundredth of the speed a unit, out of deep water
// and where there was a wall
#[test]
fn a_step_off_the_ground_costs_speed() {
    let after = |blocks: Vec<Block>, waterlevel| {
        let mut pm = among(blocks);
        pm.origin = Vec3::new(-100.0, 0.0, FEET + GAP);
        pm.velocity = Vec3::new(400.0, 0.0, 0.0);
        pm.waterlevel = waterlevel;
        pm.step_slide(Footing::Ground).unwrap();
        assert!(pm.origin.z() > FEET + 1.0);
        pm.velocity.x()
    };
    let stair = || vec![ground(0.0), step(-60.0, 10.0)];
    assert!(close(after(stair(), 1), 360.0));
    assert!(close(after(stair(), 2), 400.0));
    // A ramp from the floor is no wall.
    let ramp = vec![(SLOPE, SLOPE.dot(Vec3::new(-60.0, 0.0, 0.0)))];
    assert!(close(after(vec![ground(0.0), ramp], 1), 400.0));
}

// spec FTEBI-21.51: with `pm_stepdown` a player that runs off a step stays on the ground
#[test]
fn a_player_steps_down_onto_ground() {
    let height_over = |blocks| {
        let mut pm = among(blocks);
        pm.vars.settings.step_down = true;
        pm.origin = Vec3::new(0.0, 0.0, FEET + 10.0);
        pm.velocity = Vec3::new(10.0, 0.0, 0.0);
        pm.step_slide(Footing::Ground).unwrap();
        pm.origin.z() - FEET
    };
    assert!(close(height_over(vec![ground(0.0)]), GAP));
    assert_eq!(height_over(vec![ground(-20.0)]), 10.0);
    assert_eq!(height_over(Vec::new()), 10.0);
    let side = Vec3::new(0.0, 0.8, 0.6);
    let out = side.dot(Vec3::new(0.0, -SIDE, 0.0));
    assert_eq!(height_over(vec![vec![(side, out)]]), 10.0);
}

// spec FTEBI-21.52: friction on a ladder is six times the ground's, and there is none in the air
#[test]
fn a_ladder_slows_a_player() {
    let after = |speed, on_ladder| {
        let mut pm = among(Vec::new());
        pm.frametime = 0.01;
        pm.on_ladder = on_ladder;
        pm.velocity = Vec3::new(speed, 0.0, 0.0);
        pm.friction().unwrap();
        pm.velocity.x()
    };
    assert!(close(after(200.0, true), 152.0));
    assert!(close(after(50.0, true), 26.0));
    assert_eq!(after(1.0, false), 1.0);
    assert_eq!(after(0.5, false), 0.0);
}

// spec FTEBI-21.52: the edge is looked for 16 ahead
#[test]
fn an_edge_is_16_ahead() {
    let is_at_edge = |out: f32, way: [f32; 2]| {
        let mut pm = among(vec![block([-out, -out, -100.0], [out, out, 0.0])]);
        pm.vars.settings.edge_look = EdgeLook::Line;
        pm.origin = Vec3::new(0.0, 0.0, FEET + GAP);
        pm.velocity = Vec3::new(way[0], way[1], 0.0) * 200.0;
        pm.is_at_edge(200.0).unwrap()
    };
    for way in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
        assert!(!is_at_edge(16.5, way), "{way:?}");
        assert!(is_at_edge(15.5, way), "{way:?}");
    }
    // The ground goes on ahead and not behind.
    let mut pm = among(vec![block([-5.0, -5.0, -100.0], [100.0, 100.0, 0.0])]);
    pm.vars.settings.edge_look = EdgeLook::Line;
    pm.origin = Vec3::new(0.0, 0.0, FEET + GAP);
    pm.velocity = Vec3::new(120.0, 160.0, 0.0);
    assert!(!pm.is_at_edge(200.0).unwrap());
}

// spec FTEBI-21.54: `pm_bunnyspeedcap` keeps what a player gains in the air to so many times its top
// speed, and takes nothing that it had
#[test]
fn a_speed_cap_takes_only_what_is_gained() {
    let after = |speed: f32, cap| {
        let mut pm = among(Vec::new());
        pm.vars.settings.bunny_speed_cap = cap;
        pm.velocity = Vec3::new(speed, 0.0, 50.0);
        pm.air_accelerate(Wish {
            way: Vec3::new(0.0, 1.0, 0.0),
            speed: 320.0,
        });
        assert_eq!(pm.velocity.z(), 50.0);
        pm.velocity.with_z(0.0).length()
    };
    let gained = |speed: f32| speed.hypot(30.0);
    assert!(close(after(400.0, 0.0), gained(400.0)));
    assert!(close(after(400.0, 1.0), 400.0));
    assert!(close(after(319.0, 1.0), 320.0));
    assert!(close(after(100.0, 1.0), gained(100.0)));
    assert!(close(after(400.0, 2.0), gained(400.0)));
}

// spec QW-10.9: a player that swims or climbs is pressed down from a step and one more above where
// it goes, when that is free
#[test]
fn a_climber_is_pressed_onto_a_step() {
    let pressed = |blocks| {
        let mut pm = among(blocks);
        pm.origin = Vec3::new(-90.0, 0.0, FEET + GAP);
        pm.velocity = Vec3::new(400.0, 0.0, 0.0);
        let is_pressed = pm.press_down().unwrap();
        (is_pressed, pm.origin)
    };
    let (is_pressed, place) = pressed(vec![ground(0.0), step(-50.0, 18.5)]);
    assert!(is_pressed);
    assert!(same(place, [-50.0, 0.0, FEET + 18.5 + GAP]), "{place:?}");
    // A beam where it starts from.
    let beam = block([-100.0, -100.0, 60.0], [0.0, 100.0, 62.0]);
    let (is_pressed, place) = pressed(vec![beam]);
    assert!(!is_pressed);
    assert_eq!(place.x(), -90.0);
    let (is_pressed, _) = pressed(vec![ground(200.0)]);
    assert!(!is_pressed);
}

// spec FTEBI-21.53: on a ladder a wish to climb or go down at 100 or more is ten times as fast, and
// the jump button climbs
#[test]
fn a_ladder_is_climbed() {
    let way = |rise, buttons| {
        let mut pm = among(Vec::new());
        pm.cmd = MoveCmd {
            moves: [100, 0, rise],
            buttons,
            ..MoveCmd::default()
        };
        pm.ladder_move().unwrap();
        assert!(same(pm.origin, (pm.velocity * 0.1).get()));
        pm.velocity.z() / pm.velocity.x()
    };
    assert!(close(way(99, 0), 0.99));
    assert!(close(way(100, 0), 10.0));
    assert!(close(way(-99, 0), -0.99));
    assert!(close(way(-100, 0), -10.0));
    assert!(close(way(0, BUTTON_JUMP), 3.2));

    // Where it cannot be pressed down it flies on.
    let beam = block([-100.0, -100.0, 50.0], [100.0, 100.0, 51.0]);
    let mut pm = among(vec![beam]);
    pm.cmd.moves = [100, 0, 0];
    pm.ladder_move().unwrap();
    assert!(close(pm.origin.x(), 10.0), "{:?}", pm.origin);
}

// spec FTEBI-21.54: a player that goes faster than 1000 steps in the air as on the ground
#[test]
fn the_fastest_step_in_the_air() {
    let steps = |speed| {
        let mut pm = among(vec![ground(0.0), step(-60.0, 15.0)]);
        pm.vars.gravity = 0.0;
        pm.origin = Vec3::new(-100.0, 0.0, FEET + 10.0);
        pm.velocity = Vec3::new(speed, 0.0, 0.0);
        pm.air_move().unwrap();
        pm.origin.x() > -76.0
    };
    assert!(!steps(999.0));
    assert!(!steps(1000.0));
    assert!(steps(1001.0));
}

// spec FTEBI-21.53: where being on the ground lasts, a player is on it once it has landed
#[test]
fn a_landing_lasts() {
    let on_ground = |blocks, keeps_ground| {
        let mut pm = among(blocks);
        pm.vars.settings.keeps_ground = keeps_ground;
        pm.origin = Vec3::new(-100.0, 0.0, FEET + 5.0);
        pm.velocity = Vec3::new(600.0, 0.0, 0.0);
        pm.air_move().unwrap();
        pm.onground
    };
    let wall = || block([-60.0, -500.0, -500.0], [0.0, 500.0, 500.0]);
    assert_eq!(on_ground(vec![ground(0.0)], true), Some(0));
    assert_eq!(on_ground(vec![ground(0.0)], false), None);
    assert_eq!(on_ground(vec![wall()], true), None);
}

// spec FTEBI-21.54: with `pm_slidefix` a player on the ground loses only its speed up, and falls
#[test]
fn gravity_pulls_on_the_ground_by_a_setting() {
    let after = |rise| {
        let mut pm = among(Vec::new());
        pm.onground = Some(0);
        pm.vars.settings.slide_fix = true;
        pm.velocity = Vec3::new(100.0, 0.0, rise);
        pm.air_move().unwrap();
        pm.velocity.z()
    };
    assert!(close(after(50.0), -80.0));
    assert!(close(after(0.0), -80.0));
    assert!(close(after(-50.0), -130.0));
}

// spec FTEBI-21.54: a look straight up or down is taken as one a little off it
#[test]
fn a_straight_look_has_a_way_forward() {
    let ahead_of = |pitch: f32, down| {
        let mut pm = among(Vec::new());
        pm.forward = Vec3::ZERO;
        pm.angles = [pitch, 0.0, 0.0];
        pm.down = down;
        pm.look_off_straight();
        pm.forward
    };
    let fall = Vec3::new(0.0, 0.0, -1.0);
    let (sine, cosine) = 89.1_f32.to_radians().sin_cos();
    assert!(same(ahead_of(90.0, fall), [cosine, 0.0, -sine]));
    assert!(same(ahead_of(-90.0, fall), [cosine, 0.0, sine]));
    assert_eq!(ahead_of(89.0, fall), Vec3::ZERO);
    assert_eq!(ahead_of(90.0, Vec3::new(1.0, 0.0, 0.0)), Vec3::ZERO);
}

// spec FTEBI-21.55: a player is on a ladder when it looks at something near in front of it
#[test]
fn a_ladder_is_in_front() {
    let found = |x| {
        let mut pm = among(vec![ground(0.0), step(x, 500.0)]);
        pm.around.has_ladder = true;
        pm.origin = Vec3::new(0.0, 0.0, FEET + GAP);
        pm.categorize_position().unwrap();
        (pm.on_ladder, pm.onground)
    };
    assert_eq!(found(36.0), (true, None));
    assert_eq!(found(50.0), (false, Some(0)));
}

// spec FTEBI-21.55: a player on the ground is put onto it, but not one that flies or wades
#[test]
fn a_player_is_put_onto_the_ground() {
    let height = |kind, water, keeps_ground| {
        let mut pm = among(vec![ground(0.0)]);
        pm.kind = kind;
        pm.around.water = water;
        pm.vars.settings.keeps_ground = keeps_ground;
        pm.onground = Some(0);
        pm.origin = Vec3::new(0.0, 0.0, FEET + 0.5);
        pm.categorize_position().unwrap();
        assert_eq!(pm.onground, Some(0));
        pm.origin.z() - FEET
    };
    assert!(close(height(Kind::Normal, None, false), GAP));
    assert!(close(height(Kind::Normal, Some(10.0), false), GAP));
    assert_eq!(height(Kind::Normal, Some(40.0), false), 0.5);
    assert_eq!(height(Kind::Fly, None, false), 0.5);
    assert_eq!(height(Kind::Normal, None, true), 0.5);
}

// spec FTEBI-21.55: nobody stands who goes up faster than 180
#[test]
fn a_fast_climb_leaves_the_ground() {
    let ground_at = |rise, was, keeps_ground| {
        let mut pm = among(vec![ground(0.0)]);
        pm.vars.settings.keeps_ground = keeps_ground;
        pm.onground = was;
        pm.origin = Vec3::new(0.0, 0.0, FEET + 0.5);
        pm.velocity = Vec3::new(0.0, 0.0, rise);
        pm.categorize_position().unwrap();
        pm.onground
    };
    assert_eq!(ground_at(180.0, None, false), Some(0));
    assert_eq!(ground_at(181.0, Some(0), false), None);
    assert_eq!(ground_at(0.0, None, true), None);
    assert_eq!(ground_at(0.0, Some(0), true), Some(0));
}

// spec FTEBI-21.55: from a slope too steep to stand on, the ground is looked for further along it
#[test]
fn the_ground_is_found_past_a_steep_slope() {
    let found = |below: f32| {
        // The player meets the slope after half a unit, and has as much left to go.
        let at = Vec3::new(SIDE, 0.0, -FEET);
        let slope = vec![(STEEP, STEEP.dot(at) - 0.3 - GAP)];
        let mut pm = among(vec![slope, ground(-FEET - 0.5 - below)]);
        pm.waterjumptime = 1.0;
        let place = pm.find_ground().unwrap();
        assert!(place.is_some());
        (pm.onground, pm.touches.len(), pm.waterjumptime)
    };
    assert_eq!(found(0.1), (Some(1), 1, 0.0));
    assert_eq!(found(0.25), (None, 0, 1.0));
}

// spec FTEBI-21.55: a player that is in something solid is on no ground, and its jump out of the
// water is over
#[test]
fn a_player_in_a_block_is_on_no_ground() {
    let mut pm = among(vec![ground(0.0)]);
    pm.onground = Some(0);
    pm.waterjumptime = 1.0;
    assert_eq!(pm.find_ground().unwrap(), None);
    assert_eq!((pm.onground, pm.waterjumptime), (None, 0.0));
}

// spec FTEBI-21.55: a player that walks on walls has its way down from the first of four looks that
// meets something
#[test]
fn a_wall_walker_clings_to_what_is_near() {
    let sideways = Vec3::new(0.0, 1.0, 0.0);
    let down_by = |blocks| {
        let mut pm = among(blocks);
        pm.down = sideways;
        pm.cling().unwrap();
        pm.down
    };
    let fall = Vec3::new(0.0, 0.0, -1.0);
    let ahead = Vec3::new(1.0, 0.0, 0.0);
    let wide = 100.0;
    assert_eq!(down_by(Vec::new()), sideways);
    assert_eq!(down_by(vec![ground(-30.0), step(10.0, wide)]), ahead);
    assert_eq!(down_by(vec![ground(-30.0), step(40.0, wide)]), fall);
    // A pillar below.
    let pillar = block([-5.0, -5.0, -90.0], [5.0, 5.0, -40.0]);
    assert_eq!(down_by(vec![pillar]), fall);
    // A block further ahead, below.
    let further = block([60.0, -5.0, -60.0], [80.0, 5.0, -45.0]);
    assert_eq!(down_by(vec![further]), ahead);
    // One below and behind.
    let behind = block([-50.0, -5.0, -90.0], [-30.0, 5.0, -35.0]);
    assert_eq!(down_by(vec![behind]), fall);
}

/// A player on the ground that holds the jump button.
fn jumper(velocity: Vec3) -> PlayerMove<Blocks> {
    let mut pm = among(Vec::new());
    pm.onground = Some(0);
    pm.cmd.buttons = BUTTON_JUMP;
    pm.velocity = velocity;
    pm
}

// spec FTEBI-21.53: a jump of a player that goes down into the ground is along the ground
#[test]
fn a_jump_from_a_slope_goes_along_it() {
    let speed = |rise| {
        let mut pm = jumper(Vec3::new(100.0, 0.0, rise));
        pm.ground_normal = SLOPE;
        pm.check_jump();
        assert_eq!(pm.onground, None);
        pm.velocity.x()
    };
    assert_eq!(speed(10.0), 100.0);
    assert_eq!(speed(0.0), 100.0);
    assert!(close(speed(-10.0), 59.2));
}

// spec FTEBI-21.53: a jump may follow another within 50 milliseconds while the button is held
#[test]
fn a_held_button_jumps_again_soon() {
    let jumps = |since| {
        let mut pm = jumper(Vec3::ZERO);
        pm.oldbuttons = BUTTON_JUMP;
        pm.jump_msec = since;
        pm.check_jump();
        pm.onground.is_none()
    };
    assert!(!jumps(0));
    assert!(jumps(30));
}

// spec FTEBI-21.53: `pm_ktjump` gives a player that falls a share of a whole jump
#[test]
fn a_jump_has_a_share_of_its_speed() {
    let after = |rise, kind| {
        let mut pm = jumper(Vec3::new(0.0, 0.0, rise));
        pm.kind = kind;
        pm.vars.settings.kt_jump = 0.25;
        pm.check_jump();
        pm.velocity.z()
    };
    assert!(close(after(-100.0, Kind::Normal), 195.0));
    assert!(close(after(10.0, Kind::Normal), 280.0));
    assert!(close(after(-100.0, Kind::WallWalk), 170.0));
}

/// Something ahead of a swimmer whose middle is at 0, from `low` to `high`.
fn obstacle(low: f32, high: f32) -> Block {
    block([20.0, -500.0, low], [500.0, 500.0, high])
}

// spec FTEBI-21.53: a swimmer jumps out onto what is in front of its waist, with room above it
#[test]
fn a_swimmer_climbs_a_ledge() {
    let climbs = |low, high, setup: fn(&mut PlayerMove<Blocks>)| {
        let mut pm = among(vec![obstacle(low, high)]);
        pm.forward = Vec3::new(0.6, 0.0, -0.8);
        setup(&mut pm);
        pm.check_water_jump().unwrap();
        let has_climbed = pm.waterjumptime == 2.0;
        if has_climbed {
            assert!(same(pm.velocity, [50.0, 0.0, 310.0]));
            assert_eq!(pm.oldbuttons, BUTTON_JUMP);
        }
        has_climbed
    };
    assert!(climbs(-500.0, 20.0, |_| {}));
    assert!(!climbs(-500.0, 33.0, |_| {}));
    assert!(!climbs(-500.0, 7.0, |_| {}));
    // Two higher it looks again, and then for air two higher too.
    assert!(climbs(9.0, 33.0, |_| {}));
    assert!(!climbs(9.0, 35.0, |_| {}));
    assert!(!climbs(11.0, 20.0, |_| {}));
    let shorter: fn(&mut PlayerMove<Blocks>) = |pm| {
        pm.size = Bounds::new(Vec3::new(-16.0, -16.0, -20.0), Vec3::new(16.0, 16.0, 32.0));
    };
    assert!(climbs(11.0, 20.0, shorter), "its waist is 4 higher");

    assert!(climbs(-500.0, 20.0, |pm| pm.velocity = Vec3::new(0.0, 0.0, -180.0)));
    assert!(!climbs(-500.0, 20.0, |pm| pm.velocity = Vec3::new(0.0, 0.0, -181.0)));
    assert!(climbs(-500.0, 20.0, |pm| pm.waterjumptime = -1.0));
    assert!(!climbs(-500.0, 20.0, |pm| pm.waterjumptime = 1.0));
    assert!(!climbs(-500.0, 20.0, |pm| pm.kind = Kind::Dead));
}

// spec FTEBI-21.53: only a player in water to its waist, and not its eyes, climbs out, and none that
// flies
#[test]
fn a_wader_climbs_out() {
    let climbs = |top, kind| {
        let mut pm = among(vec![obstacle(-500.0, 20.0)]);
        pm.around.water = Some(top);
        pm.kind = kind;
        pm.player_move().unwrap();
        pm.waterjumptime > 0.0
    };
    assert!(!climbs(0.0, Kind::Normal));
    assert!(climbs(10.0, Kind::Normal));
    assert!(!climbs(30.0, Kind::Normal));
    assert!(!climbs(10.0, Kind::Fly));
}

// spec FTEBI-21.53: a player that flies goes up by the world, and one that turns every way by itself
#[test]
fn a_flyer_goes_up() {
    let goes = |kind| {
        let mut pm = among(Vec::new());
        pm.kind = kind;
        pm.up = Vec3::new(1.0, 0.0, 0.0);
        pm.forward = Vec3::new(0.0, 1.0, 0.0);
        pm.cmd.moves = [50, 0, 100];
        pm.free_move().unwrap();
        pm.velocity
    };
    assert!(same(goes(Kind::Fly), [0.0, 50.0, 100.0]));
    assert!(same(goes(Kind::SixDegrees), [100.0, 50.0, 0.0]));
}

// spec FTEBI-21.48: where a player that is stuck is put
#[test]
fn a_stuck_player_is_freed() {
    let freed = |depth: f32, setup: fn(&mut PlayerMove<Blocks>)| {
        let mut pm = among(vec![ground(-FEET + depth)]);
        setup(&mut pm);
        pm.nudge_position().unwrap();
        pm.origin
    };
    assert_eq!(freed(0.0, |_| {}), Vec3::ZERO);
    assert_eq!(freed(0.1, |_| {}), Vec3::new(0.0, 0.0, 0.125));
    assert_eq!(freed(0.2, |_| {}), Vec3::new(0.0, 0.0, 0.25));
    assert_eq!(freed(0.3, |_| {}), Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(freed(5.5, |_| {}), Vec3::new(0.0, 0.0, 6.0));
    assert_eq!(freed(17.0, |_| {}), Vec3::new(0.0, 0.0, 17.0));
    assert_eq!(freed(17.5, |_| {}), Vec3::ZERO, "it knows no safe place");
    // A quarter of a unit either way along an axis comes before a whole one up.
    let beside = |x: f32| {
        let mut pm = among(vec![ground(-FEET - 50.0)]);
        pm.around
            .blocks
            .push(block([x - 1.0, -99.0, -99.0], [x + 1.0, 99.0, 99.0]));
        pm.nudge_position().unwrap();
        pm.origin
    };
    let out = SIDE + 0.8;
    assert_eq!(beside(-out), Vec3::new(0.25, 0.0, 0.0));
    assert_eq!(beside(out), Vec3::new(-0.25, 0.0, 0.0));
    // The place tried last becomes the safe one as the safe one is tried.
    let last = Vec3::new(0.125, 0.125, 17.0);
    assert_eq!(
        freed(17.5, |pm| pm.safe = Some(Vec3::new(0.0, 0.0, 99.0))),
        last
    );
    assert_eq!(
        freed(17.5, |pm| pm.safe = Some(Vec3::new(0.0, 0.0, 9.0))),
        Vec3::ZERO
    );
    let by_a_hole: fn(&mut PlayerMove<Blocks>) = |pm| {
        pm.safe = Some(Vec3::new(0.0, 0.0, 99.0));
        pm.around.hole = true;
    };
    assert_eq!(freed(17.5, by_a_hole), Vec3::new(0.0, 0.0, 99.0));
}
