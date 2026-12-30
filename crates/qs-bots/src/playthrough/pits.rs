// SPDX-License-Identifier: GPL-3.0-or-later

//! The traps of a level (BOT-12.8): places that a player can get into and not out of.
//!
//! Finding them takes two steps. First, the moves of the level say which places might be traps: those
//! that moves lead to from the player's way through the level, and that no moves lead back from. Then a
//! player that knows nothing is put in each of them, and the game says whether it gets out.
//!
//! A *pit* is all the places that moves lead to from one place. A player that falls in is somewhere in
//! the pit from then on.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use qs_nav::{
    Areas, Harm, LevelMap, Links, MovingEntities, PlaceId, PredictionResult, Reachability, Scene,
};
use qs_sim::{STEP_HEIGHT, World};
use qs_units::Vec3;

use super::run::{FrameResult, Run};
use super::{Coverage, Dangers, GameStop, PlayError, Setup};
use crate::view::standing;

/// How long, in seconds, a player looks for the way out of a place that may be a trap.
const TIME_TO_ESCAPE: f64 = 60.0;

/// How far apart the points of a place are that a player is put at.
const APART: f32 = 32.0;
/// The angles that a player looks at when it is put in a place: straight along the x axis.
const AHEAD: [f32; 3] = [0.0; 3];

/// What is said of a move into a pit that stops the game.
const STOPS_ON_THE_WAY: &str = "an error, as a player goes into the pit from here";

/// What became of a player put in a place that may be a trap.
enum Escape {
    /// It got out. It came to these places, and from the last of them to the way or out of the level.
    GotOut(BTreeSet<PlaceId>),
    /// It found no way out, or died.
    Trapped,
    /// The game stopped.
    Stopped(GameStop),
    /// It was still looking when its time was over, or there was no room for it.
    Unknown,
}

/// Whether a player can get into a pit.
enum Entry {
    /// A move takes it in.
    Open,
    /// No move takes it in, and the game stops as it tries one that begins here.
    StopsGame(Vec3),
    /// No move takes it in.
    Closed,
}

/// The places that a player can come to from its way through a level, and which of them it can come back
/// from.
pub(super) struct Pits<'a> {
    pub(super) map: &'a LevelMap,
    moves: Arc<[Reachability]>,
    /// The places that a move leads to from each place, and those that a move leads from to it.
    forward: Links,
    backward: Links,
    /// The links between two places of one deadly pool, both ways.
    pool: Links,
    /// The places that the player went by.
    visited: BTreeSet<PlaceId>,
    /// The places that moves lead to from those.
    reachable: BTreeSet<PlaceId>,
    /// The places that a player gets back to its way from, none of them deadly.
    safe: BTreeSet<PlaceId>,
    /// How long the level has been played, with the time in places that may be traps.
    pub(super) seconds: f64,
}

impl<'a> Pits<'a> {
    /// Those beside the way of `run`, by the moves that its player can make.
    pub(super) fn new(setup: &Setup<'_>, run: &Run, map: &'a LevelMap) -> Self {
        let me = setup.player(&run.world);
        let areas = &map.areas;
        let moves = map.reachabilities_for(&me.map_or_else(|| run.world.motion(), |me| me.motion));
        let (mut forward, mut backward, mut pool) = <(Links, Links, Links)>::default();
        for mv in moves.iter() {
            // No move leads on out of lava, as a player dies there.
            match (areas.harm(mv.from), areas.harm(mv.to)) {
                (Harm::Kills, Harm::Kills) => {
                    pool.add(mv.from, mv.to);
                    pool.add(mv.to, mv.from);
                }
                (Harm::Kills, Harm::None | Harm::Hurts) => {}
                (Harm::None | Harm::Hurts, _) => {
                    forward.add(mv.from, mv.to);
                    backward.add(mv.to, mv.from);
                }
            }
        }
        Self {
            map,
            reachable: forward.reachable_from(run.visited.clone()),
            safe: safe_places(areas, &backward, run.visited.clone()),
            visited: run.visited.clone(),
            moves,
            forward,
            backward,
            pool,
            seconds: run.seconds(),
        }
    }

    /// Whether moves lead to `place` from the player's way.
    pub(super) fn is_reachable(&self, place: PlaceId) -> bool {
        self.reachable.contains(&place)
    }

