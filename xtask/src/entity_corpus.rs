// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask entity-corpus [--write] [--maps <dir>]... <codebase>...`: the entity definitions
//! `qc-entities` derives from each codebase's spawn functions (P5-03, MAP-1), as the FGD file
//! `project.entities` writes, compared with the golden file
//! `docs/spec/vectors/entities/<dir name>.fgd`; `--write` rewrites the golden file instead.
//!
//! With `--maps`, every map under each directory, a `.bsp` in a `.pak` or on its own, is read
//! with `qs-bsp` and its entity lump with `qs-map`, and each codebase must define a class for
//! every classname the maps use: the engine frees an entity whose classname names no function
//! (EDICT-8.5). The maps CI holds are LibreQuake's; a game folder with id's maps checks those.
//! Each map is also checked against each codebase as `map.check` does (MAP-8, P5-04), and the
//! diagnostics counted; and in each, the first key of a field is misspelt, and the check must
//! report it with that field as the fix (MAP-8.2).
//!
//! With `--logic` too, each map is opened with each codebase and its triggers fired as
//! `map.logic_issues` fires them (L-76, FIRE-4): the issues found are printed by kind and
//! counted, and a map the codebase's program cannot spawn is listed. A corpus map's issues fail
//! nothing: the corpus is not ours to put right, and the counts are the record of a run. Four
//! levels `qs-map-gen` makes are fired too, and any issue in one of them, or one that does not
//! spawn, fails the check: the generator is ours.
//!
//! With `--playable`, four levels `qs-map-gen` makes are played with each codebase's program, as
//! `map.playability` plays a map (L-77, MAP-36, BOT-12). The check fails when the player does not reach the
//! exit of one, is trapped in one, or never comes to a key of one: the generator is ours.
//!
//! With `--balance`, each map is opened with each codebase and its balance sheets made as
//! `map.balance` makes them (L-78, BALANCE-2): on every skill and in every kind of game, the
//! sheet's monsters and secrets must be the program's own `total_monsters` and `total_secrets`
//! after the spawn, or the check fails; what the sheet of normal skill in single player holds is
//! printed, the record of a run. A map the program cannot spawn is listed and fails nothing, but
//! a program that gives no map a sheet, as one that does not build, fails the check.
//!
//! With `--budget`, each map is opened with each codebase and its budget made as `map.budget`
//! makes it (L-79, BUDGET-2.3): its edicts, precached models and sounds and light styles must
//! be those of the game started on the same map with id's limits, on each skill, or the check
//! fails; a map past id's limits, which that game cannot start, is listed and compared with
//! nothing. Each map's target line is printed, the record of a run.
//!
//! With `--release`, each map's BSP is opened alone and `map.issues` run on it, and the issues
//! of the release checklist (L-99, RELEASE-1, RELEASE-2) printed for each, the record of a run.
//! [`CLEAN_MAP`], a LibreQuake level that Ironwail's checklist passes, must have none, or the
//! check fails.
//!
//! The codebases come from `cargo xtask corpus fetch id-1.01 rerelease`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use qc_entities::{EntitySchema, MapDiagnosticKind};

use crate::codegen_corpus::server_progs;
use crate::evals::Context;
use qs_bsp::{Bsp, BspLoader};
use qs_map::MapFile;
use qs_map_edit::{MAP_ISSUES, MAP_OPEN, MapGame as _, MapIssues};
use qs_pak::Pak;
use qs_workbench::entity_classes::PROJECT_ENTITIES;
use qs_workbench::map_balance::{MAP_BALANCE, MapBalance, SKILLS};
use qs_workbench::map_budget::{MAP_BUDGET, MapBudget, MapLimit, Used};
use qs_workbench::map_filter::{GameMode, Skill};
use qs_workbench::map_logic::MAP_LOGIC_ISSUES;
use qs_workbench::map_playable::{ExitReach, MAP_PLAYABILITY, Playability, SeenLevel, Sought};
use qs_workbench::{
    Config, Dialect, FsLoader, OPEN_PROJECT, RELEASE_CHECKLIST, Workbench, register,
};

/// Where the golden files are, under the repository root.
const GOLDEN: &str = "docs/spec/vectors/entities";

/// The codebase read in the vanilla dialect; every other is FTEQCC's.
const VANILLA: &str = "id-1.01";

