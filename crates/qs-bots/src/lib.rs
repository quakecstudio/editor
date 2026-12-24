// SPDX-License-Identifier: GPL-3.0-or-later

//! Bots for the preview host (L-87, ENG-18, ADR-0031), as `docs/spec/bots.md` describes them.
//!
//! A bot is a client slot with no connection whose moves come from here: each server frame,
//! [`Bots::drive`] gives each bot the server brought in (`addbot`, BOT-1) a [`Mind`], reads what
//! a client in its place could see, and sets its move. The mod's own player QuakeC plays the
//! bot, so bots work with any mod and the server stays id-exact. A mind routes along the map's
//! [`Graph`] (BOT-2), the playability check's moves of `qs-map-gen`, toward the goal it needs
//! most (BOT-4); fights the nearest foe it sees with an aim its skill sets (BOT-3, BOT-5);
//! holds the best weapon of a table a mod may replace (BOT-6); and presses fire to respawn
//! (BOT-3.3). Each bot draws its own random numbers (BOT-8).

mod aim;
mod fight;
mod goals;
mod menu;
mod mind;
mod openings;
mod rng;
#[cfg(test)]
mod tests;
mod walk;
mod weapons;

use std::collections::BTreeMap;

use qc_progs::Progs;
use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_map_gen::playable::{Ground, Moves, PlayError};
use qs_nav::{Areas, NavError};
use qs_sim::scenario::Driver;
use qs_sim::spawn::Inhibit;
use qs_sim::{
    Body, BotChange, BotSkill, ClientId, Motion, QcValue, SlotKind, UserCmd, World, WorldError,
};
use qs_units::{Bounds, Vec3};

pub use aim::Aim;
#[cfg(test)]
pub(crate) use goals::follow_need;
pub use goals::{choose, weigh};
pub use mind::{Level, Mind, Mode, Purpose, View, away, movers_away, route_start, standing};
pub use openings::measured as measured_openings;
pub use qs_map_gen::playable::{
    Avoid, Doorway, Graph, LiftTravel, LiftTrigger, Mover, Opening, Place, Route, Touch, Touched,
    Wading,
};
pub use rng::BotRng;
pub use walk::{Leap, Progress, Stride, Swim, Walk};
pub use weapons::{Ammo, Pickup, Reach, Water, Weapon, Weapons};

/// The seed a host gives its bots when it has none of its own (BOT-8.1).
pub(crate) const DEFAULT_SEED: u64 = 1996;

/// What a running game tells of its level that the compiled map does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InPlay {
    /// Where a player has stood that the spawns do not lead to (AGPLAY-4.22).
    pub stood: Vec<Vec3>,
    /// Where the mod's QuakeC moves each lift, and from where it sends it up (BOT-2.11, BOT-2.13).
    pub lifts: Vec<LiftTravel>,
    /// The numbers the level moves a player by (BOT-4.16).
    pub motion: Motion,
    /// What touching each button and trigger moves, from the level's QuakeC (BOT-11.1).
    pub openings: Vec<Opening>,
    /// Each brush model's entity in the game and its `origin`, by which the graph takes the doors
    /// the game has opened for good as open (BOT-2.26).
    pub origins: Vec<(usize, Vec3)>,
}

impl InPlay {
    /// `world`'s level, where a player has stood at `stood`.
    #[must_use]
    pub fn of(world: &World, progs: &Progs<'_>, stood: Vec<Vec3>) -> Self {
        let mut triggers = BTreeMap::new();
        for body in world.bodies(progs) {
            if body.solid.to_bits() == goals::SOLID_TRIGGER.to_bits()
                && let Some(QcValue::Entity(plat)) = world.edict_field(progs, body.number, "enemy")
                && plat != 0
            {
                let bounds = Bounds::new(body.abs.mins(), body.abs.maxs());
                triggers.insert(plat, LiftTrigger { bounds });
            }
        }
        let mut lifts = Vec::new();
        let mut origins = Vec::new();
        for n in 0..world.num_edicts() {
            let field = |name| world.edict_field(progs, n, name);
            let Some(QcValue::String(classname)) = field("classname") else {
                continue;
            };
            let Some(QcValue::String(model)) = field("model") else {
                continue;
            };
            let model = core::str::from_utf8(&model)
                .ok()
                .and_then(|model| model.strip_prefix('*')?.parse().ok());
            if let (Some(model), Some(QcValue::Vector(origin))) = (model, field("origin")) {
                origins.push((model, Vec3::from_array(origin)));
            }
            if let ("func_plat", Some(model)) = (&*String::from_utf8_lossy(&classname), model)
                && let Some(QcValue::Vector([_, _, up])) = field("pos1")
                && let Some(QcValue::Vector([_, _, down])) = field("pos2")
                && up > down
            {
                let trigger = triggers.get(&n).copied();
                lifts.push(LiftTravel {
                    model,
                    up,
                    down,
                    trigger,
                });
            }
        }
        Self {
            stood,
            lifts,
            motion: world.motion(),
            openings: Vec::new(),
            origins,
        }
    }
}

