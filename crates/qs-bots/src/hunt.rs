// SPDX-License-Identifier: GPL-3.0-or-later

//! Going back for foes. A way on may open only once some monsters are dead. So a bot that is to leave a
//! level remembers each foe that it met and left alive. When it knows no way on, or nothing new is left
//! there, it goes back and kills them, the nearest first.
//!
//! Implements BOT-4.30, BOT-4.32 and BOT-4.33.

use std::collections::BTreeMap;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::aim::angle_between;
use crate::view::{View, alive, has_flag, standing};

/// How long, in seconds, a bot goes back for foes and kills none before it gives up on all of them.
const MOST_IN_VAIN: f64 = 300.0;
/// How far, in degrees, a bot turns to see all round it: it sees half of the circle at once
/// ([`SIGHT_CONE`](crate::view::SIGHT_CONE)).
const ALL_ROUND: f32 = 180.0;
/// `FL_ONGROUND` (`WinQuake/server.h`).
const FL_ONGROUND: u32 = 512;

/// What the bot knows of a foe that it met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    /// It was alive when the bot last saw it.
    Alive,
    /// The bot went back for it and could not get it.
    GivenUp,
    /// The bot went back for it and did not find it.
    Lost,
    Dead,
}

/// Where a bot goes to get at a foe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Approach {
    /// To the foe.
    ToFoe,
    /// To where the bot saw the foe from, as it knows no route to the foe.
    ToSighting,
}

/// Where a foe and the bot were when the bot saw it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sighting {
    foe: Vec3,
    /// `None` when the bot was in the air, where it could not stand to fight.
    bot: Option<Vec3>,
}

/// A foe that a bot has met.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Foe {
    status: Status,
    last: Sighting,
    /// Where the foe was at first, as it stands there again when the level begins again. The bot's
    /// place is the first from which it saw the foe with its feet on the ground.
    first: Sighting,
    approach: Approach,
}

/// A foe to go back for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LivingFoe {
    pub(crate) edict: EdictNumber,
    /// Where the bot last saw it.
    pub(crate) at: Vec3,
    /// Where the bot saw it from, `None` when it was in the air each time.
    pub(crate) seen_from: Option<Vec3>,
}

/// How far a bot has turned round on the spot to look for a foe that it came back for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    edict: EdictNumber,
    /// How far it has turned, in degrees.
    turned: f32,
    /// Which way it looked a frame ago, in degrees.
    yaw: f32,
}

/// The foes that a bot has met, and how it gets on with going back for them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hunt {
    foes: BTreeMap<EdictNumber, Foe>,
    /// How long it has gone back for foes since it last killed one, in seconds.
    in_vain: f64,
    /// `None` when it is not turning round.
    turn: Option<Turn>,
    /// Whether it has killed one and not looked yet for what that opened.
    has_killed: bool,
}

impl Hunt {
    /// Notes where the foes in `view` are and which have died. Says whether one died.
    pub(crate) fn note_foes(&mut self, view: &View<'_>) -> bool {
        let mut has_one_died = false;
        for (n, foe) in &mut self.foes {
            if foe.status != Status::Dead && !view.body(n.index()).is_some_and(alive) {
                foe.status = Status::Dead;
                has_one_died = true;
            }
        }
        let is_in_the_air = !has_flag(view.me, FL_ONGROUND) && view.me.waterlevel <= 0.0;
        let bot = (!is_in_the_air).then(|| standing(view.me));
        for body in view.seen.iter().filter_map(|&n| view.body(n)) {
            let sighting = Sighting {
                foe: standing(body),
                bot,
            };
            let edict = EdictNumber::new(body.number);
            // The bot has found this one, and would turn all round again if it lost it.
            self.turn = self.turn.filter(|turn| turn.edict != edict);
            let foe = self.foes.entry(edict).or_insert(Foe {
                status: Status::Alive,
                last: sighting,
                first: sighting,
                approach: Approach::ToFoe,
            });
            match foe.status {
                Status::Alive | Status::GivenUp => {}
                Status::Lost => foe.status = Status::Alive,
                // The game has given a dead one's edict to another.
                Status::Dead => {
                    foe.status = Status::Alive;
                    foe.last = sighting;
                }
            }
            foe.last.foe = sighting.foe;
            foe.last.bot = bot.or(foe.last.bot);
            foe.first.bot = foe.first.bot.or(bot);
        }
        has_one_died
    }

