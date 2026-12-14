// SPDX-License-Identifier: GPL-3.0-or-later

//! Which game each module of the open project plays (L-182): the names the editor shows and
//! `project.info` answers, where each module's game comes from, and `project.state_games`,
//! which writes the games the user confirms into `quakec.toml` (PRJ-2.23).

use std::path::PathBuf;

use qc_engines::Engine;
pub use qc_ide::GameSource;
use qc_progs::Game;
use qs_bsp::BspFormat;
use qs_commands::{Command, Outcome, Precondition, RegisterError, Registry};
use qs_engine::Flavour;
use qs_map_edit::MapGame;
use qs_map_gen::Roster;
use qs_vfs::{GameEdition, Hexen2Edition, MissionPack};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::tools::DialectName;
use crate::{HasWorkbench, WorkbenchError};

/// The id of the command that writes modules' games into `quakec.toml`.
pub const STATE_GAMES: &str = "project.state_games";

/// The game a module plays, as the editor names it to the user (L-182). The order is which
/// game a set of modules plays when they differ (PRJ-3.16): the greatest of theirs, Hexen II
/// over the rerelease over QuakeWorld over Quake.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub enum GameName {
    /// Quake, played on the original game's data.
    #[serde(rename = "quake")]
    Quake,
    /// QuakeWorld (QW-1).
    #[serde(rename = "quakeworld")]
    QuakeWorld,
    /// Quake built for the 2021 rerelease's engine (ENG-8).
    #[serde(rename = "quake_rerelease")]
    QuakeRerelease,
    /// Hexen II (H2-1).
    #[serde(rename = "hexen2")]
    Hexen2,
}

impl GameName {
    /// The game of a module checked against `engine` (ENGT-3.15).
    #[must_use]
    pub const fn of(engine: Engine) -> Self {
        match engine {
            Engine::Kex => Self::QuakeRerelease,
            Engine::QuakeWorld => Self::QuakeWorld,
            Engine::Hexen2 => Self::Hexen2,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::VkQuake
            | Engine::Fteqw
            | Engine::DarkPlaces => Self::Quake,
        }
    }

    /// The game data it plays over: the original's for Quake and QuakeWorld.
    #[must_use]
    pub const fn flavour(self) -> Flavour {
        match self {
            Self::Quake | Self::QuakeWorld => Flavour::Original,
            Self::QuakeRerelease => Flavour::Rerelease,
            Self::Hexen2 => Flavour::Hexen2,
        }
    }

    /// The edition the editor spawns a map of it in, with no install read (H2-31.5): Hexen
    /// II's full game, `registered` 1 (H2-8.7), so its registered precaches run (H2-4.8), as
    /// they must for the classes a level made for it holds (H2-30.2); for the others the
    /// engine's default.
    #[must_use]
    pub fn spawned_edition(self) -> GameEdition {
        match self {
            Self::Quake | Self::QuakeRerelease | Self::QuakeWorld => GameEdition::default(),
            Self::Hexen2 => GameEdition::Hexen2 {
                edition: Hexen2Edition::Registered,
                mission_pack: MissionPack::Absent,
            },
        }
    }

    /// What the editor calls it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Quake => "Quake",
            Self::QuakeRerelease => "Quake rerelease",
            Self::QuakeWorld => "QuakeWorld",
            Self::Hexen2 => "Hexen II",
        }
    }
}

impl MapGame for GameName {
    fn maps(self) -> BspFormat {
        match self {
            Self::Quake | Self::QuakeRerelease | Self::QuakeWorld => BspFormat::Quake,
            Self::Hexen2 => BspFormat::Hexen2,
        }
    }

    fn roster(self) -> Roster {
        match self {
            Self::Quake | Self::QuakeRerelease | Self::QuakeWorld => Roster::Quake,
            Self::Hexen2 => Roster::Hexen2,
        }
    }
}

/// A game `quakec.toml` can state (PRJ-2.21): its `game` key's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum StatedGame {
    /// `quake`.
    #[serde(rename = "quake")]
    Quake,
    /// `quakeworld`.
    #[serde(rename = "quakeworld")]
    QuakeWorld,
    /// `hexen2`.
    #[serde(rename = "hexen2")]
    Hexen2,
}

impl StatedGame {
    /// Every game, in the order the editor offers them.
    pub const ALL: [Self; 3] = [Self::Quake, Self::QuakeWorld, Self::Hexen2];

