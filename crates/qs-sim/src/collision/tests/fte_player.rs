// SPDX-License-Identifier: GPL-3.0-or-later

//! What FTE's player meets as a command moves it (FTEBI-21.47, FTEBI-21.48).

use qc_progs::Engine;
use qs_bsp::ClipNode;

use super::*;
use crate::collision::contents::Contents;
use crate::collision::fte_player::{FtePhysEnts, Portals};
use crate::pmove::Fit;
use crate::world::tests::quake_on;

/// The entity that moves.
const PLAYER: usize = 1;
/// The one that it meets.
const THING: usize = 2;
const POINT: Bounds = Bounds::at(Vec3::ZERO);

fn size() -> Bounds {
    body().bounds
}

/// A wall that fills everything where x is below 0. Its models are as it is.
fn wall() -> MapSpec {
    MapSpec {
        planes: vec![
            plane([1.0, 0.0, 0.0], 0.0, 0),
            plane([1.0, 0.0, 0.0], 16.0, 0),
        ],
        clipnodes: vec![ClipNode {
            planenum: 1,
            children: [CONTENTS_EMPTY, CONTENTS_SOLID],
        }],
        submodels: vec![([-64.0, -64.0, -64.0], [16.0, 64.0, 64.0])],
        ..MapSpec::default()
    }
}

/// A brush model at `x`, which fills the 64 units behind it.
fn model(solid: Solid, x: f32) -> Body {
    Body {
        solid,
        pusher: true,
        modelindex: 2.0,
        origin: Vec3::new(x, 0.0, 0.0),
        bounds: Bounds::new(Vec3::splat(-64.0), Vec3::new(16.0, 64.0, 64.0)),
        ..body()
    }
}

/// What a player can meet who is near the middle of a map.
struct Near {
    host: TestHost,
    ents: FtePhysEnts,
}

impl Near {
    fn new(spec: &MapSpec, things: &[(Body, FteBody)]) -> Self {
        Self::of_player(spec, FteBody::default(), things)
    }

    fn of_player(spec: &MapSpec, player: FteBody, things: &[(Body, FteBody)]) -> Self {
        let bodies = core::iter::once(body()).chain(things.iter().map(|(body, _)| *body));
        let mut host = TestHost {
            collision: Collision::for_profile(&bsp(spec), quake_on(Engine::Fteqw)),
            ..TestHost::new(spec, bodies.collect())
        };
        host.fte.insert(PLAYER, player);
        for (n, (_, fte)) in things.iter().enumerate() {
            host.fte.insert(THING + n, *fte);
            link(&mut host, THING + n);
        }
        let ents = FtePhysEnts::near(&host, PLAYER, Vec3::ZERO).unwrap();
        Self { host, ents }
    }

    fn trace(&self, from: [f32; 3], to: [f32; 3]) -> Trace {
        let line = (from.into(), to.into());
        self.ents.trace(&self.host.collision, line, size()).unwrap()
    }

    /// The same for a box of no size.
    fn point(&self, from: [f32; 3], to: [f32; 3]) -> Trace {
        let line = (from.into(), to.into());
        self.ents.trace(&self.host.collision, line, POINT).unwrap()
    }

    fn fit(&self, x: f32, portals: Portals) -> Fit {
        let place = Vec3::new(x, 0.0, 0.0);
        let collision = &self.host.collision;
        self.ents.fit(collision, place, size(), portals).unwrap()
    }

    fn contents(&self, at: [f32; 3]) -> Contents {
        let collision = &self.host.collision;
        self.ents.contents(collision, at.into()).unwrap()
    }

    fn about(&self, at: [f32; 3]) -> Contents {
        let collision = &self.host.collision;
        let about = self.ents.contents_about(collision, at.into(), size());
        about.unwrap()
    }
}

fn skin(skin: f32) -> FteBody {
    FteBody {
        skin,
        ..FteBody::default()
    }
}

/// The open space that a floor far below leaves.
fn open() -> MapSpec {
    MapSpec {
        planes: vec![
            plane([0.0, 0.0, 1.0], -200.0, 2),
            plane([0.0, 0.0, 1.0], -176.0, 2),
        ],
        ..MapSpec::default()
    }
}

/// Whether `thing` is among what a player can meet, and then whether it stops the player and whether
/// the two touch.
fn met(player: FteBody, thing: Body, fte: FteBody) -> Option<(bool, bool)> {
    let near = Near::of_player(&open(), player, &[(thing, fte)]);
    let found = near.ents.get(1)?;
    assert_eq!(found.info, THING);
    let trace = near.trace([60.0, 0.0, 0.0], [-60.0, 0.0, 0.0]);
    Some((trace.ent == Some(1), found.touches))
}