    /// The bot has been going back for a foe for `seconds` more.
    pub(crate) fn add_time(&mut self, seconds: f64) {
        self.in_vain += seconds;
    }

    /// A foe died while the bot was going back for one.
    pub(crate) const fn note_kill(&mut self) {
        self.in_vain = 0.0;
        self.has_killed = true;
    }

    /// Whether the bot has killed one since this was last asked.
    pub(crate) fn take_kill(&mut self) -> bool {
        std::mem::take(&mut self.has_killed)
    }

    /// The foes that the bot could go back for: none once it has given up on all of them.
    pub(crate) fn living_foes(&self) -> Vec<LivingFoe> {
        if self.has_given_up() {
            return Vec::new();
        }
        let foes = self.foes.iter();
        foes.filter(|(_, foe)| foe.status == Status::Alive)
            .map(|(&edict, foe)| LivingFoe {
                edict,
                at: foe.last.foe,
                seen_from: foe.last.bot,
            })
            .collect()
    }

    /// Picks the foe that the bot comes to soonest, with the length of the route. Each of `foes` has the
    /// length of the route to it, and of the one to where the bot saw it from, which counts only when
    /// there is none to the foe itself.
    pub(crate) fn pick_nearest(
        &mut self,
        foes: impl Iterator<Item = (LivingFoe, Option<f32>, Option<f32>)>,
    ) -> Option<(EdictNumber, f32)> {
        let (edict, approach, length) = foes
            .filter_map(|(foe, to_foe, to_sighting)| {
                let to_foe = to_foe.map(|length| (foe.edict, Approach::ToFoe, length));
                to_foe.or_else(|| Some((foe.edict, Approach::ToSighting, to_sighting?)))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))?;
        self.foes.get_mut(&edict)?.approach = approach;
        Some((edict, length))
    }

    /// Where the bot goes to get at the foe `edict`, `None` for one that it does not go back for.
    pub(crate) fn destination(&self, edict: EdictNumber) -> Option<Vec3> {
        let foe = self.foes.get(&edict)?;
        if self.has_given_up() || foe.status != Status::Alive {
            return None;
        }
        match foe.approach {
            Approach::ToFoe => Some(foe.last.foe),
            Approach::ToSighting => foe.last.bot,
        }
    }

    /// Whether the bot, which came back for the foe `edict` and now looks along `yaw`, has to turn
    /// further to have looked all round for it.
    pub(crate) fn keep_turning(&mut self, edict: EdictNumber, yaw: f32) -> bool {
        let new = Turn {
            edict,
            turned: 0.0,
            yaw,
        };
        let turn = self.turn.filter(|turn| turn.edict == edict);
        let mut turn = turn.unwrap_or(new);
        // What the bot asked for is not what it turned: the game cuts a view to steps (PHYS-9.6).
        turn.turned += angle_between(turn.yaw, yaw).abs();
        turn.yaw = yaw;
        self.turn = Some(turn);
        turn.turned < ALL_ROUND
    }

    /// The bot walks on, and would have to turn all round again where it comes to.
    pub(crate) const fn stop_turning(&mut self) {
        self.turn = None;
    }

    /// The bot came to where it last saw the foe `edict`, and does not see it. It goes back for it only
    /// once it has seen it again.
    pub(crate) fn lose(&mut self, edict: EdictNumber) {
        if let Some(foe) = self.foes.get_mut(&edict) {
            foe.status = Status::Lost;
        }
    }

    /// The bot could not get the foe `edict`, and does not go back for it. A lost foe stays lost, so the
    /// bot does go back for that one if it sees it again.
    pub(crate) fn give_up(&mut self, edict: EdictNumber) {
        let foe = self.foes.get_mut(&edict);
        if let Some(foe) = foe.filter(|foe| foe.status == Status::Alive) {
            foe.status = Status::GivenUp;
        }
    }

    /// The game has begun the level again, and put each foe back where it was.
    pub(crate) fn restart_level(&mut self) {
        self.in_vain = 0.0;
        self.turn = None;
        for foe in self.foes.values_mut() {
            foe.status = Status::Alive;
            foe.last = foe.first;
        }
    }

    /// Whether the bot has gone back for foes too long and killed none.
    fn has_given_up(&self) -> bool {
        self.in_vain > MOST_IN_VAIN
    }
}

#[cfg(test)]
mod tests;
