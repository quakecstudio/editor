// SPDX-License-Identifier: GPL-3.0-or-later

//! The places beside a player's way that it may come to and not get out of (BOT-12.8). The moves of
//! the level say which may be such; the game says which are.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use qs_nav::{
    Areas, Harm, LevelMap, Links, MovingEntities, PlaceId, PredictionResult, Reachability, Scene,
};
use qs_sim::{STEP_HEIGHT, World};
use qs_units::Vec3;

use crate::mind::standing;

use super::{Dangers, Frame, GameStop, Play, PlayError, Run, Seen};

/// How long, in seconds, a player looks for the way out of a place that may be a trap.
const LOOKS_FOR: f64 = 60.0;

/// How far apart the points of a place are that a player is put at.
const APART: f32 = 32.0;
/// The angles that a player looks at when it is put in a place: straight along the x axis.
const AHEAD: [f32; 3] = [0.0; 3];

/// What is said of a move into a pit that stops the game.
const STOPS_ON_THE_WAY: &str = "an error, as a player goes into the pit from here";

/// What became of a player put in a place that may be a trap.
enum Tried {
    /// It came to these places, and from the last of them to the way or out of the level.
    GotOut(BTreeSet<PlaceId>),
    /// It found no way out, or died.
    Trapped,
    /// The game stopped.
    Stopped(GameStop),
    /// It was still looking when its time was over, or there was no room for it.
    Unsettled,
}

/// The places that the links `back` lead to from those of `way`, with those. No player is safe in lava:
/// that one swam on through it does not say that another would live.
fn back_to(areas: &Areas, back: &Links, mut way: BTreeSet<PlaceId>) -> BTreeSet<PlaceId> {
    way.retain(|&place| areas.harm(place) != Harm::Kills);
    back.all_along(way)
}

/// How a player gets into a pit.
enum LeadIn {
    /// It makes a move into it.
    Made,
    /// It makes none, and the game stops as it tries one that begins here.
    Stops(Vec3),
    /// It does not.
    None,
}

/// The places that moves lead to from a player's way through a level, with those that lead back.
pub(super) struct Pits<'a> {
    pub(super) map: &'a LevelMap,
    moves: Arc<[Reachability]>,
    on: Links,
    back: Links,
    /// The links between two places of one deadly pool, both ways.
    pool: Links,
    /// The places of the way.
    way: BTreeSet<PlaceId>,
    /// The places that moves lead to from the way.
    reached: BTreeSet<PlaceId>,
    /// The places that moves lead from to the way, none of them deadly.
    safe: BTreeSet<PlaceId>,
    /// How long the level has been played, with each look round a place that may be a trap.
    pub(super) seconds: f64,
}

impl<'a> Pits<'a> {
    /// Those beside the way of `run`, by the moves that its player makes.
    pub(super) fn beside(play: &Play<'_>, run: &Run, map: &'a LevelMap) -> Self {
        let me = play.player(&run.world);
        let areas = &map.areas;
        let moves = map.reachabilities_for(&me.map_or_else(|| run.world.motion(), |me| me.motion));
        let (mut on, mut back, mut pool) = <(Links, Links, Links)>::default();
        for mv in moves.iter() {
            // No move leads on out of lava, as a player dies there.
            match (areas.harm(mv.from), areas.harm(mv.to)) {
                (Harm::Kills, Harm::Kills) => {
                    pool.add(mv.from, mv.to);
                    pool.add(mv.to, mv.from);
                }
                (Harm::Kills, Harm::None | Harm::Hurts) => {}
                (Harm::None | Harm::Hurts, _) => {
                    on.add(mv.from, mv.to);
                    back.add(mv.to, mv.from);
                }
            }
        }
        Self {
            map,
            reached: on.all_along(run.way.clone()),
            safe: back_to(areas, &back, run.way.clone()),
            way: run.way.clone(),
            moves,
            on,
            back,
            pool,
            seconds: run.seconds(),
        }
    }

    /// Whether moves lead to `place` from the way.
    pub(super) fn is_reached(&self, place: PlaceId) -> bool {
        self.reached.contains(&place)
    }

