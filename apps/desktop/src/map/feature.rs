// SPDX-License-Identifier: GPL-3.0-or-later

//! The map's feature (P6-41): the map view, the map editor and what it last showed, the open
//! map's backups and disk watch, and the Entities outliner and Properties panel, which the
//! shell used to hold.

mod assets;
mod brushes;
mod checks;
mod compiling;
mod disk;
mod edits;
mod panels;

pub(crate) use checks::Budgeting;

use std::path::PathBuf;

use qs_map_edit::MapRevision;
use qs_map_edit::{MAP_OPEN, MapDocument, MapOpenParams};

use crate::entities::{Outliner, Properties};
use crate::features::{Commands, ShellRequest};
use crate::map::editor::{DiskNotice, MapEditor};
use crate::map::view::MapView;
use crate::shell::{CentreTab, ShellError, Workspace};

use crate::disk_watch::DiskWatch;

/// The map's state.
#[derive(Default)]
pub(crate) struct MapFeature {
    /// The map view, once a map is shown.
    pub(crate) map: Option<MapView>,
    /// The map editor's view and key editor (P5-06).
    pub(crate) map_editor: MapEditor,
    /// The map the map editor last showed, to notice one newly opened.
    pub(crate) map_opened: Option<PathBuf>,
    /// When the open map was last backed up, in egui seconds, and at which of its edits
    /// (P6-20).
    pub(crate) backed_up: (f64, MapRevision),
    /// The modified times of the open map and the project's QuakeC, to notice another
    /// program's writes (P5-17).
    pub(crate) disk_watch: DiskWatch,
    /// The Entities outliner's filter.
    pub(crate) outliner: Outliner,
    /// The Properties panel's edits.
    pub(crate) properties: Properties,
    /// What the map's glue asked of the window, carried out when the call returns.
    requests: Vec<ShellRequest>,
    /// The map text the last copy wrote, which the window puts on the clipboard (P7-08).
    copied: Option<String>,
    /// The map's edits a playability check running on its own thread started at (L-77).
    playing: Option<MapRevision>,
    /// The map's edits a budget being made on its own thread started at (L-79).
    budgeting: Option<MapRevision>,
}

impl MapFeature {
    /// What the map's glue asked of the window since the last call.
    pub(crate) fn take_requests(&mut self) -> Vec<ShellRequest> {
        std::mem::take(&mut self.requests)
    }

    /// Opens the map at `path` in the map editor; [`MapFeature::sync_map`] shows it.
    pub(crate) fn open_map(&mut self, commands: &mut Commands<'_>, path: PathBuf) {
        let opened: Result<serde_json::Value, ShellError> =
            commands.attempt(MAP_OPEN, &MapOpenParams { path });
        if let Err(error) = opened {
            tracing::warn!(%error, "map not opened");
        }
    }

    /// When a map was opened since the last frame, by `map.open` from anywhere: gives the map
    /// editor the project's entity classes and their models, starts its camera at the player
    /// start and shows the Map tab.
    pub(crate) fn sync_map(&mut self, commands: &mut Commands<'_>) {
        let path = commands
            .session()
            .context()
            .workbench
            .map()
            .map(|document| document.path().to_path_buf());
        // The profile chosen from anywhere, the palette and the agent too, is the one shown.
        let chosen = commands
            .session()
            .context()
            .workbench
            .chosen_profile()
            .to_owned();
        self.map_editor.profiles_mut().set_chosen(chosen);
        if path == self.map_opened {
            // The world named other WADs, or another game was chosen (P6-10).
            let context = commands.session().context();
            let chosen = context
                .preview
                .game_folder(context.preview.title(context.workbench.played_game()));
            if context
                .workbench
                .map()
                .is_some_and(|document| self.map_editor.textures_stale(document, chosen))
            {
                self.load_map_textures(commands);
            }
            return;
        }
        self.map_opened.clone_from(&path);
        if path.is_none() {
            return;
        }
        self.load_map_classes(commands);
        self.load_map_textures(commands);
        // Another map's portals and last run are not this one's.
        self.map_editor.profiles_mut().set_portals(None);
        self.map_editor.profiles_mut().clear_run();
        self.load_profiles(commands);
        self.backed_up.1 = commands.session().context().map_edits();
        self.map_editor.set_disk(DiskNotice::None);
        self.map_editor.reset_camera();
        self.map_editor.set_keys(None, None);
        self.requests.push(ShellRequest::ShowCentre(CentreTab::Map));
    }
}

impl Workspace {
    /// The open map's edits, which a list of its issues or matches is good for.
    pub(crate) fn map_edits(&self) -> MapRevision {
        self.workbench.map().map_or_default(MapDocument::edits)
    }
}