/// `cargo xtask entity-corpus`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// Write the golden files instead of comparing with them.
    #[arg(long)]
    write: bool,
    /// A directory of maps (`.pak` files and `.bsp` files, searched below it) whose
    /// classnames each codebase must define; repeated for several.
    #[arg(long = "maps")]
    maps: Vec<PathBuf>,
    /// Also fire each map's triggers with each codebase's program and count the logic
    /// issues (`map.logic_issues`).
    #[arg(long)]
    logic: bool,
    /// Also play generated levels with each codebase's program (`map.playability`).
    #[arg(long)]
    playable: bool,
    /// Also make each map's balance sheets with each codebase's program (`map.balance`).
    #[arg(long)]
    balance: bool,
    /// Also make each map's budget with each codebase's program (`map.budget`) and compare
    /// its spawn counts with the game's.
    #[arg(long)]
    budget: bool,
    /// Also print each map's release checklist issues (`map.issues`), and fail when
    /// [`CLEAN_MAP`] has any.
    #[arg(long)]
    release: bool,
    /// Each codebase directory.
    #[arg(required = true)]
    codebases: Vec<PathBuf>,
}

pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    let mut used: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut maps = Vec::new();
    let mut compiled = Vec::new();
    for dir in &args.maps {
        for (label, map, bsp) in read_maps(dir)? {
            for classname in map.entities.iter().filter_map(|e| e.classname()) {
                let classname = String::from_utf8_lossy(classname).into_owned();
                used.entry(classname).or_default().insert(label.clone());
            }
            if args.logic || args.balance || args.budget || args.release {
                compiled.push((label.clone(), bsp));
            }
            maps.push((label, map));
        }
    }
    let mut ok = true;
    if args.release {
        ok &= check_release(&compiled)?;
    }
    let corpus = compiled.clone();
    for codebase in &args.codebases {
        ok &= check(root, codebase, args.write, &used)?;
        if !maps.is_empty() {
            ok &= check_maps(codebase, &maps)?;
        }
        if args.logic {
            ok &= check_logic(codebase, &compiled)?;
        }
        if args.playable {
            ok &= check_playable(codebase)?;
        }
        if args.balance {
            ok &= check_balance(codebase, &corpus)?;
        }
        if args.budget {
            ok &= check_budget(codebase, &corpus)?;
        }
    }
    println!(
        "entity-corpus: {}",
        if ok { "all checks passed" } else { "FAILED" }
    );
    Ok(ok)
}

/// Checks one codebase: its FGD against the golden file and its classes against the maps'.
fn check(
    root: &Path,
    dir: &Path,
    write: bool,
    used: &BTreeMap<String, BTreeSet<String>>,
) -> Result<bool, String> {
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{}: no directory name", dir.display()))?
        .to_owned();
    let (fgd, classes) = entities(dir, dialect_of(dir)?)?;
    let mut ok = true;
    let golden = root.join(GOLDEN).join(format!("{name}.fgd"));
    if write {
        fs::create_dir_all(root.join(GOLDEN)).map_err(|e| format!("{GOLDEN}: {e}"))?;
        fs::write(&golden, &fgd).map_err(|e| format!("{}: {e}", golden.display()))?;
        println!("entity-corpus: {name}: wrote {}", golden.display());
    } else {
        let want = fs::read_to_string(&golden).map_err(|e| format!("{}: {e}", golden.display()))?;
        if want == fgd {
            println!(
                "ok    {name}: {} classes match {GOLDEN}/{name}.fgd",
                classes.len()
            );
        } else {
            ok = false;
            println!("FAIL  {name}: the classes differ from {GOLDEN}/{name}.fgd");
            for (n, (want, got)) in want.lines().zip(fgd.lines()).enumerate() {
                if want != got {
                    println!("      line {}: want {want:?}", n.saturating_add(1));
                    println!("      line {}: got  {got:?}", n.saturating_add(1));
                    break;
                }
            }
            println!("      (cargo xtask entity-corpus --write rewrites the golden file)");
        }
    }
    if !used.is_empty() {
        let missing: Vec<String> = used
            .iter()
            .filter(|(classname, _)| !classes.contains(*classname))
            .map(|(classname, maps)| {
                let maps: Vec<&str> = maps.iter().map(String::as_str).collect();
                format!("{classname} ({})", maps.join(", "))
            })
            .collect();
        if missing.is_empty() {
            println!(
                "ok    {name}: a class for each of the {} classnames the maps use",
                used.len()
            );
        } else {
            ok = false;
            println!(
                "FAIL  {name}: no class for {} classnames the maps use: {}",
                missing.len(),
                missing.join("; ")
            );
        }
    }
    Ok(ok)
}