// spec FTEBI-21.47: what a player can meet, and what of it stops the player
#[test]
fn what_a_player_can_meet() {
    let usual = FteBody::default();
    let of = |solid| Body { solid, ..body() };
    let stops = Some((true, true));
    let passes = Some((false, true));
    for (solid, filled, wanted) in [
        (Solid::BBox, 0.0, stops),
        (Solid::SlideBox, 0.0, stops),
        (Solid::BBox, -2.0, stops),
        (Solid::BBox, -3.0, passes),
        (Solid::Ladder, 0.0, passes),
        (Solid::Trigger, 0.0, None),
        (Solid::Trigger, -1.0, passes),
        (Solid::Trigger, -2.0, stops),
        (Solid::Trigger, -3.0, passes),
        (Solid::Trigger, -100.0, passes),
        (Solid::Not, 0.0, None),
        (Solid::Corpse, 0.0, None),
    ] {
        let found = met(usual, of(solid), skin(filled));
        assert_eq!(found, wanted, "{solid:?} {filled}");
    }
    let point = Body {
        size: Vec3::ZERO,
        ..body()
    };
    assert_eq!(met(usual, point, usual), None);
    let own = Body {
        owner: Some(PLAYER),
        ..body()
    };
    assert_eq!(met(usual, own, usual), None);
}

// spec FTEBI-21.47: what is in another dimension is not met, or is met without a touch
#[test]
fn a_player_meets_its_own_dimensions() {
    let player = FteBody {
        dimension_hit: 1,
        dimension_solid: 1,
        ..FteBody::default()
    };
    let thing = |dimension_solid, dimension_hit| FteBody {
        dimension_solid,
        dimension_hit,
        ..FteBody::default()
    };
    assert_eq!(met(player, body(), thing(2, 1)), None);
    assert_eq!(met(player, body(), thing(3, 2)), Some((true, false)));
    assert_eq!(met(player, body(), thing(1, 1)), Some((true, true)));
}

// spec FTEBI-21.47: a box is a box, whatever its model, and a brush model is turned by its angles
#[test]
fn a_brush_model_is_turned() {
    let stop = |thing: Body| {
        let near = Near::new(&wall(), &[(thing, FteBody::default())]);
        near.point([60.0, 0.0, 0.0], [-60.0, 0.0, 0.0]).endpos.x()
    };
    let solid_box = Body {
        modelindex: 2.0,
        ..body()
    };
    assert!((stop(solid_box) - 16.0).abs() < 0.1);
    assert!((stop(model(Solid::Bsp, 20.0)) - 20.0).abs() < 0.1);
    let turned = Body {
        angles: [0.0, 180.0, 0.0],
        ..model(Solid::Bsp, 20.0)
    };
    let near = Near::new(&wall(), &[(turned, FteBody::default())]);
    let out = near.point([-60.0, 0.0, 0.0], [60.0, 0.0, 0.0]);
    assert!((out.endpos.x() - 20.0).abs() < 0.1, "{out:?}");
}

// spec FTEBI-21.48: a brush model that is not turned is met inside its bounds alone
#[test]
fn a_model_is_met_in_its_bounds() {
    let past = |angles| {
        let thing = Body {
            angles,
            ..model(Solid::Bsp, 50.0)
        };
        let near = Near::new(&wall(), &[(thing, FteBody::default())]);
        let trace = near.trace([90.0, 100.0, 0.0], [40.0, 100.0, 0.0]);
        trace.ent
    };
    assert_eq!(past([0.0; 3]), None);
    assert_eq!(past([0.0, 0.0, 180.0]), Some(1));
}

// spec FTEBI-21.48: a player goes into the hole that a portal makes in a wall, and not past the
// portal's own side
#[test]
fn a_portal_makes_a_hole_in_a_wall() {
    let at_wall = |solid, y| {
        let near = Near::new(&wall(), &[(model(solid, 0.0), FteBody::default())]);
        let trace = near.trace([100.0, y, 0.0], [-100.0, y, 0.0]);
        (trace.ent, trace.endpos.x().round())
    };
    assert_eq!(at_wall(Solid::Bsp, 0.0), (Some(0), 16.0));
    assert_eq!(at_wall(Solid::Portal, 0.0), (Some(1), 0.0));
    assert_eq!(at_wall(Solid::Portal, 39.0), (Some(1), 0.0));
    assert_eq!(at_wall(Solid::Portal, 45.0), (Some(0), 16.0));
}

