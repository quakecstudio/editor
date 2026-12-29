// SPDX-License-Identifier: GPL-3.0-or-later

//! The files of a run, placed in the mod's folder: the program, the map and the project's assets.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use qc_progs::Game;

use super::error::PreviewError;
use crate::export::{MAP_FILES, MAPS_DIR, asset_files};

/// The name the game's `map` command takes for `given` (L-228): a name as it is; the path of a
/// `.map` or `.bsp` under the `maps` folder of the project at `project`, or from it, without
/// the folder and the extension.
pub(super) fn level_name(given: &str, project: Option<&Path>) -> String {
    let path = Path::new(given);
    let path = project
        .and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path);
    let path = path.strip_prefix(MAPS_DIR).unwrap_or(path);
    let is_level = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("map") || extension.eq_ignore_ascii_case("bsp")
    });
    let path = if is_level {
        path.with_extension("")
    } else {
        path.to_path_buf()
    };
    path.to_string_lossy().replace('\\', "/")
}

/// Puts what a game on the map `map` reads of the project at `project` where the game
/// reads it, the mod `mod_name`'s folder under `build`: the map, when the project compiled
/// it, from `beside` or the project's `maps` ([`place_project_map`]), then the project's
/// other files ([`place_project_assets`]). What Play does before it starts the host, and a
/// scenario and a scenario test before they play (SCN-2.7).
pub(crate) fn place_played(
    project: &Path,
    mod_name: &str,
    map: &str,
    beside: Option<&Path>,
) -> Result<(), PreviewError> {
    place_project_map(project, mod_name, map, beside)?;
    place_project_assets(project, mod_name, Some(map))
}

/// Puts the map `name` the project compiled where the game reads maps, the mod's `maps` under
/// `build`, when none is there or an older one. The BSP is the one beside the open map, in
/// `beside`, when that map is `name`, else the one in the project's `maps`; its `.lit` and
/// `.ent` go with it, and those of an older compile do not stay, which would colour it or
/// people it wrongly. A map the project did not compile is the game's own, a name that is no
/// file's name is the host's to refuse, and a map open where the game reads maps is already
/// there: nothing is done for any of them.
pub(super) fn place_project_map(
    project: &Path,
    mod_name: &str,
    name: &str,
    beside: Option<&Path>,
) -> Result<(), PreviewError> {
    if Path::new(name).file_name().is_none_or(|file| file != name) {
        return Ok(());
    }
    let made = |path: PathBuf| {
        std::fs::metadata(path)
            .and_then(|file| file.modified())
            .ok()
    };
    let file = |extension: &str| format!("{name}.{extension}");
    let maps = project.join(MAPS_DIR);
    let folders = beside.into_iter().chain(std::iter::once(maps.as_path()));
    let Some(from) = folders
        .into_iter()
        .find(|folder| folder.join(file("bsp")).is_file())
    else {
        return Ok(());
    };
    let to = project.join("build").join(mod_name).join(MAPS_DIR);
    // A copy of a file onto itself empties it.
    if from
        .canonicalize()
        .ok()
        .zip(to.canonicalize().ok())
        .is_some_and(|(from, to)| from == to)
    {
        return Ok(());
    }
    // The newest of what the compile and a save of the entities wrote.
    let compiled = MAP_FILES
        .iter()
        .filter_map(|extension| made(from.join(file(extension))))
        .max();
    if made(to.join(file("bsp"))).is_some_and(|there| Some(there) >= compiled) {
        return Ok(());
    }
    let written = |path: PathBuf| move |error| PreviewError::Write(path, error);
    std::fs::create_dir_all(&to).map_err(written(to.clone()))?;
    for extension in MAP_FILES {
        let (source, placed) = (from.join(file(extension)), to.join(file(extension)));
        if source.is_file() {
            std::fs::copy(&source, &placed).map_err(written(placed))?;
        } else if placed.is_file() {
            std::fs::remove_file(&placed).map_err(written(placed))?;
        }
    }
    Ok(())
}

/// The list of what Play placed, in the mod's folder under `build`: a line for each file, its
/// name, and the size and the time of the project's file it was made from.
const PLACED_LIST: &str = ".placed";

/// What a placed file was made from: the size of the project's file and when it was last
/// changed, in nanoseconds since 1970. A file is placed again when either is no longer so,
/// whether the file is newer or older than it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: u128,
}

impl Stamp {
    /// The stamp of the file at `path`; `None` for one that cannot be read.
    pub(super) fn of(path: &Path) -> Option<Self> {
        let file = std::fs::metadata(path).ok()?;
        let modified = file
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        Some(Self {
            len: file.len(),
            modified,
        })
    }
}

/// What Play placed in the mod's folder, by name.
#[derive(Debug, Default, PartialEq, Eq)]
struct Placed(BTreeMap<String, Stamp>);

impl Placed {
    /// The list at `path`; empty when there is none. A line that is no name and two numbers,
    /// or whose name is no path under the folder, is not taken: the list is a file anyone
    /// can write, and what it names may be removed.
    pub(super) fn read(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let entry = |line: &str| {
            let mut parts = line.split('\t');
            let name = parts.next()?;
            let stamp = Stamp {
                len: parts.next()?.parse().ok()?,
                modified: parts.next()?.parse().ok()?,
            };
            let inside = Path::new(name)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)));
            (inside && !name.is_empty()).then(|| (name.to_owned(), stamp))
        };
        Self(text.lines().filter_map(entry).collect())
    }

    /// The list as its file's text.
    pub(super) fn text(&self) -> String {
        self.0
            .iter()
            .map(|(name, stamp)| format!("{name}\t{}\t{}\n", stamp.len, stamp.modified))
            .collect::<Vec<_>>()
            .concat()
    }
}

