// SPDX-License-Identifier: GPL-3.0-or-later

//! `quakec-ide doctor`: what an installed QuakeC Studio can reach where it runs (P4-18): the
//! games it finds, the preview host beside it started headless on a game and stopped over its
//! bridge, and the system keychain, an entry written, read back and deleted. The release's
//! install tests run it from each package, the Flatpak's from inside its sandbox, so a package
//! that cannot find Steam, start the host or reach the keychain fails before it ships.
//!
//! Each check prints one `ok`, `WARN` or `FAIL` line, as the repository's other checks do: a
//! warning is what does not stop the IDE but stops Play, such as no game found.

use std::io::Write;
use std::path::{Path, PathBuf};

use qc_progs::Game;
use qs_engine::{Flavour, LaunchSpec, locate_host, prepare_run_root};
use qs_install::{Install, Title};
use qs_models::{KeyStore, Keychain, Secret};
use qs_workbench::Installs;

/// The keychain entry the check writes and deletes; the agent's keys are under other names.
const KEYCHAIN_PROBE: &str = "quakec-ide-doctor";

/// The map the host is started on for Quake, which every edition and LibreQuake has.
const QUAKE_START_MAP: &str = "start";

/// The map the host is started on for Hexen II, the first of every edition (H2-9.4).
const HEXEN2_START_MAP: &str = "demo1";

/// The checks `doctor` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, clap::ValueEnum)]
pub(crate) enum Check {
    /// The game installs found in the stores' usual places.
    Games,
    /// The preview host beside this program, started headless and stopped.
    Host,
    /// The system keychain.
    Keychain,
}

impl Check {
    /// Every check, in the order they run.
    pub(crate) const ALL: [Self; 3] = [Self::Games, Self::Host, Self::Keychain];

    /// The word a check's line starts with.
    const fn name(self) -> &'static str {
        match self {
            Check::Games => "games",
            Check::Host => "preview host",
            Check::Keychain => "keychain",
        }
    }
}

/// What `doctor` was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Doctor {
    /// The checks to run.
    pub(crate) checks: Vec<Check>,
    /// The game folder chosen for each title (PRJ-3.14); the host plays Quake's, else Hexen
    /// II's, else the first install found.
    pub(crate) chosen: Installs,
    /// Whether finding no game fails the games check.
    pub(crate) require_game: bool,
}

/// One check's outcome: what it found, or why it failed.
type Outcome = Result<Found, String>;

/// What a check that did not fail found.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    /// All is well: what was found.
    Ok(String),
    /// Something the user should act on, with how.
    Warn(String),
}

/// What `games` says when it finds nothing, with how to choose a game.
const NO_GAME: &str = "none found in the stores' usual places; name one with --game, or choose \
    the game folder in QuakeC Studio, which the command line then uses";

impl Doctor {
    /// Runs `doctor`, writing a line per check to `out`; whether every check passed.
    pub(crate) fn run(&self, out: &mut impl Write) -> std::io::Result<bool> {
        let installs: Vec<Install> = Title::ALL
            .into_iter()
            .flat_map(Title::find_installs)
            .collect();
        let mut passed = true;
        for check in Check::ALL {
            if !self.checks.contains(&check) {
                continue;
            }
            let outcome = match check {
                Check::Games => {
                    let requirement = if self.require_game {
                        Requirement::Required
                    } else {
                        Requirement::Optional
                    };
                    games(&self.chosen, &installs, requirement)
                }
                Check::Host => {
                    let game = self
                        .chosen
                        .quake
                        .as_deref()
                        .or(self.chosen.hexen2.as_deref());
                    host(game, &installs).map(Found::Ok)
                }
                Check::Keychain => keychain(&Keychain).map(Found::Ok),
            };
            match outcome {
                Ok(Found::Ok(found)) => writeln!(out, "ok    {}: {found}", check.name())?,
                Ok(Found::Warn(what)) => writeln!(out, "WARN  {}: {what}", check.name())?,
                Err(why) => {
                    passed = false;
                    writeln!(out, "FAIL  {}: {why}", check.name())?;
                }
            }
        }
        Ok(passed)
    }
}

/// Whether `doctor` fails when no game is found (`--require-game`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Requirement {
    /// It fails.
    Required,
    /// It only reports it.
    Optional,
}