    /// Puts a player in each place of the game `world` that may be a trap, and adds the traps to
    /// `dangers`, with the places where the game stops. The smallest pits come first (BOT-12.8). Says
    /// whether each such place has been checked.
    pub(super) fn find_traps(
        &mut self,
        setup: &Setup<'_>,
        world: &World,
        dangers: &mut Dangers,
    ) -> Result<Coverage, PlayError> {
        let middles: BTreeMap<PlaceId, Vec3> = self.map.areas.middles().collect();
        let mut unchecked = self.unchecked_places(dangers);
        let Some(mut pits) = self.smallest_first(setup, &unchecked) else {
            return Ok(Coverage::Part);
        };
        let without_foes = setup.without_foes(world.clone())?;
        let mut coverage = Coverage::All;
        // The traps that a player might get into, had the game not stopped on the way in.
        let mut unentered: BTreeSet<PlaceId> = BTreeSet::new();
        while let Some((size, place)) = pits.pop_first() {
            // Each place is checked once.
            if !unchecked.remove(&place) {
                continue;
            }
            if !(setup.keep_playing)(self.seconds) {
                return Ok(Coverage::Part);
            }
            let Some(&at) = middles.get(&place) else {
                continue;
            };
            let pit = self.pit_of(place);
            // A monster that stands there says nothing of the level.
            let room = [world, &without_foes].into_iter().find_map(|world| {
                let with_player = self.with_player_in(setup, world, place, at)?;
                Some((world, with_player))
            });
            let (world, escape) = match room {
                Some((world, with_player)) => (world, self.try_to_escape(setup, with_player)?),
                None => (world, Escape::Unknown),
            };
            match escape {
                Escape::GotOut(mut visited) => {
                    visited.insert(place);
                    let safe = safe_places(&self.map.areas, &self.backward, visited);
                    self.safe.extend(safe);
                    unchecked.retain(|place| !self.safe.contains(place));
                }
                Escape::Trapped => match self.entry_to(setup, world, place, &pit) {
                    Entry::Open => {
                        dangers.traps.push(at);
                        unentered.retain(|place| !pit.contains(place));
                        self.remove_trap(&mut unchecked, &pit);
                    }
                    Entry::StopsGame(at) => {
                        let message = STOPS_ON_THE_WAY.to_owned();
                        dangers.add_stop(GameStop { at, message });
                        unentered.insert(place);
                    }
                    Entry::Closed => {}
                },
                Escape::Stopped(stop) => {
                    match self.entry_to(setup, world, place, &pit) {
                        // What leads there may be a trap all the same.
                        Entry::Open | Entry::StopsGame(_) => {
                            dangers.add_stop(stop);
                            unchecked.retain(|place| !pit.contains(place));
                        }
                        Entry::Closed => {}
                    }
                }
                Escape::Unknown => {
                    coverage = Coverage::Part;
                    unchecked.retain(|place| !pit.contains(place));
                }
            }
            // What came of one part of a deadly pool does not hold for each.
            let pool = self.pool.reachable_from(BTreeSet::from([place]));
            if let Some(&other) = pool.intersection(&unchecked).next() {
                pits.insert((size, other));
            }
        }
        Ok(if unentered.is_empty() {
            coverage
        } else {
            Coverage::Part
        })
    }

    /// The places that may be traps, without those of the traps in `dangers`.
    fn unchecked_places(&self, dangers: &Dangers) -> BTreeSet<PlaceId> {
        let is_beside_way =
            |place: &PlaceId| !self.safe.contains(place) && !self.visited.contains(place);
        let reachable = self.reachable.iter().copied();
        let mut unchecked: BTreeSet<PlaceId> = reachable.filter(is_beside_way).collect();
        // A player that died in a place on the way has said nothing of the pits beside it.
        let known = dangers.traps.iter();
        let known = known.filter_map(|&at| self.map.areas.place_at(at));
        for place in known.filter(is_beside_way) {
            self.remove_trap(&mut unchecked, &self.pit_of(place));
        }
        unchecked
    }

    /// One place of each pit among `unchecked`, with how many places the pit has. `None` when the time
    /// is over.
    fn smallest_first(
        &self,
        setup: &Setup<'_>,
        unchecked: &BTreeSet<PlaceId>,
    ) -> Option<BTreeSet<(usize, PlaceId)>> {
        let mut pits = BTreeSet::new();
        let mut others = unchecked.clone();
        while let Some(place) = others.pop_first() {
            if !(setup.keep_playing)(self.seconds) {
                return None;
            }
            // The places that lead to each other have one pit. A large level has too many places to keep
            // the pit of each.
            let pit = self.pit_of(place);
            let into = self.places_into(place);
            others.retain(|other| !(pit.contains(other) && into.contains(other)));
            pits.insert((pit.len(), place));
        }
        Some(pits)
    }

    /// The places that moves lead to from `place`, with the whole of each deadly pool among them.
    fn pit_of(&self, place: PlaceId) -> BTreeSet<PlaceId> {
        let pit = self.forward.reachable_from(BTreeSet::from([place]));
        self.pool.reachable_from(pit)
    }

