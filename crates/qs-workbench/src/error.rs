// SPDX-License-Identifier: GPL-3.0-or-later

//! Why the workbench could not do what it was asked.

use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use qc_ide::RenameError;
use qc_project::ProjectError;
use qs_map::qbsp::QbspError;
use qs_map_edit::{EntityIndex, MapEditError};
use qs_wad::write::WadWriteError;

use crate::{Beyond, HunkId, Location};

/// Why the workbench could not open, change or save a project or a file.
#[derive(Debug)]
pub enum WorkbenchError {
    /// A checkpoint could not be made, listed or restored (P4-05).
    Checkpoint(qs_checkpoint::CheckpointError),
    /// A rename was refused.
    Rename(RenameError),
    /// The file could not be written.
    Save {
        /// The file.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// The project file could not be read or is invalid.
    Project(ProjectError),
    /// The file could not be read.
    NoFile {
        /// The file.
        path: PathBuf,
    },
    /// No project is open.
    NoProject,
    /// There is no quick fix at the place.
    NoFix {
        /// The file.
        path: PathBuf,
        /// The byte offset.
        offset: usize,
    },
    /// A staged hunk's number is not one waiting for a decision.
    NoHunk {
        /// The number.
        id: HunkId,
    },
    /// A search's pattern is not a regular expression (P4-33).
    Pattern {
        /// The pattern.
        pattern: String,
        /// Why it is not one.
        reason: String,
    },
    /// The offset is past the end of the file.
    Offset {
        /// The file.
        path: PathBuf,
        /// The offset asked for.
        offset: usize,
        /// The file's length in bytes.
        len: usize,
    },
    /// A command asked at a place was given no place, or two: an offset and a line and
    /// column.
    Place {
        /// The file.
        path: PathBuf,
    },
    /// A change proposed to a file outside the open project's directory (L-169).
    OutsideProject {
        /// The file.
        path: PathBuf,
        /// The project's directory.
        root: PathBuf,
    },
    /// A line and column the file does not have.
    Outside {
        /// The file.
        path: PathBuf,
        /// The place asked for.
        location: Location,
        /// Why the file has no such place.
        beyond: Beyond,
    },
    /// A range that ends before it starts.
    Reversed {
        /// The file.
        path: PathBuf,
        /// The range's start.
        start: usize,
        /// The range's end, before its start.
        end: usize,
    },
    /// No map is open in the map view.
    NoMap,
    /// A `.map` that does not parse, or a key it cannot hold.
    Map {
        /// The file.
        path: PathBuf,
        /// Why.
        error: qs_map::MapError,
    },
    /// The project's server QuakeC does not compile to a program to spawn a map with.
    NotBuilt,
    /// A WAD could not be read (P6-16, WAD-2).
    Wad {
        /// The WAD.
        path: PathBuf,
        /// Why.
        error: qs_wad::WadError,
    },
    /// A WAD could not be written (P6-16, WAD-5).
    WadWrite {
        /// The WAD.
        path: PathBuf,
        /// Why.
        error: WadWriteError,
    },
    /// Another project was asked to open while the open one has unsaved changes, which
    /// opening it would drop (L-149).
    UnsavedChanges {
        /// The files with unsaved changes, in path order.
        paths: Vec<PathBuf>,
    },
    /// The open map's world has no brushes, so there is no level to compile (L-137).
    NoWorldBrushes,
    /// The open map is a BSP with no `.map` source, so there is nothing to compile (P6-13).
    NoMapSource {
        /// The BSP.
        path: PathBuf,
    },
    /// The project's compile profiles file could not be read (P6-20).
    ProfilesRead {
        /// The file.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// The project's compile profiles file is not a list of profiles (P6-20).
    ProfilesParse {
        /// The file.
        path: PathBuf,
        /// Why.
        error: toml::de::Error,
    },
    /// The open map's portal file is not one vis reads (P6-20).
    PortalFile {
        /// The file.
        path: PathBuf,
        /// Why.
        error: qs_map_vis::VisError,
    },
    /// No compile profile has this name (P6-20).
    UnknownProfile {
        /// The name.
        name: String,
    },
    /// The project file's text does not declare the project's modules, so no game could be
    /// written into it (PRJ-2.23).
    Stating(qc_project::StatingError),
    /// The open project has no module of this name (L-152).
    UnknownModule {
        /// The name.
        name: String,
        /// The modules it has.
        modules: Vec<String>,
    },
    /// The map compiler stopped (P6-13, QBSP-1).
    MapCompile {
        /// Why.
        error: qs_map_bsp::CompileError,
    },
    /// The light compiler stopped (P6-12, LIGHT-1).
    MapLight {
        /// Why.
        error: qs_map_light::LightError,
    },
    /// The open map's entity lump cannot be written as qbsp writes it.
    MapLump {
        /// The map.
        path: PathBuf,
        /// Why.
        error: QbspError,
    },
    /// The open map's entities do not spawn with the project's program.
    Spawn {
        /// The map.
        path: PathBuf,
        /// Why.
        error: qs_sim::WorldError,
    },
    /// The game did not keep the entity at the skill and in the kind of game given, so it
    /// cannot be fired (FIRE-5.1).
    NotSpawned {
        /// The entity.
        entity: EntityIndex,
    },
    /// The open map's playability could not be checked (L-77).
    Playability {
        /// Why.
        error: qs_bots::PlayError,
    },
    /// The entity cannot be fired (FIRE-1.3).
    NotFired {
        /// The entity.
        entity: EntityIndex,
        /// Why.
        error: qs_sim::FireError,
    },
    /// A map command could not open, change or save the open map.
    MapEdit(MapEditError),
    /// A region compile's box has no volume, or its rooms no brushes (MAP-16.1).
    NoRegion,
    /// A region compile names an entity that is in no room (MAP-16.5).
    NotInRoom {
        /// The entity.
        entity: EntityIndex,
    },
    /// Play from here with a region puts the player outside it (MAP-16.5).
    EyeOutsideRegion,
    /// The map is played from its own start and has none (L-52).
    NoPlayerStart,
    /// The map is played from its own start, in a region the start is outside (L-52).
    StartOutsideRegion,
    /// A region's sealing brushes could not be written (MAP-16.3).
    RegionSeal(qs_map::BrushError),
}

impl fmt::Display for WorkbenchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Checkpoint(error) => error.fmt(f),
            Self::Rename(error) => error.fmt(f),
            Self::Save { path, error } => {
                write!(f, "{}: cannot be written: {error}", path.display())
            }
            Self::Project(error) => error.fmt(f),
            Self::Stating(error) => error.fmt(f),
            Self::NoFile { path } => write!(f, "{}: cannot be read", path.display()),
            Self::NoProject => f.write_str("no project is open"),
            Self::NoFix { path, offset } => {
                write!(f, "{}: no quick fix at byte {offset}", path.display())
            }
            Self::NoHunk { id } => write!(f, "{id} is not staged"),
            Self::Pattern { pattern, reason } => {
                write!(f, "{pattern}: not a regular expression: {reason}")
            }
            Self::Offset { path, offset, len } => write!(
                f,
                "{}: offset {offset} is past the end of the file, {len} bytes",
                path.display()
            ),
            Self::Place { path } => write!(
                f,
                "{}: give the place as an offset, or as a line and a column",
                path.display()
            ),
            Self::OutsideProject { path, root } => write!(
                f,
                "{} is outside the project, {}: only the project's files are changed",
                path.display(),
                root.display()
            ),
            Self::Outside {
                path,
                location,
                beyond,
            } => {
                let (line, column) = (location.line(), location.column());
                write!(f, "{}: ", path.display())?;
                match beyond {
                    Beyond::Zero => write!(
                        f,
                        "line {line}, column {column} is no place: both count from 1"
                    ),
                    Beyond::NoLine { lines: 1 } => {
                        write!(f, "the file has no line {line}: it has 1 line")
                    }
                    Beyond::NoLine { lines } => {
                        write!(f, "the file has no line {line}: it has {lines} lines")
                    }
                    Beyond::PastEnd { length } => write!(
                        f,
                        "line {line} has {length} character{}, so column {column} is past its \
                         end; its last column is {}",
                        if *length == 1 { "" } else { "s" },
                        length.saturating_add(1)
                    ),
                }
            }
            Self::Reversed { path, start, end } => write!(
                f,
                "{}: the range ends at {end}, before its start at {start}",
                path.display()
            ),
            Self::NoMap => f.write_str("no map is open"),
            Self::Map { path, error } => write!(f, "{}: {error}", path.display()),
            Self::NotBuilt => f.write_str("the project's server QuakeC does not compile"),
            Self::Wad { path, error } => write!(f, "{}: {error}", path.display()),
            Self::WadWrite { path, error } => write!(f, "{}: {error}", path.display()),
            Self::UnsavedChanges { paths } => {
                let names: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
                write!(
                    f,
                    "the open project has unsaved changes in {}: save them (file.save) or throw \
                     them away (file.revert) before opening another project",
                    names.join(", ")
                )
            }
            Self::NoWorldBrushes => f.write_str(qs_map_edit::NO_WORLD_BRUSHES),
            Self::NoMapSource { path } => {
                write!(
                    f,
                    "{}: a BSP with no .map source to compile",
                    path.display()
                )
            }
            Self::ProfilesRead { path, error } => {
                write!(f, "cannot read {}: {error}", path.display())
            }
            Self::ProfilesParse { path, error } => {
                write!(
                    f,
                    "{} is not a list of compile profiles: {error}",
                    path.display()
                )
            }
            Self::PortalFile { path, error } => write!(f, "{}: {error}", path.display()),
            Self::UnknownProfile { name } => write!(f, "no compile profile is called {name:?}"),
            Self::UnknownModule { name, modules } => write!(
                f,
                "the project has no module called {name:?}; its modules are {}",
                modules.join(", ")
            ),
            Self::MapCompile { error } => write!(f, "the map does not compile: {error}"),
            Self::MapLight { error } => write!(f, "the map does not light: {error}"),
            Self::MapLump { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Spawn { path, error } => write!(f, "{}: {error}", path.display()),
            Self::NotSpawned { entity } => write!(
                f,
                "the game does not keep entity {} at that skill and in that kind of game",
                entity.get()
            ),
            Self::NotFired { entity, error } => {
                write!(f, "entity {} cannot be fired: {error}", entity.get())
            }
            Self::Playability { error } => write!(f, "the map cannot be checked: {error}"),
            Self::MapEdit(error) => error.fmt(f),
            Self::NoRegion => f.write_str("the region has no volume"),
            Self::NotInRoom { entity } => write!(
                f,
                "entity {} is in no layer or group, so it names no room",
                entity.get()
            ),
            Self::EyeOutsideRegion => {
                f.write_str("the camera is outside the region: play from inside it")
            }
            Self::StartOutsideRegion => f.write_str(
                "the map's player start is outside the region: play from the camera, inside it",
            ),
            Self::NoPlayerStart => f.write_str(
                "the map has no player start: place an info_player_start, or play from the camera",
            ),
            Self::RegionSeal(error) => write!(f, "the region's seal: {error}"),
        }
    }
}

