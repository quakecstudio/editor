// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask hexen2 <data dir>`: what a Hexen II install's game data shows of our Hexen II
//! game (L-91): each program file loads under its definition and is refused under Quake's and
//! QuakeWorld's (H2-1.1), its edicts lay out against the definitions its CRC names, and each
//! system global and field is where those definitions put it (H2-1.3, H2-1.4). Game data is
//! never in the repository, so this runs on a local install and its output is the recorded
//! result.

use std::fs;
use std::path::{Path, PathBuf};

use qc_edict::EdictLayout;
use qc_edict::system::{SysVar, SystemDefs};
use qc_progs::{Def, Game, Progs, ReadError, ReadOptions};

/// `cargo xtask hexen2 <data dir>`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// The game directory holding the program files, `data1` of a Hexen II 1.11 install or the
    /// mission pack's `portals`.
    data: PathBuf,
}

/// Checks every program file of `args.data`; true when each check passed.
pub(crate) fn main(_root: &Path, args: &Args) -> Result<bool, String> {
    let files = program_files(&args.data)?;
    if files.is_empty() {
        return Err(format!("{}: no progs*.dat", args.data.display()));
    }
    let mut ok = true;
    for path in files {
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        ok &= check(&name, &bytes);
    }
    println!(
        "hexen2: {}",
        if ok {
            "every check passed"
        } else {
            "failures found"
        }
    );
    Ok(ok)
}

/// The files of `dir` named `progs*.dat` in any case, sorted.
fn program_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name().is_some_and(|name| {
                let name = name.to_string_lossy().to_ascii_lowercase();
                name.starts_with("progs") && name.ends_with(".dat")
            })
        })
        .collect();
    files.sort();
    Ok(files)
}

/// Prints `ok` or `FAIL` for `what`, passing on whether it held.
fn verdict(held: bool, what: &str) -> bool {
    println!("{}  {what}", if held { "ok  " } else { "FAIL" });
    held
}

/// Every check of one program file, each printed.
fn check(name: &str, bytes: &[u8]) -> bool {
    let progs = match Progs::read_with(bytes, ReadOptions::of(Game::Hexen2)) {
        Ok(progs) => progs,
        Err(error) => return verdict(false, &format!("{name}: under Hexen2: {error}")),
    };
    let crc = progs.header().crc;
    let Some(definitions) = Game::Hexen2.definitions_of(crc) else {
        return verdict(
            false,
            &format!("{name}: CRC {crc} names no Hexen II definitions"),
        );
    };
    let mut ok = verdict(
        true,
        &format!("{name}: loads under Hexen2, CRC {crc} names {definitions:?}"),
    );
    for other in [Game::Quake, Game::QuakeWorld] {
        let refused = Progs::read_with(bytes, ReadOptions::of(other)).map(drop)
            == Err(ReadError::HeaderCrc { crc });
        ok &= verdict(
            refused,
            &format!("{name}: refused under {other:?} for its CRC"),
        );
    }
    ok &= match EdictLayout::for_progs(&progs) {
        Ok(layout) => verdict(
            layout.definitions() == definitions,
            &format!(
                "{name}: edicts of {} fields laid out against {:?}",
                layout.entityfields(),
                layout.definitions()
            ),
        ),
        Err(error) => verdict(false, &format!("{name}: edict layout: {error}")),
    };
    let defs = SystemDefs::of(definitions);
    ok &= placed(name, "global", defs.globals(), |var| {
        progs.ed_find_global(var.name.as_bytes())
    });
    ok &= placed(name, "field", defs.fields(), |var| {
        progs.ed_find_field(var.name.as_bytes())
    });
    ok
}

/// Whether each of `vars` is defined in the file, by `find`, at its slot with its type, the
/// first that is not printed.
fn placed(name: &str, kind: &str, vars: &[SysVar], find: impl Fn(&SysVar) -> Option<Def>) -> bool {
    let wrong = vars.iter().find(|var| {
        !find(var).is_some_and(|def| {
            usize::try_from(def.ofs).is_ok_and(|ofs| ofs == var.slot)
                && def.def_type().etype() == Some(var.etype)
        })
    });
    match wrong {
        Some(var) => verdict(
            false,
            &format!(
                "{name}: system {kind} {} is not a {:?} at slot {}",
                var.name, var.etype, var.slot
            ),
        ),
        None => verdict(
            true,
            &format!(
                "{name}: each of the {} system {kind}s at its slot with its type",
                vars.len()
            ),
        ),
    }
}
