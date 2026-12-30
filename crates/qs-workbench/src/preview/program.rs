// SPDX-License-Identifier: GPL-3.0-or-later

//! The project's program as Play finds it built, and the game it plays.

use std::path::{Path, PathBuf};

use qc_ide::ModuleBuild;
use qc_progs::{Game, OpcodeSet};
use qc_project::Loader;
use qs_engine::Flavour;
use qs_sim::debug::resolve;

use super::error::PreviewError;
use super::game_options::GameOptions;
use super::run_files::place_program;
use crate::games::GameName;
use crate::precaches::GameSearchPath;
use crate::{Workbench, WorkbenchError};

/// What Play plays, as the user chose it, and what was read to answer about it.
#[derive(Debug, Default)]
pub(crate) struct PlayChoice {
    /// The module Play builds and runs, when one was chosen (L-152).
    pub(crate) module: Option<String>,
    /// The game Play plays and the open map is checked for (L-86, L-88): single player, coop or
    /// deathmatch, the players and the bots, as `preview.set_game` chose them.
    pub(crate) game: GameOptions,
    /// The base folder of the game Play plays, whose files precaches are looked up in (L-151).
    pub(crate) game_base: Option<PathBuf>,
    /// That game's search path, kept while the game and the project's add-on stay the same.
    pub(crate) search_path: Option<GameSearchPath>,
    /// The program `preview.breakpoint` last looked a line up in (BRIDGE-4.9).
    line_program: Option<LineProgram>,
}

/// The project's server program as [`Workbench::statement_on_line`] last compiled it, and the
/// hash of its files' names and text it was compiled from.
#[derive(Debug)]
struct LineProgram {
    key: u64,
    progs: Vec<u8>,
    lines: Vec<i32>,
}

/// A project built to play: its root, its first program, the mod folder the program is in,
/// the add-on of the game it is built on (PRJ-2.13) and the game it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BuiltProgram {
    pub(crate) project: PathBuf,
    pub(crate) progs: PathBuf,
    pub(crate) mod_name: String,
    pub(crate) base: Option<String>,
    pub(crate) flavour: Flavour,
    pub(crate) game: Game,
    /// The opcodes the program is run with, its module's engine's.
    pub(crate) opcodes: OpcodeSet,
}

impl<L: Loader> Workbench<L> {
    /// Whether the project's server program has a statement on `line` of `file`, as the
    /// running game finds a breakpoint's (BRIDGE-4.9): compiled in memory, nothing written, and
    /// compiled again only once its files' text has changed; `None` when it does not compile, so
    /// cannot tell.
    pub(crate) fn statement_on_line(&mut self, file: &Path, line: u32) -> Option<bool> {
        self.root()?;
        let line = i32::try_from(line).ok()?;
        let name = file.to_string_lossy().replace('\\', "/");
        let mut cached = self.play.line_program.take();
        for module in self.host.project_modules() {
            if module.kind != qc_project::ModuleKind::Ssqc {
                continue;
            }
            let mut hasher = std::hash::DefaultHasher::new();
            for (index, file_name) in module.names.iter().enumerate() {
                std::hash::Hash::hash(file_name, &mut hasher);
                std::hash::Hash::hash(
                    module.db.file_text(qc_sema::FileId::new(index)),
                    &mut hasher,
                );
            }
            let key = std::hash::Hasher::finish(&hasher);
            if cached.as_ref().is_none_or(|program| program.key != key) {
                let names = module.names;
                let compiled = qc_codegen::compile_module(module.db, module.input, |id| {
                    names.get(id.index()).cloned().unwrap_or_default()
                })
                .ok()?;
                cached = Some(LineProgram {
                    key,
                    progs: qc_progs::write(&compiled.progs).ok()?,
                    lines: compiled.lno.lines,
                });
            }
            break;
        }
        let program = cached?;
        let progs =
            qc_progs::Progs::read_with(&program.progs, qc_progs::ReadOptions::UNCHECKED).ok()?;
        let found = resolve(&progs, &program.lines, &name, line).is_some();
        self.play.line_program = Some(program);
        Some(found)
    }

