// SPDX-License-Identifier: GPL-3.0-or-later

//! What game data the preview can play (P3-21): the folder the modder chose, or the first
//! install `qs-install` finds, as found, partial or missing, with the files it lacks
//! (FS-6.5). The first-run panel draws it; the files are read where they are, never copied.

use std::path::{Path, PathBuf};

use qs_engine::Flavour;
use qs_install::{Install, MissingReason, Title};
use qs_templates::Template;
use qs_vfs::{H2_MISSION_PACK, StdFs};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Whether the game data can be played, and what it lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GameState {
    /// The original registered game, or for a project for the rerelease the rerelease: Play
    /// works.
    Found,
    /// The original game's first episode alone, with no `id1/pak1.pak`: Play works on its maps.
    SharewareOnly,
    /// The 2021 rerelease alone, as the Epic Games Store and Game Pass sell it: no original
    /// `id1`, so Play does not work on a project for the original game.
    RereleaseOnly,
    /// No game data.
    Missing,
    /// The game, but not the add-on the project is built on (PRJ-2.14): Play does not work
    /// until the install has it.
    BaseMissing,
}

impl GameState {
    /// Whether the preview can play this game data.
    #[must_use]
    pub const fn plays(self) -> bool {
        matches!(self, Self::Found | Self::SharewareOnly)
    }

    /// Whether the game data holds the game itself, whatever add-on a project is built on.
    #[must_use]
    pub const fn holds_game(self) -> bool {
        matches!(self, Self::Found | Self::SharewareOnly | Self::BaseMissing)
    }
}

/// The install of `title` at `folder`, or with `None` the first one found on this machine.
fn install_at(folder: Option<&Path>, title: Title) -> Option<Install> {
    match folder {
        Some(folder) => title.examine_folder(folder),
        None => title.find_installs().into_iter().next(),
    }
}

/// Which games the game data holds, whatever game the open project is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Games {
    /// No game data.
    None,
    /// The original game alone.
    Original,
    /// The 2021 rerelease alone.
    Rerelease,
    /// Both.
    Both,
}

impl Games {
    /// What `folder` holds of Quake, or with `None` the first Quake install found on this
    /// machine: the games the starters are for.
    #[must_use]
    pub fn check(folder: Option<&Path>) -> Self {
        install_at(folder, Title::Quake).map_or(Self::None, |install| Self::of(&install))
    }

    /// What `install` holds.
    fn of(install: &Install) -> Self {
        match (&install.original, &install.rerelease) {
            (Some(_), Some(_)) => Self::Both,
            (Some(_), None) => Self::Original,
            (None, Some(_)) => Self::Rerelease,
            (None, None) => Self::None,
        }
    }
}

/// What the game data offers a new project (L-28, L-102): the games it holds, and the
/// add-ons of its rerelease a starter can be built on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Starters {
    /// The games of the game folder, or of the first install found ([`Games::check`]).
    pub games: Games,
    /// The add-on starters whose add-on the rerelease holds, in [`Template::ALL`]'s order.
    pub add_ons: Vec<Template>,
}

impl Starters {
    /// What `folder` offers, or with `None` the installs found on this machine, each looked
    /// for once. An add-on is offered when a rerelease holds its game directory with a
    /// `pak0.pak`, whatever its case on disk (FS-6.8): with no folder any install's, as a
    /// project built on one is played over the first install that has it (PRJ-2.14).
    #[must_use]
    pub fn check(folder: Option<&Path>) -> Self {
        let installs: Vec<Install> = match folder {
            Some(folder) => Title::Quake.examine_folder(folder).into_iter().collect(),
            None => Title::Quake.find_installs(),
        };
        let holds = |base: &str| {
            installs
                .iter()
                .filter_map(|install| install.rerelease.as_ref())
                .any(|rerelease| rerelease.add_on(base).is_some())
        };
        Self {
            games: installs.first().map_or(Games::None, Games::of),
            add_ons: Template::ALL
                .into_iter()
                .filter(|template| template.base().is_some_and(holds))
                .collect(),
        }
    }
}

