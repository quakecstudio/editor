// SPDX-License-Identifier: GPL-3.0-or-later

//! What a `func_door`'s keys mean in each game, and what opens only to a player that has a key or a
//! puzzle piece (BOT-2.17).

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::spawn::Inhibit;
use qs_units::Vec3;

use super::{Held, Read, Volume, movedir};

/// What opens to a player once it has all it needs.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lock {
    /// The bits it needs.
    pub(super) needs: Held,
    /// What it opens, through every chain.
    pub(super) opens: Held,
}

/// The game whose QuakeC moves the map's doors and reads their keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rules {
    /// id's `doors.qc`, which QuakeWorld's is too.
    Quake,
    /// Raven's `doors.hc` and `triggers.hc`.
    Hexen2,
}

/// Quake's `spawnflags` of a door that needs a key (`doors.qc`).
const DOOR_GOLD_KEY: u32 = 8;
const DOOR_SILVER_KEY: u32 = 16;
/// `DOOR_TOGGLE` in Quake and in Hexen II.
const DOOR_TOGGLE: u32 = 32;
const HEXEN2_DOOR_TOGGLE: u32 = 8;
/// `SECRET_OPEN_ONCE`: a secret door that stays open (`doors.qc`, `doors.hc`).
const SECRET_OPEN_ONCE: u32 = 1;
/// Hexen II's `REVERSE`: the door opens the other way.
const HEXEN2_REVERSE: u32 = 2;
/// Hexen II's `DOOR_NO_PP` and `SPAWNFLAG_NO_PP`: it opens to a player that does not have the pieces.
const HEXEN2_DOOR_NO_PP: u32 = 128;
const HEXEN2_TRIGGER_NO_PP: u32 = 32;
/// The keys that name the pieces a Hexen II door or trigger needs.
const PUZZLE_PIECES: [&[u8]; 4] = [
    b"puzzle_piece_1",
    b"puzzle_piece_2",
    b"puzzle_piece_3",
    b"puzzle_piece_4",
];
/// How much of a door's size it keeps in its frame when open, when it has no `lip` (`doors.qc`).
const DOOR_LIP: f32 = 8.0;

impl Rules {
    /// Those of the game that frees a map's entities as `inhibit`.
    pub(super) const fn of(inhibit: Inhibit) -> Self {
        match inhibit {
            Inhibit::Quake { .. } | Inhibit::QuakeWorld => Self::Quake,
            Inhibit::Hexen2 { .. } => Self::Hexen2,
        }
    }

    /// Whether a door of `flags` is moved back by its next firing and not by itself.
    pub(super) const fn toggles(self, flags: u32) -> bool {
        let toggle = match self {
            Self::Quake => DOOR_TOGGLE,
            Self::Hexen2 => HEXEN2_DOOR_TOGGLE,
        };
        flags & toggle != 0
    }

    /// Whether a `func_door_secret` of `flags` comes back by itself once open (`fd_secret_move3`).
    /// id's waits "`if (!(self.spawnflags & SECRET_OPEN_ONCE))`". Raven's waits "`if(!self.spawnflags
    /// & SECRET_OPEN_ONCE)`", which negates the flags before the mask, so a door with any flag
    /// stays open.
    pub(super) const fn secret_returns(self, flags: u32) -> bool {
        match self {
            Self::Quake => flags & SECRET_OPEN_ONCE == 0,
            Self::Hexen2 => flags == 0,
        }
    }

    /// The names of the keys or pieces `r`, a door or a trigger, needs, all of them. A trigger with
    /// `health` is shot, and then fires to a player that has none (`multi_killed`).
    pub(super) fn needs(self, r: &Read<'_>) -> BTreeSet<String> {
        let flags = r.number(b"spawnflags");
        let triggers = ["trigger_once", "trigger_multiple"];
        match (self, r.classname.as_str()) {
            // "`if (self.spawnflags & DOOR_GOLD_KEY) self.items = IT_KEY2;`" comes last.
            (Self::Quake, "func_door") if flags & DOOR_GOLD_KEY != 0 => {
                BTreeSet::from(["item_key2".to_owned()])
            }
            (Self::Quake, "func_door") if flags & DOOR_SILVER_KEY != 0 => {
                BTreeSet::from(["item_key1".to_owned()])
            }
            (Self::Hexen2, "func_door") if flags & HEXEN2_DOOR_NO_PP == 0 => {
                PUZZLE_PIECES.iter().filter_map(|key| r.text(key)).collect()
            }
            (Self::Hexen2, class)
                if triggers.contains(&class)
                    && flags & HEXEN2_TRIGGER_NO_PP == 0
                    && !r.set(b"health") =>
            {
                PUZZLE_PIECES.iter().filter_map(|key| r.text(key)).collect()
            }
            _ => BTreeSet::new(),
        }
    }