/// Whether the asset `name` is a file of the map `played`: `maps/<played>.<ending>`.
fn of_played_map(name: &str, played: Option<&str>) -> bool {
    let name = Path::new(name);
    name.parent() == Some(Path::new(MAPS_DIR))
        && played.is_some_and(|played| name.file_stem().is_some_and(|stem| stem == played))
}

/// Puts the project's own assets where the game reads them, the mod's folder under `build`
/// (ADR-0008: the build output holds "the project's assets as the engine expects them"): each
/// file under the project's `progs`, `sound`, `gfx`, `music`, `textures` and `env`, and each
/// compiled map under its `maps`.
///
/// The folder is a copy of the project's assets, kept by one rule: Play lists what it placed
/// ([`PLACED_LIST`]) and what each was made from, places a file that is not there or whose
/// project file is no longer the one it was made from, and takes away only what it placed
/// and the project no longer has. A file put in the folder by other means is never touched,
/// and neither are the programs the build wrote at its top. The files of the map `played`
/// are [`place_project_map`]'s, which may take them from beside the open map.
pub(crate) fn place_project_assets(
    project: &Path,
    mod_name: &str,
    played: Option<&str>,
) -> Result<(), PreviewError> {
    let to = project.join("build").join(mod_name);
    let written = |path: &Path| {
        let path = path.to_path_buf();
        move |error| PreviewError::Write(path, error)
    };
    let assets = asset_files(project).map_err(|error| {
        PreviewError::Write(
            project.to_path_buf(),
            std::io::Error::other(error.to_string()),
        )
    })?;
    let list = to.join(PLACED_LIST);
    let before = Placed::read(&list);
    // What was placed for a file the project has since lost goes first: on a file system
    // that takes `Brute.mdl` for `brute.mdl`, a file named anew is then placed under its new
    // name, not removed under its old one.
    for name in before.0.keys().filter(|name| !assets.contains_key(*name)) {
        let path = to.join(name);
        if path.is_file() {
            std::fs::remove_file(&path).map_err(written(&path))?;
        }
    }
    let mut after = Placed::default();
    for (name, from) in &assets {
        let placed = to.join(name);
        let was = before.0.get(name).copied();
        let stamp = Stamp::of(from);
        let kept =
            of_played_map(name, played) || (stamp.is_some() && stamp == was && placed.is_file());
        if !kept {
            if let Some(folder) = placed.parent() {
                std::fs::create_dir_all(folder).map_err(written(folder))?;
            }
            std::fs::copy(from, &placed).map_err(written(&placed))?;
        }
        if let Some(stamp) = if kept { was } else { stamp } {
            after.0.insert(name.clone(), stamp);
        }
    }
    if after != before {
        std::fs::create_dir_all(&to).map_err(written(&to))?;
        std::fs::write(&list, after.text()).map_err(written(&list))?;
    }
    Ok(())
}

/// Where the game plays the program at `progs` of the project at `project` (PRJ-3.7, L-173):
/// in the mod's folder, `build/<mod_name>/`, which the run root links as the game's folder
/// (ADR-0008). A program a module builds elsewhere, as its own `output` puts it, is copied
/// there with its line map (LNO-1), under the name `game`'s server loads first (QW-1.1). The
/// folder is compared as the file system resolves it, so a program already there under another
/// spelling (letter case, a link) is never copied onto itself. A copy has the oldest time a file
/// can have: it may stand where another module writes its program, and that module's next
/// `-ffiletimes` build (FTEF-21.43) must not take it for its own, up to date.
pub(crate) fn place_program(
    project: &Path,
    mod_name: &str,
    progs: &Path,
    game: Game,
) -> Result<PathBuf, PreviewError> {
    let folder = project.join("build").join(mod_name);
    let placed = placed_program(project, mod_name, progs, game);
    if placed == progs {
        return Ok(placed);
    }
    let copy = |from: &Path, to: &Path| {
        let failed = |error| PreviewError::PlaceProgram {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            error,
        };
        std::fs::create_dir_all(&folder).map_err(failed)?;
        std::fs::copy(from, to).map_err(failed)?;
        std::fs::File::options()
            .write(true)
            .open(to)
            .and_then(|file| file.set_modified(std::time::SystemTime::UNIX_EPOCH))
            .map_err(failed)
    };
    copy(progs, &placed)?;
    let lines = progs.with_extension("lno");
    let placed_lines = placed.with_extension("lno");
    if lines.is_file() {
        copy(&lines, &placed_lines)?;
    } else if placed_lines.is_file() {
        // A line map another program left there is not this one's.
        std::fs::remove_file(&placed_lines).map_err(|error| PreviewError::PlaceProgram {
            from: lines,
            to: placed_lines.clone(),
            error,
        })?;
    }
    Ok(placed)
}

/// Where [`place_program`] puts the program at `progs`, with nothing copied: `progs` itself
/// when it is built in the mod's folder `build/<mod_name>/` under any spelling, else that
/// folder's file of the name `game`'s server loads first (PRJ-3.11, QW-1.1). Play plays it
/// there and `project.export` exports it under that name (PRJ-3.18).
pub(crate) fn placed_program(project: &Path, mod_name: &str, progs: &Path, game: Game) -> PathBuf {
    let folder = project.join("build").join(mod_name);
    let resolved = |path: &Path| std::fs::canonicalize(path).ok();
    let built_in = progs.parent().and_then(resolved);
    if progs.parent() == Some(folder.as_path())
        || built_in.is_some_and(|built_in| resolved(&folder) == Some(built_in))
    {
        return progs.to_path_buf();
    }
    folder.join(game.progs_files().first().copied().unwrap_or("progs.dat"))
}
