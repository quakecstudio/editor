// SPDX-License-Identifier: GPL-3.0-or-later

//! What the map editor is given of the project and the game: textures, entity classes, the files
//! a key may name, and prefabs.

use qs_map_edit::MapGame as _;
use std::path::Path;

use qs_map_edit::textures::TextureSources;
use qs_map_edit::{GameFile, GameFilesParams, MAP_GAME_FILES, MAP_PREFABS, Prefabs};
use qs_workbench::entity_classes::{EntitiesFound, EntitiesParams, PROJECT_ENTITIES};

use super::MapFeature;
use crate::features::Commands;
use crate::map::fields::Searched;
use crate::shell::ShellError;

impl MapFeature {
    /// Gives the map editor the open map's textures: the WADs its world names, found in the
    /// project, beside the map or in the detected game, and the game's palette (P6-10).
    pub(crate) fn load_map_textures(&mut self, commands: &mut Commands<'_>) {
        let context = commands.session().context();
        let Some(document) = context.workbench.map() else {
            return;
        };
        let played = context.workbench.played_game();
        let game = context.preview.game_base_path(played);
        let sources = TextureSources::load(
            document,
            context.workbench.root(),
            (game.as_deref(), played.maps()),
            context
                .preview
                .game_folder(context.preview.title(context.workbench.played_game())),
        );
        self.map_editor.set_texture_sources(sources);
        let root = commands
            .session()
            .context()
            .workbench
            .root()
            .map(Path::to_path_buf);
        self.map_editor.set_project_root(root);
    }

    /// Gives the map editor the project's entity classes and their models.
    pub(crate) fn load_map_classes(&mut self, commands: &mut Commands<'_>) {
        let classes: Result<EntitiesFound, ShellError> =
            commands.attempt(PROJECT_ENTITIES, &EntitiesParams::default());
        let context = commands.session().context();
        let project = context.workbench.root().map(Path::to_path_buf);
        let game = context
            .preview
            .game_base_path(context.workbench.played_game());
        match classes {
            Ok(found) => {
                self.map_editor.set_classes(
                    found.classes.iter(),
                    project.as_deref(),
                    game.as_deref(),
                );
                self.map_editor.set_targeting(found.targeting);
            }
            Err(error) => tracing::warn!(%error, "no entity classes for the map"),
        }
        self.refresh_game_files(commands);
    }

    /// Reads the project's and the game's files a key naming one offers (MAP-8.11), every kind
    /// in one listing, and whether the game's were searched too.
    pub(crate) fn refresh_game_files(&mut self, commands: &mut Commands<'_>) {
        let context = commands.session().context();
        let searched = if context
            .preview
            .game_base_path(context.workbench.played_game())
            .is_some()
        {
            Searched::ProjectAndGame
        } else {
            Searched::Project
        };
        let files: Result<Vec<GameFile>, ShellError> =
            commands.attempt(MAP_GAME_FILES, &GameFilesParams { kind: None });
        match files {
            Ok(files) => self.map_editor.set_files(files, searched),
            Err(error) => tracing::warn!(%error, "no game files for the key editor"),
        }
    }

    /// Lists the project's prefabs in the map editor's prefab browser; none when no project
    /// is open, so the browser does not ask again (P6-23).
    pub(crate) fn list_prefabs(
        &mut self,
        commands: &mut Commands<'_>,
    ) -> Result<serde_json::Value, ShellError> {
        let found: Result<Prefabs, ShellError> =
            commands.attempt(MAP_PREFABS, &serde_json::json!({}));
        let prefabs = found.as_ref().map_or_default(|found| found.prefabs.clone());
        self.map_editor.set_prefabs(prefabs);
        found.map(|_| serde_json::Value::Null)
    }
}