/// The FGD of a codebase's classes and their names, through `project.entities` as the editor
/// runs it.
fn entities(dir: &Path, dialect: Dialect) -> Result<(String, BTreeSet<String>), String> {
    let mut registry = qs_commands::Registry::new();
    register(&mut registry).map_err(|e| e.to_string())?;
    let config = Config {
        dialect: Some(dialect),
        ..Config::default()
    };
    let mut session = qs_commands::Session::new(Workbench::new(FsLoader, config), registry);
    session
        .execute(OPEN_PROJECT, serde_json::json!({ "path": dir }))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let scratch = std::env::temp_dir().join(format!("xtask-entity-corpus-{}", std::process::id()));
    fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let fgd_path = scratch.join("classes.fgd");
    let found = session
        .execute(PROJECT_ENTITIES, serde_json::json!({ "fgd": fgd_path }))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let fgd = fs::read_to_string(&fgd_path).map_err(|e| format!("{}: {e}", fgd_path.display()))?;
    // The scratch directory holds nothing else.
    fs::remove_dir_all(&scratch).ok();
    let names = found
        .get("classes")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|class| class.get("name").and_then(serde_json::Value::as_str))
        .map(str::to_owned)
        .collect();
    Ok((fgd, names))
}

/// The dialect a codebase is read in: vanilla for [`VANILLA`], else FTEQCC's.
pub(crate) fn dialect_of(dir: &Path) -> Result<Dialect, String> {
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{}: no directory name", dir.display()))?;
    Ok(if name == VANILLA {
        Dialect::Vanilla
    } else {
        Dialect::Fteqcc
    })
}

/// Checks every map against one codebase (MAP-8): counts the diagnostics, and in each map
/// misspells the first key that names a field, which the check must report with that field
/// as the fix (MAP-8.2).
fn check_maps(dir: &Path, maps: &[(String, MapFile)]) -> Result<bool, String> {
    let config = Config {
        dialect: Some(dialect_of(dir)?),
        ..Config::default()
    };
    let mut workbench = Workbench::new(FsLoader, config);
    workbench
        .open_project(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let schema = workbench
        .entity_schema()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = dir.display();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut misses = Vec::new();
    for (label, map) in maps {
        for diagnostic in schema.check(map) {
            let kind = match diagnostic.kind {
                MapDiagnosticKind::NoClassname => "no classname",
                MapDiagnosticKind::EmptyClassname => "empty classname",
                MapDiagnosticKind::UnknownClass { .. } => "unknown classname",
                MapDiagnosticKind::UnknownKey { .. } => "unknown key",
                MapDiagnosticKind::BadValue { .. } => "bad value",
                MapDiagnosticKind::NoTarget { .. } => "dangling target",
                MapDiagnosticKind::Untargeted { .. } => "untargeted targetname",
            };
            let count = counts.entry(kind).or_default();
            *count = count.saturating_add(1);
        }
        if let Some(miss) = misspelling_missed(&schema, map) {
            misses.push(format!("{label}: {miss}"));
        }
    }
    let found: Vec<String> = counts.iter().map(|(k, n)| format!("{n} {k}")).collect();
    println!(
        "info  {name}: map.check over {} maps: {}",
        maps.len(),
        if found.is_empty() {
            "nothing".to_owned()
        } else {
            found.join(", ")
        }
    );
    if misses.is_empty() {
        println!(
            "ok    {name}: a misspelt key in each of the {} maps is reported with its field",
            maps.len()
        );
        Ok(true)
    } else {
        println!(
            "FAIL  {name}: a misspelt key was not reported with its field: {}",
            misses.join("; ")
        );
        Ok(false)
    }
}

/// Fires the triggers of every map with one codebase's program, as `map.logic_issues` does
/// (FIRE-4), and prints what it found: the issues by kind, each issue, and the maps the
/// program could not spawn. It is a record, not a verdict.
fn check_logic(dir: &Path, maps: &[(String, Vec<u8>)]) -> Result<bool, String> {
    let mut registry = qs_commands::Registry::new();
    register(&mut registry).map_err(|e| e.to_string())?;
    let config = Config {
        dialect: Some(dialect_of(dir)?),
        ..Config::default()
    };
    let mut session = qs_commands::Session::new(Workbench::new(FsLoader, config), registry);
    session
        .execute(OPEN_PROJECT, serde_json::json!({ "path": dir }))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let scratch = std::env::temp_dir().join(format!("xtask-logic-corpus-{}", std::process::id()));
    fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    // Levels `qs-map-gen` makes for the game the codebase plays, its classes and its format.
    let game = session.context().played_game();
    let mut maps = maps.to_vec();
    maps.extend(generated_levels(game.maps(), game.roster())?);
    let fired = fire_maps(&mut session, &scratch, dir, &maps);
    // The scratch directory holds nothing else, and goes whether the firing finished or not.
    fs::remove_dir_all(&scratch).ok();
    fired
}

/// [`check_logic`]'s firing of each map, in `scratch`.
fn fire_maps(
    session: &mut qs_commands::Session<Workbench<FsLoader>>,
    scratch: &Path,
    dir: &Path,
    maps: &[(String, Vec<u8>)],
) -> Result<bool, String> {
    let name = dir.display();
    // A generated level with an issue, or one that does not spawn, fails the check.
    let mut ours_ok = true;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut fired = 0_u64;
    let mut unspawned = Vec::new();
    for (label, bsp) in maps {
        let path = scratch.join("map.bsp");
        fs::write(&path, bsp).map_err(|e| format!("{}: {e}", path.display()))?;
        session
            .execute(MAP_OPEN, serde_json::json!({ "path": path }))
            .map_err(|e| format!("{label}: {e}"))?;
        match session.execute(MAP_LOGIC_ISSUES, serde_json::json!({})) {
            Ok(found) => {
                fired = fired.saturating_add(
                    found
                        .get("fired")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0),
                );
                let issues = found.get("issues").and_then(serde_json::Value::as_array);
                for issue in issues.into_iter().flatten() {
                    let text = |key: &str| {
                        issue
                            .get(key)
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    };
                    if label.starts_with(GENERATED) {
                        ours_ok = false;
                        println!("FAIL  {name}: {label}: {}", text("message"));
                    } else {
                        println!("info  {name}: {label}: {}", text("message"));
                    }
                    let count = counts.entry(text("kind")).or_default();
                    *count = count.saturating_add(1);
                }
            }
            Err(error) => {
                ours_ok &= !label.starts_with(GENERATED);
                unspawned.push(format!("{label}: {error}"));
            }
        }
    }
    let found: Vec<String> = counts.iter().map(|(k, n)| format!("{n} {k}")).collect();
    println!(
        "info  {name}: map.logic_issues over {} maps, {fired} entities fired: {}",
        maps.len(),
        if found.is_empty() {
            "no issue".to_owned()
        } else {
            found.join(", ")
        }
    );
    if !unspawned.is_empty() {
        println!(
            "info  {name}: {} maps were not fired: {}",
            unspawned.len(),
            unspawned.join("; ")
        );
    }
    if ours_ok {
        println!("ok    {name}: no logic issue in the {GENERATED_LEVELS} generated levels");
    }
    Ok(ours_ok)
}