/// The game data a folder holds, or the first install found holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GameFiles {
    /// Whether it can be played.
    pub state: GameState,
    /// The folder looked in, or the install found; `None` when nothing was found anywhere.
    pub folder: Option<PathBuf>,
    /// The game's files it lacks, relative to the folder, such as `id1/pak1.pak`.
    pub missing: Vec<String>,
}

impl GameFiles {
    /// What `folder` holds, or with `None` the first install found on this machine, of the
    /// game a project for `flavour` built on the add-on `built_on` plays over (ADR-0008, H2-9,
    /// PRJ-2.14): its base folder's two PAKs missing when there is none, and the add-on's pak
    /// or folder when the install lacks it. With no folder an install with the add-on is taken
    /// first, as Play takes it.
    #[must_use]
    pub fn check(folder: Option<&Path>, flavour: Flavour, built_on: Option<&str>) -> Self {
        let title = flavour.title();
        let installs: Vec<Install> = match folder {
            Some(folder) => title.examine_folder(folder).into_iter().collect(),
            None => title.find_installs(),
        };
        let holds = |install: &&Install| {
            built_on.is_some_and(|name| Self::add_on_dir(install, flavour, name).is_some())
        };
        let install = installs.iter().find(holds).or_else(|| installs.first());
        match install {
            Some(install) => Self::of(install, flavour).with_add_on(install, flavour, built_on),
            None => Self {
                state: GameState::Missing,
                folder: folder.map(Path::to_path_buf),
                missing: ["pak0.pak", "pak1.pak"]
                    .into_iter()
                    .map(|pak| format!("{}/{pak}", title.base_game()))
                    .collect(),
            },
        }
    }

    /// The game directory of the add-on `name` in the base `install` plays a project for
    /// `flavour` over (FS-6.8).
    fn add_on_dir<'a>(
        install: &'a Install,
        flavour: Flavour,
        name: &str,
    ) -> Option<&'a qs_install::GameDir> {
        let base = match flavour {
            Flavour::Rerelease => install.rerelease.as_ref().or(install.original.as_ref()),
            Flavour::Original | Flavour::Hexen2 => install.original.as_ref(),
        }?;
        base.add_on(name)
    }

    /// These files with the add-on `built_on` missing when `install` lacks it, the game's base
    /// being there (PRJ-2.14): Hexen II's mission pack's `pak3.pak` (H2-9.1), a published
    /// add-on's `pak0.pak`, else the folder of a mod that may be of loose files (FS-6.8).
    fn with_add_on(mut self, install: &Install, flavour: Flavour, built_on: Option<&str>) -> Self {
        let Some(name) = built_on else {
            return self;
        };
        if Self::add_on_dir(install, flavour, name).is_some() || !self.state.holds_game() {
            return self;
        }
        let missing = match flavour {
            Flavour::Hexen2 if name.eq_ignore_ascii_case(H2_MISSION_PACK) => {
                format!("{name}/pak3.pak")
            }
            Flavour::Original | Flavour::Rerelease if !qs_install::is_published(name) => {
                name.to_owned()
            }
            Flavour::Hexen2 | Flavour::Original | Flavour::Rerelease => format!("{name}/pak0.pak"),
        };
        self.state = GameState::BaseMissing;
        self.missing.push(missing);
        self
    }

    /// What `install` holds: its missing files (FS-6.5) say whether it is partial. A project
    /// for the rerelease lacks nothing of an install with the rerelease.
    fn of(install: &Install, flavour: Flavour) -> Self {
        let rerelease_plays = match flavour {
            Flavour::Rerelease => install.rerelease.is_some(),
            Flavour::Original | Flavour::Hexen2 => false,
        };
        if rerelease_plays {
            return Self {
                state: GameState::Found,
                folder: Some(install.root.clone()),
                missing: Vec::new(),
            };
        }
        let validation = install.validate(&StdFs);
        let reason = |wanted: MissingReason| validation.missing.iter().any(|m| m.reason == wanted);
        let state = if reason(MissingReason::RereleaseOnly) {
            GameState::RereleaseOnly
        } else if reason(MissingReason::SharewareOnly) {
            GameState::SharewareOnly
        } else {
            GameState::Found
        };
        Self {
            state,
            folder: Some(install.root.clone()),
            missing: validation
                .missing
                .iter()
                .map(|m| m.file.to_owned())
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests;
