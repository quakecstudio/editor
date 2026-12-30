// SPDX-License-Identifier: GPL-3.0-or-later

//! `project.entities`: the entity classes the open project's server QuakeC defines, read from
//! its spawn functions (`qc_entities::entities`, P5-03), and written as an FGD file for other map
//! editors when asked.

use std::collections::BTreeMap;
use std::path::PathBuf;

use qc_entities::{EntityClass, Fgd, FileUse, Found, Key, KeyType, ModuleCode, Shape};
use qc_progs::Game;
use qc_project::ModuleKind;
use qs_commands::{Command, Outcome, Precondition, RegisterError, Registry};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{HasWorkbench, Workbench, WorkbenchError};
use qs_map_edit::solid::PlayerBox;
use qs_map_edit::{ClassInfo, FlagInfo, GameFileKind, KeyChoice, KeyInfo, Placement};
use qs_sim::spawn::{
    EDICT_SPAWNFLAG_NOT_DEATHMATCH, EDICT_SPAWNFLAG_NOT_EASY, EDICT_SPAWNFLAG_NOT_HARD,
    EDICT_SPAWNFLAG_NOT_MEDIUM, H2_SPAWNFLAG_NOT_CLERIC, H2_SPAWNFLAG_NOT_COOP,
    H2_SPAWNFLAG_NOT_DEATHMATCH, H2_SPAWNFLAG_NOT_EASY, H2_SPAWNFLAG_NOT_HARD,
    H2_SPAWNFLAG_NOT_MEDIUM, H2_SPAWNFLAG_NOT_NECROMANCER, H2_SPAWNFLAG_NOT_PALADIN,
    H2_SPAWNFLAG_NOT_SINGLE, H2_SPAWNFLAG_NOT_THEIF,
};
use qs_units::{Bounds, Vec3};

/// The id of `project.entities`.
pub const PROJECT_ENTITIES: &str = "project.entities";

/// The parameters of `project.entities`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntitiesParams {
    /// Write the classes to this FGD file too; no file is written when absent.
    #[serde(default)]
    pub fgd: Option<PathBuf>,
}

/// What `project.entities` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EntitiesFound {
    /// Every class, by classname.
    pub classes: Vec<ClassInfo>,
    /// The FGD file written, when one was asked for.
    pub fgd: Option<PathBuf>,
    /// The keys the code fires entities by, sorted (MAP-8.8).
    pub targeting: Vec<String>,
}

/// The box of `game`'s player (START-1.3, START-1.4).
pub(crate) const fn player_box(game: Game) -> PlayerBox {
    match game {
        Game::Quake | Game::QuakeWorld => PlayerBox::Quake,
        Game::Hexen2 => PlayerBox::Hexen2,
    }
}

/// The class of the place a teleporter puts a player at, in Quake and in Hexen II (START-4.5).
const TELEPORT_DESTINATION: &str = "info_teleport_destination";

/// What of `class`'s entity is in the world, as the map editor reads it (START-4.4, START-4.5), in a
/// game whose player's box is `player`.
pub(crate) fn placement_of(class: &EntityClass, player: PlayerBox) -> Placement {
    if class.name == TELEPORT_DESTINATION {
        return Placement::Arrival(player);
    }
    match class.placement {
        qc_entities::Placement::Live => Placement::Live,
        qc_entities::Placement::Static => Placement::Static,
        qc_entities::Placement::Point => Placement::Point,
    }
}

