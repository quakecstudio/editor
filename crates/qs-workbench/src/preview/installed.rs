// SPDX-License-Identifier: GPL-3.0-or-later

//! Playing a game installed on this machine with no project (L-247): Quake, its rerelease or
//! Hexen II, the base game or one of the install's game folders, a mission pack, an add-on or
//! a mod. Steam and GOG Galaxy start an owned game in one click, and the rerelease's Add-Ons
//! menu and Quake Injector list an install's game folders and start one; this is that, in the
//! preview host.
//!
//! The host is started with the install's base directory as `-basedir` and the folder as
//! `-game`, as id's engine reads them, so the IDE makes no run root and writes nothing into
//! the install (PLAT-6). The game itself saves into its game folder, as when it is started
//! from its store. Console, Entities and Pause work as in Play; the debugger and a reload,
//! which need the project's source, need the project's game ([`Precondition::ProjectGame`]).

use std::path::PathBuf;

use qc_progs::{Engine, Game, GameProfile, NotPlayed, Progs, ReadOptions};
use qs_commands::{Command, NoParams, Outcome, RegisterError, Registry};
use qs_engine::{MISSION_PACK_OPTION, RunRoot};
use qs_install::{GameBase, GameDir, Install, Release, Title, is_published};
use qs_sim::FteStart;
use qs_vfs::{H2_HEXENWORLD, H2_MISSION_PACK, LoadedFile, StdFs, Vfs, VfsError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::run_files::level_name;
use super::{GameStart, HasPreview, Installs, Played, Preview, PreviewError, PreviewStatus};
use crate::GameOptions;

#[cfg(doc)]
use qs_commands::Precondition;

/// The id of the command that starts an installed game with no project.
pub const PLAY_INSTALLED: &str = "game.play_installed";

/// The id of the command that lists the games installed on this machine.
pub const INSTALLED_GAMES: &str = "game.installed";

/// What a game folder of an install is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FolderKind {
    /// A mission pack or an add-on published with the game, such as `hipnotic` or Hexen II's
    /// `portals` (FS-6.8, H2-9.1).
    AddOn,
    /// Any other folder of a game's files: a mod of loose files or of its own pak.
    Mod,
}

/// A game folder of an install, beside its base game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InstalledFolder {
    /// Its name on disk, as `-game` takes it.
    pub name: String,
    /// Whether it is an add-on or a mod.
    pub kind: FolderKind,
}

/// One game of an install found on this machine, and its game folders.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InstalledGame {
    /// Quake or Hexen II.
    pub title: Title,
    /// Which of the install's games: the original, the rerelease or Hexen II.
    pub release: Release,
    /// The install's folder, as `game.play_installed` takes it.
    pub install: PathBuf,
    /// Its base directory, which the host is given with `-basedir`.
    pub base: PathBuf,
    /// Its game folders, the add-ons first, then the mods, each by name.
    pub folders: Vec<InstalledFolder>,
}

impl InstalledGame {
    /// Every game of every install of Quake and Hexen II on this machine: first the folder
    /// `chosen` for each title (PRJ-3.14), which may be one no store put there (PLAT-8), then
    /// each install the stores' folders hold. An install reached both ways is listed once.
    #[must_use]
    pub fn find(chosen: &Installs) -> Vec<Self> {
        Self::listed(Title::ALL.into_iter().flat_map(|title| {
            chosen
                .of(title)
                .and_then(|folder| title.examine_folder(folder))
                .into_iter()
                .chain(title.find_installs())
        }))
    }

    /// The games of `installs`, in their order, an install whose folder resolves to one
    /// listed before left out.
    fn listed(installs: impl IntoIterator<Item = Install>) -> Vec<Self> {
        let mut roots: Vec<PathBuf> = Vec::new();
        let mut games = Vec::new();
        for install in installs {
            let root =
                std::fs::canonicalize(&install.root).unwrap_or_else(|_| install.root.clone());
            if roots.contains(&root) {
                continue;
            }
            roots.push(root);
            games.extend(Self::of(&install));
        }
        games
    }

