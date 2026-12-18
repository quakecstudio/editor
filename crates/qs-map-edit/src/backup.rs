// SPDX-License-Identifier: GPL-3.0-or-later

//! Automatic backups of the open map (P6-20, MAP-28): the map as it is in the editor, saved or
//! not, written to `autosave/<name>.<n>.map` beside it, as TrenchBroom keeps its autosaves in a
//! folder beside the map, numbered from 1. `map.save` takes one of what it saved, the window
//! takes one at an interval while the map has unsaved edits, and the last
//! `BACKUPS_KEPT` are kept. After a crash, `map.backups` lists them and
//! `map.restore_backup` puts one in the editor, as an edit that undo takes back.

use std::path::{Path, PathBuf};

use qs_commands::{Command, NoParams, Outcome, Precondition};
use qs_map::MapFile;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{HasMap, MapEditError, MapStore};
use crate::{MAP_EXTENSION, MapSource, edit_map};

/// The id of `map.backup`.
pub const MAP_BACKUP: &str = "map.backup";
/// The id of `map.backups`.
pub const MAP_BACKUPS: &str = "map.backups";
/// The id of `map.restore_backup`.
pub const MAP_RESTORE_BACKUP: &str = "map.restore_backup";
/// The folder beside a map its backups are written to, which holds none of the project's own
/// files.
pub const BACKUP_FOLDER: &str = "autosave";
/// How many backups of a map are kept, the oldest removed past it.
pub(crate) const BACKUPS_KEPT: usize = 20;

/// One backup of the open map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Backup {
    /// Its file.
    pub path: PathBuf,
    /// Its number, the newest the highest.
    pub number: u32,
}

/// The name of the map at `map` without its extension, and the folder its backups go in.
fn stem_and_folder(map: &Path) -> (String, PathBuf) {
    let stem = map
        .file_stem()
        .map_or_default(|stem| stem.to_string_lossy().into_owned());
    let folder = map.parent().map_or_default(|dir| dir.join(BACKUP_FOLDER));
    (stem, folder)
}

/// The backups of the map at `map`, the newest first.
fn backups_of(map: &Path) -> Vec<Backup> {
    let (stem, folder) = stem_and_folder(map);
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return Vec::new();
    };
    let mut found: Vec<Backup> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let number = name
                .strip_prefix(&stem)?
                .strip_prefix('.')?
                .strip_suffix(MAP_EXTENSION)?
                .strip_suffix('.')?
                .parse()
                .ok()?;
            Some(Backup {
                path: entry.path(),
                number,
            })
        })
        .collect();
    found.sort_by_key(|backup| std::cmp::Reverse(backup.number));
    found
}

impl MapStore {
    /// Writes the open map, as it is in the editor, as its next backup, and removes the oldest
    /// past [`BACKUPS_KEPT`]; the backup's file.
    ///
    /// # Errors
    ///
    /// [`MapEditError::NoMap`] with no map open, [`MapEditError::NoMapSource`] for a BSP,
    /// and [`MapEditError::Save`] when the backup cannot be written.
    pub(crate) fn backup_map(&mut self) -> Result<Backup, MapEditError> {
        let document = self.map().ok_or(MapEditError::NoMap)?;
        if let MapSource::Bsp(_) = document.source() {
            return Err(MapEditError::NoMapSource {
                path: document.path().to_path_buf(),
            });
        }
        let map = document.path().to_path_buf();
        let text = document.file().to_bytes();
        let existing = backups_of(&map);
        let number = existing
            .first()
            .map_or(1, |newest| newest.number.saturating_add(1));
        let (stem, folder) = stem_and_folder(&map);
        let failed = |path: &Path| {
            let path = path.to_path_buf();
            move |error| MapEditError::Save { path, error }
        };
        std::fs::create_dir_all(&folder).map_err(failed(&folder))?;
        let path = folder.join(format!("{stem}.{number}.{MAP_EXTENSION}"));
        std::fs::write(&path, text).map_err(failed(&path))?;
        // The new one is kept; of those before it, the newest `BACKUPS_KEPT - 1`.
        for old in existing.iter().skip(BACKUPS_KEPT.saturating_sub(1)) {
            std::fs::remove_file(&old.path).map_err(failed(&old.path))?;
        }
        Ok(Backup { path, number })
    }

