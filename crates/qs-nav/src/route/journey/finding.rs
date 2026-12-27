// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding out where a move leads that sends the player elsewhere, as a teleporter does: a trial of
//! it ends in the place (NAV-4.5, NAV-6.7, NAV-6.10).
//!
//! Implements NAV-4.5.

use crate::areas::PlaceId;
use crate::areas::water::Harm;
use crate::motion::attempt::Attempt;
use crate::motion::level::Level;
use crate::motion::trial::{Outcome, Trial};
use crate::moves::{Lands, Move};
use crate::route::journey::{Journey, LevelEnd};
use crate::route::known_moves::MoveId;
use crate::route::planner::{Position, Risk};

/// A move that a trial has found to lead to another place than it was to.
#[derive(Clone, Copy, Debug)]
pub(super) struct Found {
    way: MoveId,
    mv: Move,
    finding: Finding,
}

/// What a player found out of where a move leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Finding {
    /// To another place, or to none that it knows, as in the midst of a pool.
    Way,
    Nothing,
    /// To where the player knew it to lead.
    Known,
    /// To a place that it wants to go to, and knew no way to.
    Wanted,
    /// Out of the level, and the player means to leave it.
    LevelEnd,
}

impl Journey {
    /// Begins to try `made`, a move from the player's place that leads no one knows where, to find
    /// out (NAV-4.5).
    pub(crate) fn begin_to_find_out(&mut self, level: &Level<'_>, mv: Move) {
        let way = self.planner.moves.add(mv);
        let attempt = Attempt::from_floor(mv);
        let scene = level.scene(&self.things);
        self.trial = Trial::new(attempt, &scene, level.world.copy_to_try(), level.id)
            .map(|trial| (Some(way), Box::new(trial)));
    }

    /// Does not make the move that it has tried last.
    pub(crate) fn drop_trial(&mut self) {
        self.trial = None;
    }

    /// The move under way, when it leads where something sends the player.
    pub(crate) fn is_sent_by(&self) -> Option<&Move> {
        let mv = self.planner.moves.get(self.current.as_ref()?.way?)?;
        (mv.lands == Lands::Elsewhere).then_some(mv)
    }

    /// Goes where `entered` was found to lead, by the move that the player learnt then (NAV-6.7);
    /// false when it has not found that out from there.
    pub(crate) fn try_known_way_in(&mut self, level: &Level<'_>, entered: &Move) -> bool {
        let mut ways = self.planner.moves.from(entered.from);
        let known = ways.find_map(|way| {
            let mv = *self.planner.moves.get(way)?;
            let is_it = mv.lands == Lands::Elsewhere && mv.to != mv.from;
            (is_it && mv.end == entered.end).then_some((way, mv))
        });
        let scene = level.scene(&self.things);
        self.trial = known.and_then(|(way, mv)| {
            Trial::new(
                Attempt::from_floor(mv),
                &scene,
                level.world.copy_to_try(),
                level.id,
            )
            .map(|trial| (Some(way), Box::new(trial)))
        });
        self.trial.is_some()
    }

    /// Goes on finding out where that move leads: `None` until it is over, and then whether it
    /// leads to another place. The player goes in at once where it leads to one that `is_wanted`.
    pub(crate) fn find_out(
        &mut self,
        level: &Level<'_>,
        is_wanted: impl Fn(PlaceId) -> bool,
    ) -> Option<Finding> {
        self.go_on_trying(level);
        if self
            .trial
            .as_ref()
            .is_some_and(|(_, trial)| trial.outcome.is_none())
        {
            return None;
        }
        let scene = level.scene(&self.things);
        let kills = |place| scene.harm(place) == Harm::Kills;
        let found = self.trial.as_ref().and_then(|(_, trial)| {
            let mv = trial.attempt.planned();
            match trial.outcome? {
                Outcome::LevelEnd if self.level_end == LevelEnd::Taken => Some(Finding::LevelEnd),
                Outcome::Made(_) if mv.to != mv.from && !kills(mv.to) => Some(Finding::Known),
                Outcome::LevelEnd
                | Outcome::Made(_)
                | Outcome::Missed(_)
                | Outcome::Stopped
                | Outcome::Untried => None,
            }
        });
        // The trial stays, for the player to set out by.
        if found.is_some() {
            return found;
        }
        // What it has seen on the way is no way that this leads.
        let Some((Some(way), mut trial)) = self.trial.take() else {
            return Some(Finding::Nothing);
        };
        let Some(found) = self.note_where_it_led(level, way, &trial, is_wanted) else {
            return Some(if trial.is_sent {
                Finding::Way
            } else {
                Finding::Nothing
            });
        };
        if found.finding == Finding::Wanted {
            trial.leads_by(found.mv);
            self.trial = Some((Some(found.way), trial));
        }
        Some(found.finding)
    }

    /// Learns where the move `way` leads when its trial ended in another place than it was to: up
    /// on a lift that the player did not know, or past a teleporter (NAV-4.5). Gives the move
    /// there.
    pub(super) fn note_where_it_led(
        &mut self,
        level: &Level<'_>,
        way: MoveId,
        trial: &Trial,
        is_wanted: impl Fn(PlaceId) -> bool,
    ) -> Option<Found> {
        let (&mv, ended) = self.planner.moves.get(way).zip(trial.ended())?;
        let after = Level {
            world: trial.world(),
            ..*level
        };
        while self.note_news_of_things(&after, &ended.motion) {}
        let to = after.scene(&self.things).place_at(ended.at)?;
        if to == mv.from {
            return None;
        }
        let known = self.planner.moves.from(mv.from).find(|&way| {
            let known = self.planner.moves.get(way);
            known.is_some_and(|known| known.to == to && known.lands == Lands::Elsewhere)
        });
        let mv = Move {
            to,
            lands: Lands::Elsewhere,
            ..mv
        };
        if let Some(way) = known {
            let finding = Finding::Way;
            return Some(Found { way, mv, finding });
        }
        let here = Position {
            place: mv.from,
            at: mv.start,
        };
        let scene = level.scene(&self.things);
        let kills = scene.harm(to) == Harm::Kills;
        let has_way = || {
            self.planner
                .lengths(&scene, here, Risk::Trap, |_| true)
                .contains_key(&to)
        };
        let finding = if is_wanted(to) && !kills && !has_way() {
            Finding::Wanted
        } else {
            Finding::Way
        };
        Some(Found {
            way: self.planner.moves.add(mv),
            mv,
            finding,
        })
    }
}
