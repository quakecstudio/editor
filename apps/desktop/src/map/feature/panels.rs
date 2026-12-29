// SPDX-License-Identifier: GPL-3.0-or-later

//! What the panels show of the open map, read again when it changes: the outline, the selected
//! entity's keys, the entities hidden, and the edits waiting for review.

use qs_map_edit::{
    EntityKeys, EntityParams, LayerInfo, MAP_ACCEPT, MAP_ENTITY, MAP_LAYERS, MAP_OUTLINE,
    MAP_REJECT, MAP_STAGED, MapDocument, MapHunk, MapHunksParams, OutlineParams, OutlineRow,
};
use qs_workbench::map::filter::{FilterParams, MAP_FILTER, MapFiltered};

use super::MapFeature;
use crate::features::Commands;
use crate::map::editor::ShowFilter;
use crate::map::review::ReviewAction;
use crate::shell::ShellError;

impl MapFeature {
    /// Finds the entities the game does not spawn under `show` with
    /// `map.entities_removed_by_skill`, for the map editor to hide; every entity shown when it
    /// fails.
    pub(crate) fn filter_map(
        &mut self,
        commands: &mut Commands<'_>,
        show: ShowFilter,
    ) -> Result<(), ShellError> {
        let Some(edits) = commands
            .session()
            .context()
            .workbench
            .map()
            .map(MapDocument::edits)
        else {
            return Ok(());
        };
        let Some((skill, mode)) = show.game() else {
            self.map_editor.set_hidden(show, Some(Vec::new()), edits);
            return Ok(());
        };
        let filtered: Result<MapFiltered, ShellError> =
            commands.attempt(MAP_FILTER, &FilterParams { skill, mode });
        match filtered {
            Ok(filtered) => {
                self.map_editor
                    .set_hidden(show, Some(filtered.removed), edits);
                Ok(())
            }
            Err(error) => {
                self.map_editor.set_hidden(show, None, edits);
                Err(error)
            }
        }
    }

    /// Reads the open map's outline again when the map or the outline's filter changed since it
    /// was read (P5-16).
    pub(crate) fn refresh_map_outline(&mut self, commands: &mut Commands<'_>) {
        // The rows change with the map's edits, not with the selection.
        let Some(revision) = commands
            .session()
            .context()
            .workbench
            .map()
            .map(MapDocument::edits)
        else {
            return;
        };
        let Some(filter) = self.map_editor.outline_stale(revision) else {
            return;
        };
        let params = OutlineParams {
            filter: Some(filter.clone()),
        };
        let rows: Result<Vec<OutlineRow>, ShellError> = commands.attempt(MAP_OUTLINE, &params);
        self.map_editor
            .set_outline(rows.unwrap_or_default(), revision, filter);
    }

    /// Reads the keys of the open map's selected entity for the key editor.
    pub(crate) fn refresh_map_keys(&mut self, commands: &mut Commands<'_>) {
        let map = commands.session().context().workbench.map();
        let revision = map.map(MapDocument::revision);
        let selected = map.and_then(MapDocument::selected);
        let keys = selected.and_then(|entity| {
            let keys: Result<EntityKeys, ShellError> =
                commands.attempt(MAP_ENTITY, &EntityParams { entity });
            keys.ok().map(|keys| (entity, keys))
        });
        // A file added to the project since is offered, and no longer marked missing.
        let names_files = keys
            .as_ref()
            .is_some_and(|(_, keys)| keys.keys.iter().any(|key| key.file.is_some()));
        self.map_editor.set_keys(keys, revision);
        if names_files {
            self.refresh_game_files(commands);
        }
        let layers: Result<Vec<LayerInfo>, ShellError> =
            commands.attempt(MAP_LAYERS, &serde_json::json!({}));
        self.map_editor.set_layers(layers.unwrap_or_default());
    }

    /// Accepts or rejects map edits waiting for review, and shows the hunks left (P6-21).
    pub(crate) fn review_action(
        &mut self,
        commands: &mut Commands<'_>,
        action: ReviewAction,
    ) -> Result<serde_json::Value, ShellError> {
        let (id, hunks) = match action {
            ReviewAction::Accept(hunks) => (MAP_ACCEPT, hunks),
            ReviewAction::Reject(hunks) => (MAP_REJECT, hunks),
        };
        let left: Vec<MapHunk> = commands.attempt(id, &MapHunksParams { hunks })?;
        let revision = commands
            .session()
            .context()
            .workbench
            .map()
            .map(MapDocument::revision);
        self.map_editor.review_mut().set_hunks(left, revision);
        Ok(serde_json::Value::Null)
    }

    /// Reads the map edits waiting for review again when the map changed, its review included,
    /// from anywhere: the agent, MCP and the palette too (P6-21); whether it did.
    pub(crate) fn refresh_map_review(&mut self, commands: &mut Commands<'_>) -> bool {
        let Some(revision) = commands
            .session()
            .context()
            .workbench
            .map()
            .map(MapDocument::revision)
        else {
            return false;
        };
        if !self.map_editor.review().stale(revision) {
            return false;
        }
        let read: Result<Vec<MapHunk>, ShellError> =
            commands.attempt(MAP_STAGED, &serde_json::json!({}));
        self.map_editor
            .review_mut()
            .set_hunks(read.unwrap_or_default(), Some(revision));
        true
    }
}