/// The game's counts of a map started with id's limits on each skill, the most of the skills
/// (BUDGET-2.3): edicts, precached models, precached sounds and light styles; `Err` when a
/// skill's game does not start.
fn started_counts(progs: &[u8], bsp: &[u8]) -> Result<[usize; 4], String> {
    let progs = qc_progs::Progs::read(progs).map_err(|e| format!("{e:?}"))?;
    let bsp = Bsp::read(bsp, BspLoader::default()).map_err(|e| e.to_string())?;
    let mut most = [0_usize; 4];
    for skill in SKILLS {
        let files: qs_sim::ModelFiles = std::rc::Rc::new(|_: &str| None);
        let options = qs_sim::LoadOptions {
            settings: vec![("skill".to_owned(), skill.setting().to_owned())],
            ..qs_sim::LoadOptions::default()
        };
        let mut world =
            qs_sim::World::load(&progs, "map", &bsp, files, options).map_err(|e| e.to_string())?;
        world.settle(&progs).map_err(|e| e.to_string())?;
        let counts = [
            world.num_edicts(),
            world.precached(qc_builtins::Precache::Model),
            world.precached(qc_builtins::Precache::Sound),
            world.light_styles_set(),
        ];
        for (slot, count) in most.iter_mut().zip(counts) {
            *slot = (*slot).max(count);
        }
    }
    Ok(most)
}

/// Makes the budget of every map with one codebase's program, as `map.budget` does (L-79), and
/// checks its spawn counts against the game started on the map (BUDGET-2.3).
fn check_budget(dir: &Path, maps: &[(String, Vec<u8>)]) -> Result<bool, String> {
    let dialect = dialect_of(dir)?;
    let progs = server_progs(dir, dialect)?;
    let mut registry = qs_commands::Registry::new();
    register(&mut registry).map_err(|e| e.to_string())?;
    let config = Config {
        dialect: Some(dialect),
        ..Config::default()
    };
    let mut session = qs_commands::Session::new(Workbench::new(FsLoader, config), registry);
    session
        .execute(OPEN_PROJECT, serde_json::json!({ "path": dir }))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let scratch = std::env::temp_dir().join(format!("xtask-budget-corpus-{}", std::process::id()));
    fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let made = budget_maps(&mut session, &scratch, dir, &progs, maps);
    // The scratch directory holds nothing else, and goes whether the budgets were made or not.
    fs::remove_dir_all(&scratch).ok();
    made
}