    /// The name of the key or piece `r` is, as [`Rules::needs`] names it.
    pub(super) fn gives(self, r: &Read<'_>) -> Option<String> {
        match (self, r.classname.as_str()) {
            (Self::Quake, "item_key1" | "item_key2") => Some(r.classname.clone()),
            (Self::Hexen2, "puzzle_piece") => r.text(b"puzzle_id"),
            _ => None,
        }
    }

    /// Whether door `r` opens only when it is shot: it has `health`, and in Hexen II no `thingtype`,
    /// with which it opens when touched as well ("`if (!self.thingtype && self.health) return;`",
    /// `LinkDoors`).
    pub(super) fn shot_open(self, r: &Read<'_>) -> bool {
        r.set(b"health") && (self == Self::Quake || !r.set(b"thingtype"))
    }

    /// How far door `r`, drawn in `volume`, moves to open: `pos2 = pos1 + movedir*(fabs(movedir*size)
    /// - lip)`, or `level` for its size in Hexen II. `None` for a Hexen II door that turns
    /// (`v_angle`), which is taken to be out of the way.
    pub(super) fn opens_by(self, r: &Read<'_>, volume: Volume) -> Option<Vec3> {
        if let Some(by) = r.movedir() {
            return Some(by);
        }
        let mut way = movedir(r.angles());
        let mut level = None;
        if self == Self::Hexen2 {
            if r.vector(b"v_angle").is_some_and(|turn| !turn.is_zero()) {
                return None;
            }
            if r.number(b"spawnflags") & HEXEN2_REVERSE != 0 {
                way = way.map(|part| -part);
            }
            level = r.float(b"level").filter(|level| *level != 0.0);
        }
        Some(r.slides(way, volume, level, DOOR_LIP))
    }

    /// Whether what has the `targetname` `name` is fired once in a game at most (BOT-2.10): the one
    /// entity of `all` that targets it fires once, or is a `trigger_relay` that is itself fired
    /// once.
    pub(super) fn fired_once(self, name: &str, all: &[Read<'_>]) -> bool {
        let mut name = name.to_owned();
        // A ring of relays comes to no other end.
        for _ in all {
            let mut firers = all
                .iter()
                .filter(|r| r.targets().any(|target| target == name));
            let (Some(firer), None) = (firers.next(), firers.next()) else {
                return false;
            };
            match firer.classname.as_str() {
                "trigger_counter" | "trigger_once" | "trigger_secret" => return true,
                "func_button" | "trigger_multiple" => return firer.waits_forever(),
                "func_door" => {
                    let toggles = self.toggles(firer.number(b"spawnflags"));
                    return firer.waits_forever() && !toggles;
                }
                "trigger_relay" => {
                    let Some(next) = firer.text(b"targetname") else {
                        return false;
                    };
                    name = next;
                }
                class => return class.starts_with("monster_"),
            }
        }
        false
    }
}

impl Held {
    /// The bits of `names` in `pieces`, `None` for no names.
    pub(super) fn all(names: &BTreeSet<String>, pieces: &BTreeMap<String, usize>) -> Option<Self> {
        names
            .iter()
            .filter_map(|name| pieces.get(name))
            .map(|&piece| Self::door(piece))
            .reduce(Self::with)
    }

    /// What it, fired for sure by a move, opens for a player that holds `held` (BOT-2.21): itself,
    /// and what each lock it is part of opens, once `held` with it has all the lock needs. So a
    /// Hexen II trigger that needs a puzzle piece opens its door for a player with the piece.
    pub(super) fn unlocking(self, held: Self, locks: &[Lock]) -> Self {
        let all = held.with(self);
        locks
            .iter()
            .filter(|lock| lock.needs.shared(self) != Self::default() && all.covers(lock.needs))
            .fold(self, |opens, lock| opens.with(lock.opens))
    }

    /// With all that `locks` open to a player that holds it.
    pub(super) fn unlocked(mut self, locks: &[Lock]) -> Self {
        loop {
            let opened = locks
                .iter()
                .filter(|lock| self.covers(lock.needs))
                .fold(self, |held, lock| held.with(lock.opens));
            if opened == self {
                return self;
            }
            self = opened;
        }
    }
}
