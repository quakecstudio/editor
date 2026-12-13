// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR-0008's run roots: `<project>/build/run/<flavour>`, holding `id1`, a directory link to
//! the install's, and `<mod>`, a directory link to the build output `<project>/build/<mod>`;
//! a project built on an add-on of the game (PRJ-2.14) has a link to the install's directory
//! of it too, and the rerelease's also links `QuakeEX.kpf` on macOS and Linux. Each is made,
//! or repaired, before every launch, and nothing is written inside the install.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use qs_install::{GameBase, LinkError, Title, link_dir};
use qs_vfs::H2_MISSION_PACK;

/// Which game a run root runs (ADR-0008).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flavour {
    /// The original game, `<install>/id1`: Quake's, which QuakeWorld plays over too.
    Original,
    /// The 2021 rerelease, `<install>/rerelease/id1`.
    Rerelease,
    /// Hexen II, `<install>/data1` (H2-8.1).
    Hexen2,
}

impl Flavour {
    /// The run root's folder name under `build/run`.
    #[must_use]
    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Rerelease => "rerelease",
            Self::Hexen2 => "hexen2",
        }
    }

    /// The game whose installs it plays over: Quake's, or Hexen II's.
    #[must_use]
    pub const fn title(self) -> Title {
        match self {
            Self::Original | Self::Rerelease => Title::Quake,
            Self::Hexen2 => Title::Hexen2,
        }
    }
}

/// A run root, ready to launch in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRoot {
    /// The run root: what the host is given with `-basedir`.
    pub path: PathBuf,
    /// The mod's folder name in it: what the host is given with `-game`. `None` plays
    /// `id1` alone, as a game root whose `id1` is not the registered game must be played: id's
    /// engine refuses a mod there (`COM_CheckRegistered`, FS-4.5).
    pub game: Option<String>,
    /// The add-on the mod is built on (PRJ-2.14). It is played only with a mod over it.
    pub base: Option<BuiltOn>,
    /// The rerelease's `QuakeEX.kpf` to give the host with `-kpf`, on Windows, where a
    /// junction cannot link a file (ADR-0008).
    pub kpf: Option<PathBuf>,
}

/// The add-on a mod is built on (PRJ-2.14), by its folder's name in the run root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuiltOn {
    /// An add-on given to the host with a `-game` of its own before the mod's, so the mod is
    /// searched first and the add-on next (FS-1.11).
    Game(String),
    /// Hexen II's mission pack, given as uHexen2 takes it, `-portals`, since Hexen II reads
    /// one `-game` only (H2-8.8, H2-8.9).
    MissionPack(String),
}

impl BuiltOn {
    /// The add-on's folder name in the run root, as it is named on disk.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Game(name) | Self::MissionPack(name) => name,
        }
    }
}

impl RunRoot {
    /// The words that name the game's folders to the host, in the order it adds them: the
    /// add-on the mod is built on (`-game <add-on>`, or Hexen II's `-portals`), then
    /// `-game <mod>`; none when no mod is played.
    #[must_use]
    pub fn game_words(&self) -> Vec<String> {
        let mut words = Vec::new();
        let Some(mod_name) = &self.game else {
            return words;
        };
        match &self.base {
            Some(BuiltOn::Game(name)) => words.extend(["-game".to_owned(), name.clone()]),
            Some(BuiltOn::MissionPack(_)) => words.push(MISSION_PACK_OPTION.to_owned()),
            None => {}
        }
        words.extend(["-game".to_owned(), mod_name.clone()]);
        words
    }
}

/// uHexen2's option that adds the mission pack (H2-8.8).
const MISSION_PACK_OPTION: &str = "-portals";