/// [`check_budget`]'s budgets of each map, in `scratch`.
fn budget_maps(
    session: &mut qs_commands::Session<Workbench<FsLoader>>,
    scratch: &Path,
    dir: &Path,
    progs: &[u8],
    maps: &[(String, Vec<u8>)],
) -> Result<bool, String> {
    let name = dir.display();
    let mut ok = true;
    let mut compared = 0_usize;
    for (label, bsp) in maps {
        let path = scratch.join("map.bsp");
        fs::write(&path, bsp).map_err(|e| format!("{}: {e}", path.display()))?;
        session
            .execute(MAP_OPEN, serde_json::json!({ "path": path }))
            .map_err(|e| format!("{label}: {e}"))?;
        let found = session
            .execute(MAP_BUDGET, serde_json::json!({}))
            .map_err(|e| format!("{label}: {e}"))?;
        let budget: MapBudget =
            serde_json::from_value(found).map_err(|e| format!("{label}: {e}"))?;
        let Some(target) = budget.engines.first() else {
            return Err(format!("{label}: no engine's budget"));
        };
        let used = |limit: MapLimit| {
            target
                .lines
                .iter()
                .find(|line| line.limit == limit)
                .and_then(|line| match line.used {
                    Used::Count { count, .. } => Some(count),
                    // A map past the budget's room is past what the game started with too.
                    Used::AtLeast { .. } | Used::NotMeasured { .. } => None,
                })
        };
        let limits = [
            MapLimit::Edicts,
            MapLimit::ModelPrecaches,
            MapLimit::SoundPrecaches,
            MapLimit::LightStyles,
        ];
        let budgeted: Option<Vec<usize>> = limits.iter().map(|&limit| used(limit)).collect();
        match (budgeted, started_counts(progs, bsp)) {
            (Some(budgeted), Ok(started)) => {
                compared = compared.saturating_add(1);
                if budgeted != started {
                    ok = false;
                    println!(
                        "FAIL  {name}: {label}: map.budget counts {budgeted:?} edicts, models, \
                         sounds and light styles; the game started {started:?}"
                    );
                } else {
                    println!(
                        "info  {name}: {label}: {} edicts, {} models, {} sounds, {} light styles",
                        started[0], started[1], started[2], started[3]
                    );
                }
            }
            (None, Ok(started)) => {
                ok = false;
                println!(
                    "FAIL  {name}: {label}: map.budget measured no spawn; the game started with \
                     {started:?}"
                );
            }
            (_, Err(error)) => println!("info  {name}: {label}: the game did not start: {error}"),
        }
    }
    if compared == 0 && !maps.is_empty() {
        ok = false;
        println!("FAIL  {name}: no map of {} was compared", maps.len());
    }
    if ok {
        println!(
            "ok    {name}: the budget of each of {compared} maps counts the edicts, precaches \
             and light styles of the game started on it"
        );
    }
    Ok(ok)
}

/// The label of a level `qs-map-gen` made, before its seed.
const GENERATED: &str = "generated-";
/// Makes the balance sheets of every map with one codebase's program, as `map.balance` does
/// (L-78), and checks that each sheet's monsters and secrets are the program's own counters.
fn check_balance(dir: &Path, maps: &[(String, Vec<u8>)]) -> Result<bool, String> {
    let mut registry = qs_commands::Registry::new();
    register(&mut registry).map_err(|e| e.to_string())?;
    let config = Config {
        dialect: Some(dialect_of(dir)?),
        ..Config::default()
    };
    let mut session = qs_commands::Session::new(Workbench::new(FsLoader, config), registry);
    session
        .execute(OPEN_PROJECT, serde_json::json!({ "path": dir }))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let scratch = std::env::temp_dir().join(format!("xtask-balance-corpus-{}", std::process::id()));
    fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let made = balance_maps(&mut session, &scratch, dir, maps);
    // The scratch directory holds nothing else, and goes whether the sheets were made or not.
    fs::remove_dir_all(&scratch).ok();
    made
}

