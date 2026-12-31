// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask engine-signs <codebase or .dat>...`: what in each program tells which engine it
//! was made for (P8-06), as a Markdown table row a program. A codebase's modules are compiled as
//! `codegen-corpus` compiles them; a `.dat` file is read as it is. `docs/spikes/engine-signs.md`
//! explains the columns.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use qc_engines::{BuiltinRef, EngineBuiltins};
use qc_progs::hexen2_opcode::Hexen2Opcode;
use qc_progs::opcode::Opcode;
use qc_progs::{Engine, Format, Game, GameProfile, Op, Progs, ReadOptions};
use qc_project::{Dialect, ModuleKind, open};

use crate::codegen_corpus::{compiled, database};
use crate::oracles::rerelease::autoprototypes;

/// `cargo xtask engine-signs <codebase or .dat>...`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// Codebase directories and program files.
    #[arg(required = true)]
    paths: Vec<PathBuf>,
}

/// Runs `cargo xtask engine-signs` with the arguments `args`.
pub(crate) fn main(_root: &Path, args: &Args) -> Result<bool, String> {
    println!("| {} |", COLUMNS.join(" | "));
    println!("|{}", " --- |".repeat(COLUMNS.len()));
    let mut ok = true;
    for path in &args.paths {
        // A codebase's own folder is often `src`, which names nothing.
        let shown = path
            .iter()
            .rev()
            .find(|part| *part != "src")
            .unwrap_or_default()
            .to_string_lossy();
        if path.is_file() {
            let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let folder = path.parent().unwrap_or(path);
            let beside = Beside {
                csprogs: folder.join("csprogs.dat").is_file(),
                menu: folder.join("menu.dat").is_file(),
                manifest: has_manifest(folder)?,
            };
            let name = path.display().to_string();
            println!(
                "{}",
                Signs::read(&bytes, kind_of(path))?.row(&name, &beside)
            );
            continue;
        }
        let declared = path.join("quakec.toml").is_file();
        let project = open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let has = |kind| project.modules.iter().any(|module| module.kind == kind);
        let beside = Beside {
            csprogs: has(ModuleKind::Csqc),
            menu: has(ModuleKind::Menuqc),
            manifest: has_manifest(path)?,
        };
        for module in &project.modules {
            let dialect = if declared {
                module.dialect
            } else {
                Dialect::Fteqcc
            };
            let (mut db, input) = database(module, dialect, autoprototypes(&shown))?;
            let name = format!("{shown} {}", module.name);
            match compiled(module, &mut db, &input) {
                Ok(built) => {
                    let bytes =
                        qc_progs::write(&built.progs).map_err(|e| format!("{name}: {e}"))?;
                    println!("{}", Signs::read(&bytes, module.kind)?.row(&name, &beside));
                }
                Err(problem) => {
                    ok = false;
                    println!("FAIL  {name}: {problem}");
                }
            }
        }
    }
    Ok(ok)
}

/// The table's columns.
const COLUMNS: [&str; 11] = [
    "Program",
    "Kind",
    "Header CRC",
    "Format",
    "Opcodes its game's engine lacks",
    "Builtins declared",
    "Builtins called, and how many each engine lacks",
    "`csprogs.dat`",
    "`menu.dat`",
    "FTE manifest",
    "Engine found",
];

/// What a game folder has beside its server program.
struct Beside {
    csprogs: bool,
    menu: bool,
    manifest: bool,
}

/// Whether `folder` has one of FTE's manifests, a `.fmf` file.
fn has_manifest(folder: &Path) -> Result<bool, String> {
    let files = fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    Ok(files
        .flatten()
        .any(|file| file.path().extension() == Some(OsStr::new("fmf"))))
}

/// The kind of the program an engine loads from a file of `path`'s name.
fn kind_of(path: &Path) -> ModuleKind {
    match path.file_name().and_then(OsStr::to_str) {
        Some("csprogs.dat") => ModuleKind::Csqc,
        Some("menu.dat") => ModuleKind::Menuqc,
        Some(_) | None => ModuleKind::Ssqc,
    }
}

