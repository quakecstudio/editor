// SPDX-License-Identifier: GPL-3.0-or-later

//! What a caller needs to compile the project's modules.

use std::path::Path;

use qc_progs::GameProfile;
use qc_project::{Dialect, Loader, ModuleKind, normalize};
use qc_sema::{Db, ModuleInput};

use super::AnalysisHost;
use crate::diagnostics::GraphDiagnostic;

/// Where a project module's game comes from (PRJ-3.15): written in `quakec.toml`, or guessed;
/// `project.info` answers it as `written`, `files`, `built` or `server`.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum GameSource {
    /// Its `game` key, or the project's (PRJ-2.24, PRJ-2.21).
    Written,
    /// Its files: an output named `qwprogs.dat`, or HexenC sources.
    Files,
    /// Its built program's header, read again after each build; Quake before it is built.
    Built,
    /// The first server module's, for a client or menu module.
    Server,
}

impl GameSource {
    /// Whether the game is a guess, which `quakec.toml` may state instead (L-182).
    #[must_use]
    pub const fn is_guess(self) -> bool {
        match self {
            Self::Written => false,
            Self::Files | Self::Built | Self::Server => true,
        }
    }
}

/// One project module as the build compiles it: its name, where its program goes, its
/// database with the editor's text of each open file, what it compiles, and the name each of
/// its files is recorded by in the progs, as its `progs.src` lists it (QC-25.4).
pub struct ModuleBuild<'a> {
    /// The module's name (PRJ-2.4).
    pub name: &'a str,
    /// Where its program goes (PRJ-3.7).
    pub output: &'a Path,
    /// The directory its compiler runs in, its source's (PRJ-3.5), which a relative path its
    /// options name is under.
    pub base: &'a Path,
    /// Its database.
    pub db: &'a mut Db,
    /// The files it preprocesses and compiles.
    pub input: &'a ModuleInput,
    /// The name of each of its files, `names[i]` being `FileId::new(i)`'s.
    pub names: Vec<String>,
    /// Its game and the engine it is built for (ENGT-3.17), which its program must load
    /// (ENGT-3.12).
    pub profile: GameProfile,
    /// Where its game comes from (PRJ-3.15).
    pub game_source: GameSource,
    /// Its kind: server, client or menu QuakeC.
    pub kind: ModuleKind,
    /// The dialect it is read in.
    pub dialect: qc_syntax::Dialect,
    /// The dialect its project file names, which may read as another: PreQCC's QuakeC is read
    /// as FTEQCC's (PRJ-2.17).
    pub named_dialect: Dialect,
    /// The project graph's diagnostics (PRJ-6.5) on files the compiler does not read itself,
    /// such as a list-form `progs.src` or `quakec.toml`: an error among them stops its build as
    /// a compile error does (PRJ-6.6). One in a file it compiles, or an `#include` there, the
    /// compiler's preprocessor reports itself.
    pub graph: Vec<GraphDiagnostic>,
}

impl<L: Loader> AnalysisHost<L> {
    /// The names of the project's modules that build a program, in the order declared or
    /// found, as [`Self::project_modules`] gives them.
    pub fn module_names(&self) -> impl Iterator<Item = &str> {
        self.modules
            .iter()
            .filter_map(|module| module.output.as_ref().map(|output| output.name.as_str()))
    }

    /// The project's modules' names, in the order declared or found, each with its
    /// game and engine (ENGT-3.17), and where that game comes from (PRJ-3.15).
    pub fn module_games(&self) -> impl Iterator<Item = (&str, GameProfile, GameSource)> {
        self.modules.iter().filter_map(|module| {
            module
                .output
                .as_ref()
                .map(|output| (output.name.as_str(), module.profile, output.game))
        })
    }

    /// The project's server modules' names, in the order declared or found, each with its game
    /// and engine (ENGT-3.17).
    pub fn server_modules(&self) -> impl Iterator<Item = (&str, GameProfile)> {
        self.modules
            .iter()
            .filter(|module| module.kind == ModuleKind::Ssqc)
            .filter_map(|module| {
                let output = module.output.as_ref()?;
                Some((output.name.as_str(), module.profile))
            })
    }

    /// The project's modules, in the order declared or found, each as the build compiles it.
    pub fn project_modules(&mut self) -> Vec<ModuleBuild<'_>> {
        let mut graphs = Vec::with_capacity(self.modules.len());
        for index in 0..self.modules.len() {
            let found: Vec<qc_project::Diagnostic> =
                self.modules.get(index).map_or_default(|module| {
                    module
                        .graph_diagnostics
                        .iter()
                        .filter(|d| !module.files.contains(&normalize(&d.file)))
                        .cloned()
                        .collect()
                });
            let mut placed = Vec::with_capacity(found.len());
            for d in &found {
                placed.push(self.graph_diagnostic(d));
            }
            graphs.push(placed);
        }
        let mut builds = Vec::new();
        for (module, graph) in self.modules.iter_mut().zip(graphs) {
            let Some(output) = &module.output else {
                continue;
            };
            let names = module
                .files
                .iter()
                .map(|path| {
                    path.strip_prefix(&output.base)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .collect();
            builds.push(ModuleBuild {
                name: &output.name,
                output: &output.path,
                base: &output.base,
                db: &mut module.db,
                input: &module.input,
                names,
                profile: module.profile,
                game_source: output.game,
                kind: module.kind,
                dialect: module.dialect,
                named_dialect: output.named,
                graph,
            });
        }
        builds
    }
}
