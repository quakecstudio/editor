// SPDX-License-Identifier: GPL-3.0-or-later

//! Starting a game: the project built, its files placed, the host launched on them.

use std::path::PathBuf;

use qc_ide::Precached;
use qc_progs::{Game, OpcodeSet};
use qc_project::Loader;
use qs_commands::{Command, Outcome, Precondition};
use qs_engine::{LaunchSpec, RunRoot, locate_host, prepare_run_root};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::commands::PreviewStatus;
use super::error::PreviewError;
use super::game_folders::game_base;
use super::game_options::GameOptions;
use super::program::{BuiltProgram, refuse_another_game};
use super::run_files::{level_name, place_project_assets, place_project_map};
use super::{GameStart, HasPreview, Host, Live, PlayState, Played, Preview, Step};
use crate::Workbench;
use crate::precaches::MissingFileFound;

/// The host's words that run a program with `opcodes`: none for the game's own, which the host
/// runs without being told.
pub(super) fn opcode_words(opcodes: OpcodeSet) -> Vec<String> {
    match opcodes {
        OpcodeSet::Game => Vec::new(),
        OpcodeSet::Fteqw => vec![LaunchSpec::OPCODES.to_owned(), opcodes.name().to_owned()],
    }
}

impl Preview {
    /// Builds the open project and starts the host on its first program, on `map` or the
    /// host's own first map, playing the game `game` names; a host already running is stopped
    /// first.
    ///
    /// # Errors
    ///
    /// [`PreviewError`] when the project does not build, no game is found, the run root
    /// cannot be made or the host does not start.
    pub fn play<L: Loader>(
        &mut self,
        workbench: &mut Workbench<L>,
        map: Option<String>,
        game: GameOptions,
    ) -> Result<(), PreviewError> {
        let map = map.map(|given| level_name(&given, workbench.root()));
        let built = self.checked_build(workbench)?;
        // P6-44: a map the project compiled is read from where the game reads maps.
        if let Some(name) = &map {
            let beside = workbench.beside_open_map(name);
            let placed =
                place_project_map(&built.project, &built.mod_name, name, beside.as_deref());
            self.noted(placed)?;
        }
        self.play_built(built, map, GameStart::Running, game)
    }

    /// Builds the open project to play, its error said in the window (L-150), and keeps the
    /// files it precaches that are in neither the project nor the game (QCD-7.124). id's engine
    /// stops only when a missing model's precache runs, so Play still starts.
    pub(crate) fn checked_build<L: Loader>(
        &mut self,
        workbench: &mut Workbench<L>,
    ) -> Result<BuiltProgram, PreviewError> {
        workbench.set_game_base(self.game_base_path(workbench.played_game()));
        self.missing.clear();
        let built = workbench.built_program();
        let built = self.noted(built)?;
        for file in workbench.missing_files() {
            let at = file.at(&built.project);
            self.missing.push((
                file.kind,
                MissingFileFound {
                    file: file.file,
                    at,
                },
            ));
        }
        Ok(built)
    }

    /// `result`, its error said on the toolbar and in the console first (L-150): a Play that
    /// fails shows why in the window, whoever asked for it, and with the call that precaches
    /// the file when the failure names one the game lacks (L-151).
    pub(super) fn noted<T>(&mut self, result: Result<T, PreviewError>) -> Result<T, PreviewError> {
        let result = result.map_err(|failure| {
            let named = failure.to_string();
            let Some((_, found)) = self
                .missing
                .iter()
                .find(|(_, found)| named.contains(&found.file))
            else {
                return failure;
            };
            PreviewError::Precached {
                failure: Box::new(failure),
                file: found.file.clone(),
                at: found.at.clone(),
            }
        });
        if let Err(error) = &result {
            let said = format!("Play failed: {error}");
            self.push_line(&said, "error");
            self.status = Some(said);
        }
        result
    }

    /// Starts the host on the program `built` gives, the project, its program and its mod
    /// folder, on `map` or the host's own first map, running or paused as `start` says and
    /// playing the game `game` names; a host already running is stopped first. Options that do
    /// not make a game are refused before anything is built or stopped.
    pub(crate) fn play_built(
        &mut self,
        built: BuiltProgram,
        map: Option<String>,
        start: GameStart,
        game: GameOptions,
    ) -> Result<(), PreviewError> {
        let started = self.start_built(built, map, start, game);
        self.noted(started)
    }

    /// [`Self::play_built`], before its error is said.
    fn start_built(
        &mut self,
        built: BuiltProgram,
        map: Option<String>,
        start: GameStart,
        game: GameOptions,
    ) -> Result<(), PreviewError> {
        let mut words = game.host_words().map_err(PreviewError::GameOptions)?;
        let BuiltProgram {
            project,
            progs,
            mod_name,
            base: built_on,
            flavour,
            game: plays,
            opcodes,
        } = built;
        words.extend(opcode_words(opcodes));
        refuse_another_game(&progs, plays)?;
        self.stop();
        place_project_assets(&project, &mod_name, map.as_deref())?;
        // ADR-0008: the project's own game, the rerelease's files for a rerelease project.
        let folder = self.game_folder(flavour.title());
        let (base, flavour) = game_base(folder, flavour, built_on.as_deref())?;
        self.flavour = flavour;
        let run_root = prepare_run_root(&project, flavour, &base, &mod_name, built_on.as_deref())
            .map_err(PreviewError::RunRoot)?;
        self.launch(
            run_root,
            (map, start),
            words,
            (plays, Played::Project),
            &mod_name,
        )?;
        if let Some(live) = &mut self.live {
            live.opcodes = opcodes;
        }
        let sounds: Vec<String> = self
            .missing
            .iter()
            .filter(|(kind, _)| *kind == Precached::Sound)
            .map(|(_, found)| {
                format!(
                    "{} is in neither the project nor the game: {} precaches it",
                    found.file, found.at
                )
            })
            .collect();
        for said in sounds {
            self.push_line(&said, "warning");
        }
        self.set_breakpoints();
        self.refresh()
    }