/// [`check_balance`]'s sheets of each map, in `scratch`.
fn balance_maps(
    session: &mut qs_commands::Session<Workbench<FsLoader>>,
    scratch: &Path,
    dir: &Path,
    maps: &[(String, Vec<u8>)],
) -> Result<bool, String> {
    let name = dir.display();
    let mut ok = true;
    let mut sheets = 0_usize;
    for (label, bsp) in maps {
        let path = scratch.join("map.bsp");
        fs::write(&path, bsp).map_err(|e| format!("{}: {e}", path.display()))?;
        session
            .execute(MAP_OPEN, serde_json::json!({ "path": path }))
            .map_err(|e| format!("{label}: {e}"))?;
        let started = std::time::Instant::now();
        let found = match session.execute(MAP_BALANCE, serde_json::json!({})) {
            Ok(found) => found,
            Err(error) => {
                println!("info  {name}: {label}: not spawned: {error}");
                continue;
            }
        };
        let took = started.elapsed().as_millis();
        let balance: MapBalance =
            serde_json::from_value(found).map_err(|e| format!("{label}: {e}"))?;
        for sheet in &balance.sheets {
            sheets = sheets.saturating_add(1);
            // BALANCE-2.5: the sheet's totals are the program's counters.
            #[expect(clippy::float_cmp, reason = "spec BALANCE-2.5: counts summed exactly")]
            let counted = sheet.map.monster_count == sheet.total_monsters
                && sheet.map.secrets.amount == sheet.total_secrets;
            if !counted {
                ok = false;
                println!(
                    "FAIL  {name}: {label}: {:?} {:?}: {} monsters and {} secrets counted, the \
                     program's total_monsters {} and total_secrets {}",
                    sheet.skill,
                    sheet.mode,
                    sheet.map.monster_count,
                    sheet.map.secrets.amount,
                    sheet.total_monsters,
                    sheet.total_secrets
                );
            }
            if sheet.skill == Skill::Normal && sheet.mode == GameMode::Single {
                let ratio = sheet
                    .ratio
                    .map_or_else(|| "no ratio".to_owned(), |r| format!("ratio {r:.2}"));
                println!(
                    "info  {name}: {label}: {} monsters of {} health, {} damage, {} health, {} \
                     armour, {} secrets, {ratio}; twelve sheets in {took} ms",
                    sheet.map.monster_count,
                    sheet.map.monster_health,
                    sheet.map.damage,
                    sheet.map.health.amount,
                    sheet.map.armour.amount,
                    sheet.map.secrets.amount
                );
            }
        }
    }
    // A program that spawns no map, as one that does not build, has checked nothing.
    if sheets == 0 && !maps.is_empty() {
        ok = false;
        println!(
            "FAIL  {name}: no map of {} gave a balance sheet",
            maps.len()
        );
    }
    if ok {
        println!(
            "ok    {name}: each of {sheets} balance sheets over {} maps counts the program's \
             total_monsters and total_secrets",
            maps.len()
        );
    }
    Ok(ok)
}

/// Plays the generated levels with the program of the codebase at `dir` (BOT-12), each on its own thread:
/// whether the player leaves each by its exit, is trapped nowhere in it and comes to each of its keys.
fn check_playable(dir: &Path) -> Result<bool, String> {
    let game = playing(dir)?.context().played_game();
    let levels = generated_levels(game.maps(), game.roster())?;
    let scratch = std::env::temp_dir().join(format!("xtask-play-corpus-{}", std::process::id()));
    fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let played = std::thread::scope(|scope| {
        let play = |(label, bsp)| {
            let scratch = &scratch;
            scope.spawn(move || play_level(dir, scratch, label, bsp))
        };
        #[expect(
            clippy::needless_collect,
            reason = "every level's thread starts before the first is waited for"
        )]
        let runs: Vec<_> = levels
            .iter()
            .map(|(label, bsp)| play((label, bsp)))
            .collect();
        let over = runs.into_iter().map(|run| {
            let result = run.join();
            result.map_err(|_| "a level's thread panicked".to_owned())?
        });
        over.collect::<Result<Vec<bool>, String>>()
    });
    // The scratch directory holds nothing else, and goes whether the levels were played or not.
    fs::remove_dir_all(&scratch).ok();
    Ok(played?.into_iter().all(|is_ok| is_ok))
}

/// A session with the codebase at `dir` open.
fn playing(dir: &Path) -> Result<qs_commands::Session<Context>, String> {
    let mut registry = qs_commands::Registry::new();
    register(&mut registry).map_err(|e| e.to_string())?;
    qs_workbench::register_preview(&mut registry).map_err(|e| e.to_string())?;
    let config = Config {
        dialect: Some(dialect_of(dir)?),
        ..Config::default()
    };
    let mut session = qs_commands::Session::new(Context::new(None, config), registry);
    session
        .execute(OPEN_PROJECT, serde_json::json!({ "path": dir }))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(session)
}

