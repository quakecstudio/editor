// SPDX-License-Identifier: GPL-3.0-or-later

//! Bots for the preview host (L-87, ENG-18, ADR-0031), as `docs/spec/bots.md` describes them.
//!
//! A bot is a client slot with no connection whose moves come from here: each server frame,
//! [`Bots::drive`] gives each bot the server brought in (`addbot`, BOT-1) a [`Mind`], reads what
//! a client in its place could see, and sets its move. The mod's own player QuakeC plays the
//! bot, so bots work with any mod and the server stays id-exact. A mind goes about in
//! the level by what it has seen of it (`qs-nav`, ADR-0036), toward the goal it needs most
//! (BOT-4); fights the nearest foe it sees with an aim its skill sets (BOT-3, BOT-5);
//! holds the best weapon of a table a mod may replace (BOT-6); and presses fire to respawn
//! (BOT-3.3). Each bot draws its own random numbers (BOT-8).

mod aim;
mod fight;
mod goals;
mod hunt;
mod menu;
mod mind;
mod playthrough;
mod rng;
#[cfg(test)]
mod tests;
mod weapons;

use std::collections::BTreeMap;

use qc_progs::Progs;
use qs_bsp::Bsp;
use qs_nav::{Areas, Level, LevelMap, NavError};
use qs_sim::scenario::Driver;
use qs_sim::{Body, BotChange, ClientId, Skill, SlotKind, UserCmd, World, WorldError};

pub use aim::Aim;
#[cfg(test)]
pub(crate) use goals::follow_need;
pub use goals::{choose, weigh};
pub use mind::{Life, Mind, Mode, Purpose, View, standing};
pub use playthrough::{Ending, GameStop, PlayError, Playthrough, Seen};
pub use qs_nav::WeaponRange;
pub use rng::BotRng;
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

/// The bots of a game: a mind for each, the level they go about in, the weapon table and the seed.
#[derive(Debug)]
pub struct Bots {
    minds: BTreeMap<ClientId, Mind>,
    map: Option<LevelMap>,
    weapons: Weapons,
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
            mind.enters_level();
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

/// What the minds of a level's players share in a server frame.
struct Frame<'a> {
    map: Option<&'a LevelMap>,
    weapons: &'a Weapons,
    bodies: Vec<Body>,
    mode: Mode,
    frametime: f64,
}

impl Frame<'_> {
    /// The move that `mind` sends in it, `None` for a slot with no player.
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
            mind.read(&text);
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
