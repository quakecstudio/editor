// SPDX-License-Identifier: GPL-3.0-or-later

//! The places beside a player's way that it may come to and not get out of (BOT-12.8). The moves of
//! the level say which may be such; the game says which are.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use qs_nav::{Areas, Links, Move, MovingThings, Outcome, PlaceId, Scene};
use qs_sim::{Motion, World};
use qs_units::Vec3;

use super::{Frame, Play, PlayError, Run, Seen};

/// How long, in seconds, a player looks for the way out of a place that may be a trap.
const LOOKS_FOR: f64 = 60.0;

/// The angles that a player looks at when it is put in a place: straight along the x axis.
const AHEAD: [f32; 3] = [0.0; 3];

/// What became of a player put in a place that may be a trap.
enum Tried {
    /// It came to these places, and from the last of them to the way or out of the level.
    GotOut(BTreeSet<PlaceId>),
    Trapped,
    /// It was still looking when its time was over.
    OutOfTime,
}

/// The places that moves lead to from a player's way through a level, with those that lead back.
pub(super) struct Pits<'a> {
    pub(super) areas: &'a Areas,
    moves: Arc<[Move]>,
    on: Links,
    back: Links,
    /// The places that moves lead to from the way.
    reached: BTreeSet<PlaceId>,
    /// The places that moves lead from to the way.
    safe: BTreeSet<PlaceId>,
}

impl<'a> Pits<'a> {
    /// Those beside `way`, for a player that the level moves by `motion`.
    pub(super) fn beside(way: &BTreeSet<PlaceId>, areas: &'a Areas, motion: &Motion) -> Self {
        let moves = areas.moves_for(motion);
        let (mut on, mut back) = (Links::default(), Links::default());
        for mv in moves.iter() {
            on.add(mv.from, mv.to);
            back.add(mv.to, mv.from);
        }
        Self {
            areas,
            reached: on.all_along(way.clone()),
            safe: back.all_along(way.clone()),
            moves,
            on,
            back,
        }
    }

    /// Whether moves lead to `place` from the way.
    pub(super) fn is_reached(&self, place: PlaceId) -> bool {
        self.reached.contains(&place)
    }

    /// The traps in the game of `run`, a point of each, and whether each place that may be one has
    /// been settled. A player is put in each such place, those that lead to the fewest others first.
    /// The place is a trap when the player finds no way out, and a move made from outside it leads in.
    pub(super) fn traps(
        mut self,
        play: &Play<'_>,
        run: &Run,
    ) -> Result<(Vec<Vec3>, Seen), PlayError> {
        let middles: BTreeMap<PlaceId, Vec3> = self.areas.middles().collect();
        let mut left: BTreeSet<PlaceId> = self.reached.difference(&self.safe).copied().collect();
        let (mut traps, mut seen) = (Vec::new(), Seen::All);
        loop {
            let within = |&place: &PlaceId| (place, self.on.all_along(BTreeSet::from([place])));
            let fewest = left.iter().map(within).min_by_key(|(_, pit)| pit.len());
            let Some((place, pit)) = fewest else {
                break;
            };
            left.remove(&place);
            if !(play.goes_on)(run.seconds()) {
                return Ok((traps, Seen::Part));
            }
            let Some(&at) = middles.get(&place) else {
                continue;
            };
            match self.tries(play, &run.world, at)? {
                Tried::GotOut(been) => {
                    self.safe.extend(self.back.all_along(been));
                    left.retain(|place| !self.safe.contains(place));
                }
                Tried::Trapped if self.lead_in(play, &run.world, &pit) => {
                    traps.push(at);
                    // What leads to it only is the way into the same trap.
                    let into = self.back.all_along(pit);
                    left.retain(|place| !into.contains(place));
                }
                Tried::Trapped => {}
                Tried::OutOfTime => seen = Seen::Part,
            }
        }
        Ok((traps, seen))
    }

    /// Puts a player that knows nothing of the level at `at` in a copy of `world`.
    fn tries(&self, play: &Play<'_>, world: &World, at: Vec3) -> Result<Tried, PlayError> {
        let mut world = world.clone();
        if world.move_player(play.progs, at, AHEAD).is_err() {
            return Ok(Tried::OutOfTime);
        }
        let mut run = Run::from(play, world);
        while run.seconds() < LOOKS_FOR {
            let frame = run.frame(play)?;
            if frame == Frame::Left || run.way.iter().any(|place| self.safe.contains(place)) {
                return Ok(Tried::GotOut(run.way));
            }
            if run.mind.has_no_way_on() {
                return Ok(Tried::Trapped);
            }
        }
        Ok(Tried::OutOfTime)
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
