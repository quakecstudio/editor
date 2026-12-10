// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask codegen-corpus [--game <game>] <dir>...`: compiles every module of each
//! codebase with `qc-codegen` in the dialect its `quakec.toml` declares, or under the FTEQCC
//! profile with none (P2-07, COMP-3), as `fteqcc-profile` opens them, printing for each module that does not compile its first problem at its file and
//! line, and fails when any does not. With `--game`, each compiled program, and the program the
//! codebase ships when it has one, must load under that game's definition and be refused under
//! every other (QW-1.1, QW-1.2). With `--lowering`, it also prints how far the lowering of the
//! typed tree covers each module's bodies, and each body it could not read (ADR-0032, L-109).

use std::fs;
use std::path::{Path, PathBuf};

use qc_codegen::{CompileError, compile_module};
use qc_diag::LineIndex;
use qc_project::{Dialect, FsLoader, Module, Opening, open};
use qc_sema::{Db, FileId, ModuleInput};

use crate::oracles::Game;
use crate::oracles::rerelease::autoprototypes;

/// `cargo xtask codegen-corpus <codebase directory>...`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// The codebase directories.
    #[arg(required = true)]
    dirs: Vec<PathBuf>,
    /// The game whose definition each program must load under, such as `quakeworld` for id's
    /// `qw-qc` (QW-1.2).
    #[arg(long, value_enum)]
    game: Option<Game>,
    /// Print how far the lowering of the typed tree covers each module's bodies.
    #[arg(long)]
    lowering: bool,
    /// A compiler option every module is built with after its own (PRJ-2.18), such as
    /// `-Thexen2` for Raven's HexenC.
    #[arg(long = "option", allow_hyphen_values = true)]
    options: Vec<String>,
}

