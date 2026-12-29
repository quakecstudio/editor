// SPDX-License-Identifier: GPL-3.0-or-later

//! What the window's commands work on: the layout, the open project and the play loop.

use qs_commands::params::{Offer, SourceValues, ValueSource};
use qs_commands::{Precondition, Preconditions};
use qs_layout::{HasLayout, Layout};
use qs_workbench::sources::WorkspaceSources;
use qs_workbench::{FsLoader, HasPreview, HasWorkbench, Preview, PreviewConfig, Workbench};

/// What the window's commands work on.
#[derive(Debug)]
pub struct Workspace {
    /// The panels' layout.
    pub layout: Layout,
    /// The open project and file.
    pub workbench: Workbench<FsLoader>,
    /// The play loop: the preview host, when it runs.
    pub preview: Preview,
}

impl Preconditions for Workspace {
    fn is_met(&self, precondition: Precondition) -> bool {
        self.workbench.is_met(precondition) || self.preview.is_met(precondition)
    }
}

impl HasPreview for Workspace {
    fn workbench_and_preview(&mut self) -> (&mut Workbench<FsLoader>, &mut Preview) {
        (&mut self.workbench, &mut self.preview)
    }
}

impl qs_map_edit::HasMap for Workspace {
    type Project = Workbench<FsLoader>;
    type Live = Preview;

    fn map_store(&mut self) -> &mut qs_map_edit::MapStore {
        self.workbench.maps_mut()
    }

    fn map_project(&mut self) -> &mut Workbench<FsLoader> {
        &mut self.workbench
    }

    fn live_map(&mut self) -> Option<&mut Preview> {
        Some(&mut self.preview)
    }
}

impl HasWorkbench for Workspace {
    type Loader = FsLoader;

    fn workbench(&mut self) -> &mut Workbench<FsLoader> {
        &mut self.workbench
    }
}

impl SourceValues for Workspace {
    fn values(&mut self, source: ValueSource) -> Vec<Offer> {
        self.source_values(source)
    }
}

impl HasLayout for Workspace {
    fn layout_mut(&mut self) -> &mut Layout {
        &mut self.layout
    }
}

/// Where the play loop finds the host and the game, for this app's executable.
pub(super) fn preview_config() -> PreviewConfig {
    PreviewConfig::from_env(std::env::current_exe().unwrap_or_default())
}