/// The game folders `chosen` (by `--game`, `QS_GAME_DIR` or in the app), Quake's then Hexen
/// II's, then the installs found, by game, store and folder; with neither, or a chosen folder
/// that is not there, a warning saying how to choose one, or a failure when one is required.
fn games(chosen: &Installs, installs: &[Install], requirement: Requirement) -> Outcome {
    let folders: Vec<(Title, &Path)> = Title::ALL
        .into_iter()
        .filter_map(|title| chosen.of(title).map(|folder| (title, folder)))
        .collect();
    if let Some((_, folder)) = folders.iter().find(|(_, folder)| !folder.is_dir()) {
        let gone = format!(
            "the chosen game folder {} is not there; name one with --game, or choose the game \
             folder in QuakeC Studio again",
            folder.display()
        );
        return match requirement {
            Requirement::Required => Err(gone),
            Requirement::Optional => Ok(Found::Warn(gone)),
        };
    }
    let mut found: Vec<String> = folders
        .iter()
        .map(|(title, folder)| match title {
            Title::Quake => format!("chosen: {}", folder.display()),
            Title::Hexen2 => format!("chosen for {}: {}", title.name(), folder.display()),
        })
        .collect();
    found.extend(installs.iter().map(|install| {
        format!(
            "{} ({:?}) at {}",
            install.title.name(),
            install.source,
            install.root.display()
        )
    }));
    if !found.is_empty() {
        return Ok(Found::Ok(found.join("; ")));
    }
    match requirement {
        Requirement::Required => Err(NO_GAME.to_owned()),
        Requirement::Optional => Ok(Found::Warn(NO_GAME.to_owned())),
    }
}

/// The host beside this program, started headless on `game`, a Quake or a Hexen II folder (or
/// the first install with an original game), as that game, and stopped over its bridge.
fn host(game: Option<&Path>, installs: &[Install]) -> Result<String, String> {
    let me = std::env::current_exe().map_err(|e| format!("this program's path: {e}"))?;
    let path = locate_host(None, &me).map_err(|e| e.to_string())?;
    let install = match game {
        Some(folder) => examined(folder)?,
        None => installs
            .iter()
            .find(|install| install.original.is_some())
            .cloned()
            .ok_or_else(|| {
                format!(
                    "found at {}, but no game to start it on: name one with --game",
                    path.display()
                )
            })?,
    };
    let (flavour, definition, start_map) = match install.title {
        Title::Quake => (Flavour::Original, Game::Quake, QUAKE_START_MAP),
        Title::Hexen2 => (Flavour::Hexen2, Game::Hexen2, HEXEN2_START_MAP),
    };
    let base = install
        .original
        .ok_or_else(|| format!("{}: no original game here", install.root.display()))?;
    let scratch = std::env::temp_dir().join(format!("quakec-ide-doctor-{}", std::process::id()));
    let mut run_root =
        prepare_run_root(&scratch, flavour, &base, "doctor", None).map_err(|e| e.to_string())?;
    // A game that is not the registered one refuses a mod (FS-4.5); `id1` alone always plays.
    run_root.game = None;
    let spec = LaunchSpec {
        host: path.clone(),
        run_root,
        map: Some(start_map.to_owned()),
        socket: socket(),
        extra: vec![
            LaunchSpec::HEADLESS.to_owned(),
            LaunchSpec::DEFINITION.to_owned(),
            definition.name().to_owned(),
        ],
    };
    let mut running = spec
        .launch("quakec-ide doctor")
        .map_err(|e| e.to_string())?;
    let stopped = running
        .client
        .shutdown()
        .map_err(|e| format!("shutdown: {e}"));
    if stopped.is_err() {
        // The host is of no use once its bridge failed.
        running.child.kill().ok();
    }
    let status = running.child.wait().map_err(|e| e.to_string());
    // The run root is scratch; a file left in it does no harm.
    std::fs::remove_dir_all(&scratch).ok();
    stopped?;
    let status = status?;
    if !status.success() {
        return Err(format!("{} stopped with {status}", path.display()));
    }
    Ok(format!(
        "{} played {start_map} on {} ({}) and stopped",
        path.display(),
        base.path.display(),
        install.title.name()
    ))
}

/// The install of Quake or of Hexen II at `folder`, the one `--game` names.
fn examined(folder: &Path) -> Result<Install, String> {
    Title::ALL
        .into_iter()
        .find_map(|title| title.examine_folder(folder))
        .ok_or_else(|| {
            format!(
                "{}: no game here: neither Quake's id1 nor Hexen II's data1",
                folder.display()
            )
        })
}

/// The socket or named pipe the host listens at, unique to this run.
fn socket() -> PathBuf {
    let name = format!("quakec-ide-doctor-{}", std::process::id());
    if cfg!(windows) {
        PathBuf::from(format!(r"\\.\pipe\{name}"))
    } else {
        std::env::temp_dir().join(format!("{name}.sock"))
    }
}