    /// Whether a person is offered `engine` for its game folders (ENGT-6.8): it plays a game
    /// that they may hold, by rules of its own.
    #[must_use]
    pub fn offers(&self, engine: Engine) -> bool {
        let games: &[Game] = match self.release {
            Release::Original | Release::Rerelease => &[Game::Quake, Game::QuakeWorld],
            Release::Hexen2 => &[Game::Hexen2],
        };
        games
            .iter()
            .filter_map(|&game| GameProfile::new(game, engine).ok())
            .any(GameProfile::has_own_play)
    }

    /// Each game `install` holds, the original game before the rerelease.
    #[must_use]
    pub fn of(install: &Install) -> Vec<Self> {
        install
            .bases()
            .map(|(release, base)| {
                let mut folders: Vec<InstalledFolder> = base
                    .game_dirs
                    .iter()
                    .filter_map(|dir| {
                        FolderKind::of(install.title, dir).map(|kind| InstalledFolder {
                            name: dir.name.clone(),
                            kind,
                        })
                    })
                    .collect();
                folders.sort_by_key(|folder| folder.kind == FolderKind::Mod);
                Self {
                    title: install.title,
                    release,
                    install: install.root.clone(),
                    base: base.path.clone(),
                    folders,
                }
            })
            .collect()
    }
}

impl FolderKind {
    /// What the game folder `dir` of an install of `title` is: an add-on when its name is
    /// a published add-on's and it holds its pak, or Hexen II's mission pack, else a mod;
    /// `None` for HexenWorld's `hw`, which Hexen II's `-game` adds nothing for (H2-8.9).
    fn of(title: Title, dir: &GameDir) -> Option<Self> {
        let published = match title {
            Title::Quake => is_published(&dir.name) && dir.pak0.is_some(),
            Title::Hexen2 if dir.name.eq_ignore_ascii_case(H2_HEXENWORLD) => return None,
            Title::Hexen2 => dir.name.eq_ignore_ascii_case(H2_MISSION_PACK),
        };
        Some(if published { Self::AddOn } else { Self::Mod })
    }
}

/// The game the host plays for `release`.
const fn game_of(release: Release) -> Game {
    match release {
        Release::Original | Release::Rerelease => Game::Quake,
        Release::Hexen2 => Game::Hexen2,
    }
}

/// What `game.play_installed` starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledPlay {
    /// The install's folder.
    pub install: PathBuf,
    /// Which of its games.
    pub release: Release,
    /// The game folder to play, by name; the base game alone when `None`.
    pub folder: Option<String>,
    /// The map to start on; the host's own first map when `None`.
    pub map: Option<String>,
    /// The engine to play it as; the one its program was made for when `None`.
    pub engine: Option<Engine>,
}

impl InstalledPlay {
    /// The game of the install, its base directory, and the folder asked for as the install
    /// names it on disk, whatever its case (FS-3.7).
    fn resolve(&self) -> Result<(GameBase, Option<GameDir>), PreviewError> {
        let title = self.title();
        let base = title
            .examine_folder(&self.install)
            .and_then(|install| install.base(self.release).cloned())
            .ok_or_else(|| PreviewError::NoGame {
                folder: Some(self.install.clone()),
                title,
            })?;
        let folder = match &self.folder {
            None => None,
            Some(name) => Some(
                base.game_dirs
                    .iter()
                    .filter(|dir| FolderKind::of(title, dir).is_some())
                    .find(|dir| dir.name.eq_ignore_ascii_case(name))
                    .cloned()
                    .ok_or_else(|| PreviewError::NoGameFolder {
                        folder: name.clone(),
                        base: base.path.clone(),
                    })?,
            ),
        };
        Ok((base, folder))
    }

    /// The title of the game it plays.
    const fn title(&self) -> Title {
        match self.release {
            Release::Original | Release::Rerelease => Title::Quake,
            Release::Hexen2 => Title::Hexen2,
        }
    }

