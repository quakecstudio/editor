// SPDX-License-Identifier: GPL-3.0-or-later

//! Precached files the game will not find (QCD-7.124, L-151): a model or sound a precache call
//! names by a string literal or a constant string global that is neither one of the project's files nor on the search path
//! of the game Play plays. id's engine stops at a missing model and plays on without a missing
//! sound, so Play refuses the first and the Problems panel warns of both, at the call.

use std::path::{Path, PathBuf};

use qc_ide::{Code, Diagnostic, Precache, Precached};
use qc_project::Loader;
use qs_commands::{Command, Outcome, Precondition};
use qs_vfs::{StdFs, Vfs};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::preview::{HasPreview, PreviewError};
use crate::problem::problems;
use crate::{Location, Problem, Workbench};

/// The game's search path precached files are looked up on, with the engine's words that
/// opened it.
#[derive(Debug)]
pub(crate) struct GameSearchPath {
    /// `-basedir` and, for an add-on, `-game`, as the engine is given them.
    words: Vec<String>,
    /// The search path they open.
    vfs: Vfs<StdFs>,
}

/// A precache whose file neither the project nor the game has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingFile {
    /// The file the game would read: a model's path, or a sound's under `sound/`.
    pub file: String,
    /// The call that precaches it.
    pub problem: Problem,
    /// A model or a sound.
    pub kind: Precached,
}

impl<L: Loader> Workbench<L> {
    /// Sets the base folder of the game Play plays, whose search path precached files are
    /// looked up on; `None` when no game is found, and nothing is then reported. The problems
    /// are listed again when it changes.
    pub fn set_game_base(&mut self, base: Option<PathBuf>) {
        if self.play.game_base != base {
            self.play.game_base = base;
            self.problems = self.all_problems();
        }
    }

    /// Every precache whose file is neither under the project's folder nor on the game's
    /// search path (QCD-7.124), by path then source order; none with no project or no game.
    pub fn missing_files(&mut self) -> Vec<MissingFile> {
        let (Some(root), Some(base)) = (self.root.clone(), self.play.game_base.clone()) else {
            return Vec::new();
        };
        let mut words = vec!["-basedir".to_owned(), base.to_string_lossy().into_owned()];
        if let Some(add_on) = self.host.project_base() {
            words.extend(["-game".to_owned(), add_on.to_owned()]);
        }
        let precaches = self.host.precaches();
        // The search path is read once per game and add-on, not at every edit: opening it
        // reads each archive's directory.
        if self
            .play
            .search_path
            .as_ref()
            .is_none_or(|files| files.words != words)
        {
            self.play.search_path = Vfs::new(StdFs, &words, ".")
                .ok()
                .map(|vfs| GameSearchPath { words, vfs });
        }
        let Some(GameSearchPath { vfs: game, .. }) = &self.play.search_path else {
            return Vec::new();
        };
        let mut missing = Vec::new();
        for Precache {
            path,
            span,
            kind,
            name,
        } in precaches
        {
            let file = kind.file(&name);
            if root.join(&file).is_file() || game.find(file.as_bytes()).is_some() {
                continue;
            }
            let text = self.host.text(&path).unwrap_or_default();
            missing.push(MissingFile {
                problem: Problem {
                    location: Location::of(&text, span.start),
                    path,
                    diagnostic: Diagnostic {
                        code: Code::W0327,
                        message: format!("{file} is in neither the project nor the game"),
                        span,
                    },
                },
                file,
                kind,
            });
        }
        missing
    }

    /// The project's problems by file: in each, the analysis's, then the precached files the
    /// game will not find.
    pub(crate) fn all_problems(&mut self) -> Vec<Problem> {
        let mut problems = problems(&mut self.host);
        self.add_missing_files(&mut problems);
        problems
    }

    /// `problems` with the precached files the game will not find put after the other
    /// problems of their files; the sort keeps each file's order.
    pub(crate) fn add_missing_files(&mut self, problems: &mut Vec<Problem>) {
        let missing = self.missing_files();
        if missing.is_empty() {
            return;
        }
        problems.extend(missing.into_iter().map(|missing| missing.problem));
        problems.sort_by(|a, b| a.path.cmp(&b.path));
    }
}

impl MissingFile {
    /// Where its precache is, as `defs.qc:12` from the project's folder `root`.
    #[must_use]
    pub fn at(&self, root: &Path) -> String {
        let path = self
            .problem
            .path
            .strip_prefix(root)
            .unwrap_or(&self.problem.path);
        format!("{}:{}", path.display(), self.problem.location.line())
    }
}

/// The id of the command that lists the files the project precaches that the game would not
/// find.
pub const CHECK_FILES: &str = "project.check_files";

/// A precached file the game would not find, as `project.check_files` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MissingFileFound {
    /// The file: a model's path, or a sound's under `sound/`.
    pub file: String,
    /// Where the call that precaches it is, `defs.qc:12` from the project's folder.
    pub at: String,
}

/// `project.check_files`: the precached files in neither the project nor the game (L-151).
pub(crate) struct CheckFilesCommand;

impl<C: HasPreview + 'static> Command<C> for CheckFilesCommand {
    const ID: &'static str = CHECK_FILES;
    const SUMMARY: &'static str = "Checks that each model and sound the open project precaches \
        exists, in the project or in the game's files. The Problems \
        panel shows the missing ones where they are precached.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = qs_commands::NoParams;
    type Output = Vec<MissingFileFound>;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        _params: qs_commands::NoParams,
    ) -> Result<Outcome<Vec<MissingFileFound>, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        workbench.set_game_base(preview.game_base_path(workbench.played_game()));
        let root = workbench.root().map_or_default(Path::to_path_buf);
        let found = workbench
            .missing_files()
            .iter()
            .map(|missing| MissingFileFound {
                file: missing.file.clone(),
                at: missing.at(&root),
            })
            .collect();
        Ok(Outcome::outside_history(found))
    }
}