/// [`check_playable`]'s play of the level `label`, compiled to `bsp`, which it writes to `scratch`.
fn play_level(dir: &Path, scratch: &Path, label: &str, bsp: &[u8]) -> Result<bool, String> {
    let failed = |error: &dyn std::fmt::Display| format!("{label}: {error}");
    let path = scratch.join(format!("{label}.bsp"));
    fs::write(&path, bsp).map_err(|e| failed(&e))?;
    let mut session = playing(dir)?;
    session
        .execute(MAP_OPEN, serde_json::json!({ "path": path }))
        .map_err(|e| failed(&e))?;
    let found = session
        .execute(MAP_PLAYABILITY, serde_json::json!({}))
        .map_err(|e| failed(&e))?;
    let found: Playability = serde_json::from_value(found).map_err(|e| failed(&e))?;
    let has_missed_key = found.unreached.iter().any(|one| one.kind == Sought::Key);
    let is_finished = found.exit == ExitReach::Reached;
    let is_settled = found.seen == SeenLevel::All && found.stops.is_empty();
    let is_ok = is_finished && is_settled && found.traps.is_empty() && !has_missed_key;
    println!(
        "{}  {}: {label}: {:?} after {:.0} s of play, saw {:?}, trapped at {:?}, stopped at {:?}, never came to {:?}",
        if is_ok { "ok  " } else { "FAIL" },
        dir.display(),
        found.exit,
        found.seconds,
        found.seen,
        found.traps,
        found.stops,
        found.unreached
    );
    Ok(is_ok)
}

/// A LibreQuake level Ironwail's whole checklist passes: lit and vised, two
/// `trigger_changelevel`s with their `map`, an intermission camera, entities left out of a
/// skill, 10 coop and 10 deathmatch starts, music track 9, a title and one sky of 256 by 128.
const CLEAN_MAP: &str = "lq_e0m2.bsp";

/// Opens each map's BSP alone and prints the release checklist's issues `map.issues` gives
/// (L-99); fails when [`CLEAN_MAP`] has any or is not among the maps.
fn check_release(maps: &[(String, Vec<u8>)]) -> Result<bool, String> {
    let mut registry = qs_commands::Registry::new();
    register(&mut registry).map_err(|e| e.to_string())?;
    qs_workbench::register_preview(&mut registry).map_err(|e| e.to_string())?;
    let mut session = qs_commands::Session::new(Context::new(None, Config::default()), registry);
    let scratch = std::env::temp_dir().join(format!("xtask-release-corpus-{}", std::process::id()));
    fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let checked = release_maps(&mut session, &scratch, maps);
    // The scratch directory holds nothing else, and goes whether the maps were checked or not.
    fs::remove_dir_all(&scratch).ok();
    checked
}

/// [`check_release`]'s issues of each map, in `scratch`.
fn release_maps(
    session: &mut qs_commands::Session<Context>,
    scratch: &Path,
    maps: &[(String, Vec<u8>)],
) -> Result<bool, String> {
    let mut clean = None;
    for (label, bsp) in maps {
        let path = scratch.join("map.bsp");
        fs::write(&path, bsp).map_err(|e| format!("{}: {e}", path.display()))?;
        session
            .execute(MAP_OPEN, serde_json::json!({ "path": path }))
            .map_err(|e| format!("{label}: {e}"))?;
        let found = session
            .execute(MAP_ISSUES, serde_json::json!({}))
            .map_err(|e| format!("{label}: {e}"))?;
        let found: MapIssues =
            serde_json::from_value(found).map_err(|e| format!("{label}: {e}"))?;
        let checklist: Vec<&str> = found
            .issues
            .iter()
            .map(|issue| issue.message.as_str())
            .filter(|message| message.contains(RELEASE_CHECKLIST))
            .collect();
        println!(
            "info  {label}: {} release checklist issues",
            checklist.len()
        );
        for message in &checklist {
            println!("        {message}");
        }
        if label.ends_with(CLEAN_MAP) {
            clean = Some(checklist.is_empty());
        }
    }
    match clean {
        Some(true) => Ok(true),
        Some(false) => {
            println!("FAIL  {CLEAN_MAP}, which Ironwail's checklist passes, has checklist issues");
            Ok(false)
        }
        None => Err(format!("{CLEAN_MAP} is not among the maps")),
    }
}

/// How many generated levels `--logic` fires (L-76) and `--playable` plays (L-77).
const GENERATED_LEVELS: u64 = 4;
/// The textures the generated levels are painted from: names of id's, which the firing does
/// not read.
const LEVEL_TEXTURES: &[&str] = &[
    "tech04_1",
    "sfloor4_1",
    "tech01_1",
    "tech03_1",
    "adoor01_2",
    "*water1",
    "sky1",
    "trigger",
];