    /// The game and engine that `run_root`'s program plays as, `words` naming Hexen II's
    /// mission pack: on the engine asked for, or the one ENGT-6 finds. A program that cannot
    /// be read is the game's own engine's, and the host says why it does not play.
    fn profile(&self, run_root: &RunRoot, words: &[String]) -> Result<GameProfile, NotPlayed> {
        let game = game_of(self.release);
        // ENGT-6.1: with no engine asked for, the program is the one FTEQW finds.
        let engine = self.engine.unwrap_or(Engine::Fteqw);
        let loads =
            GameProfile::new(game, engine).unwrap_or_else(|_| GameProfile::first_of(engine));
        let bytes = self
            .program(loads, run_root, words)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "the program's engine could not be found");
                None
            });
        let progs = bytes
            .as_deref()
            .and_then(|bytes| Progs::read_with(bytes, ReadOptions::UNCHECKED).ok());
        let Some(engine) = self.engine else {
            return Ok(progs.map_or_else(
                || GameProfile::own(game),
                |progs| GameProfile::of_program(game, &progs),
            ));
        };
        // ENGT-6.5: a QuakeWorld mod beside `id1` is QuakeWorld's where the engine plays that.
        progs
            .and_then(|progs| progs.game())
            .and_then(|stated| GameProfile::new(stated, engine).ok())
            .map_or_else(|| GameProfile::new(game, engine), Ok)
    }

    /// The program of `run_root` that the server of `loads` loads (ENGT-6.9); `None` without
    /// one.
    fn program(
        &self,
        loads: GameProfile,
        run_root: &RunRoot,
        words: &[String],
    ) -> Result<Option<Vec<u8>>, VfsError> {
        let base = run_root.path.to_string_lossy();
        let mut args = vec!["-basedir".to_owned(), base.into_owned()];
        args.extend(run_root.game_words());
        args.extend_from_slice(words);
        let vfs = if loads.starts_as_fte() {
            Vfs::fteqw(StdFs, &args, ".")
        } else {
            match self.title() {
                Title::Quake => Vfs::new(StdFs, &args, ".")?,
                Title::Hexen2 => Vfs::hexen2(StdFs, &args, ".")?,
            }
        };
        let map = self.map_name().unwrap_or_default();
        let named = FteStart::new(&vfs, &args).named_program(None);
        let name = vfs.server_progs(loads, &map, named.as_deref());
        Ok(vfs.load(name.as_bytes())?.map(LoadedFile::into_bytes))
    }

    /// The map to start on as the game's `map` command takes it, as Play names it: a name, or
    /// a path under `maps` with its extension, given as the name; `None` when blank.
    fn map_name(&self) -> Option<String> {
        self.map
            .as_deref()
            .map(str::trim)
            .filter(|map| !map.is_empty())
            .map(|map| level_name(map, None))
    }
}

impl Preview {
    /// Starts the host on `play`'s install, its base directory as `-basedir` and its folder as
    /// `-game`, playing the game `game` names; a host already running is stopped first. Nothing
    /// is built, and nothing is written into the install (PLAT-6).
    ///
    /// # Errors
    ///
    /// [`PreviewError::NoGame`] when the install holds no game of the release,
    /// [`PreviewError::NoGameFolder`] when it has no folder of the name,
    /// [`PreviewError::NotPlayed`] when the engine asked for does not play the game, and the
    /// errors of a launch.
    pub fn play_installed(
        &mut self,
        play: &InstalledPlay,
        game: GameOptions,
    ) -> Result<(), PreviewError> {
        // A failure names no file a project precaches.
        self.missing.clear();
        let started = self.start_installed(play, game);
        self.noted(started)
    }