    /// The game a module guessed to play `name` is stated as: the rerelease is Quake's.
    #[must_use]
    pub const fn of(name: GameName) -> Self {
        match name {
            GameName::Quake | GameName::QuakeRerelease => Self::Quake,
            GameName::QuakeWorld => Self::QuakeWorld,
            GameName::Hexen2 => Self::Hexen2,
        }
    }

    /// The game the programs run in.
    #[must_use]
    pub const fn game(self) -> Game {
        match self {
            Self::Quake => Game::Quake,
            Self::QuakeWorld => Game::QuakeWorld,
            Self::Hexen2 => Game::Hexen2,
        }
    }

    /// What the editor calls it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Quake => GameName::Quake.label(),
            Self::QuakeWorld => GameName::QuakeWorld.label(),
            Self::Hexen2 => GameName::Hexen2.label(),
        }
    }
}

/// One module's game to write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModuleGameChoice {
    /// The module, by name (PRJ-2.4).
    pub module: String,
    /// Its game.
    pub game: StatedGame,
}

/// The parameters of `project.state_games`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StateGamesParams {
    /// The modules whose games to write.
    pub games: Vec<ModuleGameChoice>,
    /// The project's dialect to write with them (PRJ-2.25); the file keeps its own when not
    /// given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialect: Option<DialectName>,
}

/// One module of the open project and the game it plays, as the toolbar's picker shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleGame {
    /// The module's name (PRJ-2.4).
    pub name: String,
    /// The game it plays.
    pub game: GameName,
    /// Where that game comes from.
    pub from: GameSource,
}

impl ModuleGame {
    /// What the picker calls it: its name and its game, and that the game is a guess when
    /// quakec.toml does not state it.
    #[must_use]
    pub fn label(&self) -> String {
        if self.from.is_guess() {
            format!("{} - {} (guessed)", self.name, self.game.label())
        } else {
            format!("{} - {}", self.name, self.game.label())
        }
    }
}

impl<L: qc_project::Loader> crate::Workbench<L> {
    /// The open project's modules, in the order declared, each with the game it plays.
    #[must_use]
    pub fn module_games(&self) -> Vec<ModuleGame> {
        self.host
            .module_games()
            .map(|(name, engine, source)| ModuleGame {
                name: name.to_owned(),
                game: GameName::of(engine),
                from: source,
            })
            .collect()
    }

    /// Writes `games` into the open project's `quakec.toml` (PRJ-2.23), with `dialect` as the
    /// project's (PRJ-2.25), making one for a bare project, and reads the project again; returns
    /// the file written.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoProject`] with no project open; [`WorkbenchError::UnknownModule`]
    /// for a module it does not have; [`WorkbenchError::UnsavedChanges`] while `quakec.toml`
    /// has unsaved changes, which writing it would save unasked;
    /// [`WorkbenchError::Stating`] when its text does not declare the project's modules;
    /// [`WorkbenchError::Save`] when it cannot be written; and [`WorkbenchError::Project`]
    /// when the project does not open.
    pub fn state_games(
        &mut self,
        games: &[ModuleGameChoice],
        dialect: Option<DialectName>,
    ) -> Result<PathBuf, WorkbenchError> {
        let games: Vec<(String, Game)> = games
            .iter()
            .map(|choice| (choice.module.clone(), choice.game.game()))
            .collect();
        let (path, text) = self
            .host
            .stating_games(&games, dialect.map(DialectName::dialect))
            .map_err(|error| match error {
                qc_ide::StateGamesError::NoProject => WorkbenchError::NoProject,
                qc_ide::StateGamesError::Project(error) => WorkbenchError::Project(error),
                qc_ide::StateGamesError::Games(qc_project::StatingError::UnknownModule {
                    name,
                    modules,
                }) => WorkbenchError::UnknownModule { name, modules },
                qc_ide::StateGamesError::Games(error) => WorkbenchError::Stating(error),
            })?;
        if self.unsaved.contains(&path) {
            return Err(WorkbenchError::UnsavedChanges { paths: vec![path] });
        }
        std::fs::write(&path, text).map_err(|error| WorkbenchError::Save {
            path: path.clone(),
            error,
        })?;
        self.disk_changed()?;
        Ok(path)
    }
}

/// `project.state_games`: writes modules' games into `quakec.toml` (PRJ-2.23).
struct StateGamesCommand;