/// `class` as the map editor and `project.entities` give it, `files` the kind of file each key
/// that names one names (MAP-8.11), in `game`.
pub(crate) fn class_info(
    class: &EntityClass,
    files: &BTreeMap<String, GameFileKind>,
    game: Game,
) -> ClassInfo {
    ClassInfo {
        name: class.name.clone(),
        found: match class.found {
            Found::Documented => "documented",
            Found::Unreferenced => "unreferenced",
        }
        .to_owned(),
        shape: match class.shape {
            Shape::Point => "point",
            Shape::Brush => "brush",
        }
        .to_owned(),
        color: class.color,
        size: class
            .size
            .map(|[min, max]| Bounds::new(Vec3::from(min), Vec3::from(max))),
        model: class.model.clone(),
        shift: class.shift.map(Vec3::from),
        placement: placement_of(class, player_box(game)),
        doc: class.doc.clone(),
        keys: class
            .keys
            .iter()
            .map(|key| KeyInfo {
                name: key.name.clone(),
                ty: match key.ty {
                    KeyType::Float => "float",
                    KeyType::Vector => "vector",
                    KeyType::String => "string",
                    KeyType::Entity => "entity",
                    KeyType::Function => "function",
                    KeyType::Other => "other",
                }
                .to_owned(),
                default: key.default.clone(),
                comment: key.comment.clone(),
                choices: key
                    .choices
                    .iter()
                    .map(|choice| KeyChoice {
                        value: choice.value.clone(),
                        name: choice.name.clone(),
                    })
                    .collect(),
                file: files.get(&key.name).copied(),
            })
            .collect(),
        spawnflags: spawnflags(class, game),
    }
}

/// The flags Quake's engine itself tests on every entity (EDICT-8.4), each named as the modder
/// reads it: freed on a skill, or in deathmatch. `SPAWNFLAG_NOT_HARD` frees it on skill "2 or
/// more", so on nightmare too.
const ENGINE_FLAGS: &[(i32, &str)] = &[
    (EDICT_SPAWNFLAG_NOT_EASY, "Not in easy"),
    (EDICT_SPAWNFLAG_NOT_MEDIUM, "Not in normal"),
    (EDICT_SPAWNFLAG_NOT_HARD, "Not in hard or nightmare"),
    (EDICT_SPAWNFLAG_NOT_DEATHMATCH, "Not in deathmatch"),
];

/// Hexen II's (H2-13.8): in single player it frees an entity for a class too, each named as the
/// game's menu names it.
const HEXEN2_ENGINE_FLAGS: &[(i32, &str)] = &[
    (H2_SPAWNFLAG_NOT_PALADIN, "Not for the Paladin"),
    (H2_SPAWNFLAG_NOT_CLERIC, "Not for the Crusader"),
    (
        H2_SPAWNFLAG_NOT_NECROMANCER,
        "Not for the Necromancer or the Demoness",
    ),
    (H2_SPAWNFLAG_NOT_THEIF, "Not for the Assassin"),
    (H2_SPAWNFLAG_NOT_EASY, "Not in easy"),
    (H2_SPAWNFLAG_NOT_MEDIUM, "Not in medium"),
    (H2_SPAWNFLAG_NOT_HARD, "Not in hard or nightmare"),
    (H2_SPAWNFLAG_NOT_DEATHMATCH, "Not in deathmatch"),
    (H2_SPAWNFLAG_NOT_COOP, "Not in coop"),
    (H2_SPAWNFLAG_NOT_SINGLE, "Not in single player"),
];

/// The world's class, which is the level itself: no skill or game mode leaves it out.
const WORLDSPAWN: &str = "worldspawn";

/// `class`'s spawnflags by value, then those of `game`'s engine (EDICT-8.4, H2-13.8) where the class uses none of
/// their bits, so a monster is kept off a skill by a tick rather than a number typed; the
/// world's class has its own alone.
fn spawnflags(class: &EntityClass, game: Game) -> Vec<FlagInfo> {
    let mut flags: Vec<FlagInfo> = class
        .spawnflags
        .iter()
        .map(|flag| FlagInfo {
            value: flag.value,
            name: flag.name.clone(),
        })
        .collect();
    if class.name == WORLDSPAWN {
        return flags;
    }
    let engine_flags = match game {
        Game::Quake | Game::QuakeWorld => ENGINE_FLAGS,
        Game::Hexen2 => HEXEN2_ENGINE_FLAGS,
    };
    for &(value, name) in engine_flags {
        let value = value.unsigned_abs();
        if !flags.iter().any(|flag| flag.value == value) {
            flags.push(FlagInfo {
                value,
                name: Some(name.to_owned()),
            });
        }
    }
    flags
}

