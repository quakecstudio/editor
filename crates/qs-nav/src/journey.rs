// SPDX-License-Identifier: GPL-3.0-or-later

//! The way from one floor to another (NAV-4). A route is planned over moves that no one has tried, and
//! each is tried from where the player is, in a copy of the game as it is then, just before it is made.
//! So what a door or a lift does at that moment is in the trial, and nothing is tried that no one goes
//! to make. Quake III keeps a player off a move that failed it for a while (`BotAddToAvoidReach`).
//!
//! Implements NAV-4.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use qc_progs::Progs;
use qs_sim::{ClientId, UserCmd, World};
use qs_units::Vec3;

use crate::areas::{Areas, PlaceId};
use crate::making::{Making, Mover, Trial};
use crate::movers::{Rests, Scene};
use crate::moves::{Move, Travel};

/// How long, in seconds, a move that failed is kept out of a route, doubled each time it fails again
/// (NAV-4.3). Quake III's `AVOIDREACH_TIME` is 6.
const KEPT_OUT: f64 = 6.0;
/// The most times that is doubled.
const DOUBLED: u32 = 5;
/// The most moves tried in a frame: with none made of them, the player stands and tries more in the next.
const TRIALS: u8 = 4;
/// How much longer than its trial a move may take before it has failed.
const LONGER: f64 = 1.0;
/// How near the place it goes to a player is there, across.
const THERE: f32 = 24.0;
/// The speed a move's length is turned into a time by.
const RUNS: f32 = 320.0;
/// What a move is taken to cost, in milliseconds besides its length, by how likely it is to fail.
const STEP_COST: u32 = 20;
const JUMP_COST: u32 = 300;
const LEAP_COST: u32 = 900;
/// The same for a ride, and for a thing that is to come first.
const RIDE_COST: u32 = 3000;
/// How often, in seconds, a player looks where the things that move are.
const LOOKS: f64 = 0.1;
/// Milliseconds in a second.
const MILLIS: f32 = 1000.0;

/// What a player does next on its way (NAV-4.1).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// It sends this command.
    Go(UserCmd),
    /// It has come to where it goes.
    Arrived,
    /// No route is left that it has not failed on lately.
    NoWay,
}

/// A move that failed a player.
#[derive(Clone, Copy, Debug)]
struct Failed {
    /// Until when it is kept out of a route.
    until: f64,
    times: u32,
}

/// The moves that have failed a player, by their places among those it goes by.
#[derive(Clone, Debug, Default)]
struct Failures(BTreeMap<usize, Failed>);

impl Failures {
    /// Keeps the move `way` out of routes for a while from `now` (NAV-4.3).
    fn add(&mut self, way: usize, now: f64) {
        let failed = self.0.entry(way).or_insert(Failed {
            until: now,
            times: 0,
        });
        failed.times = failed.times.saturating_add(1).min(DOUBLED);
        failed.until = now + KEPT_OUT * f64::from(failed.times.saturating_sub(1)).exp2();
    }

    /// Whether the move `way` is kept out of routes at `now`.
    fn keep_out(&self, way: usize, now: f64) -> bool {
        self.0.get(&way).is_some_and(|failed| failed.until > now)
    }
}

/// A move being made, and when it has taken too long.
#[derive(Clone, Copy, Debug)]
struct Under {
    way: usize,
    making: Making,
    until: f64,
}

/// One player's way round a level (NAV-4): the moves of the level, those that have failed the player
/// lately, and the one it is making.
#[derive(Clone, Debug)]
pub struct Journey {
    moves: Vec<Move>,
    /// The moves from each floor, by their places in `moves`.
    from: BTreeMap<PlaceId, Vec<usize>>,
    failed: Failures,
    under: Option<Under>,
    /// The things that move, as the player has seen them, and when it looks again.
    rests: Rests,
    looks: f64,
}

impl Journey {
    /// A journey in a level that has `moves`.
    #[must_use]
    pub fn new(moves: Vec<Move>) -> Self {
        let mut journey = Self {
            moves: Vec::new(),
            from: BTreeMap::new(),
            failed: Failures::default(),
            under: None,
            rests: Rests::default(),
            looks: 0.0,
        };
        journey.learn(moves);
        journey
    }

    /// Adds `moves` to those it goes by.
    fn learn(&mut self, moves: Vec<Move>) {
        for made in moves {
            let ways = self.from.entry(made.from).or_default();
            ways.push(self.moves.len());
            self.moves.push(made);
        }
    }

