// SPDX-License-Identifier: GPL-3.0-or-later

//! The computer players (L-87, ENG-18, ADR-0031), as `docs/spec/bots.md` describes them.
//!
//! A bot is a player's slot on the server with no one connected to it. Before each server frame,
//! [`Bots::drive`] gives every bot's [`Mind`] a [`View`] of what a player in its place could see, and
//! hands the server the move that the mind answers with. The mod's own QuakeC does the rest, as it does
//! for any player. So bots work with any mod, and the server stays id-exact.
//!
//! [`Playthrough`] uses one such bot to find out whether a level can be finished.
//!
//! The README says where everything is, and follows one frame of a bot from start to end.

mod aim;
mod fight;
mod hunt;
mod menu;
mod mind;
mod need;
mod playthrough;
mod rng;
#[cfg(test)]
mod tests;
mod view;
mod weapons;

use std::collections::BTreeMap;

use qc_progs::Progs;
use qs_bsp::Bsp;
use qs_nav::{Areas, Level, LevelMap, NavError};
use qs_sim::scenario::Driver;
use qs_sim::{Body, BotChange, ClientId, Skill, SlotKind, UserCmd, World, WorldError};

pub use aim::Aim;
pub use mind::{Mind, Purpose};
#[cfg(test)]
pub(crate) use need::follow_need;
pub use need::{choose, weigh};
pub use playthrough::{Coverage, Ending, GameStop, PlayError, Playthrough};
pub use qs_nav::WeaponRange;
pub use rng::BotRng;
pub use view::{Mode, View, standing};
pub use weapons::{Ammo, Pickup, Water, Weapon, Weapons};

/// The seed a host gives its bots when it has none of its own (BOT-8.1).
pub(crate) const DEFAULT_SEED: u64 = 1996;

/// Why bots have no way about a map.
#[derive(Debug)]
pub enum BotError {
    /// The BSP did not read.
    Bsp(String),
    /// Its areas were not found.
    Areas(NavError),
}

impl core::fmt::Display for BotError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Bsp(why) => write!(f, "the map did not read: {why}"),
            Self::Areas(why) => why.fmt(f),
        }
    }
}

impl core::error::Error for BotError {}

/// All the bots of a game.
#[derive(Debug)]
pub struct Bots {
    minds: BTreeMap<ClientId, Mind>,
    /// The level that they are in, `None` in none.
    map: Option<LevelMap>,
    /// The weapons that they know, best first.
    weapons: Weapons,
    /// What their random numbers start from.
    seed: u64,
}

/// The bots' minds as an agent's checkpoint keeps them (AGPLAY-3.5).
#[derive(Clone, Debug)]
pub struct BotMinds(BTreeMap<ClientId, Mind>);

impl Default for Bots {
    /// Bots in no level, who stand where they are (BOT-7.2), with id's weapons and `DEFAULT_SEED`.
    fn default() -> Self {
        Self {
            minds: BTreeMap::new(),
            map: None,
            weapons: Weapons::id(),
            seed: DEFAULT_SEED,
        }
    }
}

impl Bots {
    /// The bots with a mod's weapon table (BOT-6.1).
    #[must_use]
    pub fn with_weapons(mut self, weapons: Weapons) -> Self {
        self.weapons = weapons;
        self
    }

    /// The weapon table they hold their weapons by (BOT-6.1).
    #[must_use]
    pub const fn weapons(&self) -> &Weapons {
        &self.weapons
    }

    /// The bots with the host's seed (BOT-8.1).
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// The bots are in the level of the compiled map `bsp` from now on, of which they know nothing
    /// yet (BOT-9.7).
    ///
    /// # Errors
    ///
    /// [`BotError::Areas`] for a map that they cannot go about in: they stand where they are
    /// (BOT-7.2).
    pub fn enter_level(&mut self, bsp: &Bsp<'_>) -> Result<(), BotError> {
        self.leave_level();
        self.map = Some(LevelMap::of(bsp).map_err(BotError::Areas)?);
        Ok(())
    }

    /// The bots are in no level: they know nothing of the one that they were in, and stand where
    /// they are.
    pub fn leave_level(&mut self) {
        for mind in self.minds.values_mut() {
            mind.forget_level();
        }
        self.map = None;
    }

    /// The areas of the level that they are in, `None` in none.
    #[must_use]
    pub const fn areas(&self) -> Option<&Areas> {
        match &self.map {
            Some(map) => Some(&map.areas),
            None => None,
        }
    }

