// SPDX-License-Identifier: GPL-3.0-or-later

//! Why the play loop could not do what it was asked.

use std::path::PathBuf;

use qc_progs::{Game, NotPlayed};
use qs_engine::{ClientError, LaunchError, RunRootError};
use qs_install::Title;
use qs_units::DVec3;

use super::game_options::GameOptionsError;
use crate::{Gravity, ModuleBuilt, Reported, WorkbenchError};

/// Why a preview command did not do what it was asked.
#[derive(Debug)]
pub enum PreviewError {
    /// No project is open, or it could not be built.
    Build(WorkbenchError),
    /// The project built no program, so there is nothing to play.
    NothingBuilt(Vec<ModuleBuilt>),
    /// Play failed on a file the program precaches that is in neither the project nor the game
    /// (QCD-7.124, L-151): the failure, the file and where it is precached, `defs.qc:12`.
    Precached {
        /// The failure, which names the file.
        failure: Box<PreviewError>,
        /// The file.
        file: String,
        /// Where the call that precaches it is.
        at: String,
    },
    /// The module's program could not be copied into the mod's folder, `build/<mod>/`, where
    /// the run root links it (L-173).
    PlaceProgram {
        /// The program, or its line map.
        from: PathBuf,
        /// Where it was to go.
        to: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// The install has no game folder of that name (L-247).
    NoGameFolder {
        /// The name asked for.
        folder: String,
        /// The install's base directory looked in.
        base: PathBuf,
    },
    /// The engine asked for does not play the install's game (ENGT-3.16).
    NotPlayed(NotPlayed),
    /// No game was found, or the folder given holds none.
    NoGame {
        /// The folder given, if any.
        folder: Option<PathBuf>,
        /// The game looked for.
        title: Title,
    },
    /// The program built declares no game's system definitions, so no engine loads it
    /// (PRJ-3.19).
    NoSystemDefinitions {
        /// The program.
        program: PathBuf,
        /// The game the project is for.
        plays: Game,
    },
    /// The program built is for another game than the one the project is for (PRJ-3.19).
    WrongGame {
        /// The program.
        program: PathBuf,
        /// The game its header names.
        built_for: Game,
        /// The game the project is for.
        plays: Game,
    },
    /// The run root could not be made.
    RunRoot(RunRootError),
    /// The host did not start or connect.
    Launch(LaunchError),
    /// The host answered a command with an error, or went away.
    Bridge(ClientError),
    /// The command needs a running host.
    NotRunning,
    /// The project's game or target was changed while its game runs, and the host keeps the game
    /// and the engine it was started with (ENGT-3.17).
    OtherProfile,
    /// Fields are edited only while the game is paused.
    NotPaused,
    /// The selected edict has no such field, or nothing is selected.
    NoField(String),
    /// The text is not a value of the field's type.
    BadValue {
        /// The field.
        field: String,
        /// Its type.
        kind: String,
    },
    /// A file the command writes could not be written.
    Write(PathBuf, std::io::Error),
    /// The player's box fits nowhere near the eye given: in or beside solid, or off the map.
    NoRoom(DVec3),
    /// The player's box fits nowhere near the map's own player start, whose origin this is.
    NoRoomAtStart(DVec3),
    /// The game, the players and the bots asked for do not make a game (L-86).
    GameOptions(GameOptionsError),
    /// The project's program has no statement on the line, so a breakpoint there would never
    /// stop the game (BRIDGE-4.9).
    NoStatement {
        /// The file.
        file: PathBuf,
        /// The line.
        line: u32,
    },
}

impl core::fmt::Display for PreviewError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Build(error) => write!(f, "{error}"),
            Self::NothingBuilt(modules) => {
                // L-168: the first error, where it is, then how many more there are.
                let failed = modules.iter().filter(|m| !m.built).count();
                let errors: Vec<&Reported> = modules
                    .iter()
                    .flat_map(|m| &m.problems)
                    .filter(|problem| problem.gravity == Gravity::Error)
                    .collect();
                let plural = |n: usize| if n == 1 { "" } else { "s" };
                write!(
                    f,
                    "the project built no program: {} error{} in {failed} module{}",
                    errors.len(),
                    plural(errors.len()),
                    plural(failed)
                )?;
                let Some(first) = errors.first() else {
                    return Ok(());
                };
                f.write_str(", the first ")?;
                if let Some(place) = &first.place {
                    let file = place.path.file_name().unwrap_or(place.path.as_os_str());
                    write!(
                        f,
                        "at {}:{}: ",
                        file.to_string_lossy(),
                        place.location.line()
                    )?;
                }
                write!(f, "{}: {}", first.code, first.message)
            }
            Self::Precached { failure, file, at } => write!(
                f,
                "{failure}: {at} precaches {file}, which is in neither the project nor the game"
            ),
            Self::PlaceProgram { from, to, error } => write!(
                f,
                "{} could not be copied to {}, the mod's folder the game plays: {error}",
                from.display(),
                to.display()
            ),
            Self::NoGameFolder { folder, base } => {
                write!(f, "{}: no game folder {folder} here", base.display())
            }
            Self::NotPlayed(error) => error.fmt(f),
            Self::NoGame {
                folder: Some(path),
                title,
            } => write!(f, "{}: no {} game here", path.display(), title.name()),
            Self::NoGame {
                folder: None,
                title,
            } => {
                write!(f, "no {} install was found", title.name())
            }
            Self::NoSystemDefinitions { program, plays } => {
                let file = match plays {
                    Game::Quake | Game::QuakeWorld => "defs.qc",
                    Game::Hexen2 => "global.hc and entity.hc",
                };
                write!(
                    f,
                    "the program does not start with {}'s system definitions, the globals and \
                     fields its engine reads, so {} cannot load it: put {}'s {file} first in \
                     progs.src ({})",
                    plays.title(),
                    plays.title(),
                    plays.title(),
                    program.display()
                )
            }
            Self::WrongGame {
                program,
                built_for,
                plays,
            } => write!(
                f,
                "the program is built for {}, and the project is for {}: build it with {}'s \
                 system definitions, or name game = \"{}\" in quakec.toml ({})",
                built_for.title(),
                plays.title(),
                plays.title(),
                built_for.name(),
                program.display()
            ),
            Self::RunRoot(error) => write!(f, "{error}"),
            Self::Launch(error) => write!(f, "{error}"),
            Self::Bridge(error) => write!(f, "{error}"),
            Self::OtherProfile => f.write_str(
                "the project is now for another game or engine than the running game; stop the game and play it again",
            ),
            Self::NotRunning => f.write_str("the game is not running"),
            Self::NotPaused => f.write_str("pause the game to edit its fields"),
            Self::NoField(field) => write!(f, "the selected entity has no field {field}"),
            Self::BadValue { field, kind } => write!(f, "{field} takes a {kind}"),
            Self::Write(path, error) => write!(f, "{}: {error}", path.display()),
            Self::NoRoom(eye) => {
                let [x, y, z] = eye.get();
                write!(
                    f,
                    "there is no room for the player at ({x} {y} {z}) or above or below it: \
                     move the camera out of the wall, the floor or the door or other entity it \
                     is in"
                )
            }
            Self::NoRoomAtStart(start) => {
                let [x, y, z] = start.get();
                write!(
                    f,
                    "there is no room for the player at the map's player start, ({x} {y} {z}), \
                     or above or below it: move the info_player_start out of the wall, the \
                     floor or the door or other entity it is in"
                )
            }
            Self::GameOptions(error) => write!(f, "{error}"),
            Self::NoStatement { file, line } => write!(
                f,
                "no statement is on line {line} of {}, so a breakpoint there would never stop \
                 the game",
                file.display()
            ),
        }
    }
}

impl std::error::Error for PreviewError {}

impl From<ClientError> for PreviewError {
    fn from(error: ClientError) -> Self {
        Self::Bridge(error)
    }
}
