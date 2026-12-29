// SPDX-License-Identifier: GPL-3.0-or-later

//! What the workbench's commands share: [`HasWorkbench`], the context they run in, their
//! registration, and `project.open`. Every other command is beside the code it runs.

use std::path::PathBuf;

use qc_project::Loader;
use qs_commands::{Command, Outcome, Precondition, Preconditions, RegisterError, Registry};
use qs_map_edit::register_map_edit;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::build::{BuildProject, CheckProject};
use crate::check::TakeChecked;
use crate::checkpoints::register_checkpoints;
use crate::editing::{FormatFile, ReadFile, RevertFile, SaveFile, UpdateFile};
use crate::entity_classes::register_entities;
use crate::files_changed::FilesChangedCommand;
use crate::games::register_games;
use crate::git::register_git;
use crate::language::{
    CodeActions, CodeFix, Complete, Definition, HoverCommand, InlayHints, References, RenameCommand,
};
use crate::map::balance::register_map_balance;
use crate::map::budget::register_map_budget;
use crate::map::check::register_map;
use crate::map::filter::MapFilter;
use crate::map::logic::register_map_logic;
use crate::models::register_models;
use crate::next_edit::register_next_edit;
use crate::open_files::{CloseFile, OpenFileCommand};
use crate::open_paths::register_open_paths;
use crate::reference::register_reference;
use crate::search::register_search;
use crate::sprites::register_sprites;
use crate::staged::register_staged;
use crate::terminal::register_terminal;
use crate::tools::register_tools;
use crate::vm_run::register_vm;
use crate::{EntryKind, HasMap, MapStore, Workbench, WorkbenchError};

/// A context the workbench commands work on: one that has a [`Workbench`], and so the map
/// open in it.
pub trait HasWorkbench: HasMap {
    /// How its workbench reads files.
    type Loader: Loader;

    /// The workbench.
    fn workbench(&mut self) -> &mut Workbench<Self::Loader>;
}

impl<L: Loader> HasMap for Workbench<L> {
    type Project = Self;
    type Live = crate::Preview;

    fn map_store(&mut self) -> &mut MapStore {
        self.maps_mut()
    }

    fn map_project(&mut self) -> &mut Self {
        self
    }

    fn live_map(&mut self) -> Option<&mut crate::Preview> {
        None
    }
}

impl<L: Loader> Preconditions for Workbench<L> {
    /// A project or a map is met when one is open; a workbench runs no game.
    fn is_met(&self, precondition: Precondition) -> bool {
        match precondition {
            Precondition::Project => self.root().is_some(),
            Precondition::Map => self.map().is_some(),
            Precondition::Game | Precondition::PausedGame | Precondition::ProjectGame => false,
        }
    }
}

impl<L: Loader> HasWorkbench for Workbench<L> {
    type Loader = L;

    fn workbench(&mut self) -> &mut Self {
        self
    }
}

/// The id of the command that opens a project.
pub const OPEN_PROJECT: &str = "project.open";

/// Registers the workbench commands.
///
/// # Errors
///
/// [`RegisterError`] when one of their ids is taken.
pub fn register<C: HasWorkbench + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(OpenProject)?;
    registry.register(BuildProject)?;
    registry.register(CheckProject)?;
    registry.register(TakeChecked)?;
    registry.register(OpenFileCommand)?;
    registry.register(UpdateFile)?;
    registry.register(SaveFile)?;
    registry.register(FormatFile)?;
    registry.register(CodeActions)?;
    registry.register(CodeFix)?;
    registry.register(InlayHints)?;
    registry.register(ReadFile)?;
    registry.register(CloseFile)?;
    registry.register(RevertFile)?;
    registry.register(Definition)?;
    registry.register(References)?;
    registry.register(HoverCommand)?;
    registry.register(Complete)?;
    registry.register(RenameCommand)?;
    register_terminal(registry)?;
    register_git(registry)?;
    register_staged(registry)?;
    register_next_edit(registry)?;
    register_tools(registry)?;
    register_games(registry)?;
    register_entities(registry)?;
    register_reference(registry)?;
    register_models(registry)?;
    register_sprites(registry)?;
    register_map(registry)?;
    register_map_edit(registry)?;
    registry.register(FilesChangedCommand)?;
    registry.register(MapFilter)?;
    register_map_balance(registry)?;
    register_map_budget(registry)?;
    register_map_logic(registry)?;
    register_open_paths(registry)?;
    register_search(registry)?;
    register_checkpoints(registry)?;
    register_vm(registry)
}

/// The parameters of `project.open`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenProjectParams {
    /// The project directory: the one holding `quakec.toml`, or `progs.src` and
    /// `csprogs.src`.
    pub path: PathBuf,
}

/// What `project.open` returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ProjectOpened {
    /// How many files the project reads.
    pub files: usize,
}

/// `project.open`: opens a project.
struct OpenProject;

impl<C: HasWorkbench + 'static> Command<C> for OpenProject {
    const ID: &'static str = OPEN_PROJECT;
    const SUMMARY: &'static str = "Opens the QuakeC project in a directory: its quakec.toml, \
        or its progs.src and csprogs.src.";
    type Params = OpenProjectParams;
    type Output = ProjectOpened;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: OpenProjectParams,
    ) -> Result<Outcome<ProjectOpened, C>, WorkbenchError> {
        let workbench = context.workbench();
        workbench.open_project(&params.path)?;
        let files = workbench
            .tree()
            .iter()
            .filter(|entry| matches!(entry.kind, EntryKind::File(_)))
            .count();
        Ok(Outcome::outside_history(ProjectOpened { files }))
    }
}