/// An entry written to `store`, read back the same and deleted.
fn keychain(store: &impl KeyStore) -> Result<String, String> {
    let probe = Secret::new(format!("doctor-{}", std::process::id()));
    store
        .set(KEYCHAIN_PROBE, &probe)
        .map_err(|e| format!("cannot write an entry: {e}"))?;
    let read = store.get(KEYCHAIN_PROBE);
    let deleted = store.delete(KEYCHAIN_PROBE);
    match read {
        Ok(Some(back)) if back == probe => {}
        Ok(Some(_)) => return Err("an entry read back differs from the one written".to_owned()),
        Ok(None) => return Err("an entry written is not there to read".to_owned()),
        Err(e) => return Err(format!("cannot read an entry: {e}")),
    }
    deleted.map_err(|e| format!("cannot delete an entry: {e}"))?;
    Ok("an entry written, read back and deleted".to_owned())
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use qs_models::{KeyStore as _, MemoryKeys};

    use std::path::Path;

    use qs_install::Title;
    use qs_workbench::Installs;

    use super::{Check, Doctor, Found, NO_GAME, Requirement, examined, games, keychain};

    /// A fresh folder for test `name` holding an empty `pak0.pak` in `base`.
    fn game_folder(name: &str, base: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("qs-doctor-{name}-{}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(base)).unwrap();
        std::fs::write(dir.join(base).join("pak0.pak"), b"PACK").unwrap();
        dir
    }

    // spec PRJ-3.15, H2-9.1: --game takes a Quake folder or a Hexen II one, and the games check
    // names each install's game; a folder with neither base is refused, naming both
    #[test]
    fn a_hexen2_folder_is_a_game() {
        let h2 = game_folder("hexen2", "data1");
        let install = examined(&h2).unwrap();
        assert_eq!(install.title, Title::Hexen2);
        let found = games(
            &Installs::default(),
            std::slice::from_ref(&install),
            Requirement::Required,
        )
        .unwrap();
        let line = format!("Hexen II ({:?}) at {}", install.source, h2.display());
        assert_eq!(found, Found::Ok(line));
        let quake = examined(&game_folder("quake", "id1")).unwrap();
        assert_eq!(quake.title, Title::Quake);
        let neither = game_folder("neither", "maps");
        let error = examined(&neither).unwrap_err();
        assert!(
            error.ends_with("no game here: neither Quake's id1 nor Hexen II's data1"),
            "{error}"
        );
    }

    // No spec statement: P4-18: the keychain check writes, reads back and deletes its entry,
    // leaving the store as it found it
    #[test]
    fn the_keychain_check_leaves_nothing_behind() {
        let store = MemoryKeys::new();
        assert!(keychain(&store).is_ok());
        assert_eq!(store.get(super::KEYCHAIN_PROBE).unwrap(), None);
    }

    // No spec statement: P4-18, L-133: finding no game warns, saying how to choose one, and
    // fails when one is required; a folder chosen by --game or in the app is a game found when
    // it is there
    #[test]
    fn no_game_warns_and_fails_only_when_one_is_required() {
        let none = Installs::default();
        let quake = |folder: &Path| Installs {
            quake: Some(folder.to_path_buf()),
            hexen2: None,
        };
        assert_eq!(
            games(&none, &[], Requirement::Optional),
            Ok(Found::Warn(NO_GAME.to_owned()))
        );
        assert!(NO_GAME.contains("--game") && NO_GAME.contains("QuakeC Studio"));
        assert_eq!(
            games(&none, &[], Requirement::Required),
            Err(NO_GAME.to_owned())
        );
        let chosen = std::env::temp_dir();
        assert_eq!(
            games(&quake(&chosen), &[], Requirement::Required),
            Ok(Found::Ok(format!("chosen: {}", chosen.display())))
        );
        // spec PRJ-3.14: Hexen II's folder saved in the app is a game found too.
        let both = Installs {
            quake: Some(chosen.clone()),
            hexen2: Some(chosen.clone()),
        };
        assert_eq!(
            games(&both, &[], Requirement::Required),
            Ok(Found::Ok(format!(
                "chosen: {0}; chosen for Hexen II: {0}",
                chosen.display()
            )))
        );
        let gone = chosen.join(format!("qs-doctor-gone-{}", std::process::id()));
        let hexen2_gone = Installs {
            quake: None,
            hexen2: Some(gone.clone()),
        };
        assert!(games(&hexen2_gone, &[], Requirement::Required).is_err());
        let refused = games(&quake(&gone), &[], Requirement::Required);
        assert!(
            refused
                .as_ref()
                .is_err_and(|why| why.contains("is not there")),
            "{refused:?}"
        );
        assert!(matches!(
            games(&quake(&gone), &[], Requirement::Optional),
            Ok(Found::Warn(_))
        ));
    }

    // No spec statement: P4-18: only the checks asked for run, each a line
    #[test]
    fn only_the_checks_asked_for_run() {
        let mut out = Vec::new();
        let doctor = Doctor {
            checks: vec![Check::Games],
            chosen: Installs::default(),
            require_game: false,
        };
        assert!(doctor.run(&mut out).unwrap());
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(
            text.starts_with("ok    games: ") || text.starts_with("WARN  games: "),
            "{text}"
        );
    }
}
