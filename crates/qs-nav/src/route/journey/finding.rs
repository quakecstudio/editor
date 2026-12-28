// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding out where a move leads that sends the player elsewhere, as a teleporter does: a
//! prediction of it ends in the place (NAV-4.5, NAV-6.7, NAV-6.10).
//!
//! Implements NAV-4.5.

use crate::areas::water::Harm;
use crate::areas::{Location, PlaceId};
use crate::motion::level::Level;
use crate::motion::prediction::{MovePrediction, PredictionResult};
use crate::motion::travel::TravelState;
use crate::reachability::{Landing, Reachability};
use crate::route::journey::{ExitPolicy, Journey, NextTravel};
use crate::route::known_reachabilities::ReachabilityId;

/// A move that a prediction has found to lead to another place than it was to.
#[derive(Clone, Copy, Debug)]
pub(super) struct FoundReachability {
    id: ReachabilityId,
    reachability: Reachability,
    destination: Destination,
}

/// What a player found out of where a move leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    /// To another place, or to none that it knows, as in the midst of a pool.
    OtherPlace,
    Nowhere,
    /// To where the player knew it to lead.
    KnownPlace,
    /// To a place that it wants to go to, and knew no way to.
    WantedPlace,
    /// Out of the level, and the player means to leave it.
    Exit,
}

impl Journey {
    /// Begins to try `made`, a move from the player's place that leads no one knows where, to find
    /// out (NAV-4.5).
    pub(crate) fn begin_probe(&mut self, level: &Level<'_>, reach: Reachability) {
        let id = self.planner.reachabilities.add(reach);
        let attempt = TravelState::from_floor(reach);
        self.begin_prediction(level, Some(id), attempt);
    }

    /// Does not make the move that it has tried last.
    pub(crate) fn drop_prediction(&mut self) {
        self.next = None;
    }

    /// The move under way, when it leads where something sends the player.
    pub(crate) fn teleporting_reachability(&self) -> Option<&Reachability> {
        let reach = self
            .planner
            .reachabilities
            .get(self.current.as_ref()?.id?)?;
        (reach.landing == Landing::Elsewhere).then_some(reach)
    }

    /// Goes where `entered` was found to lead, by the move that the player learnt then (NAV-6.7);
    /// false when it has not found that out from there.
    pub(crate) fn use_known_destination(
        &mut self,
        level: &Level<'_>,
        entered: &Reachability,
    ) -> bool {
        let known = self
            .planner
            .reachabilities
            .from(entered.from)
            .find_map(|id| {
                let reach = *self.planner.reachabilities.get(id)?;
                let is_it = reach.landing == Landing::Elsewhere && reach.to != reach.from;
                (is_it && reach.end == entered.end).then_some((id, reach))
            });
        self.next = None;
        if let Some((id, reach)) = known {
            self.begin_prediction(level, Some(id), TravelState::from_floor(reach));
        }
        self.next.is_some()
    }

    /// Goes on finding out where that move leads: `None` until it is over, and then whether it
    /// leads to another place. The player goes in at once where it leads to one that `is_wanted`.
    pub(crate) fn continue_probe(
        &mut self,
        level: &Level<'_>,
        is_wanted: impl Fn(PlaceId) -> bool,
    ) -> Option<Destination> {
        self.continue_prediction(level);
        if self
            .next
            .as_ref()
            .is_some_and(|next| next.prediction.result.is_none())
        {
            return None;
        }
        let scene = level.scene(&self.entities);
        let kills = |place| scene.harm(place) == Harm::Kills;
        let found = self.next.as_ref().and_then(|next| {
            let reach = next.prediction.travel.planned();
            match next.prediction.result? {
                PredictionResult::LevelEnd if self.exit_policy == ExitPolicy::Allowed => {
                    Some(Destination::Exit)
                }
                PredictionResult::Reached(_) if reach.to != reach.from && !kills(reach.to) => {
                    Some(Destination::KnownPlace)
                }
                PredictionResult::LevelEnd
                | PredictionResult::Reached(_)
                | PredictionResult::EndedAt(_)
                | PredictionResult::GameError
                | PredictionResult::NotPlaced => None,
            }
        });
        // The prediction stays, for the player to set out by.
        if found.is_some() {
            return found;
        }
        // What it has seen on the way is no way that this leads.
        let Some(NextTravel {
            id: Some(id),
            mut prediction,
        }) = self.next.take()
        else {
            return Some(Destination::Nowhere);
        };
        let Some(found) = self.note_destination(level, id, &prediction, is_wanted) else {
            return Some(if prediction.is_teleported {
                Destination::OtherPlace
            } else {
                Destination::Nowhere
            });
        };
        if found.destination == Destination::WantedPlace {
            prediction.set_found(found.reachability);
            self.next = Some(NextTravel {
                id: Some(found.id),
                prediction,
            });
        }
        Some(found.destination)
    }

    /// Learns where the move `id` leads when its prediction ended in another place than it was to:
    /// up on a lift that the player did not know, or past a teleporter (NAV-4.5). Gives the move
    /// there.
    pub(super) fn note_destination(
        &mut self,
        level: &Level<'_>,
        id: ReachabilityId,
        prediction: &MovePrediction,
        is_wanted: impl Fn(PlaceId) -> bool,
    ) -> Option<FoundReachability> {
        let (&reach, ended) = self
            .planner
            .reachabilities
            .get(id)
            .zip(prediction.ended())?;
        let after = Level {
            world: prediction.world(),
            ..*level
        };
        while self.note_new_rests(&after, &ended.motion) {}
        let to = after.scene(&self.entities).place_at(ended.position)?;
        if to == reach.from {
            return None;
        }
        let known = self.planner.reachabilities.from(reach.from).find(|&id| {
            let known = self.planner.reachabilities.get(id);
            known.is_some_and(|known| known.to == to && known.landing == Landing::Elsewhere)
        });
        let reach = Reachability {
            to,
            landing: Landing::Elsewhere,
            ..reach
        };
        if let Some(id) = known {
            let finding = Destination::OtherPlace;
            return Some(FoundReachability {
                id,
                reachability: reach,
                destination: finding,
            });
        }
        let here = Location {
            place: reach.from,
            point: reach.start,
        };
        let scene = level.scene(&self.entities);
        let kills = scene.harm(to) == Harm::Kills;
        let has_way = || {
            self.planner
                .lengths(&scene, here, |_| true)
                .contains_key(&to)
        };
        let finding = if is_wanted(to) && !kills && !has_way() {
            Destination::WantedPlace
        } else {
            Destination::OtherPlace
        };
        Some(FoundReachability {
            id: self.planner.reachabilities.add(reach),
            reachability: reach,
            destination: finding,
        })
    }
}
