// SPDX-License-Identifier: GPL-3.0-or-later

//! A project: its modules and settings, and why one does not open.

use std::path::{Path, PathBuf};
use std::{fmt, io};

use qc_progs::Game;

use super::PRJ_MANIFEST;
use super::dialect::{Dialect, Target};
use super::manifest::{Action, ManifestError, Task};
use super::module::{Module, ModuleKind};

/// The directory, in the project, that build output goes in (PRJ-3.7, ADR-0008).
pub(crate) const PRJ_BUILD_DIR: &str = "build";

/// An opened project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// The project directory.
    pub root: PathBuf,
    /// Its `quakec.toml`, or `None` for a bare project.
    pub manifest: Option<PathBuf>,
    /// Its name.
    pub name: String,
    /// The single directory name its build output goes in (PRJ-2.3, ADR-0008).
    pub mod_name: String,
    /// The add-on of the game the mod is built on, a directory of the install beside `id1`
    /// (PRJ-2.13); none for a mod built on the game alone.
    pub base: Option<String>,
    /// The project's dialect; a module may override it.
    pub dialect: Dialect,
    /// The project's target engine; a module may override it.
    pub target: Target,
    /// Its modules, in the order declared or found.
    pub modules: Vec<Module>,
    /// Its tasks, in the order declared (PRJ-2.10); none for a bare project.
    pub tasks: Vec<Task>,
    /// The mod's name in the engines' Mods menu, written to `descript.ion` (PRJ-2.15); none
    /// when `quakec.toml` gives none, and for a bare project.
    pub title: Option<String>,
    /// The mod's actions for the engines' key setup menu, in the order declared, written to
    /// `bindlist.lst` (PRJ-2.16); none for a bare project.
    pub actions: Vec<Action>,
    /// The game `quakec.toml` names (PRJ-2.24); none when it names none, and for a bare
    /// project.
    pub game: Option<Game>,
    /// The module played when none is chosen (PRJ-2.22); none when `quakec.toml` names none,
    /// and for a bare project.
    pub default_module: Option<String>,
}

impl Project {
    /// Puts each module whose output `quakec.toml` does not give at its default path, the
    /// file name of its kind in its own game as the project and its files state it (PRJ-3.7,
    /// PRJ-3.15): `defaulted` says, module by module, which ones.
    pub(super) fn place_default_outputs(&mut self, defaulted: &[bool]) {
        for (module, _) in self
            .modules
            .iter_mut()
            .zip(defaulted)
            .filter(|(_, defaulted)| **defaulted)
        {
            let game = module.stated_game(self.game).unwrap_or_default();
            module.output = default_output(&self.root, &self.mod_name, module.kind, game);
        }
    }
}

/// Why a project did not open.
#[derive(Debug)]
pub enum ProjectError {
    /// A file could not be read.
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// `quakec.toml` is not valid (PRJ-2.1).
    Manifest {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        error: ManifestError,
    },
    /// A directory with neither `quakec.toml` nor `progs.src` (PRJ-1.2).
    NoProject {
        /// The directory.
        dir: PathBuf,
    },
    /// An option given to a project with no `quakec.toml` chooses the files or the output,
    /// which its `progs.src` and the build directory give (PRJ-2.18).
    BadOption {
        /// The option.
        option: String,
    },
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Manifest { path, error } => write!(f, "{}: {error}", path.display()),
            Self::NoProject { dir } => {
                write!(f, "{}: no {PRJ_MANIFEST} and no progs.src", dir.display())
            }
            Self::BadOption { option } => write!(
                f,
                "option \"{option}\" chooses the files or the output, which progs.src and the \
                 build directory give"
            ),
        }
    }
}

impl std::error::Error for ProjectError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Manifest { error, .. } => Some(error),
            Self::NoProject { .. } | Self::BadOption { .. } => None,
        }
    }
}

/// `build/<mod>/<file of the kind in game>` in the project (PRJ-3.7).
pub(super) fn default_output(root: &Path, mod_name: &str, kind: ModuleKind, game: Game) -> PathBuf {
    root.join(PRJ_BUILD_DIR)
        .join(mod_name)
        .join(kind.output_file(game))
}
