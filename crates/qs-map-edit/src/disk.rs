// SPDX-License-Identifier: GPL-3.0-or-later

//! The open map changed by another program (P5-17, MAP-32). When its file is among those
//! `files.changed` is told of, the map with no unsaved edits is read again with its selection
//! kept, and one with unsaved edits keeps them and waits for `map.resolve_disk_change`.
//! `map.compare_with_disk` lists how the map on disk differs from the one being edited.

use std::path::{Path, PathBuf};

use qs_commands::{Command, Outcome, Precondition};
use qs_map::MapFile;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{EntityIndex, LiveChange, MapDocument, MapRead};
use crate::{HasMap, LiveMap, MapEditError, MapStore};

/// The id of `map.resolve_disk_change`.
pub const MAP_RESOLVE: &str = "map.resolve_disk_change";
/// The id of `map.compare_with_disk`.
pub const MAP_COMPARE: &str = "map.compare_with_disk";

/// What happened to the open map when its file changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MapOnDisk {
    /// Not changed, or no map is open.
    #[default]
    Same,
    /// It had no unsaved edits and was read again, its selection kept.
    Reloaded,
    /// It has unsaved edits, kept until `map.resolve_disk_change` says which to take.
    Conflict,
}

/// Which map `map.resolve_disk_change` keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// The map on disk, the unsaved edits dropped.
    Disk,
    /// The map being edited, to be saved over the one on disk.
    Mine,
}

/// The parameters of `map.resolve_disk_change`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveParams {
    /// Which map to keep.
    pub keep: Keep,
}

/// One way the map on disk differs from the one being edited, by entity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MapDifference {
    /// The entity, by its place in the map on disk.
    pub entity: EntityIndex,
    /// How it differs, as the map editor says it.
    pub text: String,
}

impl MapDocument {
    /// The map on disk, when another program changed it while this one had unsaved edits.
    #[must_use]
    pub const fn conflict(&self) -> Option<&MapFile> {
        self.conflict.as_ref()
    }
}

impl MapStore {
    /// Reads the open map's file again after another program wrote it: with no unsaved edits it
    /// replaces the map, keeping the selection where the map still has it; with unsaved edits
    /// it is kept aside as the conflict.
    fn map_on_disk(&mut self) -> Result<MapOnDisk, MapEditError> {
        let Some(document) = self.document.as_ref() else {
            return Ok(MapOnDisk::Same);
        };
        let path = document.path.clone();
        let read = MapRead::of(&path, document.maps)?;
        let Some(document) = self.document.as_mut() else {
            return Ok(MapOnDisk::Same);
        };
        if read.origin == document.origin && read.disk == document.disk {
            document.conflict = None;
            return Ok(MapOnDisk::Same);
        }
        if document.unsaved {
            document.conflict = Some(read.file);
            document.touch();
            return Ok(MapOnDisk::Conflict);
        }
        self.reopen_map(&path)?;
        Ok(MapOnDisk::Reloaded)
    }

    /// Reads the open map at `path` again, keeping its selection where the map still has it.
    fn reopen_map(&mut self, path: &Path) -> Result<(), MapEditError> {
        let Some((selected, maps)) = self
            .document
            .as_ref()
            .map(|document| (document.selected, document.maps))
        else {
            return Ok(());
        };
        let count = self.open_map(path, maps)?.file.entities.len();
        if let Some(document) = self.document.as_mut() {
            document.selected = selected.filter(|entity| entity.get() < count);
        }
        Ok(())
    }

    /// Takes the map on disk or keeps the one being edited, after another program changed it.
    fn resolve_map(&mut self, keep: Keep) -> Result<(), MapEditError> {
        let document = self.map_mut()?;
        let path = document.path.clone();
        match keep {
            Keep::Disk => self.reopen_map(&path)?,
            Keep::Mine => {
                let maps = self.map_mut()?.maps;
                let read = MapRead::of(&path, maps)?;
                let document = self.map_mut()?;
                document.origin = read.origin;
                document.disk = read.disk;
                document.conflict = None;
                document.touch();
            }
        }
        Ok(())
    }
}