/// Why a run root could not be made.
#[derive(Debug)]
pub enum RunRootError {
    /// The mod's name is not a single folder name, or has a `"`, which no console line can
    /// name.
    BadModName(String),
    /// The mod's name is the game's own folder's, `id1` or Hexen II's `data1`, in some letter
    /// case, which the run root links to the install.
    ModIsBaseGame {
        /// The mod's name.
        name: String,
        /// The game's own folder.
        base_game: &'static str,
    },
    /// The mod's folder has the name of the add-on the project is built on, in some letter
    /// case, so one link in the run root would have to be both (PRJ-2.14).
    ModIsBase(String),
    /// The mod's name is that of another folder of the install, in some letter case, whose
    /// place the mod would take on the search path (PRJ-3.17).
    ModIsInstallFolder {
        /// The mod's name.
        name: String,
        /// The install's folder, as it is named on disk.
        folder: String,
        /// Whether the folder is a game directory a project can be built on (PRJ-2.14).
        buildable: Buildable,
    },
    /// A Hexen II project is built on an add-on other than the mission pack: Hexen II plays one
    /// `-game` folder, the mod's, and adds the mission pack only with `-portals` (H2-8.12).
    Hexen2Base(String),
    /// The install has no directory of this name with a `pak0.pak`, so the add-on the project
    /// is built on (PRJ-2.14) is not there to play over.
    NoBase {
        /// The add-on's name.
        base: String,
        /// The install's base directory.
        install: PathBuf,
    },
    /// A link could not be made or repaired.
    Link(LinkError),
    /// A folder could not be made.
    Io {
        /// The folder.
        path: PathBuf,
        /// The host's error.
        error: std::io::Error,
    },
}

impl fmt::Display for RunRootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadModName(name) => write!(
                f,
                "{name:?} is not a single folder name without a double quote, as the game names \
                 its folders"
            ),
            Self::ModIsBaseGame { name, base_game } => write!(
                f,
                "the project's mod {name:?} is the game's own folder, {base_game}: give the mod \
                 a folder of its own with quakec.toml's [project] mod"
            ),
            Self::ModIsBase(name) => write!(
                f,
                "the mod's folder {name:?} has the name of the add-on the project is built on"
            ),
            Self::Hexen2Base(name) => write!(
                f,
                "a Hexen II project can be built only on the mission pack, {H2_MISSION_PACK:?}, \
                 not {name:?}: Hexen II plays one game folder, the mod's"
            ),
            Self::ModIsInstallFolder {
                name,
                folder,
                buildable,
            } => {
                write!(
                    f,
                    "the project's mod {name:?} is the install's own folder, {folder}: give the \
                     mod a folder of its own with quakec.toml's [project] mod"
                )?;
                match buildable {
                    Buildable::Yes => write!(
                        f,
                        ", and to build on {folder} write base = \"{folder}\" under [project]"
                    ),
                    Buildable::No => Ok(()),
                }
            }
            Self::NoBase { base, install } => write!(
                f,
                "the project is built on {base:?}, and {} has no {base}/pak0.pak",
                install.display()
            ),
            Self::Link(error) => write!(f, "{error}"),
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for RunRootError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Link(error) => Some(error),
            Self::Io { error, .. } => Some(error),
            Self::BadModName(_)
            | Self::ModIsBaseGame { .. }
            | Self::ModIsBase(_)
            | Self::Hexen2Base(_)
            | Self::ModIsInstallFolder { .. }
            | Self::NoBase { .. } => None,
        }
    }
}

impl From<LinkError> for RunRootError {
    fn from(error: LinkError) -> Self {
        Self::Link(error)
    }
}

