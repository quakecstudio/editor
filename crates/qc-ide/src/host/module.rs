// SPDX-License-Identifier: GPL-3.0-or-later

//! One module of the open project: its files, and the analysis of them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_engines::{BuiltinRef, EngineBuiltins};
use qc_progs::GameProfile;
use qc_project::{Dialect, ModuleKind};
use qc_sema::{Db, FileId, ModuleAnalysis, ModuleInput};
use qc_syntax::Parse;

use super::build::GameSource;
use crate::actions::editor_diagnostics;

/// One module: its files, its database and what was last derived from them.
#[derive(Debug)]
pub(crate) struct ModuleState {
    /// The module's kind, which selects the engine table (ENGT-3.11).
    pub(crate) kind: ModuleKind,
    /// The game it is for and the engine it is checked against (ENGT-3.17).
    pub(crate) profile: GameProfile,
    /// The dialect it is read in.
    pub(crate) dialect: qc_syntax::Dialect,
    /// Its files, `FileId::new(i)` being `files[i]`, as the file graph orders them.
    pub(crate) files: Vec<PathBuf>,
    /// The files it preprocesses and compiles.
    pub(super) input: ModuleInput,
    /// Whether it resolves with FTEQCC's autoprototyping (FTE-22.3).
    pub(super) autoproto: bool,
    /// Where the module comes from.
    pub(super) origin: Origin,
    /// Its incremental database.
    pub(crate) db: Db,
    /// What was derived from the files' current text, `None` after an edit.
    pub(super) data: Option<ModuleData>,
    /// The project graph's diagnostics for the module (PRJ-6.5).
    pub(crate) graph_diagnostics: Vec<qc_project::Diagnostic>,
    /// Where a project module is built to, and the names its files are recorded by; `None`
    /// for an open file no module compiles.
    pub(super) output: Option<Output>,
}

/// Where a project module's program goes (PRJ-3.7), and the directory its files are named from
/// in the progs, its `progs.src`'s (QC-25.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Output {
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) base: PathBuf,
    pub(super) named: Dialect,
    pub(super) game: GameSource,
}

/// Where a module comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// A module of the project.
    Project,
    /// An open file no module of the project compiles, analysed on its own.
    Unlisted,
}

/// What the features read of one module, derived once per edit.
#[derive(Debug)]
pub(crate) struct ModuleData {
    /// The module read as the compiler reads it, shared with the database's memo.
    pub(crate) analysis: Rc<ModuleAnalysis>,
    /// Each file's tree as written, `parses[i]` being `FileId::new(i)`'s.
    pub(crate) parses: Vec<Parse>,
    /// The builtin each global name is declared as (ENGT-4.12, ENGT-4.17).
    pub(crate) builtins: HashMap<String, BuiltinRef>,
    /// The `W0311` warnings for the module's target engine (ENGT-4).
    pub(crate) missing: Vec<qc_sema::FileDiagnostic>,
    /// The editor's own diagnostics: unused locals and missing precaches (QCD-7.115,
    /// QCD-7.125).
    pub(crate) editor: Vec<qc_sema::FileDiagnostic>,
}

impl ModuleState {
    /// The id of `path` in this module, if the module has it.
    pub(crate) fn file_id(&self, path: &Path) -> Option<FileId> {
        self.files.iter().position(|p| p == path).map(FileId::new)
    }

    /// The path of file `file`.
    pub(crate) fn path(&self, file: FileId) -> Option<&Path> {
        self.files.get(file.index()).map(PathBuf::as_path)
    }

    /// The builtins its engine has for its kind.
    pub(crate) const fn engine_builtins(&self) -> EngineBuiltins {
        EngineBuiltins::new(self.profile, self.kind)
    }

    /// The derived data, computed if an edit invalidated it.
    pub(super) fn ensure(&mut self) -> &ModuleData {
        let data = self.data.take().unwrap_or_else(|| {
            let analysis = self.db.analyze_module(&self.input);
            let parses: Vec<Parse> = (0..self.files.len())
                .map(|index| self.db.parse(FileId::new(index)))
                .collect();
            let builtins = qc_engines::declared_builtins(&parses, self.dialect);
            let files: Vec<(FileId, &Parse)> = parses
                .iter()
                .enumerate()
                .map(|(index, parse)| (FileId::new(index), parse))
                .collect();
            let missing = self
                .engine_builtins()
                .missing(&files, &analysis.index, self.dialect);
            let editor = editor_diagnostics(&analysis.index, &parses);
            ModuleData {
                analysis,
                parses,
                builtins,
                missing,
                editor,
            }
        });
        self.data.insert(data)
    }

    /// The derived data, if computed since the last edit.
    pub(crate) fn data(&self) -> Option<&ModuleData> {
        self.data.as_ref()
    }

    /// The files it preprocesses and compiles.
    pub(crate) const fn input(&self) -> &ModuleInput {
        &self.input
    }

    /// Whether it resolves with FTEQCC's autoprototyping (FTE-22.3).
    pub(crate) const fn autoproto(&self) -> bool {
        self.autoproto
    }

    /// Sets the text of `file`, invalidating what was derived.
    pub(super) fn set_text(&mut self, file: FileId, text: Vec<u8>) {
        if let Some(path) = self.path(file).map(Path::to_path_buf) {
            self.db.set_file(file, path, text);
            self.data = None;
        }
    }
}
