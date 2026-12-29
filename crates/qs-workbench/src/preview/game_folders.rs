// SPDX-License-Identifier: GPL-3.0-or-later

//! The installs Play reads the games from, and the base folder of each game.

use std::path::{Path, PathBuf};

use qs_commands::{Command, NoParams, Outcome};
use qs_engine::Flavour;
use qs_install::Title;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::error::PreviewError;
use super::{HasPreview, Played, Preview, game_files};
use crate::games::GameName;

/// The folder each title plays from (PRJ-3.14): the one chosen or configured for it, `None`
/// for the first install of the title found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installs {
    /// Quake's: the original game's, the rerelease's and QuakeWorld's.
    pub quake: Option<PathBuf>,
    /// Hexen II's.
    pub hexen2: Option<PathBuf>,
}

impl Installs {
    /// The folder `title` plays from.
    #[must_use]
    pub fn of(&self, title: Title) -> Option<&Path> {
        match title {
            Title::Quake => self.quake.as_deref(),
            Title::Hexen2 => self.hexen2.as_deref(),
        }
    }
}

impl Preview {
    /// The folder Play reads `title` from (PRJ-3.14), when one was chosen
    /// (`preview.choose_game`) or configured: each title's own, Hexen II's the configured game
    /// folder too while it held Hexen II ([`Self::new`]). `None` for the first install of the
    /// title found.
    #[must_use]
    pub fn game_folder(&self, title: Title) -> Option<&Path> {
        match title {
            Title::Quake => self.config.game.as_deref(),
            Title::Hexen2 => self.config.hexen2_game.as_deref(),
        }
    }

    /// The folder chosen or configured for each title ([`Self::game_folder`]).
    #[must_use]
    pub fn installs(&self) -> Installs {
        Installs {
            quake: self.config.game.clone(),
            hexen2: self.config.hexen2_game.clone(),
        }
    }

    /// The game data read for a project that plays `game` (PRJ-3.14): the running game's while
    /// one runs on the project, else `game`'s; a game played from its install (L-247) is not the
    /// project's.
    const fn flavour_for(&self, game: GameName) -> Flavour {
        match &self.live {
            Some(live) if matches!(live.played, Played::Project) => self.flavour,
            Some(_) | None => game.flavour(),
        }
    }

    /// The title whose folder the map editor reads first for a project that plays `game`
    /// ([`Self::flavour_for`]).
    #[must_use]
    pub const fn title(&self, game: GameName) -> Title {
        self.flavour_for(game).title()
    }

    /// The title an install chosen at `folder` is of (PRJ-3.14): Hexen II's when it holds
    /// Hexen II, Quake's otherwise, so a folder of neither is refused as Quake's.
    #[must_use]
    pub fn title_of_folder(folder: &Path) -> Title {
        if Title::Hexen2.examine_folder(folder).is_some() {
            Title::Hexen2
        } else {
            Title::Quake
        }
    }

    /// Which games Quake's folder, or the first Quake install found, holds, whatever game the
    /// open project is for.
    #[must_use]
    pub fn games(&self) -> game_files::Games {
        game_files::Games::check(self.game_folder(Title::Quake))
    }

    /// What Quake's folder, or the installs found, offer a new project: the games and the
    /// rerelease's add-ons ([`game_files::Starters::check`]).
    #[must_use]
    pub fn starters(&self) -> game_files::Starters {
        game_files::Starters::check(self.game_folder(Title::Quake))
    }

    /// The base directory the game's files are read from for a project that plays `game`
    /// ([`Self::game_base`]); `None` when no install is found.
    #[must_use]
    pub fn game_base_path(&self, game: GameName) -> Option<std::path::PathBuf> {
        self.game_base(game).ok().map(|base| base.path)
    }

    /// The base directory the game's files are read from for a project that plays `game`
    /// (PRJ-3.14): the configured folder's, else an install's; of the running game while one
    /// runs, else of `game`, else the rerelease's where that is the only game there.
    pub(crate) fn game_base(&self, game: GameName) -> Result<qs_install::GameBase, PreviewError> {
        let flavour = self.flavour_for(game);
        let folder = self.game_folder(flavour.title());
        game_base(folder, flavour, None)
            .or_else(|_| game_base(folder, Flavour::Rerelease, None))
            .map(|(base, _)| base)
    }
}