    /// What client `id` of `world` does this frame to come to `to`, a place on a floor of `areas`
    /// (NAV-4.1).
    pub fn step(
        &mut self,
        areas: &Areas,
        world: &World,
        progs: &Progs<'_>,
        id: ClientId,
        to: Vec3,
    ) -> Step {
        let Some(me) = Mover::of(world, progs, id) else {
            return Step::NoWay;
        };
        if world.time() >= self.looks {
            self.looks = world.time() + LOOKS;
            let seen = self.rests.look(areas, world, progs, &me.motion);
            self.learn(seen);
        }
        let scene = Scene {
            areas,
            rests: &self.rests,
            world,
            progs,
        };
        if let Some(under) = &mut self.under {
            if under.making.is_made(&scene, &me) {
                self.failed.0.remove(&under.way);
                self.under = None;
            } else if world.time() > under.until {
                let way = under.way;
                self.under = None;
                self.failed.add(way, world.time());
            } else {
                return Step::Go(under.making.command(&scene, &me));
            }
        }
        // It plans from where it lands, or where it is taken.
        if me.carried || (!me.on_ground && !me.swims) {
            return Step::Go(UserCmd::default());
        }
        let (Some(here), Some(goal)) = (scene.place_at(me.at), scene.place_at(to)) else {
            return Step::NoWay;
        };
        if here == goal {
            return Self::over_floor(&me, to);
        }
        for _ in 0..TRIALS {
            let next = self.route(&scene, here, goal).first().copied();
            let Some((way, &made)) = next.and_then(|way| Some((way, self.moves.get(way)?))) else {
                return Step::NoWay;
            };
            let mut making = Making::from_floor(made);
            match making.tried(&scene, id) {
                Trial::Made(time) => {
                    let command = making.command(&scene, &me);
                    let until = world.time() + f64::from(time) + LONGER;
                    self.under = Some(Under { way, making, until });
                    return Step::Go(command);
                }
                Trial::LevelEnd | Trial::Sent(_) => {
                    let command = making.command(&scene, &me);
                    let until = world.time() + LONGER;
                    self.under = Some(Under { way, making, until });
                    return Step::Go(command);
                }
                Trial::Missed(_) | Trial::Untried => self.failed.add(way, world.time()),
            }
        }
        Step::Go(UserCmd::default())
    }

    /// Runs straight over the floor that the player and the place are both on.
    fn over_floor(me: &Mover, to: Vec3) -> Step {
        let way = (to - me.at).with_z(0.0);
        if way.length() < THERE {
            return Step::Arrived;
        }
        Step::Go(UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward: RUNS,
            ..UserCmd::default()
        })
    }

    /// The moves of the quickest route from `here` to `goal` as `scene` is, none when there is none
    /// (NAV-4.2).
    fn route(&self, scene: &Scene<'_>, here: PlaceId, goal: PlaceId) -> Vec<usize> {
        let now = scene.world.time();
        let mut came: BTreeMap<PlaceId, usize> = BTreeMap::new();
        let mut done = BTreeSet::new();
        let mut left = BinaryHeap::from([(Reverse(0_u32), here, None)]);
        while let Some((Reverse(cost), floor, by)) = left.pop() {
            if !done.insert(floor) {
                continue;
            }
            if let Some(by) = by {
                came.insert(floor, by);
            }
            if floor == goal {
                return self.back_from(goal, here, &came);
            }
            for &way in self.from.get(&floor).into_iter().flatten() {
                let kept_out = self.failed.keep_out(way, now);
                if let Some(made) = self.moves.get(way).filter(|_| !kept_out) {
                    let is_there = made.travel == Travel::Ride || scene.is_there(made.to);
                    if !is_there && !scene.may_come(made.to) {
                        continue;
                    }
                    let waits = if is_there { 0 } else { RIDE_COST };
                    let cost = cost.saturating_add(made.cost()).saturating_add(waits);
                    left.push((Reverse(cost), made.to, Some(way)));
                }
            }
        }
        Vec::new()
    }

    /// The moves that came to `goal` from `here`, the first first.
    fn back_from(
        &self,
        goal: PlaceId,
        here: PlaceId,
        came: &BTreeMap<PlaceId, usize>,
    ) -> Vec<usize> {
        let mut route = Vec::new();
        let mut floor = goal;
        while floor != here {
            let Some((&way, made)) = came
                .get(&floor)
                .and_then(|way| Some((way, self.moves.get(*way)?)))
            else {
                return Vec::new();
            };
            route.push(way);
            floor = made.from;
        }
        route.reverse();
        route
    }
}

impl Move {
    /// How long it is taken to take, in milliseconds, with what it may cost to fail (NAV-4.2).
    fn cost(&self) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a length is not below 0, and a map's is far inside u32's range"
        )]
        let runs = (self.across() / RUNS * MILLIS) as u32;
        runs.saturating_add(match self.travel {
            Travel::Walk | Travel::Fall | Travel::Swim => STEP_COST,
            Travel::Jump | Travel::ClimbOut => JUMP_COST,
            Travel::Leap => LEAP_COST,
            Travel::Ride => RIDE_COST,
        })
    }
}
