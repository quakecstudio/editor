// SPDX-License-Identifier: GPL-3.0-or-later

//! The foes that a bot has met and not killed, which it goes back to when it knows no way on
//! (BOT-4.30).

use std::collections::BTreeMap;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::mind::{View, alive, standing};

/// What a bot knows of a foe that it has met.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Foe {
    /// It stood here when the bot last saw it.
    LastSeen(Vec3),
    /// The bot went for it and did not get it.
    InVain,
}

/// The foes that a bot has met and not killed, by their edicts.
#[derive(Clone, Debug, Default)]
pub(crate) struct MetFoes(BTreeMap<EdictNumber, Foe>);

impl MetFoes {
    /// Notes where the foes in `view` are, and forgets those that are dead.
    pub(crate) fn look(&mut self, view: &View<'_>) {
        let find = |n: usize| view.bodies.iter().find(|body| body.number == n);
        self.0.retain(|n, _| find(n.index()).is_some_and(alive));
        for body in view.seen.iter().filter_map(|&n| find(n)) {
            let here = Foe::LastSeen(standing(body));
            let foe = self.0.entry(EdictNumber::new(body.number)).or_insert(here);
            if *foe != Foe::InVain {
                *foe = here;
            }
        }
    }

    /// Where the bot last saw the foe `edict`, `None` for one that it knows nothing of or could not
    /// get.
    pub(crate) fn last_seen(&self, edict: EdictNumber) -> Option<Vec3> {
        match self.0.get(&edict)? {
            Foe::LastSeen(at) => Some(*at),
            Foe::InVain => None,
        }
    }

    /// The foes that the bot could go for, each with where it last saw it.
    pub(crate) fn all(&self) -> Vec<(EdictNumber, Vec3)> {
        let foes = self.0.keys();
        foes.filter_map(|&n| Some((n, self.last_seen(n)?)))
            .collect()
    }

    /// The bot came to where it last saw the foe `edict`, which is not there.
    pub(crate) fn loses(&mut self, edict: EdictNumber) {
        self.0.remove(&edict);
    }

    /// The bot could not get the foe `edict`, and does not go for it again.
    pub(crate) fn gives_up(&mut self, edict: EdictNumber) {
        if let Some(foe) = self.0.get_mut(&edict) {
            *foe = Foe::InVain;
        }
    }

    /// It is in another level.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}