/// Reads the open map of `context` again when one of `paths`, the files another program
/// wrote, is its file: with no unsaved edits it is read again and its game told, with unsaved
/// edits they are kept for `map.resolve_disk_change` (P5-17).
///
/// # Errors
///
/// [`MapEditError`] when the map's file no longer reads.
pub fn map_files_changed<C: HasMap>(
    context: &mut C,
    paths: &[PathBuf],
) -> Result<MapOnDisk, MapEditError> {
    let store = context.map_store();
    let watched = store.map().map_or_default(MapDocument::watched);
    let same = |a: &Path, b: &Path| {
        a == b
            || std::fs::canonicalize(a)
                .ok()
                .zip(std::fs::canonicalize(b).ok())
                .is_some_and(|(a, b)| a == b)
    };
    let map = if paths
        .iter()
        .any(|path| watched.iter().any(|open| same(path, open)))
    {
        store.map_on_disk()?
    } else {
        MapOnDisk::Same
    };
    if map == MapOnDisk::Reloaded {
        out_of_step(context);
    }
    Ok(map)
}

/// Puts the open map of `context` back as its file is on disk, its unsaved edits dropped, as
/// a restored checkpoint does to every file (L-43): the map is read again and its game told;
/// a map whose file is gone, made after the checkpoint, is closed. Nothing with no map open.
///
/// # Errors
///
/// [`MapEditError`] when the map's file is there and no longer reads.
pub fn map_put_back<C: HasMap>(context: &mut C) -> Result<MapOnDisk, MapEditError> {
    let store = context.map_store();
    let Some(path) = store.map().map(|open| open.path().to_path_buf()) else {
        return Ok(MapOnDisk::Same);
    };
    if path.exists() {
        store.reopen_map(&path)?;
        out_of_step(context);
    } else {
        store.document = None;
    }
    Ok(MapOnDisk::Reloaded)
}

/// Tells the game playing the open map that the map was read again from disk, so its edits
/// wait for the next compile (P5-07, P5-17).
fn out_of_step<C: HasMap>(context: &mut C) {
    let Some(path) = context.map_store().map().map(|d| d.path().to_path_buf()) else {
        return;
    };
    if let Some(live) = context.live_map() {
        live.read_again(&path);
    }
}

/// `map.resolve_disk_change`.
pub(super) struct MapResolve;

impl<C: HasMap + 'static> Command<C> for MapResolve {
    const ID: &'static str = MAP_RESOLVE;
    const SUMMARY: &'static str = "After another program changed the open map's file while \
        it had unsaved edits: keep disk to read the file again, or mine to keep the edits and \
        save them over it.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = ResolveParams;
    type Output = ();
    type Error = MapEditError;

    fn run(&self, context: &mut C, params: ResolveParams) -> Result<Outcome<(), C>, MapEditError> {
        context.map_store().resolve_map(params.keep)?;
        if params.keep == Keep::Disk {
            out_of_step(context);
        }
        Ok(Outcome::outside_history(()))
    }
}

/// `map.compare_with_disk`.
pub(super) struct MapCompare;

impl<C: HasMap + 'static> Command<C> for MapCompare {
    const ID: &'static str = MAP_COMPARE;
    const SUMMARY: &'static str = "How the open map's file, changed by another program, differs \
        from the map being edited, entity by entity.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = qs_commands::NoParams;
    type Output = Vec<MapDifference>;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        _params: qs_commands::NoParams,
    ) -> Result<Outcome<Vec<MapDifference>, C>, MapEditError> {
        let document = context.map_store().map().ok_or(MapEditError::NoMap)?;
        let Some(disk) = document.conflict() else {
            return Ok(Outcome::unchanged(Vec::new()));
        };
        let differences = LiveChange::between(&document.file().entities, &disk.entities)
            .into_iter()
            .map(|change| change.describe(&disk.entities))
            .collect();
        Ok(Outcome::unchanged(differences))
    }
}

#[cfg(test)]
mod tests;