impl Error for WorkbenchError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Project(error) => Some(error),
            Self::Stating(error) => Some(error),
            Self::MapEdit(error) => error.source(),
            Self::Rename(error) => Some(error),
            Self::Save { error, .. } => Some(error),
            Self::Checkpoint(error) => Some(error),
            Self::Map { error, .. } => Some(error),
            Self::NoFile { .. }
            | Self::NoProject
            | Self::NoFix { .. }
            | Self::NoHunk { .. }
            | Self::Pattern { .. }
            | Self::Offset { .. }
            | Self::Place { .. }
            | Self::Outside { .. }
            | Self::OutsideProject { .. }
            | Self::Reversed { .. }
            | Self::NoMap
            | Self::NotBuilt => None,
            Self::Wad { error, .. } => Some(error),
            Self::WadWrite { error, .. } => Some(error),
            Self::NoMapSource { .. } | Self::UnsavedChanges { .. } | Self::NoWorldBrushes => None,
            Self::ProfilesRead { error, .. } => Some(error),
            Self::ProfilesParse { error, .. } => Some(error),
            Self::PortalFile { error, .. } => Some(error),
            Self::UnknownProfile { .. } | Self::UnknownModule { .. } => None,
            Self::MapCompile { error } => Some(error),
            Self::MapLight { error } => Some(error),
            Self::MapLump { error, .. } => Some(error),
            Self::Spawn { error, .. } => Some(error),
            Self::NotFired { error, .. } => Some(error),
            Self::Playability { error } => Some(error),
            Self::NotSpawned { .. } => None,
            Self::NoRegion
            | Self::NotInRoom { .. }
            | Self::EyeOutsideRegion
            | Self::NoPlayerStart
            | Self::StartOutsideRegion => None,
            Self::RegionSeal(error) => Some(error),
        }
    }
}

impl From<MapEditError> for WorkbenchError {
    fn from(error: MapEditError) -> Self {
        Self::MapEdit(error)
    }
}