    /// Starts the host in `run_root` on the map, or the host's own first map, running or
    /// paused as the start says, with `words` after the configured extra words, playing the
    /// game `plays`; the status then says it plays `name`. A host already running must have
    /// been stopped.
    pub(super) fn launch(
        &mut self,
        run_root: RunRoot,
        (map, start): (Option<String>, GameStart),
        words: Vec<String>,
        (plays, played): (Game, Played),
        name: &str,
    ) -> Result<(), PreviewError> {
        // A game embedded in the app's window needs no host program.
        let embeds = self.embedded.as_ref().is_some_and(|host| host.shows());
        let host = if embeds {
            PathBuf::new()
        } else {
            locate_host(self.config.host.as_deref(), &self.config.app)
                .map_err(PreviewError::Launch)?
        };
        let mut extra = self.config.extra.clone();
        extra.extend(words);
        // QW-1.2, H2-1: the host plays the game `plays`, the project's or the install's.
        extra.extend([LaunchSpec::DEFINITION.to_owned(), plays.name().to_owned()]);
        if start == GameStart::Paused {
            extra.push(LaunchSpec::PAUSED.to_owned());
        }
        // The window opens where it docks; `window/place` then sets its frame exactly.
        if let Some(frame) = self.dock.0.filter(|_| !embeds) {
            let at = frame.placement();
            extra.extend(["--position", &at.x.to_string(), &at.y.to_string()].map(str::to_owned));
            extra.extend(
                ["--size", &at.width.to_string(), &at.height.to_string()].map(str::to_owned),
            );
        }
        self.dock.1 = None;
        // H2-27.15: Hexen II with no map and a window opens at its menu, no level running.
        let opens_at_menu = match plays {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        let at_menu = opens_at_menu
            && map.is_none()
            && !extra.iter().any(|word| word == LaunchSpec::HEADLESS);
        let spec = LaunchSpec {
            host,
            run_root,
            map,
            socket: socket_path(),
            extra,
        };
        let (client, host) = match self.embedded.as_mut().filter(|_| embeds) {
            Some(embedded) => {
                let client = embedded
                    .start(&spec, "QuakeC Studio")
                    .map_err(PreviewError::Launch)?;
                (client, Host::Embedded)
            }
            None => {
                let running = spec.launch("QuakeC Studio").map_err(PreviewError::Launch)?;
                (running.client, Host::Process(running.child))
            }
        };
        self.live = Some(Live {
            client,
            host,
            played,
            opcodes: OpcodeSet::Game,
            map: None,
            classnames: Vec::new(),
            step: Step::Unchecked,
            edits: 0,
        });
        self.state = match start {
            GameStart::Running => PlayState::Playing,
            GameStart::Paused => PlayState::Paused,
        };
        self.status = Some(if at_menu {
            format!(
                "Playing {name}: Hexen II is at its menu with no level; \
                 start a new game from it, or give Play a map"
            )
        } else {
            format!("Playing {name}")
        });
        self.console.clear();
        Ok(())
    }
}

/// A socket or pipe name of this process's own.
pub(super) fn socket_path() -> PathBuf {
    let name = format!("quakec-studio-{}", std::process::id());
    if cfg!(windows) {
        PathBuf::from(format!(r"\\.\pipe\{name}"))
    } else {
        std::env::temp_dir().join(format!("{name}.sock"))
    }
}

/// The id of the command that builds the project and starts the game.
pub const PLAY: &str = "preview.play";

/// The parameters of `preview.play`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayParams {
    /// The map to start on, by its name as the game's `map` command takes it (`e1m1`, or
    /// `sub/e1m1` for `maps/sub/e1m1.bsp`); or the path of a `.map` or `.bsp` under the project's
    /// `maps` folder, which is played by its name. The host's own first map when absent.
    #[serde(default)]
    pub map: Option<String>,
    /// The game: single player, coop or deathmatch, the players on this machine and the bots;
    /// the one `preview.set_game` chose when absent, single player with no bots until then.
    #[serde(default)]
    pub game: Option<GameOptions>,
    /// The module to build and run, now and the next times you press Play. When not given,
    /// `project.choose_module`'s choice is used, or else the first module that builds.
    #[serde(default)]
    pub module: Option<String>,
}

/// `preview.play`: builds the project and starts the game on it.
pub(super) struct PlayCommand;

impl<C: HasPreview + 'static> Command<C> for PlayCommand {
    const ID: &'static str = PLAY;
    const SUMMARY: &'static str = "Builds the open project and starts the preview host on its \
        program, stopping a game already running.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = PlayParams;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        PlayParams { map, game, module }: PlayParams,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        if module.is_some() {
            workbench
                .choose_module(module)
                .map_err(PreviewError::Build)?;
        }
        let game = game.unwrap_or_else(|| workbench.game());
        preview.play(workbench, map, game)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}