/// What one program says of its engine.
struct Signs {
    kind: ModuleKind,
    /// The game its header CRC is of; none for a program whose definitions are its own.
    game: Option<Game>,
    format: Format,
    /// The opcodes past the ones its game's own engine has.
    opcodes: BTreeSet<String>,
    /// How many builtins it declares.
    declared: usize,
    /// The builtins it calls by the function's own name in a call statement.
    called: Vec<BuiltinRef>,
    /// The engine that ENGT-6 finds for a game folder with this program.
    found: Engine,
}

impl Signs {
    fn read(bytes: &[u8], kind: ModuleKind) -> Result<Self, String> {
        let progs = Progs::read_with(bytes, ReadOptions::UNCHECKED).map_err(|e| e.to_string())?;
        let game = progs.game();
        let mut opcodes = BTreeSet::new();
        let mut slots = BTreeSet::new();
        for statement in progs.statements() {
            let name = opcode_name(statement.op);
            if !own_opcode(game.unwrap_or(Game::Quake), statement.op) {
                opcodes.insert(name.clone());
            }
            if name.starts_with("CALL") {
                slots.insert(statement.a);
            }
        }
        let functions: BTreeSet<i32> = slots
            .into_iter()
            .filter_map(|slot| progs.globals().get(usize::try_from(slot).ok()?))
            .map(qc_types::Slot::as_i32)
            .collect();
        let called = functions
            .into_iter()
            .filter(|&index| index > 0)
            .filter_map(|index| progs.functions().get(usize::try_from(index).ok()?))
            .filter_map(|function| {
                let name = String::from_utf8_lossy(progs.string(function.s_name)?);
                match (function.builtin_number(), function.first_statement) {
                    (Some(number), _) => u32::try_from(number).ok().map(BuiltinRef::Number),
                    // PROGS-21.2: FTE looks a function with no body up by its name.
                    (None, 0) => Some(BuiltinRef::Name(name.into_owned())),
                    (None, _) => None,
                }
            })
            .collect();
        let declared = progs
            .functions()
            .iter()
            .filter(|function| function.builtin_number().is_some())
            .count();
        Ok(Self {
            kind,
            game,
            format: progs.format(),
            opcodes,
            declared,
            called,
            found: GameProfile::of_program(game.unwrap_or_default(), &progs).engine(),
        })
    }

    /// The program's row, named `name`.
    fn row(&self, name: &str, beside: &Beside) -> String {
        let game = self
            .game
            .map_or_else(|| "no game's".to_owned(), |game| format!("{game:?}"));
        let opcodes = match self.opcodes.first() {
            None => "none".to_owned(),
            Some(first) => format!("{}, such as `{first}`", self.opcodes.len()),
        };
        let lacking: Vec<String> = GameProfile::of_game(self.game.unwrap_or(Game::Quake))
            .map(|profile| (profile, EngineBuiltins::new(profile, self.kind)))
            .map(|(profile, builtins)| {
                let engine = profile.engine().name();
                if !builtins.exist() {
                    return format!("{engine} loads none");
                }
                let missing = self
                    .called
                    .iter()
                    .filter(|builtin| builtin.lookup(builtins).is_none())
                    .count();
                format!("{engine} {missing}")
            })
            .collect();
        let yes = |has: bool| if has { "yes" } else { "no" };
        format!(
            "| {name} | {:?} | {game} | {:?} | {opcodes} | {} | {}: {} | {} | {} | {} | {} |",
            self.kind,
            self.format,
            self.declared,
            self.called.len(),
            lacking.join(", "),
            yes(beside.csprogs),
            yes(beside.menu),
            yes(beside.manifest),
            self.found.name(),
        )
    }
}

/// Whether `game`'s own engine has the opcode `number`.
fn own_opcode(game: Game, number: u32) -> bool {
    let ids = Opcode::from_number(number).is_some();
    match game {
        Game::Quake | Game::QuakeWorld => ids,
        Game::Hexen2 => ids || Hexen2Opcode::from_number(number).is_some(),
    }
}

/// The name of opcode `number`: id's, or FTE's past id's, or the number.
fn opcode_name(number: u32) -> String {
    if let Some(op) = Opcode::from_number(number) {
        return op.name().to_owned();
    }
    usize::try_from(number)
        .ok()
        .and_then(|at| Op::ALL.get(at))
        .map_or_else(|| number.to_string(), |op| op.name().to_owned())
}
