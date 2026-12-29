// SPDX-License-Identifier: GPL-3.0-or-later

//! The open map's files: what other programs wrote to them (P5-17), and its backups (P6-20).

use std::path::PathBuf;

use eframe::egui;
use qs_map_edit::backup::{Backup, MAP_BACKUP, MAP_BACKUPS, MAP_RESTORE_BACKUP, RestoreParams};
use qs_map_edit::{
    BspSave, Keep, MAP_COMPARE, MAP_RESOLVE, MAP_SAVE, MapDifference, MapDocument, MapOnDisk,
    MapSaved, ResolveParams, SaveParams,
};
use qs_workbench::files_changed::{FILES_CHANGED, FilesChanged, FilesChangedParams};

use super::MapFeature;
use crate::disk_watch::DiskWatch;
use crate::features::Commands;
use crate::map::editor::DiskNotice;
use crate::shell::{MAP_BACKUP_INTERVAL, ShellError};

impl MapFeature {
    /// Looks at the open map's file and the project's QuakeC for another program's writes
    /// (P5-17): a map with no unsaved edits is read again, one with unsaved edits says so, and
    /// changed QuakeC gives the map editor its classes again.
    pub(crate) fn watch_disk(&mut self, commands: &mut Commands<'_>, ctx: &egui::Context) {
        ctx.request_repaint_after(DiskWatch::every());
        let now = std::time::Instant::now();
        if !self.disk_watch.due(now) {
            return;
        }
        let workbench = &commands.session().context().workbench;
        let mut paths = workbench.project_files();
        paths.extend(workbench.map().map_or_default(MapDocument::watched));
        paths.extend(self.map_editor.texture_watched());
        paths.extend(self.map_editor.external_watched());
        let changed = self.disk_watch.changed(now, paths);
        if !changed.is_empty() {
            self.files_changed(commands, changed);
        }
    }

    /// Asks whether the open map's files changed, whatever their modified times say.
    pub(crate) fn check_map_on_disk(&mut self, commands: &mut Commands<'_>) {
        let watched = commands
            .session()
            .context()
            .workbench
            .map()
            .map_or_default(MapDocument::watched);
        if !watched.is_empty() {
            self.files_changed(commands, watched);
        }
    }

    /// Gives `changed` to `files.changed` and shows what it did.
    pub(crate) fn files_changed(&mut self, commands: &mut Commands<'_>, changed: Vec<PathBuf>) {
        let map = commands.session().context().workbench.map().is_some();
        let wads = self.map_editor.texture_watched();
        let wad_changed = changed.iter().any(|path| wads.contains(path));
        let externals = self.map_editor.external_watched();
        // An external map written by another program is drawn again (MAP-14).
        if changed.iter().any(|path| externals.contains(path)) {
            self.map_editor.externals_changed();
        }
        let found: Result<FilesChanged, ShellError> =
            commands.attempt(FILES_CHANGED, &FilesChangedParams { paths: changed });
        match found {
            Ok(found) => {
                if found.quakec && map {
                    self.load_map_classes(commands);
                }
                match found.map {
                    MapOnDisk::Same => {}
                    MapOnDisk::Reloaded => self.map_editor.set_disk(DiskNotice::None),
                    MapOnDisk::Conflict => self.map_editor.set_disk(DiskNotice::Changed),
                }
                // A WAD written by another program, or a map read again whose world may name
                // other WADs, gives the browser its textures again (MAP-32).
                if map && (wad_changed || found.map == MapOnDisk::Reloaded) {
                    self.load_map_textures(commands);
                }
            }
            Err(error) => tracing::warn!(%error, "the changed files were not read"),
        }
    }

    /// Saves the open map.
    pub(super) fn save(
        &mut self,
        commands: &mut Commands<'_>,
    ) -> Result<serde_json::Value, ShellError> {
        let saved: Result<MapSaved, ShellError> =
            commands.attempt(MAP_SAVE, &SaveParams { bsp: BspSave::Ent });
        match saved {
            Ok(saved) => {
                self.disk_watch.wrote(saved.path);
                Ok(serde_json::Value::Null)
            }
            Err(error) => {
                // A refusal may be a change the watcher missed: look now, so the notice offers
                // a way out.
                self.check_map_on_disk(commands);
                Err(error)
            }
        }
    }

    /// Settles a map that another program wrote while it had unsaved edits, by keeping the one
    /// or the other.
    pub(super) fn resolve(
        &mut self,
        commands: &mut Commands<'_>,
        keep: Keep,
    ) -> Result<serde_json::Value, ShellError> {
        let resolved: Result<serde_json::Value, ShellError> =
            commands.attempt(MAP_RESOLVE, &ResolveParams { keep });
        if resolved.is_ok() {
            self.map_editor.set_disk(DiskNotice::None);
        }
        resolved
    }

    /// Lists how the open map differs from its file, in the notice about the file.
    pub(super) fn compare(
        &mut self,
        commands: &mut Commands<'_>,
    ) -> Result<serde_json::Value, ShellError> {
        let compared: Vec<MapDifference> = commands.attempt(MAP_COMPARE, &serde_json::json!({}))?;
        let lines = compared
            .into_iter()
            .map(|d| format!("{}: {}", d.entity, d.text))
            .collect();
        self.map_editor.set_disk(DiskNotice::Compared(lines));
        Ok(serde_json::Value::Null)
    }

    /// Puts the open map's newest backup in the editor (P6-20).
    pub(crate) fn restore_backup(
        &mut self,
        commands: &mut Commands<'_>,
    ) -> Result<serde_json::Value, ShellError> {
        let listed: Vec<Backup> = commands.attempt(MAP_BACKUPS, &serde_json::json!({}))?;
        let Some(newest) = listed.into_iter().next() else {
            return Ok(serde_json::Value::Null);
        };
        commands.attempt(MAP_RESTORE_BACKUP, &RestoreParams { path: newest.path })
    }

    /// Backs the open map up when it has edits not saved or backed up and the last backup
    /// is [`MAP_BACKUP_INTERVAL`] seconds old (P6-20).
    pub(crate) fn back_up_map(&mut self, commands: &mut Commands<'_>, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let edits = commands.session().context().map_edits();
        let unsaved = commands
            .session()
            .context()
            .workbench
            .map()
            .is_some_and(MapDocument::is_unsaved);
        let (at, backed) = self.backed_up;
        if !unsaved || edits == backed || now - at < MAP_BACKUP_INTERVAL {
            return;
        }
        self.backed_up = (now, edits);
        let taken: Result<Backup, ShellError> =
            commands.attempt(MAP_BACKUP, &serde_json::json!({}));
        if let Err(error) = taken {
            tracing::warn!(%error, "the map could not be backed up");
        }
    }
}