    /// The open map's backups, the newest first.
    ///
    /// # Errors
    ///
    /// [`MapEditError::NoMap`] with no map open.
    pub(crate) fn map_backups(&self) -> Result<Vec<Backup>, MapEditError> {
        let document = self.map().ok_or(MapEditError::NoMap)?;
        Ok(backups_of(document.path()))
    }
}

/// When `map.backup` writes a backup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BackupWhen {
    /// Whatever the map's state.
    #[default]
    Always,
    /// Only when the map has edits not yet saved, as a server that stops keeps them (L-238).
    Unsaved,
}

/// The parameters of `map.backup`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupParams {
    /// When to write it: `always` when not given, or `unsaved`, only when the map has edits
    /// not yet saved.
    #[serde(default)]
    pub when: BackupWhen,
}

/// `map.backup`.
pub(crate) struct MapBackup;

impl<C: HasMap + 'static> Command<C> for MapBackup {
    const ID: &'static str = MAP_BACKUP;
    const SUMMARY: &'static str = "Writes the open map, as it is in the editor, saved or not, as \
        its next backup in the autosave folder beside it, keeping the last 20. With when \
        unsaved, it writes one only when the map has edits not yet saved, and answers null \
        otherwise.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BackupParams;
    type Output = Option<Backup>;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BackupParams,
    ) -> Result<Outcome<Option<Backup>, C>, MapEditError> {
        let store = context.map_store();
        let saved = store.map().is_some_and(|map| !map.is_unsaved());
        let backup = match params.when {
            BackupWhen::Unsaved if saved => None,
            BackupWhen::Always | BackupWhen::Unsaved => Some(store.backup_map()?),
        };
        Ok(Outcome::outside_history(backup))
    }
}

/// `map.backups`.
pub(crate) struct MapBackups;

impl<C: HasMap + 'static> Command<C> for MapBackups {
    const ID: &'static str = MAP_BACKUPS;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists the open map's backups in the autosave folder beside \
        it, the newest first.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = NoParams;
    type Output = Vec<Backup>;
    type Error = MapEditError;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<Vec<Backup>, C>, MapEditError> {
        Ok(Outcome::unchanged(context.map_store().map_backups()?))
    }
}

/// The parameters of `map.restore_backup`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreParams {
    /// The backup's file, as `map.backups` lists it.
    pub path: PathBuf,
}

/// `map.restore_backup`.
pub(crate) struct MapRestoreBackup;

impl<C: HasMap + 'static> Command<C> for MapRestoreBackup {
    const ID: &'static str = MAP_RESTORE_BACKUP;
    // The backup is read; the open map is changed.
    const READS: &'static [&'static str] = &["path"];
    const SUMMARY: &'static str = "Puts a backup of the open map in the editor in place of the \
        map, unsaved, as an edit that undo takes back.";
    type Params = RestoreParams;
    type Output = ();
    type Error = MapEditError;

    fn run(&self, context: &mut C, params: RestoreParams) -> Result<Outcome<(), C>, MapEditError> {
        let path = params.path;
        let bytes =
            std::fs::read(&path).map_err(|_| MapEditError::NoFile { path: path.clone() })?;
        let file = MapFile::parse(&bytes).map_err(|error| MapEditError::Map {
            path: path.clone(),
            error,
        })?;
        let ((), step) = edit_map(context, |document| {
            document.replace_file(file);
            Ok(())
        })?;
        Ok(Outcome::undoable((), step))
    }
}

#[cfg(test)]
mod tests;
