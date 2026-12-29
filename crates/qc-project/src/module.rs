// SPDX-License-Identifier: GPL-3.0-or-later

//! A module: one program of a project.

use std::path::{Path, PathBuf};

use qc_lexer::Code;
use qc_preproc::{GmqccConfig, Loader, normalize};
use qc_progs::Game;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::dialect::{Dialect, Target};
use super::graph::{Define, Diagnostic, FileGraph};

/// The extension of Hexen II's QuakeC, HexenC, whose files make a module Hexen II's (PRJ-3.15).
const HEXEN_C: &str = "hc";

/// The server QuakeC output file's name (PRJ-3.7).
pub(crate) const PRJ_SSQC_OUTPUT: &str = "progs.dat";

/// The client QuakeC output file's name (PRJ-3.7).
pub(crate) const PRJ_CSQC_OUTPUT: &str = "csprogs.dat";

/// The menu QuakeC output file's name (PRJ-3.7).
pub(crate) const PRJ_MENUQC_OUTPUT: &str = "menu.dat";

/// What a module is (PRJ-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ModuleKind {
    /// Server QuakeC.
    Ssqc,
    /// Client QuakeC.
    Csqc,
    /// Menu QuakeC.
    Menuqc,
}

impl ModuleKind {
    /// The kind as `quakec.toml` writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ssqc => "ssqc",
            Self::Csqc => "csqc",
            Self::Menuqc => "menuqc",
        }
    }

    /// The output file name of this kind in `game` (PRJ-3.7): server QuakeC's the first
    /// program file the game's server tries (QW-1.1).
    #[must_use]
    pub(crate) fn output_file(self, game: Game) -> &'static str {
        match self {
            Self::Ssqc => game
                .progs_files()
                .first()
                .copied()
                .unwrap_or(PRJ_SSQC_OUTPUT),
            Self::Csqc => PRJ_CSQC_OUTPUT,
            Self::Menuqc => PRJ_MENUQC_OUTPUT,
        }
    }

    /// The kind a bare project gives a module that declares `output` (PRJ-3.3).
    #[must_use]
    pub(crate) fn from_declared_output(output: Option<&Path>) -> Self {
        let name = output
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().to_ascii_lowercase());
        match name.as_deref() {
            Some(PRJ_CSQC_OUTPUT) => Self::Csqc,
            Some(PRJ_MENUQC_OUTPUT) => Self::Menuqc,
            _ => Self::Ssqc,
        }
    }
}

/// One program of a project (PRJ-3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// Its name, unique in the project (PRJ-2.4, PRJ-1.4).
    pub name: String,
    /// What it is.
    pub kind: ModuleKind,
    /// Its `progs.src` or root source file.
    pub src: PathBuf,
    /// Its dialect.
    pub dialect: Dialect,
    /// Its target engine.
    pub target: Target,
    /// Where the IDE writes it (PRJ-3.7).
    pub output: PathBuf,
    /// The game `quakec.toml` names for it (PRJ-2.21); none when it names none, and in a bare
    /// project.
    pub game: Option<Game>,
    /// Macros defined before its first file.
    pub defines: Vec<Define>,
    /// Directories searched for included files, after the including file's own.
    pub include_dirs: Vec<PathBuf>,
    /// Names whose value only [`Self::defines`] sets, which no `#define` or `#undef` in its
    /// files changes (PRJ-5.19).
    pub fixed: Vec<String>,
    /// The compiler's command line options it is built with, after those `-D` and `-I` gave to
    /// [`Self::defines`] and [`Self::include_dirs`] (PRJ-2.18).
    pub options: Vec<String>,
    /// The files it compiles, in order.
    pub graph: FileGraph,
    /// Under GMQCC, each settings file it looks for or reads (PRJ-2.19): editing one changes
    /// its options.
    pub settings_files: Vec<PathBuf>,
}

impl Module {
    /// The game it is stated to be for (PRJ-3.15): its own `game` (PRJ-2.21); else `project`,
    /// the project's `game` (PRJ-2.24); else what its own files say.
    #[must_use]
    pub fn stated_game(&self, project: Option<Game>) -> Option<Game> {
        self.game.or(project).or_else(|| self.files_game())
    }

    /// The game its own files say it is for (PRJ-3.15): QuakeWorld when its output, or the output
    /// its `progs.src` declares, is the file QuakeWorld's server loads, `qwprogs.dat` (QW-1.1);
    /// else Hexen II when it compiles HexenC, files named `.hc` (H2-1); `None` when neither says,
    /// which leaves its built program's header to say.
    fn files_game(&self) -> Option<Game> {
        let quake_world = Game::QuakeWorld.progs_files().first();
        let named_quake_world = |path: &Path| {
            path.file_name()
                .zip(quake_world)
                .is_some_and(|(name, first)| name.eq_ignore_ascii_case(first))
        };
        if named_quake_world(&self.output)
            || self
                .graph
                .declared_output
                .as_deref()
                .is_some_and(named_quake_world)
        {
            return Some(Game::QuakeWorld);
        }
        let hexen_c = self.graph.files.iter().any(|file| {
            file.path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case(HEXEN_C))
        });
        hexen_c.then_some(Game::Hexen2)
    }

    /// GMQ-35, PRJ-2.19: under GMQCC, the settings file GMQCC reads in its source's directory,
    /// where it runs, after its command line: each setting an option after the module's own, and
    /// GMQCC's message of the file a warning at its line.
    pub(super) fn read_gmqcc_config<L: Loader>(&mut self, loader: &mut L) {
        if self.dialect != Dialect::Gmqcc {
            return;
        }
        let dir = self
            .src
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .to_path_buf();
        let mut looked = Vec::new();
        let found = GmqccConfig::file_of(&self.options)
            .into_iter()
            .find_map(|name| {
                let path = normalize(&dir.join(&name));
                let text = loader.load(&path);
                looked.push(path);
                Some((name, text.ok()?))
            });
        let Some((name, text)) = found else {
            self.settings_files = looked;
            return;
        };
        let mut open = |file: &str| {
            let path = normalize(&dir.join(file));
            let text = loader.load(&path).ok();
            looked.push(path);
            text
        };
        let config = GmqccConfig::read(&name, &text, &mut open);
        self.settings_files = looked;
        self.options.extend(config.options);
        if let Some(message) = config.message {
            self.graph.diagnostics.push(Diagnostic {
                code: Code::W0403,
                message: message.text,
                file: normalize(&dir.join(message.file)),
                line: u32::try_from(message.line).unwrap_or(u32::MAX),
            });
        }
    }
}