/// Runs `cargo xtask codegen-corpus` with the arguments `args`.
pub(crate) fn main(_root: &Path, args: &Args) -> Result<bool, String> {
    let mut ok = true;
    for dir in &args.dirs {
        let declared = dir.join("quakec.toml").is_file();
        // A codebase with no `quakec.toml` is read as FTEQCC reads it, as it is compiled.
        let opening = Opening {
            options: &args.options,
            bare_dialect: Dialect::Fteqcc,
        };
        let project = opening
            .open_dir(&mut FsLoader, dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let autoproto = dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(autoprototypes);
        for module in &project.modules {
            // The dialect the project declares, as `compile_codebase` reads it.
            let dialect = if declared {
                module.dialect
            } else {
                Dialect::Fteqcc
            };
            // One database a module: the lowering report and the compile read one analysis.
            let (mut db, input) = database(module, dialect, autoproto)?;
            if args.lowering {
                ok &= print_lowering(dir, module, dialect, (&mut db, &input));
            }
            match compiled(module, &mut db, &input) {
                Ok(built) => {
                    println!(
                        "ok    {} {}: {} statements",
                        dir.display(),
                        module.name,
                        built.progs.statements.len()
                    );
                    if let Some(game) = args.game {
                        let bytes = qc_progs::write(&built.progs)
                            .map_err(|e| format!("{}: {e}", dir.display()))?;
                        let what = format!("{} {}, compiled", dir.display(), module.name);
                        ok &= loads_only_under(&bytes, game.progs_game(), &what);
                    }
                }
                Err(problem) => {
                    ok = false;
                    println!("FAIL  {} {}: {problem}", dir.display(), module.name);
                }
            }
        }
        if let Some(game) = args.game {
            let game = game.progs_game();
            for name in game.progs_files() {
                let path = dir.join(name);
                if let Ok(bytes) = fs::read(&path) {
                    ok &= loads_only_under(&bytes, game, &path.display().to_string());
                }
            }
        }
    }
    println!(
        "codegen-corpus: {}",
        if ok {
            "every module compiles"
        } else {
            "failures found"
        }
    );
    Ok(ok)
}

/// Whether the program `bytes`, named `what`, loads under `game`'s definition and is refused
/// for its header CRC under every other game's (QW-1.2), each printed.
fn loads_only_under(bytes: &[u8], game: qc_progs::Game, what: &str) -> bool {
    let mut ok = true;
    for other in qc_progs::Game::ALL {
        let read = qc_progs::Progs::read_with(bytes, qc_progs::ReadOptions::of(other));
        let expected = if other == game {
            read.is_ok()
        } else {
            matches!(read, Err(qc_progs::ReadError::HeaderCrc { .. }))
        };
        let verdict = if other == game { "loads" } else { "is refused" };
        if expected {
            println!("ok    {what}: {verdict} under {other:?}");
        } else {
            ok = false;
            println!("FAIL  {what}: under {other:?}, {:?}", read.err());
        }
    }
    ok
}

/// A module's name and its statement count or first problem.
pub(crate) type ModuleBuild = (String, Result<usize, String>);

/// Each module of the codebase in `dir`, compiled as [`main`] compiles it, with its statement
/// count or its first problem (`cargo xtask compatibility`): in the dialect its `quakec.toml`
/// declares, or in `bare` when it has none. `Err` when the project cannot be opened or a file
/// read.
pub(crate) fn compile_codebase(dir: &Path, bare: Dialect) -> Result<Vec<ModuleBuild>, String> {
    let declared = dir.join("quakec.toml").is_file();
    let project = open(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let autoproto = dir
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(autoprototypes);
    project
        .modules
        .iter()
        .map(|module| {
            let dialect = if declared { module.dialect } else { bare };
            Ok((module.name.clone(), compile(module, dialect, autoproto)?))
        })
        .collect()
}

/// Compiles `module` in `dialect`: the progs' statement count, or why it did not compile.
/// `Err` only when a file cannot be read.
fn compile(
    module: &Module,
    dialect: Dialect,
    autoproto: bool,
) -> Result<Result<usize, String>, String> {
    let (mut db, input) = database(module, dialect, autoproto)?;
    Ok(compiled(module, &mut db, &input).map(|compiled| compiled.progs.statements.len()))
}

/// The server program of the codebase in `dir`, its first `ssqc` module compiled in
/// `dialect` and written as a progs (`cargo xtask entity-corpus --budget`).
pub(crate) fn server_progs(dir: &Path, dialect: Dialect) -> Result<Vec<u8>, String> {
    let project = open(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let autoproto = dir
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(autoprototypes);
    let module = project
        .modules
        .iter()
        .find(|module| module.kind == qc_project::ModuleKind::Ssqc)
        .ok_or_else(|| format!("{}: no server module", dir.display()))?;
    let (mut db, input) = database(module, dialect, autoproto)?;
    let built = compiled(module, &mut db, &input)
        .map_err(|problem| format!("{}: {problem}", dir.display()))?;
    qc_progs::write(&built.progs).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Prints how far the lowering of the typed tree covers the bodies of `module`, analysed in
/// `db` from `input` in `dialect`, and each whose tree it could not read; whether none is.
fn print_lowering(
    dir: &Path,
    module: &Module,
    dialect: Dialect,
    (db, input): (&mut Db, &ModuleInput),
) -> bool {
    let analysis = db.analyze_module(input);
    let report = qc_codegen::lowering_report(&analysis.index, dialect.into());
    println!(
        "lower {} {}: {} lowered, {} uncovered, {} incomplete",
        dir.display(),
        module.name,
        report.lowered,
        report.gaps.values().map(Vec::len).sum::<usize>(),
        report.incomplete,
    );
    let mut gaps: Vec<_> = report.gaps.iter().collect();
    // The most bodies first, ties by the gap's name, so two runs print the same lines.
    gaps.sort_by_cached_key(|(gap, functions)| {
        (std::cmp::Reverse(functions.len()), format!("{gap:?}"))
    });
    for (gap, functions) in gaps {
        println!(
            "gap   {:6} {gap:?}: {}",
            functions.len(),
            functions.join(", ")
        );
    }
    for (function, internal) in &report.failed {
        println!("FAIL  unlowered {function}: {internal:?}");
    }
    report.failed.is_empty()
}

/// A database holding `module`'s files in `dialect`, and the input that compiles it. `Err` when
/// a file cannot be read.
fn database(
    module: &Module,
    dialect: Dialect,
    autoproto: bool,
) -> Result<(Db, ModuleInput), String> {
    let mut db = Db::new();
    db.set_dialect(dialect.into());
    db.set_autoproto(autoproto);
    for (index, file) in module.graph.files.iter().enumerate() {
        let text = fs::read(&file.path).map_err(|e| format!("{}: {e}", file.path.display()))?;
        db.set_file(FileId::new(index), file.path.clone(), text);
    }
    Ok((db, ModuleInput::from_module(module)))
}

/// Compiles `module`, whose files and settings `db` and `input` hold: the compiled program, or
/// why it did not compile.
fn compiled(
    module: &Module,
    db: &mut Db,
    input: &ModuleInput,
) -> Result<qc_codegen::Compiled, String> {
    let names: Vec<String> = module
        .graph
        .files
        .iter()
        .map(|f| f.path.display().to_string())
        .collect();
    let result = compile_module(db, input, |id| {
        names.get(id.index()).cloned().unwrap_or_default()
    });
    result.map_err(|error| describe(db, &error))
}

/// Why a module did not compile, the first problem at its file and line.
fn describe(db: &Db, error: &CompileError) -> String {
    let place = |file: FileId, at: usize| {
        let path = db.file_path(file).unwrap_or_else(|| Path::new("?"));
        let line = LineIndex::new(db.file_text(file)).line(at);
        format!("{}:{line}", path.display())
    };
    match error {
        CompileError::Diagnostics(diagnostics) => {
            let count = diagnostics.len();
            diagnostics.first().map_or_else(
                || "no diagnostic".to_owned(),
                |d| {
                    format!(
                        "{} {} {} ({count} errors)",
                        place(d.file, d.diagnostic.span.start),
                        d.diagnostic.code.as_str(),
                        d.diagnostic.message
                    )
                },
            )
        }
        CompileError::Internal {
            file,
            span,
            internal,
        } => format!(
            "{} {}",
            place(*file, span.start),
            internal
                .uncompiled()
                .unwrap_or_else(|| format!("{internal:?}"))
        ),
        other => format!("{other:?}"),
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use std::fmt::Write as _;
    use std::path::PathBuf;

    use qc_codegen::compile_module;
    use qc_edict::system::SystemDefs;
    use qc_progs::{Definitions, Game};
    use qc_sema::{Db, FileId, ModuleInput};
    use qc_types::Etype;

    use super::loads_only_under;

    /// A program of system definitions `definitions`, each entry point empty, as our compiler
    /// writes it.
    fn defs_progs(definitions: Definitions) -> Vec<u8> {
        let defs = SystemDefs::of(definitions);
        // FTE-24.6: Hexen II's definitions get its CRC on FTEQCC's Hexen II target.
        let (dialect, mut source) = match definitions.game() {
            Game::Hexen2 => (
                qc_syntax::Dialect::Fteqcc,
                "#pragma target hexen2\n".to_owned(),
            ),
            Game::Quake | Game::QuakeWorld => (qc_syntax::Dialect::Vanilla, String::new()),
        };
        source.push_str(&defs.defs_source());
        for var in defs.globals() {
            if var.etype == Etype::Function {
                _ = writeln!(source, "void() {} = {{}};", var.name);
            }
        }
        let mut db = Db::new();
        db.set_dialect(dialect);
        let mut input = ModuleInput::default();
        db.set_file(
            FileId::new(0),
            PathBuf::from("defs.qc"),
            source.into_bytes(),
        );
        input.compiled.push(FileId::new(0));
        let compiled = compile_module(&mut db, &input, |_| "defs.qc".to_owned()).unwrap();
        qc_progs::write(&compiled.progs).unwrap()
    }

    // spec QW-1.2: a program loads under its own game's definition and is refused for its
    // header CRC under the other's
    #[test]
    fn a_program_loads_only_under_its_game() {
        for definitions in Definitions::ALL {
            let game = definitions.game();
            let bytes = defs_progs(definitions);
            assert!(loads_only_under(&bytes, game, "defs"), "{game:?}");
            for other in Game::ALL.into_iter().filter(|&other| other != game) {
                assert!(
                    !loads_only_under(&bytes, other, "defs"),
                    "{game:?} as {other:?}"
                );
            }
        }
        assert!(!loads_only_under(b"not a program", Game::Quake, "junk"));
    }
}