    /// Adds to `dangers`, those known, a point of each other trap in the game `world`, and of each place
    /// where the game stops, and says whether each place that may be one has been settled. A player is put in each such place, those that lead to
    /// the fewest others first (BOT-12.8).
    pub(super) fn find(
        &mut self,
        play: &Play<'_>,
        world: &World,
        dangers: &mut Dangers,
    ) -> Result<Seen, PlayError> {
        let middles: BTreeMap<PlaceId, Vec3> = self.map.areas.middles().collect();
        let is_beside = |place: &PlaceId| !self.safe.contains(place) && !self.way.contains(place);
        let reached = self.reached.iter().copied();
        let mut left: BTreeSet<PlaceId> = reached.filter(is_beside).collect();
        // A player that died in a place on the way has said nothing of the pits beside it.
        let known = dangers.traps.iter();
        let known = known.filter_map(|&at| self.map.areas.place_at(at));
        for place in known.filter(is_beside) {
            self.leaves_out(&mut left, &self.pit_of(place));
        }
        // One place of each pit, with how many the pit has. The places that lead to each other have one
        // pit. A large level has too many places to keep each one's.
        let mut pits: BTreeSet<(usize, PlaceId)> = BTreeSet::new();
        let mut others = left.clone();
        while let Some(place) = others.pop_first() {
            if !(play.goes_on)(self.seconds) {
                return Ok(Seen::Part);
            }
            let pit = self.pit_of(place);
            let into = self.leads_into(place);
            others.retain(|other| !(pit.contains(other) && into.contains(other)));
            pits.insert((pit.len(), place));
        }
        let mut seen = Seen::All;
        // Where the game stopped on the way in, until another way into the same pit is found.
        let mut unentered: BTreeSet<PlaceId> = BTreeSet::new();
        while let Some((size, place)) = pits.pop_first() {
            // Each place is tried once.
            if !left.remove(&place) {
                continue;
            }
            if !(play.goes_on)(self.seconds) {
                return Ok(Seen::Part);
            }
            let Some(&at) = middles.get(&place) else {
                continue;
            };
            let pit = self.pit_of(place);
            match self.tries(play, world, place, at)? {
                Tried::GotOut(mut been) => {
                    been.insert(place);
                    self.safe.extend(back_to(&self.map.areas, &self.back, been));
                    left.retain(|place| !self.safe.contains(place));
                }
                Tried::Trapped => match self.lead_in(play, world, place, &pit) {
                    LeadIn::Made => {
                        dangers.traps.push(at);
                        unentered.retain(|place| !pit.contains(place));
                        self.leaves_out(&mut left, &pit);
                    }
                    // Where the game would go on, a player may get in.
                    LeadIn::Stops(at) => {
                        let message = STOPS_ON_THE_WAY.to_owned();
                        dangers.stops_at(GameStop { at, message });
                        unentered.insert(place);
                    }
                    LeadIn::None => {}
                },
                Tried::Stopped(stop) => {
                    match self.lead_in(play, world, place, &pit) {
                        // What leads there may be a trap all the same.
                        LeadIn::Made | LeadIn::Stops(_) => {
                            dangers.stops_at(stop);
                            left.retain(|place| !pit.contains(place));
                        }
                        LeadIn::None => {}
                    }
                }
                Tried::Unsettled => {
                    seen = Seen::Part;
                    left.retain(|place| !pit.contains(place));
                }
            }
            // What came of one part of a deadly pool does not hold for each.
            let pool = self.pool.all_along(BTreeSet::from([place]));
            if let Some(&other) = pool.intersection(&left).next() {
                pits.insert((size, other));
            }
        }
        Ok(if unentered.is_empty() {
            seen
        } else {
            Seen::Part
        })
    }

    /// The places that moves lead to from `place`, with the whole of each deadly pool among them.
    fn pit_of(&self, place: PlaceId) -> BTreeSet<PlaceId> {
        let on = self.on.all_along(BTreeSet::from([place]));
        self.pool.all_along(on)
    }