/// Makes or repairs the `flavour` run root of `project` for the mod `mod_name` over the
/// install's base directory `base` (ADR-0008): its link to the base game directory, `id1`, or
/// `data1` for Hexen II ([`Title::base_game`]), its `<mod>` link to
/// `<project>/build/<mod>` (made if it is not there yet) and, for the rerelease on macOS and
/// Linux, its `QuakeEX.kpf` link. With `built_on`, the add-on the project is built on
/// (PRJ-2.14), it also links the install's directory of that name, found whatever its case
/// (FS-3.7) and linked under the name it has on disk.
///
/// # Errors
///
/// [`RunRootError`] for a mod name that is not one folder name or is the base game directory's
/// name in any case, a mod
/// folder of the add-on's name, an add-on the install does not have, a link that cannot be
/// made (a real folder in its place, an install that is gone) or a folder that cannot be made.
pub fn prepare_run_root(
    project: &Path,
    flavour: Flavour,
    base: &GameBase,
    mod_name: &str,
    built_on: Option<&str>,
) -> Result<RunRoot, RunRootError> {
    // The run root's own base game link holds the install's; a mod of that name would
    // repoint it.
    let base_game = flavour.title().base_game();
    let plain = !mod_name.is_empty()
        && mod_name != "."
        && mod_name != ".."
        // A `"` ends a quoted word of the console, so no `gamedir` line could name the folder
        // (QW-15.3).
        && !mod_name.contains(['/', '\\', ':', '"']);
    if !plain {
        return Err(RunRootError::BadModName(mod_name.to_owned()));
    }
    if mod_name.eq_ignore_ascii_case(base_game) {
        return Err(RunRootError::ModIsBaseGame {
            name: mod_name.to_owned(),
            base_game,
        });
    }
    if built_on.is_some_and(|built_on| mod_name.eq_ignore_ascii_case(built_on)) {
        return Err(RunRootError::ModIsBase(mod_name.to_owned()));
    }
    // H2-8.12: Hexen II plays the mod's one `-game` folder, over the mission pack only.
    match (flavour, built_on) {
        (Flavour::Hexen2, Some(name)) if !name.eq_ignore_ascii_case(H2_MISSION_PACK) => {
            return Err(RunRootError::Hexen2Base(name.to_owned()));
        }
        (Flavour::Hexen2 | Flavour::Original | Flavour::Rerelease, _) => {}
    }
    if let Some(folder) = install_folder_named(base, mod_name, project) {
        let buildable = if base.game_dirs.iter().any(|dir| dir.name == folder) {
            Buildable::Yes
        } else {
            Buildable::No
        };
        return Err(RunRootError::ModIsInstallFolder {
            name: mod_name.to_owned(),
            folder,
            buildable,
        });
    }
    let build = project.join("build");
    let output = build.join(mod_name);
    fs::create_dir_all(&output).map_err(|error| RunRootError::Io {
        path: output.clone(),
        error,
    })?;
    let root = build.join("run").join(flavour.dir_name());
    link_dir(&base.id1, &root.join(base_game))?;
    let built_on = match built_on {
        Some(name) => {
            let dir = base
                .game_dirs
                .iter()
                .find(|dir| dir.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| RunRootError::NoBase {
                    base: name.to_owned(),
                    install: base.path.clone(),
                })?;
            link_dir(&dir.path, &root.join(&dir.name))?;
            let name = dir.name.clone();
            Some(match flavour {
                Flavour::Hexen2 => BuiltOn::MissionPack(name),
                Flavour::Original | Flavour::Rerelease => BuiltOn::Game(name),
            })
        }
        None => None,
    };
    link_dir(&output, &root.join(mod_name))?;
    let kpf = match (flavour, &base.kpf) {
        (Flavour::Rerelease, Some(kpf)) => link_kpf(kpf, &root)?,
        (Flavour::Rerelease | Flavour::Original | Flavour::Hexen2, _) => None,
    };
    Ok(RunRoot {
        path: root,
        game: Some(mod_name.to_owned()),
        base: built_on,
        kpf,
    })
}

/// Whether an install's folder is a game directory a project can be built on (PRJ-2.14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buildable {
    /// It holds the game's first pak.
    Yes,
    /// It does not.
    No,
}

/// The install's folder named `name` in some letter case, as it is named on disk (PRJ-3.17):
/// `None` when there is none, or when it is the project's own folder or holds it, as a mod
/// kept in the install is.
fn install_folder_named(base: &GameBase, name: &str, project: &Path) -> Option<String> {
    let project = fs::canonicalize(project).ok();
    for entry in fs::read_dir(&base.path).ok()?.flatten() {
        let Ok(folder) = entry.file_name().into_string() else {
            continue;
        };
        if !folder.eq_ignore_ascii_case(name) || !entry.path().is_dir() {
            continue;
        }
        let holds_project = fs::canonicalize(entry.path())
            .ok()
            .zip(project.as_deref())
            .is_some_and(|(folder, project)| project.starts_with(folder));
        if !holds_project {
            return Some(folder);
        }
    }
    None
}

/// Links `kpf` into the run root `root` on macOS and Linux; on Windows it is passed with
/// `-kpf` instead, so it is returned.
#[cfg(not(windows))]
fn link_kpf(kpf: &Path, root: &Path) -> Result<Option<PathBuf>, RunRootError> {
    qs_install::link_file(kpf, &root.join("QuakeEX.kpf"))?;
    Ok(None)
}

#[cfg(windows)]
fn link_kpf(kpf: &Path, _root: &Path) -> Result<Option<PathBuf>, RunRootError> {
    Ok(Some(kpf.to_path_buf()))
}