    /// [`Self::play_installed`], before its error is said.
    fn start_installed(
        &mut self,
        play: &InstalledPlay,
        game: GameOptions,
    ) -> Result<(), PreviewError> {
        let mut words = game.host_words().map_err(PreviewError::GameOptions)?;
        let (base, folder) = play.resolve()?;
        let plays = game_of(play.release);
        let name = folder
            .as_ref()
            .map_or_else(|| play.title().name().to_owned(), |dir| dir.name.clone());
        // H2-8.8: Hexen II's mission pack is added with `-portals`, not `-game`.
        let game_dir = match (plays, folder) {
            (Game::Hexen2, Some(dir)) if dir.name.eq_ignore_ascii_case(H2_MISSION_PACK) => {
                words.push(MISSION_PACK_OPTION.to_owned());
                None
            }
            (_, dir) => dir.map(|dir| dir.name),
        };
        let run_root = RunRoot {
            path: base.path,
            game: game_dir,
            base: None,
            kpf: None,
        };
        let profile = play
            .profile(&run_root, &words)
            .map_err(PreviewError::NotPlayed)?;
        self.stop();
        self.launch(
            run_root,
            (play.map_name(), GameStart::Running),
            words,
            (profile, Played::Install),
            &format!("{name} on the {} engine", profile.engine().name()),
        )?;
        self.refresh()
    }
}

/// The parameters of `game.play_installed`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayInstalledParams {
    /// The install's folder, as `game.installed` lists it.
    pub install: PathBuf,
    /// Which of its games: `original`, `rerelease` or `hexen2`.
    pub release: Release,
    /// The game folder to play, by name: a mission pack, an add-on or a mod. The base game
    /// alone when absent.
    #[serde(default)]
    pub folder: Option<String>,
    /// The map to start on, by its name as the game's `map` command takes it. The host's own
    /// first map when absent.
    #[serde(default)]
    pub map: Option<String>,
    /// The engine to play it as, by its id, such as `fteqw`. When absent, a mod whose program
    /// only FTEQW plays has FTEQW, and any other the engine of the game its program is for.
    /// `quakespasm`, `ironwail`, `darkplaces` and `kex` play as `vanilla` does.
    #[serde(default)]
    pub engine: Option<Engine>,
    /// The game: single player, coop or deathmatch, the players on this machine and the bots;
    /// the one `preview.set_game` chose when absent.
    #[serde(default)]
    pub game: Option<GameOptions>,
}

/// `game.play_installed`: starts an installed game with no project.
struct PlayInstalledCommand;

impl<C: HasPreview + 'static> Command<C> for PlayInstalledCommand {
    const ID: &'static str = PLAY_INSTALLED;
    const SUMMARY: &'static str = "Starts a game installed on this machine in the preview host, \
        its base game or one of its game folders, with no project and nothing built or written \
        into the install, stopping a game already running.";
    type Params = PlayInstalledParams;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        PlayInstalledParams {
            install,
            release,
            folder,
            map,
            engine,
            game,
        }: PlayInstalledParams,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        let game = game.unwrap_or_else(|| workbench.game());
        let play = InstalledPlay {
            install,
            release,
            folder,
            map,
            engine,
        };
        preview.play_installed(&play, game)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}

/// `game.installed`: the games installed on this machine and their game folders.
struct InstalledGamesCommand;

impl<C: HasPreview + 'static> Command<C> for InstalledGamesCommand {
    const ID: &'static str = INSTALLED_GAMES;
    const SUMMARY: &'static str = "Lists the games of the Quake and Hexen II installs chosen \
        for Play and of every one the stores' folders hold on this machine, each with its install folder, its release and its game folders, which \
        game.play_installed plays.";
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    type Params = NoParams;
    type Output = Vec<InstalledGame>;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        NoParams {}: NoParams,
    ) -> Result<Outcome<Vec<InstalledGame>, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        Ok(Outcome::outside_history(InstalledGame::find(
            &preview.installs(),
        )))
    }
}

/// Registers `game.play_installed` and `game.installed`.
///
/// # Errors
///
/// [`RegisterError`] when one of their ids is taken.
pub(crate) fn register_installed<C: HasPreview + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(PlayInstalledCommand)?;
    registry.register(InstalledGamesCommand)
}

#[cfg(test)]
mod tests;