    /// Builds the project; its root, its first program and the mod folder it is in, or why there
    /// is none.
    pub(crate) fn built_program(&mut self) -> Result<BuiltProgram, PreviewError> {
        let project = self
            .root()
            .map(Path::to_path_buf)
            .ok_or(PreviewError::Build(WorkbenchError::NoProject))?;
        // L-152, PRJ-3.13: the module played alone.
        let played = self.played_module();
        let modules = self
            .build_only(played.as_deref())
            .map_err(PreviewError::Build)?;
        let Some(built) = modules.iter().find(|m| m.built) else {
            return Err(PreviewError::NothingBuilt(modules));
        };
        // ADR-0008, PRJ-3.15: the game of the module played, which another module may not be for.
        let played = built.name.clone();
        let flavour = self.flavour_where(|module| module.name == played);
        let game = self.module_game(&played);
        let opcodes = self.module_opcodes(&played);
        // L-173: the game folder is the project's mod, whatever folder the module builds to.
        let mod_name = self
            .host
            .project_mod()
            .map(str::to_owned)
            .ok_or(PreviewError::Build(WorkbenchError::NoProject))?;
        let progs = place_program(&project, &mod_name, &built.output, game)?;
        Ok(BuiltProgram {
            project,
            progs,
            mod_name,
            base: self.host.project_base().map(str::to_owned),
            flavour,
            game,
            opcodes,
        })
    }

    /// The game data the open project plays over (ADR-0008): [`Self::played_game`]'s.
    pub(crate) fn flavour(&self) -> Flavour {
        self.played_game().flavour()
    }

    /// The game the open project plays before it is built (PRJ-3.13, PRJ-3.15): the played
    /// module's, else the first module's, which Play plays when it builds; Quake with no
    /// project.
    #[must_use]
    pub fn played_game(&self) -> GameName {
        let played = self.played_module();
        let mut modules = self.host.module_games();
        let module = match played {
            Some(name) => modules.find(|(module, _, _)| *module == name),
            None => modules.next(),
        };
        module.map_or(GameName::Quake, |(_, engine, _)| GameName::of(engine))
    }

    /// The game data the modules `wanted` is true of play over: [`Self::game_where`]'s.
    pub(crate) fn flavour_where(&mut self, wanted: impl Fn(&ModuleBuild<'_>) -> bool) -> Flavour {
        self.game_where(wanted).flavour()
    }

    /// The game the modules `wanted` is true of play (PRJ-3.15, L-182): Hexen II when one is
    /// Hexen II's, else the rerelease when one is compiled for the rerelease's engine (ENGT-3.5),
    /// else QuakeWorld when one is QuakeWorld's, else Quake.
    pub(crate) fn game_where(&mut self, wanted: impl Fn(&ModuleBuild<'_>) -> bool) -> GameName {
        self.host
            .project_modules()
            .iter()
            .filter(|module| wanted(module))
            .map(|module| GameName::of(module.engine))
            .max()
            .unwrap_or(GameName::Quake)
    }

    /// The folder of the open map when its name is `name`: a BSP beside it is the one a
    /// game on that map plays (P6-44).
    pub(crate) fn beside_open_map(&self, name: &str) -> Option<PathBuf> {
        self.map()
            .filter(|open| open.path().file_stem().is_some_and(|stem| stem == name))
            .and_then(|open| open.path().parent().map(Path::to_path_buf))
    }
}

/// Refuses the program at `progs` when its header names another game's system definitions than
/// `plays`, the game the project is for, rather than letting the host load the base game's
/// program in its place, and when it names no game's, which no engine loads (PRJ-3.19); a file
/// that does not read as a program is the host's to refuse.
pub(crate) fn refuse_another_game(progs: &Path, plays: Game) -> Result<(), PreviewError> {
    let Ok(bytes) = std::fs::read(progs) else {
        return Ok(());
    };
    if qc_progs::Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).is_err() {
        return Ok(());
    }
    match Game::of_program(&bytes) {
        Some(built_for) if built_for != plays => Err(PreviewError::WrongGame {
            program: progs.to_path_buf(),
            built_for,
            plays,
        }),
        Some(_) => Ok(()),
        None => Err(PreviewError::NoSystemDefinitions {
            program: progs.to_path_buf(),
            plays,
        }),
    }
}
