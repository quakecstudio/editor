// SPDX-License-Identifier: GPL-3.0-or-later

//! The places beside a player's way that it may come to and not get out of (BOT-12.8). The moves of
//! the level say which may be such; the game says which are.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use qs_nav::{Areas, Harm, Links, Move, MovingThings, Outcome, PlaceId, Scene};
use qs_sim::{STEP_HEIGHT, World};
use qs_units::Vec3;

use crate::mind::standing;

use super::{Frame, Play, PlayError, Run, Seen};

/// How long, in seconds, a player looks for the way out of a place that may be a trap.
const LOOKS_FOR: f64 = 60.0;

/// How far apart the points of a place are that a player is put at.
const APART: f32 = 32.0;
/// The angles that a player looks at when it is put in a place: straight along the x axis.
const AHEAD: [f32; 3] = [0.0; 3];

/// What became of a player put in a place that may be a trap.
enum Tried {
    /// It came to these places, and from the last of them to the way or out of the level.
    GotOut(BTreeSet<PlaceId>),
    /// It found no way out, or died.
    Trapped,
    /// It was still looking when its time was over, or there was no room for it.
    Unsettled,
}

/// The places that moves lead to from a player's way through a level, with those that lead back.
pub(super) struct Pits<'a> {
    pub(super) areas: &'a Areas,
    moves: Arc<[Move]>,
    on: Links,
    back: Links,
    /// The links between two places of one deadly pool, both ways.
    pool: Links,
    /// The places that moves lead to from the way.
    reached: BTreeSet<PlaceId>,
    /// The places that moves lead from to the way.
    safe: BTreeSet<PlaceId>,
    /// How long the level has been played, with each look round a place that may be a trap.
    pub(super) seconds: f64,
}

impl<'a> Pits<'a> {
    /// Those beside the way of `run`.
    pub(super) fn beside(run: &Run, areas: &'a Areas) -> Self {
        let moves = areas.moves_for(&run.world.motion());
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
            areas,
            reached: on.all_along(run.way.clone()),
            safe: back.all_along(run.way.clone()),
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

    /// Adds to `traps`, those known, a point of each other in the game `world`, and says whether each
    /// place that may be one has been settled. A player is put in each such place, those that lead to
    /// the fewest others first (BOT-12.8).
    pub(super) fn traps(
        &mut self,
        play: &Play<'_>,
        world: &World,
        traps: &mut Vec<Vec3>,
    ) -> Result<Seen, PlayError> {
        let middles: BTreeMap<PlaceId, Vec3> = self.areas.middles().collect();
        let mut left: BTreeSet<PlaceId> = self.reached.difference(&self.safe).copied().collect();
        for place in traps.iter().filter_map(|&at| self.areas.place_at(at)) {
            self.leaves_out(&mut left, &self.pit_of(place));
        }
        let mut seen = Seen::All;
        loop {
            let within = |&place: &PlaceId| (place, self.pit_of(place));
            let fewest = left.iter().map(within).min_by_key(|(_, pit)| pit.len());
            let Some((place, pit)) = fewest else {
                break;
            };
            left.remove(&place);
            if !(play.goes_on)(self.seconds) {
                return Ok(Seen::Part);
            }
            let Some(&at) = middles.get(&place) else {
                continue;
            };
            match self.tries(play, world, place, at)? {
                Tried::GotOut(been) => {
                    self.safe.extend(self.back.all_along(been));
                    left.retain(|place| !self.safe.contains(place));
                }
                Tried::Trapped if self.lead_in(play, world, &pit) => {
                    traps.push(at);
                    self.leaves_out(&mut left, &pit);
                }
                Tried::Trapped => {}
                Tried::Unsettled => {
                    seen = Seen::Part;
                    left.retain(|place| !pit.contains(place));
                }
            }
        }
        Ok(seen)
    }

    /// The places that moves lead to from `place`, with the whole of each deadly pool among them.
    fn pit_of(&self, place: PlaceId) -> BTreeSet<PlaceId> {
        let on = self.on.all_along(BTreeSet::from([place]));
        self.pool.all_along(on)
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
            let frame = run.frame(play)?;
            if frame == Frame::Left || run.way.iter().any(|place| self.safe.contains(place)) {
                tried = Tried::GotOut(std::mem::take(&mut run.way));
                break;
            }
            if frame == Frame::Died || run.mind.has_no_way_on() {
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
        let others = self.areas.points_over(place, APART);
        let mut points = core::iter::once(at).chain(others);
        points.find_map(|point| {
            let origin = point.with_z(point.z() - raised);
            let mut copy = world.clone();
            let put = copy.place_player(play.progs, origin, AHEAD).ok()?;
            ((put - origin).length() < STEP_HEIGHT).then_some(copy)
        })
    }

    /// Whether a player in `world` makes a move into `pit` from outside it.
    fn lead_in(&self, play: &Play<'_>, world: &World, pit: &BTreeSet<PlaceId>) -> bool {
        let things = MovingThings::default();
        let scene = Scene {
            areas: self.areas,
            things: &things,
            world,
            progs: play.progs,
        };
        let is_in = |mv: &&Move| {
            self.is_reached(mv.from) && !pit.contains(&mv.from) && pit.contains(&mv.to)
        };
        self.moves
            .iter()
            .filter(is_in)
            .any(|mv| matches!(mv.tried(&scene, play.id), Outcome::Made(_)))
    }
}
