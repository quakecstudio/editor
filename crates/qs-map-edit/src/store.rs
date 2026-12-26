// SPDX-License-Identifier: GPL-3.0-or-later

//! The open map's place in a command context, and what map editing is given by the rest of
//! the IDE: the project the map belongs to and the game that may be playing it.
//!
//! Map editing knows nothing of QuakeC or of the engine. A context that has a map
//! ([`HasMap`]) hands it the three things it asks of them: the project's folder and what its
//! code says of entities ([`MapProject`]), the running game its edits are sent to
//! ([`LiveMap`]), and the folders the game's files are read from ([`GameFolders`]).

use qs_units::DVec3;
use std::path::{Path, PathBuf};

use qs_bsp::BspFormat;
use qs_map::{Entity, MapFile};
use qs_map_gen::Roster;

use crate::textures::{Game, GameTextures};
use crate::{ClassInfo, EntityIndex, LiveChange, MapDocument, MapRevision, QuickFix};

/// The map open in the map view, if one is.
#[derive(Debug, Default)]
pub struct MapStore {
    pub(crate) document: Option<MapDocument>,
    /// The last value the edits of a map now closed were given, past which the next map's begin.
    pub(crate) closed: MapRevision,
    /// The names of the textures of the game's levels, with the base directory and the map
    /// format they were read for: every level's BSP is read to list them, so they are read
    /// once for a game.
    level_names: Option<((PathBuf, BspFormat), Vec<String>)>,
}

impl MapStore {
    /// The names of the textures the levels of the game at `base` hold, its maps read in the
    /// format `maps`, read when first asked for and when the game's folder has changed.
    pub(crate) fn level_names(&mut self, base: &Path, maps: BspFormat) -> &[String] {
        let kept = self
            .level_names
            .take()
            .filter(|((read_for, format), _)| read_for == base && *format == maps);
        let (_, names) = self.level_names.insert(kept.unwrap_or_else(|| {
            let names = GameTextures::read(&Game::at(base, maps))
                .names()
                .map(str::to_owned)
                .collect();
            ((base.to_path_buf(), maps), names)
        }));
        names
    }
}

/// A context the map commands work on: one with a [`MapStore`].
pub trait HasMap {
    /// The project its maps belong to.
    type Project: MapProject;
    /// The game that may be playing the open map, which reads the game the project plays.
    type Live: LiveMap<Game = <Self::Project as MapProject>::Game>;

    /// The open map.
    fn map_store(&mut self) -> &mut MapStore;

    /// The project.
    fn map_project(&mut self) -> &mut Self::Project;

    /// The game, for a context that can run one: the map editor's edits reach it (P5-07).
    /// `None` for one that cannot, such as the command line's.
    fn live_map(&mut self) -> Option<&mut Self::Live>;

    /// Where the game's files are read from, for the game the project plays, nowhere for a
    /// context with no game; and the format and classes of that game's levels, with a game
    /// running or none, as the command line's.
    fn game_folders(&mut self) -> GameFolders {
        let game = self.map_project().played_game();
        let folders = self
            .live_map()
            .map_or_default(|live| live.game_folders(game));
        GameFolders {
            maps: game.maps(),
            roster: game.roster(),
            ..folders
        }
    }
}

/// What map editing reads of the game a project plays.
pub trait MapGame: Copy {
    /// The format of its maps: Hexen II's models have eight hulls (H2-10.1, H2-31.4).
    fn maps(self) -> BspFormat;

    /// Whose entity classes a level made for it is filled with (H2-30.6).
    fn roster(self) -> Roster;
}

/// What map editing asks of the project a map belongs to. Everything is answered as owned
/// data, so a command reads it and then takes the map.
pub trait MapProject {
    /// The game a project plays, as the project and the game that runs its maps name it.
    type Game: MapGame;

    /// The game the project plays, whose files its maps read.
    fn played_game(&self) -> Self::Game;

    /// The project's folder; `None` with no project open.
    fn project_root(&self) -> Option<PathBuf>;

    /// Every entity class the project's code defines, read from the code once; none with no
    /// project open. A command that asks of many classes reads them here, not one at a time.
    fn entity_classes(&mut self) -> Vec<ClassInfo>;

    /// The entity class of the name `classname` that the project's code defines; `None` when
    /// it defines none, or with no project open.
    fn entity_class(&mut self, classname: &str) -> Option<ClassInfo> {
        self.entity_classes()
            .into_iter()
            .find(|class| class.name == classname)
    }

    /// The keys by which the project's code fires other entities, beside `target` and
    /// `killtarget`.
    fn targeting_keys(&mut self) -> Vec<String>;

    /// A check of a map against the project's code (MAP-8) and what `map.playability` found of
    /// it (L-77), which needs no project; `None` when there is nothing to check it against.
    fn entity_check(&mut self) -> Option<EntityCheck>;
}

/// A check of a map's entities against a project's code: the problems of a map.
pub type EntityCheck = Box<dyn Fn(&MapFile) -> Vec<EntityProblem>>;

/// What is wrong with an entity of a map, by the project's code.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityProblem {
    /// The entity, when the problem is about one.
    pub entity: Option<EntityIndex>,
    /// The 1-based line it is on.
    pub line: u32,
    /// What is wrong.
    pub message: String,
    /// The edit that puts it right, when there is one.
    pub fix: Option<QuickFix>,
    /// The point it is at, when it is about a place rather than an entity.
    pub point: Option<DVec3>,
}

/// What map editing asks of a game that may be playing the open map.
pub trait LiveMap {
    /// The game a project plays ([`MapProject::Game`]).
    type Game;

    /// Whether the game runs on the map at `map` and holds its entities as the editor does.
    fn plays_in_step(&self, map: &Path) -> bool;

    /// Sends `changes`, made to the entities `before`, to the game playing `map` (MAP-12).
    fn send_changes(&mut self, map: &Path, before: &[Entity], changes: &[LiveChange]);

    /// Tells the game playing `map` that the editor read the map again from disk, so its
    /// edits wait for the next compile (P5-17).
    fn read_again(&mut self, map: &Path);

    /// Where the game's files are read from for a project that plays `game`.
    fn game_folders(&self, game: Self::Game) -> GameFolders;
}

/// The folders a game's files are read from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameFolders {
    /// The original game's base directory, when an install is found.
    pub base: Option<PathBuf>,
    /// The game folder the user chose, when one is.
    pub chosen: Option<PathBuf>,
    /// The format of the game's maps: Hexen II's models have eight hulls (H2-10.1).
    pub maps: BspFormat,
    /// Whose entity classes a level made for the game is filled with (H2-30.2 to H2-30.6).
    pub roster: Roster,
}
