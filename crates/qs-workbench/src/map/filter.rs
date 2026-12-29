// SPDX-License-Identifier: GPL-3.0-or-later

//! `map.entities_removed_by_skill` (P5-13, MAP-27): the entities a skill and a game mode remove,
//! found by spawning the open map in `qs-sim` against the project's server program, compiled in
//! memory, so the answer is the game's, the spawnflags test (EDICT-8.4) and the entities the QuakeC
//! removes itself included (BRIDGE-4.13). A map read from a BSP spawns its entity lump in that BSP;
//! a `.map` spawns the entity lump qbsp would write for it (MAP-2.6, MAP-6.2) in the map compiled
//! in memory as id's qbsp compiles it, so each brush entity has the model its `model` key names;
//! when the map does not compile, in the BSP beside it when there is one, else in an empty world.

use std::collections::BTreeSet;

use qs_commands::{Command, Outcome, Precondition};
use qs_map_edit::EntityIndex;
use qs_sim::{MapPlace, Skill};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{GameMode, HasWorkbench, Workbench, WorkbenchError};

/// The id of `map.entities_removed_by_skill`.
pub const MAP_FILTER: &str = "map.entities_removed_by_skill";

/// The parameters of `map.entities_removed_by_skill`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilterParams {
    /// The skill.
    #[serde(default)]
    pub skill: Skill,
    /// The kind of game.
    #[serde(default)]
    pub mode: GameMode,
}

/// What `map.entities_removed_by_skill` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MapFiltered {
    /// The entities the game does not keep at that skill and in that kind of game, the world
    /// never among them.
    pub removed: Vec<EntityIndex>,
}

impl<L: crate::Loader> Workbench<L> {
    /// The entities of the open map the game removes at `skill` in a game of `mode`: the
    /// project built, and the map's entities spawned in `qs-sim` with those settings.
    fn map_removed(
        &mut self,
        skill: Skill,
        mode: GameMode,
    ) -> Result<Vec<EntityIndex>, WorkbenchError> {
        let spawn = self.map_spawn()?;
        let kept: BTreeSet<usize> = spawn.world(skill, mode, |_, world| {
            Ok(spawn
                .places()
                .iter()
                .enumerate()
                .skip(1)
                // A spawn function may rename its entity, as id's `func_door` names itself
                // `door`; it is still kept (BRIDGE-4.18).
                .filter(|&(place, _)| world.map_edict(MapPlace::new(place)).is_some())
                .map(|(_, &entity)| entity)
                .collect())
        })?;
        let count = self
            .map()
            .map_or(0, |document| document.file().entities.len());
        Ok((1..count)
            .filter(|entity| !kept.contains(entity))
            .map(EntityIndex::new)
            .collect())
    }
}

/// `map.entities_removed_by_skill`.
pub(crate) struct MapFilter;

impl<C: HasWorkbench + 'static> Command<C> for MapFilter {
    const ID: &'static str = MAP_FILTER;
    const SUMMARY: &'static str = "The entities of the open map the game removes at a skill and in \
        a kind of game (single, coop or deathmatch). They are found by spawning the map with the \
        project's program. They are those the spawnflags rule out and those the QuakeC removes.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project, Precondition::Map];
    type Params = FilterParams;
    type Output = MapFiltered;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: FilterParams,
    ) -> Result<Outcome<MapFiltered, C>, WorkbenchError> {
        let removed = context.workbench().map_removed(params.skill, params.mode)?;
        Ok(Outcome::outside_history(MapFiltered { removed }))
    }
}

#[cfg(test)]
mod tests;