    /// The places whose pits `place` is in ([`Self::pit_of`]).
    fn places_into(&self, place: PlaceId) -> BTreeSet<PlaceId> {
        self.backward
            .reachable_from(self.pool.reachable_from(BTreeSet::from([place])))
    }

    /// Takes `pit`, a trap, out of `unchecked`, with what leads to it: that is the way into the same trap.
    fn remove_trap(&self, unchecked: &mut BTreeSet<PlaceId>, pit: &BTreeSet<PlaceId>) {
        let into = self.backward.reachable_from(pit.clone());
        unchecked.retain(|place| !into.contains(place));
    }

    /// Has the player of `world`, which knows nothing of the level, look for the way out from where it
    /// has been put.
    fn try_to_escape(&mut self, setup: &Setup<'_>, world: World) -> Result<Escape, PlayError> {
        let mut run = Run::new(setup, world);
        let mut escape = Escape::Unknown;
        while run.seconds() < TIME_TO_ESCAPE && (setup.keep_playing)(self.seconds + run.seconds()) {
            let result = match run.play_frame(setup) {
                Ok(result) => result,
                // The game stops there, as at a teleporter that leads nowhere: the rest goes on.
                Err(PlayError::World(why)) => {
                    escape = Escape::Stopped(run.game_stop(setup, &why));
                    break;
                }
                Err(why @ (PlayError::Bot(_) | PlayError::Edit(_) | PlayError::Full)) => {
                    return Err(why);
                }
            };
            let is_out = run.visited.iter().any(|place| self.safe.contains(place));
            if result == FrameResult::Left || (is_out && result != FrameResult::Died) {
                escape = Escape::GotOut(std::mem::take(&mut run.visited));
                break;
            }
            let is_trapped = match result {
                FrameResult::Died | FrameResult::Restart => true,
                FrameResult::InLevel | FrameResult::Left => run.mind.is_stuck(),
            };
            if is_trapped {
                escape = Escape::Trapped;
                break;
            }
        }
        self.seconds += run.seconds();
        Ok(escape)
    }

    /// A copy of `world` with the player at `at`, the middle of `place`, or at another point of it
    /// when something stands there. `None` when there is no room at any.
    fn with_player_in(
        &self,
        setup: &Setup<'_>,
        world: &World,
        place: PlaceId,
        at: Vec3,
    ) -> Option<World> {
        let me = setup.player(world)?;
        // Hexen II has a player's origin at its feet (NAV-3.1).
        let raised = standing(&me).z() - me.origin.z();
        let others = self.map.areas.points_over(place, APART);
        let mut points = core::iter::once(at).chain(others);
        points.find_map(|point| {
            let origin = point.with_z(point.z() - raised);
            let mut copy = world.clone();
            let put = copy.place_player(setup.progs, origin, AHEAD).ok()?;
            ((put - origin).length() < STEP_HEIGHT).then_some(copy)
        })
    }

    /// Whether a player in `world` can get into `place`, or what that leads on to, by a move from
    /// outside its `pit`.
    fn entry_to(
        &self,
        setup: &Setup<'_>,
        world: &World,
        place: PlaceId,
        pit: &BTreeSet<PlaceId>,
    ) -> Entry {
        let inside = self.forward.reachable_from(BTreeSet::from([place]));
        let entities = MovingEntities::default();
        let scene = Scene {
            areas: &self.map.areas,
            entities: &entities,
            world,
            progs: setup.progs,
            id: setup.id,
        };
        let leads_in = |mv: &&Reachability| {
            self.is_reachable(mv.from)
                && self.map.areas.harm(mv.from) != Harm::Kills
                && !pit.contains(&mv.from)
                && inside.contains(&mv.to)
        };
        let mut entry = Entry::Closed;
        for mv in self.moves.iter().filter(leads_in) {
            match mv.predict(&scene, setup.id) {
                PredictionResult::Reached(_) => return Entry::Open,
                PredictionResult::GameError => entry = Entry::StopsGame(mv.start),
                PredictionResult::EndedAt(_)
                | PredictionResult::LevelEnd
                | PredictionResult::NotPlaced => {}
            }
        }
        entry
    }
}

/// The places that a player gets to one of `visited` from, by the links `backward`, with those. No player
/// is safe in lava: that one swam on through it does not say that another would live.
fn safe_places(
    areas: &Areas,
    backward: &Links,
    mut visited: BTreeSet<PlaceId>,
) -> BTreeSet<PlaceId> {
    visited.retain(|&place| areas.harm(place) != Harm::Kills);
    backward.reachable_from(visited)
}