// spec FTEBI-21.48: a player in the hole stops a thirty-second of a unit before its side
#[test]
fn a_player_in_a_hole_stays_in_it() {
    let near = Near::new(&wall(), &[(model(Solid::Portal, 0.0), FteBody::default())]);
    let to = |x: f32, y: f32| {
        let trace = near.trace([5.0, 0.0, 0.0], [x, y, 0.0]);
        assert!(!trace.startsolid);
        trace.endpos.get()
    };
    assert_eq!(to(3.0, 0.0), [3.0, 0.0, 0.0]);
    assert_eq!(to(5.0, 40.0), [5.0, 40.0, 0.0]);
    let [_, side, _] = to(5.0, 100.0);
    assert!((side - (40.0 - 1.0 / 32.0)).abs() < 0.01, "{side}");
    let without = Near::new(&wall(), &[]);
    let stuck = without.trace([5.0, 0.0, 0.0], [3.0, 0.0, 0.0]);
    assert!(stuck.startsolid);
    assert_eq!(stuck.fraction.to_bits(), 0.0_f32.to_bits());
}

// spec FTEBI-21.48: of two things as near as each other, the first one stops the player
#[test]
fn the_first_of_two_stops_the_player() {
    let beside = Body {
        origin: Vec3::new(-16.0, 0.0, 0.0),
        ..body()
    };
    let near = Near::new(&wall(), &[(beside, FteBody::default())]);
    let trace = near.trace([100.0, 0.0, 0.0], [-100.0, 0.0, 0.0]);
    assert_eq!(trace.ent, Some(0));
}

// spec FTEBI-21.48: where a player fits, and where it is in the hole of a portal
#[test]
fn where_a_player_fits() {
    let usual = FteBody::default();
    let fit = |things: &[(Body, FteBody)], x, portals| Near::new(&wall(), things).fit(x, portals);
    let both = |things: &[(Body, FteBody)], x| {
        [Portals::Counted, Portals::Ignored].map(|portals| fit(things, x, portals))
    };
    let portal = |x| (model(Solid::Portal, x), usual);
    assert_eq!(both(&[], 20.0), [Fit::Free; 2]);
    assert_eq!(both(&[], 5.0), [Fit::Blocked; 2]);
    assert_eq!(both(&[portal(0.0)], 5.0), [Fit::InPortal; 2]);
    assert_eq!(both(&[portal(0.0)], -5.0), [Fit::Blocked; 2]);
    // In the portal's own model, which is out in the open.
    assert_eq!(both(&[portal(50.0)], 40.0), [Fit::Blocked, Fit::Free]);
    // A portal makes no hole in what is no brush model.
    let solid_box = (body(), usual);
    assert_eq!(both(&[solid_box, portal(0.0)], 5.0), [Fit::Blocked; 2]);
}

// spec FTEBI-21.47: what is at a point, in the map and in the entities there
#[test]
fn what_is_at_a_point() {
    let of = |thing: Body, filled: f32, at: [f32; 3]| {
        Near::new(&wall(), &[(thing, skin(filled))]).contents(at)
    };
    let brush = model(Solid::Bsp, 50.0);
    let (inside, before, beside) = ([45.0, 0.0, 0.0], [60.0, 0.0, 0.0], [45.0, 100.0, 0.0]);
    assert_eq!(of(brush, 0.0, [-5.0, 0.0, 0.0]), Contents::SOLID);
    assert_eq!(of(brush, 0.0, inside), Contents::SOLID);
    assert_eq!(of(brush, 0.0, before), Contents::EMPTY);
    assert_eq!(of(brush, 0.0, beside), Contents::EMPTY);
    assert_eq!(of(brush, -3.0, inside), Contents::WATER);
    assert_eq!(of(brush, -3.0, before), Contents::EMPTY);
    assert_eq!(of(brush, -3.0, beside), Contents::EMPTY);
    assert_eq!(of(brush, -1.0, inside), Contents::EMPTY);
    let pool = Body {
        origin: Vec3::new(50.0, 0.0, 0.0),
        ..body()
    };
    assert_eq!(of(pool, -3.0, inside), Contents::WATER);
    assert_eq!(of(pool, -3.0, [80.0, 0.0, 0.0]), Contents::EMPTY);
    assert_eq!(of(pool, 0.0, inside), Contents::EMPTY);
}

// spec FTEBI-21.47: what a player is in that does not stop it
#[test]
fn what_is_about_a_player() {
    let of = |thing: Body, filled: f32, at: [f32; 3]| {
        Near::new(&wall(), &[(thing, skin(filled))]).about(at)
    };
    let brush = model(Solid::Bsp, 50.0);
    let pool = Body {
        origin: Vec3::new(50.0, 0.0, 0.0),
        ..body()
    };
    let (touching, away) = ([60.0, 0.0, 0.0], [90.0, 0.0, 0.0]);
    for thing in [brush, pool] {
        assert_eq!(of(thing, -3.0, touching), Contents::WATER);
        assert_eq!(of(thing, -3.0, away), Contents::EMPTY);
        assert_eq!(of(thing, -2.0, touching), Contents::EMPTY);
        assert_eq!(of(thing, -1.0, touching), Contents::EMPTY);
    }
}