/// [`GENERATED_LEVELS`] medium levels, seeds 1 and up, filled with `roster`'s classes and each
/// compiled by id's qbsp as `qs-map-bsp` ports it for maps of the format `format`, labelled
/// with its seed.
fn generated_levels(
    format: qs_bsp::BspFormat,
    roster: qs_map_gen::Roster,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let textures: Vec<String> = LEVEL_TEXTURES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let mut levels = Vec::new();
    for seed in 1..=GENERATED_LEVELS {
        let level = qs_map_gen::Request {
            seed,
            size: qs_map_gen::Size::Medium,
            textures: &textures,
            classes: &qs_map_gen::Classes::Any,
            name: "random",
            roster,
        }
        .generate()
        .map_err(|e| format!("generated level {seed}: {e}"))?;
        let bsp = qs_map_bsp::Compiler::default()
            .for_game(format)
            .compile(&level.map.to_bytes(), None)
            .map_err(|e| format!("generated level {seed}: {e}"))?
            .bsp;
        levels.push((format!("{GENERATED}{seed}"), bsp));
    }
    Ok(levels)
}

/// Misspells the first key of `map` that names a field of four bytes or more, as its last
/// byte doubled; what the check said instead of that field as the fix, or `None` when it did.
fn misspelling_missed(schema: &EntitySchema, map: &MapFile) -> Option<String> {
    let clean = schema.check(map);
    let (index, key) = map.entities.iter().enumerate().find_map(|(index, entity)| {
        entity
            .pairs()
            .map(|pair| String::from_utf8_lossy(pair.key()).into_owned())
            .find(|key| {
                key.len() >= 4
                    && !key.starts_with('_')
                    && !clean.iter().any(|d| {
                        d.entity.get() == index
                            && matches!(&d.kind, MapDiagnosticKind::UnknownKey { key: k, .. } if k == key)
                    })
                    && schema.has_field(key)
            })
            .map(|key| (index, key))
    })?;
    let mut misspelt = key.clone();
    misspelt.push(misspelt.chars().last().unwrap_or('x'));
    let mut changed = map.clone();
    let entity = changed.entities.get_mut(index)?;
    entity
        .rename_key(key.as_bytes(), misspelt.as_bytes())
        .ok()?;
    let reported = schema
        .check(&changed)
        .into_iter()
        .find_map(|d| match d.kind {
            MapDiagnosticKind::UnknownKey { key: k, suggestion }
                if d.entity.get() == index && k == misspelt =>
            {
                Some(suggestion)
            }
            _ => None,
        });
    match reported {
        Some(Some(fix)) if fix == key => None,
        Some(fix) => Some(format!("{misspelt} suggested {fix:?}, not {key}")),
        None => Some(format!("{misspelt} was not reported")),
    }
}

/// Each map under `dir`, its BSP's entity lump read as a `.map`.
fn read_maps(dir: &Path) -> Result<Vec<(String, MapFile, Vec<u8>)>, String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    let mut files = Vec::new();
    while let Some(next) = pending.pop() {
        let entries = fs::read_dir(&next).map_err(|e| format!("{}: {e}", next.display()))?;
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    for path in files {
        let extension = path
            .extension()
            .and_then(|x| x.to_str())
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some("pak") => {
                let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let pak = Pak::read(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                for entry in pak.entries() {
                    let name = String::from_utf8_lossy(entry.name()).into_owned();
                    if !name.to_ascii_lowercase().ends_with(".bsp") {
                        continue;
                    }
                    let data = pak
                        .entry_data(&bytes, entry)
                        .map_err(|e| format!("{}: {name}: {e}", path.display()))?;
                    let label = format!("{}:{name}", path.display());
                    found.push((label.clone(), entity_lump(&label, data)?, data.to_vec()));
                }
            }
            Some("bsp") => {
                let data = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let label = path.display().to_string();
                let lump = entity_lump(&label, &data)?;
                found.push((label, lump, data));
            }
            _ => {}
        }
    }
    if found.is_empty() {
        return Err(format!("{}: no maps", dir.display()));
    }
    Ok(found)
}

/// A BSP's entities, its entity lump read as a `.map`.
fn entity_lump(label: &str, bsp: &[u8]) -> Result<MapFile, String> {
    let bsp = Bsp::read(bsp, BspLoader::default()).map_err(|e| format!("{label}: {e}"))?;
    MapFile::parse(bsp.entities()).map_err(|e| format!("{label}: {e}"))
}