    /// The map of the level that they are in, by which a player finds its way, `None` in none.
    #[must_use]
    pub const fn map(&self) -> Option<&LevelMap> {
        self.map.as_ref()
    }

    /// The skill of the bot in slot `id`, `None` for a slot with no mind.
    #[must_use]
    pub fn skill(&self, id: ClientId) -> Option<Skill> {
        self.minds.get(&id).map(Mind::skill)
    }

    /// A copy of their minds (AGPLAY-3.5).
    #[must_use]
    pub fn minds(&self) -> BotMinds {
        BotMinds(self.minds.clone())
    }

    /// Their minds put back from a copy (AGPLAY-3.6): each bot thinks on from where it was.
    pub fn set_minds(&mut self, minds: BotMinds) {
        self.minds = minds.0;
    }

    /// How many bots have a mind.
    #[must_use]
    pub fn len(&self) -> usize {
        self.minds.len()
    }

    /// Whether no bot has a mind.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.minds.is_empty()
    }

    /// A mind for each bot the server brought in since the last call, none for each it dropped
    /// or whose slot is no longer a bot's (BOT-9.1).
    pub fn take_changes(&mut self, world: &mut World) {
        for change in world.take_bot_changes() {
            match change {
                BotChange::Joined { id, skill } => {
                    self.minds.insert(id, Mind::new(id, skill, self.seed));
                }
                BotChange::Left(id) => {
                    self.minds.remove(&id);
                }
            }
        }
        // A bot dropped another way, as `kick` drops one, has no mind either.
        self.minds
            .retain(|&id, _| world.slot_kind(id) == Some(SlotKind::HostBot));
    }

    /// Before a server frame of `frametime` seconds (BOT-9.1): a mind for each bot the server
    /// brought in, none for each it dropped or whose slot is no longer a bot's, and each bot's
    /// move from its mind.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a line of sight stops the engine.
    pub fn drive(
        &mut self,
        world: &mut World,
        progs: &Progs<'_>,
        frametime: f64,
    ) -> Result<(), WorldError> {
        self.take_changes(world);
        if self.minds.is_empty() {
            return Ok(());
        }
        let frame = Frame {
            map: self.map.as_ref(),
            weapons: &self.weapons,
            bodies: world.bodies(progs),
            mode: Mode::of(world),
            frametime,
        };
        for (id, mind) in &mut self.minds {
            if let Some(cmd) = frame.command(mind, world, progs)? {
                world.set_command(*id, cmd);
            }
        }
        Ok(())
    }

    /// The move of `mind`, which plays the client in its slot in the level that the bots are in,
    /// for a server frame of `frametime` seconds; `None` for a slot with no player in `world`.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a line of sight stops the engine.
    pub fn command(
        &self,
        mind: &mut Mind,
        world: &mut World,
        progs: &Progs<'_>,
        frametime: f64,
    ) -> Result<Option<UserCmd>, WorldError> {
        let frame = Frame {
            map: self.map.as_ref(),
            weapons: &self.weapons,
            bodies: world.bodies(progs),
            mode: Mode::of(world),
            frametime,
        };
        frame.command(mind, world, progs)
    }
}

/// What is the same for every bot in a server frame.
struct Frame<'a> {
    map: Option<&'a LevelMap>,
    weapons: &'a Weapons,
    bodies: Vec<Body>,
    mode: Mode,
    frametime: f64,
}

impl Frame<'_> {
    /// The move of `mind` in this frame, `None` for a slot with no player.
    fn command(
        &self,
        mind: &mut Mind,
        world: &mut World,
        progs: &Progs<'_>,
    ) -> Result<Option<UserCmd>, WorldError> {
        let id = mind.id();
        let Some(me) = self.bodies.iter().find(|b| b.number == id.edict()) else {
            return Ok(None);
        };
        let seen = self.mode.foes_seen(world, progs, me, &self.bodies)?;
        if let Some(text) = world.take_centre_print(id) {
            mind.read_centerprint(&text);
        }
        let view = View {
            me,
            bodies: &self.bodies,
            collision: world.collision(),
            seen: &seen,
            mode: self.mode,
            time: world.time(),
            frametime: self.frametime,
        };
        let level = self.map.map(|map| Level {
            map,
            world,
            progs,
            id,
        });
        Ok(Some(mind.decide(&view, self.weapons, level)))
    }
}

impl Driver for Bots {
    fn before_frame(
        &mut self,
        world: &mut World,
        progs: &Progs<'_>,
        frametime: f64,
    ) -> Result<(), WorldError> {
        self.drive(world, progs, frametime)
    }
}
