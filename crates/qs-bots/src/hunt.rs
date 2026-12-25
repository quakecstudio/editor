// SPDX-License-Identifier: GPL-3.0-or-later

//! The foes that a bot has met, and how it goes back to those that it left alive when it knows no
//! way on (BOT-4.30).

use std::collections::BTreeMap;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::mind::{View, standing};

/// How long, in seconds, a bot goes back to one foe after the other and kills none, before it goes
/// to none any more.
const MOST_IN_VAIN: f64 = 300.0;

/// How it is with a foe that a bot has met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Alive,
    /// The bot went back to it and did not get it.
    InVain,
    Dead,
}

/// Where a bot goes to get at a foe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Approach {
    /// To the foe.
    There,
    /// To where it saw the foe from, as it knows no way to the foe.
    InSight,
}

/// A foe that a bot has met.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Foe {
    state: State,
    /// Where it stood when the bot last saw it, and where the bot stood then.
    at: Vec3,
    seen_from: Vec3,
    approach: Approach,
}

/// A foe to go back to, and the points to go to for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Quarry {
    pub(crate) edict: EdictNumber,
    pub(crate) at: Vec3,
    pub(crate) seen_from: Vec3,
}

/// The foes that a bot has met, by their edicts, and how going back to them goes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hunt {
    foes: BTreeMap<EdictNumber, Foe>,
    /// How long it has gone back to foes since it last killed one so.
    in_vain: f64,
    /// Whether it has killed one and not looked since for what that opened.
    has_slain: bool,
}

impl Hunt {
    /// Notes where the foes in `view` are and which are dead or alive again, and says whether one
    /// died.
    pub(crate) fn look(&mut self, view: &View<'_>) -> bool {
        let find = |n: usize| view.bodies.iter().find(|body| body.number == n);
        let is_foe = |n: usize| find(n).is_some_and(|body| view.mode.is_foe(view.me, body));
        let mut has_died = false;
        for (n, foe) in &mut self.foes {
            match (foe.state, is_foe(n.index())) {
                (State::Alive | State::InVain, false) => {
                    foe.state = State::Dead;
                    has_died = true;
                }
                // The level has begun again.
                (State::Dead, true) => foe.state = State::Alive,
                (State::Alive | State::InVain, true) | (State::Dead, false) => {}
            }
        }
        let seen_from = standing(view.me);
        for body in view.seen.iter().filter_map(|&n| find(n)) {
            let at = standing(body);
            let foe = self.foes.entry(EdictNumber::new(body.number));
            let foe = foe.or_insert(Foe {
                state: State::Alive,
                at,
                seen_from,
                approach: Approach::There,
            });
            foe.at = at;
            foe.seen_from = seen_from;
        }
        has_died
    }

    /// The bot has gone back to a foe for `seconds` more.
    pub(crate) fn goes_on(&mut self, seconds: f64) {
        self.in_vain += seconds;
    }

    /// A foe died as the bot went back to one.
    pub(crate) const fn slays(&mut self) {
        self.in_vain = 0.0;
        self.has_slain = true;
    }

    /// Whether the bot has killed one since this was last asked.
    pub(crate) fn has_slain(&mut self) -> bool {
        std::mem::take(&mut self.has_slain)
    }

    /// Where the bot goes for the foe `edict`, `None` for one that it does not go back to.
    pub(crate) fn way_to(&self, edict: EdictNumber) -> Option<Vec3> {
        let foe = self.foes.get(&edict).filter(|_| !self.is_over())?;
        (foe.state == State::Alive).then_some(match foe.approach {
            Approach::There => foe.at,
            Approach::InSight => foe.seen_from,
        })
    }

    /// The foes that the bot could go back to.
    pub(crate) fn quarries(&self) -> Vec<Quarry> {
        let foes = self.foes.iter().filter(|_| !self.is_over());
        foes.filter(|(_, foe)| foe.state == State::Alive)
            .map(|(&edict, foe)| Quarry {
                edict,
                at: foe.at,
                seen_from: foe.seen_from,
            })
            .collect()
    }

    /// Of `quarries`, each with the lengths of the ways to it and to where the bot saw it from, the
    /// one that is the soonest come to, with that length: to the foe itself where there is a way.
    pub(crate) fn goes_back(
        &mut self,
        quarries: impl Iterator<Item = (Quarry, Option<f32>, Option<f32>)>,
    ) -> Option<(EdictNumber, f32)> {
        let (edict, approach, length) = quarries
            .filter_map(|(quarry, there, in_sight)| {
                let there = there.map(|length| (quarry.edict, Approach::There, length));
                there.or_else(|| Some((quarry.edict, Approach::InSight, in_sight?)))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))?;
        self.foes.get_mut(&edict)?.approach = approach;
        Some((edict, length))
    }

    /// The bot came to where it last saw the foe `edict`, and does not see it.
    pub(crate) fn loses(&mut self, edict: EdictNumber) {
        self.foes.remove(&edict);
    }

    /// The bot could not get the foe `edict`, and does not go back to it.
    pub(crate) fn gives_up(&mut self, edict: EdictNumber) {
        if let Some(foe) = self.foes.get_mut(&edict) {
            foe.state = State::InVain;
        }
    }

    /// The bot begins again, and may go back to each foe that is alive.
    pub(crate) fn begins_anew(&mut self) {
        self.in_vain = 0.0;
        for foe in self.foes.values_mut() {
            if foe.state == State::InVain {
                foe.state = State::Alive;
            }
        }
    }

    /// Whether it has gone back to foes too long and killed none.
    fn is_over(&self) -> bool {
        self.in_vain > MOST_IN_VAIN
    }
}

#[cfg(test)]
mod tests;