/// What the project's server QuakeC defines for a map's entities.
pub(crate) struct ServerEntities {
    /// The entity classes, by classname; the first module's class of a name when two define
    /// it.
    pub(crate) classes: Vec<EntityClass>,
    /// The keys whose value names a file, with the kind of file each names (MAP-8.11): the
    /// first module's where two differ.
    pub(crate) files: BTreeMap<String, GameFileKind>,
    /// The keys the code fires entities by, sorted (MAP-8.8).
    pub(crate) targeting: Vec<String>,
}

impl<L: crate::Loader> Workbench<L> {
    /// The entity classes of the project's server modules, by classname; the first module's
    /// class of a name when two define it.
    pub fn entity_classes(&mut self) -> Result<Vec<EntityClass>, WorkbenchError> {
        Ok(self.server_entities()?.classes)
    }

    /// What the project's server modules define for a map's entities, each module resolved
    /// and lowered once for all of it.
    pub(crate) fn server_entities(&mut self) -> Result<ServerEntities, WorkbenchError> {
        if self.root().is_none() {
            return Err(WorkbenchError::NoProject);
        }
        let mut classes: Vec<EntityClass> = Vec::new();
        let mut files = BTreeMap::new();
        let mut targeting = std::collections::BTreeSet::new();
        for module in self.host.project_modules() {
            if module.kind != ModuleKind::Ssqc {
                continue;
            }
            let code = ModuleCode::of(module.db, module.input);
            for class in EntityClass::of_module(&code) {
                if !classes.iter().any(|known| known.name == class.name) {
                    classes.push(class);
                }
            }
            for (key, used) in Key::files(&code) {
                let kind = match used {
                    FileUse::Changelevel => GameFileKind::Level,
                    FileUse::PrecacheModel => GameFileKind::Model,
                    FileUse::PrecacheSound => GameFileKind::Sound,
                };
                files.entry(key).or_insert(kind);
            }
            targeting.extend(Key::targeting(&code));
        }
        classes.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(ServerEntities {
            classes,
            files,
            targeting: targeting.into_iter().collect(),
        })
    }

    /// The keys the project's server QuakeC fires entities by, sorted (MAP-8.8).
    pub fn targeting_keys(&mut self) -> Vec<String> {
        let mut keys = std::collections::BTreeSet::new();
        for module in self.host.project_modules() {
            if module.kind == ModuleKind::Ssqc {
                keys.extend(Key::targeting(&ModuleCode::of(module.db, module.input)));
            }
        }
        keys.into_iter().collect()
    }
}

/// `project.entities`.
struct ProjectEntities;

impl<C: HasWorkbench + 'static> Command<C> for ProjectEntities {
    const ID: &'static str = PROJECT_ENTITIES;
    const SUMMARY: &'static str = "Lists the entity classes the open project's server QuakeC \
        defines, read from its spawn functions: each class's keys, defaults, spawnflags, \
        comment, model and size; with fgd, also writes them as an FGD file for other map \
        editors.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = EntitiesParams;
    type Output = EntitiesFound;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: EntitiesParams,
    ) -> Result<Outcome<EntitiesFound, C>, WorkbenchError> {
        let game = context.workbench().project_game();
        let ServerEntities {
            classes,
            files,
            targeting,
        } = context.workbench().server_entities()?;
        if let Some(path) = &params.fgd {
            std::fs::write(path, Fgd(&classes).to_string()).map_err(|error| {
                WorkbenchError::Save {
                    path: path.clone(),
                    error,
                }
            })?;
        }
        Ok(Outcome::outside_history(EntitiesFound {
            classes: classes
                .iter()
                .map(|class| class_info(class, &files, game))
                .collect(),
            fgd: params.fgd,
            targeting,
        }))
    }
}

/// Registers `project.entities`.
pub(crate) fn register_entities<C: HasWorkbench + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(ProjectEntities)
}

#[cfg(test)]
mod tests;