impl<C: HasWorkbench + 'static> Command<C> for StateGamesCommand {
    const ID: &'static str = STATE_GAMES;
    const SUMMARY: &'static str = "Writes the game of each module named into the open \
        project's quakec.toml (quake, quakeworld or hexen2), so it is stated, not guessed, and \
        the project's dialect when one is given; a project with no quakec.toml gets one \
        declaring its modules. Answers the file written.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = StateGamesParams;
    type Output = PathBuf;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: StateGamesParams,
    ) -> Result<Outcome<PathBuf, C>, WorkbenchError> {
        let written = context
            .workbench()
            .state_games(&params.games, params.dialect)?;
        Ok(Outcome::outside_history(written))
    }
}

/// Registers `project.state_games`.
///
/// # Errors
///
/// [`RegisterError`] when its id is taken.
pub(crate) fn register_games<C: HasWorkbench + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(StateGamesCommand)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        reason = "test code: a failed unwrap or index is a failed test"
    )]

    use std::path::{Path, PathBuf};

    use qc_project::FsLoader;
    use qs_commands::{Registry, Session};
    use serde_json::{Value, json};

    use super::{GameName, GameSource, STATE_GAMES, StatedGame};
    use crate::tools::{CHOOSE_MODULE, PROJECT_INFO};
    use crate::{Config, OPEN_PROJECT, Workbench, WorkbenchError, register};

    /// A project folder on disk holding `files`, opened in a session.
    fn opened(name: &str, files: &[(&str, &str)]) -> (PathBuf, Session<Workbench<FsLoader>>) {
        let root = std::env::temp_dir().join(format!("qs-wb-games-{name}-{}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for (file, text) in files {
            std::fs::write(root.join(file), text).unwrap();
        }
        let mut registry = Registry::new();
        register(&mut registry).unwrap();
        let mut session = Session::new(Workbench::new(FsLoader, Config::default()), registry);
        session
            .execute(OPEN_PROJECT, json!({ "path": root }))
            .unwrap();
        (root, session)
    }

    fn games(session: &mut Session<Workbench<FsLoader>>) -> Vec<(Value, Value)> {
        let info = session.execute(PROJECT_INFO, json!({})).unwrap();
        info["modules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|module| (module["game"].clone(), module["game_from"].clone()))
            .collect()
    }

    // spec H2-31.5: with no install read, a Hexen II map spawns as the full game, `registered`
    // 1 and `oem` 0, and a Quake map with the engine's default edition
    #[test]
    fn a_hexen2_map_spawns_as_the_full_game() {
        let settings = |game: GameName| game.spawned_edition().settings();
        assert!(
            settings(GameName::Hexen2).contains(&("registered", "1")),
            "{:?}",
            settings(GameName::Hexen2)
        );
        assert!(settings(GameName::Hexen2).contains(&("oem", "0")));
        for game in [
            GameName::Quake,
            GameName::QuakeRerelease,
            GameName::QuakeWorld,
        ] {
            assert_eq!(game.spawned_edition(), qs_vfs::GameEdition::default());
        }
    }

    // spec PRJ-3.15: project.info names each module's game and whether quakec.toml states it or
    // it is guessed
    #[test]
    fn each_module_names_its_game_and_whether_it_is_guessed() {
        let manifest = "[[module]]\nname = \"nq\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
                        target = \"rerelease\"\n\n\
                        [[module]]\nname = \"qw\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
                        output = \"qwprogs.dat\"\n\n\
                        [[module]]\nname = \"h2\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
                        game = \"hexen2\"\n";
        let (root, mut session) = opened(
            "info",
            &[
                ("quakec.toml", manifest),
                ("progs.src", "progs.dat\na.qc\n"),
                ("a.qc", ""),
            ],
        );
        assert_eq!(
            games(&mut session),
            [
                (json!("quake_rerelease"), json!("built")),
                (json!("quakeworld"), json!("files")),
                (json!("hexen2"), json!("written")),
            ]
        );
        let labels: Vec<String> = session
            .context()
            .module_games()
            .iter()
            .map(super::ModuleGame::label)
            .collect();
        assert_eq!(
            labels,
            [
                "nq - Quake rerelease (guessed)",
                "qw - QuakeWorld (guessed)",
                "h2 - Hexen II",
            ]
        );
        // spec PRJ-3.13: the game played is the first module's while none is chosen, then the
        // chosen module's.
        assert_eq!(session.context().played_game(), GameName::QuakeRerelease);
        session
            .execute(CHOOSE_MODULE, json!({ "module": "h2" }))
            .unwrap();
        assert_eq!(session.context().played_game(), GameName::Hexen2);
        let _gone = std::fs::remove_dir_all(root);
    }

    // spec PRJ-2.23: project.state_games writes a bare project's quakec.toml, the project is
    // read again with its game stated, and the module chosen stays chosen
    #[test]
    fn a_bare_projects_game_is_written_and_read_again() {
        let (root, mut session) = opened(
            "bare",
            &[("progs.src", "qwprogs.dat\na.qc\n"), ("a.qc", "")],
        );
        assert_eq!(games(&mut session), [(json!("quakeworld"), json!("files"))]);
        session
            .execute(CHOOSE_MODULE, json!({ "module": "progs" }))
            .unwrap();
        let written = session
            .execute(
                STATE_GAMES,
                json!({ "games": [{ "module": "progs", "game": "quakeworld" }] }),
            )
            .unwrap();
        assert_eq!(
            Path::new(written.as_str().unwrap()),
            root.join("quakec.toml")
        );
        assert!(
            std::fs::read_to_string(root.join("quakec.toml"))
                .unwrap()
                .contains("game = \"quakeworld\"")
        );
        assert_eq!(
            games(&mut session),
            [(json!("quakeworld"), json!("written"))]
        );
        assert_eq!(session.context().module(), Some("progs"));
        let _gone = std::fs::remove_dir_all(root);
    }

    // spec PRJ-2.23: no game is written for a module the project lacks, nor into a quakec.toml
    // with unsaved changes, which writing would save unasked
    #[test]
    fn state_games_refuses_an_unknown_module_and_unsaved_changes() {
        let manifest = "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
        let (root, _) = opened(
            "refused",
            &[
                ("quakec.toml", manifest),
                ("progs.src", "progs.dat\na.qc\n"),
                ("a.qc", ""),
            ],
        );
        let mut workbench = Workbench::new(FsLoader, Config::default());
        workbench.open_project(&root).unwrap();
        let quake = |module: &str| super::ModuleGameChoice {
            module: module.to_owned(),
            game: StatedGame::Quake,
        };
        let error = workbench.state_games(&[quake("lan")], None).unwrap_err();
        assert!(
            matches!(error, WorkbenchError::UnknownModule { ref name, .. } if name == "lan"),
            "{error:?}"
        );
        let file = root.join("quakec.toml");
        workbench
            .update(&file, format!("# mine\n{manifest}").into_bytes())
            .unwrap();
        let error = workbench.state_games(&[quake("ssqc")], None).unwrap_err();
        assert!(
            matches!(error, WorkbenchError::UnsavedChanges { ref paths } if paths == std::slice::from_ref(&file)),
            "{error:?}"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), manifest);
        let _gone = std::fs::remove_dir_all(root);
    }

    // No spec statement: L-182, the names the editor gives each game, and the game each stands
    // for in quakec.toml
    #[test]
    fn each_game_has_its_name_and_its_key() {
        use qc_engines::Engine;
        let named: Vec<_> = Engine::ALL
            .iter()
            .map(|engine| GameName::of(*engine).label())
            .collect();
        assert_eq!(
            named,
            [
                "Quake",
                "Quake",
                "Quake",
                "Quake",
                "Quake",
                "Quake",
                "Quake rerelease",
                "QuakeWorld",
                "Hexen II"
            ]
        );
        let stated: Vec<_> = [
            GameName::Quake,
            GameName::QuakeRerelease,
            GameName::QuakeWorld,
            GameName::Hexen2,
        ]
        .map(StatedGame::of)
        .map(|game| (game.game().name(), game.label()))
        .to_vec();
        assert_eq!(
            stated,
            [
                ("quake", "Quake"),
                ("quake", "Quake"),
                ("quakeworld", "QuakeWorld"),
                ("hexen2", "Hexen II")
            ]
        );
        assert_eq!(
            StatedGame::ALL.map(StatedGame::label),
            ["Quake", "QuakeWorld", "Hexen II"]
        );
        let guesses: Vec<_> = [
            GameSource::Written,
            GameSource::Files,
            GameSource::Built,
            GameSource::Server,
        ]
        .map(GameSource::is_guess)
        .to_vec();
        assert_eq!(guesses, [false, true, true, true]);
        // spec PRJ-3.16: Hexen II over the rerelease over QuakeWorld over Quake.
        let mut ranked = [
            GameName::Hexen2,
            GameName::Quake,
            GameName::QuakeRerelease,
            GameName::QuakeWorld,
        ];
        ranked.sort_unstable();
        assert_eq!(
            ranked,
            [
                GameName::Quake,
                GameName::QuakeWorld,
                GameName::QuakeRerelease,
                GameName::Hexen2
            ]
        );
    }
}