/// The base directory of the game of `flavour`, with the flavour it is: `folder`'s, else the
/// first install found with that game. Where no install has the rerelease a rerelease project
/// plays on the original game's files, as the original. For a project built on the add-on
/// `built_on` (PRJ-2.14) the first install that has the add-on is taken before one that
/// lacks it.
pub(crate) fn game_base(
    folder: Option<&Path>,
    flavour: Flavour,
    built_on: Option<&str>,
) -> Result<(qs_install::GameBase, Flavour), PreviewError> {
    let title = flavour.title();
    let installs = match folder {
        Some(folder) => title.examine_folder(folder).into_iter().collect(),
        None => title.find_installs(),
    };
    let rereleases: Vec<_> = installs
        .iter()
        .filter_map(|i| i.rerelease.as_ref())
        .collect();
    let originals: Vec<_> = installs
        .iter()
        .filter_map(|i| i.original.as_ref())
        .collect();
    let rerelease =
        || base_with(&rereleases, built_on).map(|base| (base.clone(), Flavour::Rerelease));
    let original = || base_with(&originals, built_on).map(|base| (base.clone(), Flavour::Original));
    let found = match flavour {
        Flavour::Rerelease => rerelease().or_else(original),
        Flavour::Original => original(),
        Flavour::Hexen2 => {
            base_with(&originals, built_on).map(|base| (base.clone(), Flavour::Hexen2))
        }
    };
    found.ok_or_else(|| PreviewError::NoGame {
        folder: folder.map(Path::to_path_buf),
        title: flavour.title(),
    })
}

/// The base directory to play over of `bases`, in the order the installs were found: the first
/// that holds the add-on `built_on`, as FS-6.8 finds it, else the first, which a
/// project built on no add-on takes and one whose add-on no install has is refused on
/// (PRJ-2.14).
pub(super) fn base_with<'a>(
    bases: &[&'a qs_install::GameBase],
    built_on: Option<&str>,
) -> Option<&'a qs_install::GameBase> {
    let holds =
        |base: &&qs_install::GameBase| built_on.is_some_and(|name| base.add_on(name).is_some());
    bases
        .iter()
        .copied()
        .find(holds)
        .or_else(|| bases.first().copied())
}

/// The id of the command that says what game data the preview can play (P3-21).
pub const GAME: &str = "preview.game_files";

/// The id of the command that chooses the game folder the preview plays from (P3-21).
pub const CHOOSE_GAME: &str = "preview.choose_game";

/// `preview.game_files`: what the configured game folder, or the first install found, holds.
pub(super) struct GameCommand;

impl<C: HasPreview + 'static> Command<C> for GameCommand {
    const ID: &'static str = GAME;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Says what game data the preview plays from: the chosen \
        folder, or the first install found, as found, shareware only, rerelease only or missing for \
        the game the project is for, with the files it lacks.";
    type Params = NoParams;
    type Output = game_files::GameFiles;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        NoParams {}: NoParams,
    ) -> Result<Outcome<game_files::GameFiles, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        let flavour = workbench.flavour();
        let files = game_files::GameFiles::check(
            preview.game_folder(flavour.title()),
            flavour,
            workbench.host.project_base(),
        );
        Ok(Outcome::outside_history(files))
    }
}

/// The parameters of `preview.choose_game`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChooseGameParams {
    /// The folder to read the game from: one that a store installed, one that steamcmd or
    /// innoextract wrote, one that holds `id1`, or a game folder such as `id1` itself.
    pub path: PathBuf,
    /// Which game the folder is an install of. When not given, it is the game found there, or Hexen
    /// II when both are.
    #[serde(default)]
    pub title: Option<Title>,
}

/// `preview.choose_game`: the folder Play reads the game from, read in place; kept only when
/// it can be played.
pub(super) struct ChooseGameCommand;

impl<C: HasPreview + 'static> Command<C> for ChooseGameCommand {
    const ID: &'static str = CHOOSE_GAME;
    const SUMMARY: &'static str = "Chooses the folder the preview reads the game from, in \
        place, and says what it holds; a folder that cannot be played is not kept.";
    // The game is read where it is, never written (PLAT-6): the choice is kept in the user's
    // own settings.
    const READS: &'static [&'static str] = &["path"];
    type Params = ChooseGameParams;
    type Output = game_files::GameFiles;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: ChooseGameParams,
    ) -> Result<Outcome<game_files::GameFiles, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        // PRJ-3.14: kept as the install of the title it holds, whatever the project is for.
        let title = params
            .title
            .unwrap_or_else(|| Preview::title_of_folder(&params.path));
        let flavour = match (title, workbench.flavour()) {
            (Title::Hexen2, _) => Flavour::Hexen2,
            (Title::Quake, Flavour::Hexen2) => Flavour::Original,
            (Title::Quake, flavour) => flavour,
        };
        let files = game_files::GameFiles::check(
            Some(&params.path),
            flavour,
            workbench.host.project_base(),
        );
        // A folder with the game is kept though it lacks the project's add-on (PRJ-2.14): the
        // folder is every project's, and the answer names what this one needs.
        if files.state.holds_game() {
            match flavour.title() {
                Title::Quake => preview.config.game = Some(params.path),
                Title::Hexen2 => preview.config.hexen2_game = Some(params.path),
            }
            workbench.set_game_base(preview.game_base_path(workbench.played_game()));
        }
        Ok(Outcome::outside_history(files))
    }
}
