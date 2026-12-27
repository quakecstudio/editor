// SPDX-License-Identifier: GPL-3.0-or-later

//! The foes that a bot has met, and how it goes back to those that it left alive when it knows no
//! way on (BOT-4.30).

use std::collections::BTreeMap;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::aim::angle_between;
use crate::mind::{View, alive, has_flag, standing};

/// How long, in seconds, a bot goes back to one foe after the other and kills none, before it goes
/// to none any more.
const MOST_IN_VAIN: f64 = 300.0;
/// How far, in degrees, a bot turns to see all round it: it sees half of the circle at once
/// ([`SIGHT_CONE`](crate::mind::SIGHT_CONE)).
const LOOKS_ROUND: f32 = 180.0;
/// `FL_ONGROUND` (`WinQuake/server.h`).
const FL_ONGROUND: u32 = 512;

/// How it is with a foe that a bot has met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Alive,
    /// The bot went back to it and did not get it.
    InVain,
    /// The bot went back to it and did not find it.
    Lost,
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

/// Where a foe stood when a bot saw it, and where the bot stood, unless it was in the air: it could
/// not stand there to fight.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sighting {
    at: Vec3,
    from: Option<Vec3>,
}

/// A foe that a bot has met.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Foe {
    state: State,
    /// Where the bot last saw it.
    last: Sighting,
    /// Where the bot first saw it, as it stands there again when the level begins again, and where the
    /// bot was when it first saw it from the ground.
    first: Sighting,
    approach: Approach,
    /// Whether the bot knew no way to it when it last looked for one, or has not looked yet.
    is_unreached: bool,
}

/// A foe to go back to, and the points to go to for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Quarry {
    pub(crate) edict: EdictNumber,
    pub(crate) at: Vec3,
    pub(crate) seen_from: Option<Vec3>,
}

/// How far a bot has looked round, from where it is, for a foe that it came back to.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Round {
    edict: EdictNumber,
    /// How far its view has turned, in degrees.
    turned: f32,
    /// Where its view was a frame ago, in degrees.
    yaw: f32,
}

/// The foes that a bot has met, by their edicts, and how going back to them goes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hunt {
    foes: BTreeMap<EdictNumber, Foe>,
    /// How long it has gone back to foes since it last killed one so.
    in_vain: f64,
    /// How it looks round for the foe that it came back to, `None` when it does not.
    round: Option<Round>,
    /// Whether it has killed one and not looked since for what that opened.
    has_slain: bool,
}

impl Hunt {
    /// Notes where the foes in `view` are and which are dead, and says whether one died.
    pub(crate) fn look(&mut self, view: &View<'_>) -> bool {
        let find = |n: usize| view.bodies.iter().find(|body| body.number == n);
        let mut has_died = false;
        for (n, foe) in &mut self.foes {
            if foe.state != State::Dead && !find(n.index()).is_some_and(alive) {
                foe.state = State::Dead;
                has_died = true;
            }
        }
        let is_in_the_air = !has_flag(view.me, FL_ONGROUND) && view.me.waterlevel <= 0.0;
        let from = (!is_in_the_air).then(|| standing(view.me));
        for body in view.seen.iter().filter_map(|&n| find(n)) {
            let at = standing(body);
            let met = Sighting { at, from };
            let edict = EdictNumber::new(body.number);
            // Once it has seen the foe, it looks for it from the start again.
            self.round = self.round.filter(|round| round.edict != edict);
            let foe = self.foes.entry(edict);
            let foe = foe.or_insert(Foe {
                state: State::Alive,
                last: met,
                first: met,
                approach: Approach::There,
                is_unreached: true,
            });
            match foe.state {
                State::Alive | State::InVain => {}
                State::Lost => foe.state = State::Alive,
                // The game has given a dead one's edict to another.
                State::Dead => {
                    foe.state = State::Alive;
                    foe.last = met;
                    foe.is_unreached = true;
                }
            }
            foe.last.at = at;
            foe.last.from = from.or(foe.last.from);
            foe.first.from = foe.first.from.or(from);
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
        let is_alive = foe.state == State::Alive;
        is_alive.then_some(match foe.approach {
            Approach::There => Some(foe.last.at),
            Approach::InSight => foe.last.from,
        })?
    }

    /// Whether the bot that came back to the foe `edict`, and has its view at `yaw` now, has yet to look
    /// all round for it.
    pub(crate) fn looks_round(&mut self, edict: EdictNumber, yaw: f32) -> bool {
        let begins = Round {
            edict,
            turned: 0.0,
            yaw,
        };
        let round = self.round.filter(|round| round.edict == edict);
        let mut round = round.unwrap_or(begins);
        // What it asked for is not what it turned: the game cuts a view to steps (PHYS-9.6).
        round.turned += angle_between(round.yaw, yaw).abs();
        round.yaw = yaw;
        self.round = Some(round);
        round.turned < LOOKS_ROUND
    }

    /// The bot moves on, and so looks all round from the start where it comes to.
    pub(crate) const fn moves(&mut self) {
        self.round = None;
    }

    /// The foes that the bot could go back to.
    pub(crate) fn quarries(&self) -> Vec<Quarry> {
        let foes = self.foes.iter().filter(|_| !self.is_over());
        foes.filter(|(_, foe)| foe.state == State::Alive)
            .map(|(&edict, foe)| Quarry {
                edict,
                at: foe.last.at,
                seen_from: foe.last.from,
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
            .inspect(|(quarry, there, _)| {
                if let Some(foe) = self.foes.get_mut(&quarry.edict) {
                    foe.is_unreached = there.is_none();
                }
            })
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
        if let Some(foe) = self.foes.get_mut(&edict) {
            foe.state = State::Lost;
        }
    }

    /// The bot could not get the foe `edict`, and does not go back to it. One that it lost it still
    /// goes back to once it sees it again.
    pub(crate) fn gives_up(&mut self, edict: EdictNumber) {
        let foe = self.foes.get_mut(&edict);
        if let Some(foe) = foe.filter(|foe| foe.state == State::Alive) {
            foe.state = State::InVain;
        }
    }

    /// The bot has more ways than it had: it goes back again to the foes that it knew no way to. That
    /// it hunted in vain before does not count for these.
    pub(crate) fn takes_up_unreached(&mut self) {
        for foe in self.foes.values_mut().filter(|foe| foe.is_unreached) {
            match foe.state {
                State::Alive | State::Lost | State::InVain => {
                    foe.state = State::Alive;
                    self.in_vain = 0.0;
                }
                State::Dead => {}
            }
        }
    }

    /// The game has begun the level again, and put each foe back where it was.
    pub(crate) fn level_begins_again(&mut self) {
        self.in_vain = 0.0;
        self.round = None;
        for foe in self.foes.values_mut() {
            foe.state = State::Alive;
            foe.last = foe.first;
        }
    }

    /// Whether it has gone back to foes too long and killed none.
    fn is_over(&self) -> bool {
        self.in_vain > MOST_IN_VAIN
    }
}

#[cfg(test)]
mod tests;