    /// The places whose pits `place` is in ([`Self::pit_of`]).
    fn leads_into(&self, place: PlaceId) -> BTreeSet<PlaceId> {
        self.back
            .all_along(self.pool.all_along(BTreeSet::from([place])))
    }

    /// Takes `pit`, a trap, from `left`, with what leads to it: that is the way into the same trap.
    fn leaves_out(&self, left: &mut BTreeSet<PlaceId>, pit: &BTreeSet<PlaceId>) {
        let into = self.back.all_along(pit.clone());
        left.retain(|place| !into.contains(place));
    }

    /// Puts a player that knows nothing of the level at `place`, whose middle is `at`, in a copy of
    /// `world`.
    fn tries(
        &mut self,
        play: &Play<'_>,
        world: &World,
        place: PlaceId,
        at: Vec3,
    ) -> Result<Tried, PlayError> {
        let Some(world) = self.with_player_in(play, world, place, at) else {
            return Ok(Tried::Unsettled);
        };
        let mut run = Run::from(play, world);
        let mut tried = Tried::Unsettled;
        while run.seconds() < LOOKS_FOR && (play.goes_on)(self.seconds + run.seconds()) {
            let frame = match run.frame(play) {
                Ok(frame) => frame,
                // The game stops there, as at a teleporter that leads nowhere: the rest goes on.
                Err(PlayError::World(why)) => {
                    tried = Tried::Stopped(run.stopped(play, &why));
                    break;
                }
                Err(why @ (PlayError::Bot(_) | PlayError::Edit(_) | PlayError::Full)) => {
                    return Err(why);
                }
            };
            let is_out = run.way.iter().any(|place| self.safe.contains(place));
            if frame == Frame::Left || (is_out && frame != Frame::Died) {
                tried = Tried::GotOut(std::mem::take(&mut run.way));
                break;
            }
            let is_over = match frame {
                Frame::Died | Frame::BeginsAgain => true,
                Frame::InLevel | Frame::Left => run.mind.has_no_way_on(),
            };
            if is_over {
                tried = Tried::Trapped;
                break;
            }
        }
        self.seconds += run.seconds();
        Ok(tried)
    }

    /// A copy of `world` with the player at `at`, the middle of `place`, or at another point of it
    /// when something stands there; `None` when there is no room at any.
    fn with_player_in(
        &self,
        play: &Play<'_>,
        world: &World,
        place: PlaceId,
        at: Vec3,
    ) -> Option<World> {
        let me = play.player(world)?;
        // Hexen II has a player's origin at its feet (NAV-3.1).
        let raised = standing(&me).z() - me.origin.z();
        let others = self.map.areas.points_over(place, APART);
        let mut points = core::iter::once(at).chain(others);
        points.find_map(|point| {
            let origin = point.with_z(point.z() - raised);
            let mut copy = world.clone();
            let put = copy.place_player(play.progs, origin, AHEAD).ok()?;
            ((put - origin).length() < STEP_HEIGHT).then_some(copy)
        })
    }

    /// How a player in `world` gets into `place`, or what it leads on to, by a move from outside its `pit`.
    fn lead_in(
        &self,
        play: &Play<'_>,
        world: &World,
        place: PlaceId,
        pit: &BTreeSet<PlaceId>,
    ) -> LeadIn {
        let on = self.on.all_along(BTreeSet::from([place]));
        let things = MovingEntities::default();
        let scene = Scene {
            areas: &self.map.areas,
            entities: &things,
            world,
            progs: play.progs,
        };
        let is_in = |mv: &&Reachability| {
            self.is_reached(mv.from)
                && self.map.areas.harm(mv.from) != Harm::Kills
                && !pit.contains(&mv.from)
                && on.contains(&mv.to)
        };
        let mut found = LeadIn::None;
        for mv in self.moves.iter().filter(is_in) {
            match mv.predict(&scene, play.id) {
                PredictionResult::Reached(_) => return LeadIn::Made,
                PredictionResult::GameError => found = LeadIn::Stops(mv.start),
                PredictionResult::EndedAt(_)
                | PredictionResult::LevelEnd
                | PredictionResult::NotPlaced => {}
            }
        }
        found
    }
}