/// Why bots have no way about a map.
#[derive(Debug)]
pub enum BotError {
    /// The BSP did not read.
    Bsp(String),
    /// The ground did not read from it.
    Ground(PlayError),
    /// A search passed the most places it visits.
    TooLarge,
    /// Its areas were not found.
    Areas(NavError),
}

impl core::fmt::Display for BotError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Bsp(why) => write!(f, "the map did not read: {why}"),
            Self::Ground(why) => write!(f, "the map's ground did not read: {why}"),
            Self::TooLarge => f.write_str("the map has too many places for the bots' graph"),
            Self::Areas(why) => why.fmt(f),
        }
    }
}

impl core::error::Error for BotError {}

/// The bots of a game: a mind for each, the level they go about in, the weapon table and the seed.
#[derive(Debug)]
pub struct Bots {
    minds: BTreeMap<ClientId, Mind>,
    areas: Option<Areas>,
    graph: Option<Graph>,
    weapons: Weapons,
    seed: u64,
}

/// The bots' minds as an agent's checkpoint keeps them (AGPLAY-3.5), without the map's graph,
/// which is the level's.
#[derive(Clone, Debug)]
pub struct BotMinds(BTreeMap<ClientId, Mind>);

impl Default for Bots {
    /// Bots in no level, who stand where they are (BOT-7.2), with id's weapons and `DEFAULT_SEED`.
    fn default() -> Self {
        Self {
            minds: BTreeMap::new(),
            areas: None,
            graph: None,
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

    /// The bots are in the level of the compiled map `bsp` from now on, of which they know nothing yet
    /// (BOT-9.7).
    ///
    /// # Errors
    ///
    /// [`BotError::Areas`] for a map that they cannot go about in: they stand where they are (BOT-7.2).
    pub fn enter_level(&mut self, bsp: &Bsp<'_>) -> Result<(), BotError> {
        for mind in self.minds.values_mut() {
            mind.enters_level();
        }
        self.areas = None;
        self.areas = Some(Areas::of(bsp).map_err(BotError::Areas)?);
        Ok(())
    }

    /// The areas of the level that they are in, `None` in none.
    #[must_use]
    pub const fn areas(&self) -> Option<&Areas> {
        self.areas.as_ref()
    }

    /// The graph the bots route along from now on (BOT-2).
    pub fn set_graph(&mut self, graph: Graph) {
        self.graph = Some(graph);
    }

    /// The bots have no graph from now on, their map giving none: they stand where they are
    /// (BOT-7.2), rather than route along the last map's.
    pub fn drop_graph(&mut self) {
        self.graph = None;
    }

    /// The graph they route along, `None` until one is set (BOT-2).
    #[must_use]
    pub const fn graph(&self) -> Option<&Graph> {
        self.graph.as_ref()
    }

    /// The graph of the compiled map `bsp` of `format` (BOT-2.4, BOT-10.6), with the entities a
    /// game that frees those `inhibit` names keeps, from its spawns, with a player's moves.
    ///
    /// # Errors
    ///
    /// [`BotError`] when the map does not read or is too large.
    pub fn graph_of(bsp: &[u8], format: BspFormat, inhibit: Inhibit) -> Result<Graph, BotError> {
        Self::graph_from(bsp, format, inhibit, &InPlay::default())
    }

    /// [`Bots::graph_of`] with what the running game tells of the level, `in_play`.
    ///
    /// # Errors
    ///
    /// [`BotError`] when the map does not read or is too large.
    pub fn graph_from(
        bsp: &[u8],
        format: BspFormat,
        inhibit: Inhibit,
        in_play: &InPlay,
    ) -> Result<Graph, BotError> {
        let bsp = Bsp::read_format(bsp, BspLoader::default(), format, &[])
            .map_err(|e| BotError::Bsp(e.to_string()))?;
        let mut ground = Ground::in_game(&bsp, Moves::Player, inhibit).map_err(BotError::Ground)?;
        ground.fire_unjudged();
        ground.lifts_travel(&in_play.lifts);
        ground.moves_by(&in_play.motion);
        ground.opened_in_play(&in_play.openings);
        ground.opened_now(&in_play.origins);
        let mut starts = ground.spawns().to_vec();
        starts.extend_from_slice(&in_play.stood);
        ground.graph(&starts).ok_or(BotError::TooLarge)
    }

    /// The skill of the bot in slot `id`, `None` for a slot with no mind.
    #[must_use]
    pub fn skill(&self, id: ClientId) -> Option<BotSkill> {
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
            areas: self.areas.as_ref(),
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

    /// The move of `mind`, which plays the client in its slot in the level that the bots are in, for a
    /// server frame of `frametime` seconds; `None` for a slot with no player in `world`.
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
            areas: self.areas.as_ref(),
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
    areas: Option<&'a Areas>,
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
        let level = self.areas.map(|areas| (areas, &*world, progs));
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
