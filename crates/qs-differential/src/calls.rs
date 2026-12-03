// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The compiler differential's scripted function calls (`docs/spec/differential.md` DIFF-12,
//! P2-09, COMP-4).
//!
//! Two progs compiled from one codebase, id's `qcc`'s and `qc-codegen`'s, are each loaded in
//! `qc-vm` with the mock engine and set up as one scenario's world: the map spawned, the
//! clients entered and the scenario's frames run (DIFF-12.20). Every QuakeC function of the first progs is then called, in
//! several rounds, from that world with a drawn context (DIFF-12.2), applied to both progs by
//! name so the two calls take the same input. What each call did is compared (DIFF-12.3): how
//! it ended, the builtins it called, the named globals and every edict's named fields read
//! through their types, and the mock engine's state. When the two progs have the same
//! statements, the statements each call executed must be the same too (DIFF-12.4). The
//! statements the first progs executed are its coverage (DIFF-12.5).
//!
//! Implements `docs/spec/differential.md` DIFF-12.2 to DIFF-12.5 and DIFF-12.20.

use qc_edict::EdictNumber;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use qc_builtins::info::InfoTable;
use qc_builtins::{EngineProfile, MockBuiltins, Unimplemented};
use qc_progs::{Def, Game, Progs, ReadOptions};
use qc_types::{DefType, Etype, Slot};
use qc_vm::trace::Detail;
use qc_vm::{ErrorKind, Machine, Observer, RunError};

use crate::host::{Host, RunRefused};
use crate::runner::{ScenarioSpec, scenarios};
use crate::scenario::{self, Scenario};

mod draw;

pub(crate) use draw::Rng;
use draw::{Context, Draw, Drawer, is_accessor};

/// `OFS_RETURN` (VM-14.1): the return value's first slot.
const OFS_RETURN: usize = 1;
/// `OFS_PARM0` (VM-14.1): the first parameter slot; parameter `n` starts at `4 + 3n`.
const OFS_PARM0: usize = 4;
/// The name `qcc` gives every immediate's definition (QC-25.3); such a definition is not a
/// named global and is not compared (DIFF-12.3).
const IMMEDIATE: &[u8] = b"IMMEDIATE";

/// A value read through its definition's type, comparable across two progs (DIFF-12.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A float or pointer slot, or an entity or field slot that names none, by its bits.
    Bits(u32),
    /// An entity, by its edict's number: its bits are the number times the progs' edict size,
    /// which two progs with other fields do not share (DIFF-12.3).
    Entity(usize),
    /// A field, by its name: its bits are the field's slot, which two progs may lay out in
    /// another order (DIFF-12.3).
    FieldName(Vec<u8>),
    /// A vector's three slots, by their bits.
    Vector([u32; 3]),
    /// A string, by its text, a progs string or an engine string; `None` when it has none.
    Text(Option<Vec<u8>>),
    /// A function, by its name; `None` for function 0 or an index outside the table.
    Function(Option<Vec<u8>>),
}

/// A [`Value`] as it is read, its bytes borrowed from the world: every named global and every
/// field of every edict is read after every call and almost always agrees, so a value is
/// copied only into the difference that reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read<'a> {
    Bits(u32),
    Entity(usize),
    FieldName(&'a [u8]),
    Vector([u32; 3]),
    Text(Option<&'a [u8]>),
    Function(Option<&'a [u8]>),
}

impl Read<'_> {
    /// The value to report.
    fn value(self) -> Value {
        match self {
            Self::Bits(bits) => Value::Bits(bits),
            Self::Entity(edict) => Value::Entity(edict),
            Self::FieldName(name) => Value::FieldName(name.to_vec()),
            Self::Vector(slots) => Value::Vector(slots),
            Self::Text(text) => Value::Text(text.map(<[u8]>::to_vec)),
            Self::Function(name) => Value::Function(name.map(<[u8]>::to_vec)),
        }
    }
}

/// Where two progs' calls first differ (DIFF-12.3, DIFF-12.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// The function called, by name, or `None` for the world's setup.
    pub function: Option<Vec<u8>>,
    /// The round of the call; 0 for the setup.
    pub round: u32,
    /// What differed.
    pub what: Difference,
}

/// What differed between two calls (DIFF-12.3, DIFF-12.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Difference {
    /// The two progs name different globals or fields (DIFF-12.3).
    Definitions,
    /// One call ended in an error and the other did not, or with another message.
    Ending(Option<String>, Option<String>),
    /// The builtins called, in order, by number.
    Builtins(Vec<u32>, Vec<u32>),
    /// A named global's value.
    Global(Vec<u8>, Value, Value),
    /// One edict is free, or past the last, after one call and in use after the other.
    Free(usize),
    /// A named field of an edict.
    Field(usize, Vec<u8>, Value, Value),
    /// The mock engine's state: precaches, buffers, strings, the random source.
    Engine,
    /// The two progs have the same statements but the calls executed different ones
    /// (DIFF-12.4).
    Statements,
    /// The value the call returned, read from the return slot's first word (DIFF-12.7).
    Return(Value, Value),
    /// The first progs has a QuakeC function of this name and the second has none (DIFF-12.7).
    Missing,
}

/// The result of one compiler differential run over two progs (DIFF-12.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The calls made to each progs.
    pub calls: u32,
    /// Every call whose two runs differed, in order.
    pub divergences: Vec<Divergence>,
    /// The distinct statements the first progs executed, its setup included (DIFF-12.5).
    pub executed: BTreeSet<i32>,
    /// The first progs' statement count less the dummy statement 0 (DIFF-11.1).
    pub total_statements: u32,
    /// The error both progs ended their setup in, when they did (DIFF-12.20).
    pub setup_error: Option<String>,
}

impl Report {
    /// The fraction of the first progs' statements executed (DIFF-12.5); 0 when it has none.
    #[must_use]
    pub fn coverage(&self) -> f64 {
        coverage(&self.executed, self.total_statements)
    }
}

/// DIFF-12.13: each QuakeC function of the progs `bytes` with statements `executed` left
/// unexecuted, a line `<unexecuted>\t<of>\t<name>` each, most unexecuted first, for finding
/// what a codebase's calls do not reach.
///
/// # Errors
///
/// [`CallsError::Refused`] when the progs is refused.
pub fn uncovered(bytes: &[u8], executed: &BTreeSet<i32>) -> Result<String, CallsError> {
    let mut rows: Vec<(usize, usize, String)> = Vec::new();
    for (body, name) in bodies(bytes)? {
        let of = usize::try_from(body.end.saturating_sub(body.start)).unwrap_or(0);
        let missed = body.filter(|s| !executed.contains(s)).count();
        if missed > 0 {
            rows.push((missed, of, String::from_utf8_lossy(&name).into_owned()));
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    Ok(rows
        .iter()
        .fold(String::new(), |mut joined, (missed, of, name)| {
            _ = writeln!(joined, "{missed}\t{of}\t{name}");
            joined
        }))
}

/// The statements of `executed` in the progs `bytes`, each as `<name>\t<offset>` with the
/// function whose body holds it and its offset from that body's first statement, a body
/// running to the next function's (DIFF-15.5): statements two progs of one codebase both hold
/// in a function of one name, wherever each placed it.
///
/// # Errors
///
/// [`CallsError::Refused`] when the progs cannot be read.
pub fn executed_by_function(bytes: &[u8], executed: &BTreeSet<i32>) -> Result<String, CallsError> {
    let mut text = String::new();
    for (body, name) in bodies(bytes)? {
        let start = body.start;
        for statement in body.filter(|s| executed.contains(s)) {
            let name = String::from_utf8_lossy(&name);
            _ = writeln!(text, "{name}\t{}", statement.saturating_sub(start));
        }
    }
    Ok(text)
}

/// A function's body, its statements from its first to the next function's first, and its name.
type Body = (core::ops::Range<i32>, Vec<u8>);

/// The body of each function of the progs `bytes` with one, the last running to the progs'
/// end, in statement order.
fn bodies(bytes: &[u8]) -> Result<Vec<Body>, CallsError> {
    let progs =
        Progs::read(bytes).map_err(|e| CallsError::Refused(RunRefused::Progs(e.to_string())))?;
    let mut starts: Vec<(i32, Vec<u8>)> = progs
        .functions()
        .iter()
        .filter(|f| f.first_statement > 0)
        .map(|f| {
            let name = progs.string(f.s_name).map_or_default(<[u8]>::to_vec);
            (f.first_statement, name)
        })
        .collect();
    starts.sort();
    let end = i32::try_from(progs.statements().len()).unwrap_or(i32::MAX);
    let mut bodies = Vec::with_capacity(starts.len());
    for (k, (start, name)) in starts.iter().enumerate() {
        let next = starts.get(k.saturating_add(1)).map_or(end, |(s, _)| *s);
        bodies.push((*start..next, name.clone()));
    }
    Ok(bodies)
}

/// The fraction `executed` is of `total` statements (DIFF-12.5); 0 when `total` is 0.
#[must_use]
pub fn coverage(executed: &BTreeSet<i32>, total: u32) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let count = u32::try_from(executed.len()).unwrap_or(u32::MAX);
    f64::from(count) / f64::from(total)
}

/// What a run tells of its progress: a scenario's name, the functions called so far and the
/// functions to call.
pub type Progress<'a> = dyn Fn(&str, usize, usize) + Sync + 'a;

/// The rounds of calls to each function in the CI subset (DIFF-12.29).
pub const FAST_ROUNDS: u32 = 32;
/// The rounds of calls to each function in the nightly run (DIFF-12.29).
pub const FULL_ROUNDS: u32 = 128;
/// The rounds of calls to each function of a per-function run (DIFF-15.9): the nightly run's,
/// so a codebase's per-function runs take about as long as its nightly run.
pub const FUNCTION_ROUNDS: u32 = FULL_ROUNDS;
/// The most rounds a function is called in, as a multiple of the rounds asked for, when its
/// body still has statements no call executed (DIFF-12.16).
pub const EXTRA_ROUNDS: u32 = 4;
/// The least fraction of the first progs' statements a codebase's calls must execute
/// (DIFF-12.5, TEST-6).
pub const COVERAGE_BAR: f64 = 0.9;

/// The compiler differential over one codebase: a [`Report`] for each world of
/// [`crate::runner::scenarios`], and their statements together (DIFF-12.5).
#[derive(Clone, Debug, PartialEq)]
pub struct CodebaseReport {
    /// Each scenario's name and report, in order.
    pub scenarios: Vec<(&'static str, Report)>,
    /// The distinct statements of the first progs executed in any scenario.
    pub executed: BTreeSet<i32>,
    /// The first progs' statement count less the dummy statement 0 (DIFF-11.1).
    pub total_statements: u32,
}

impl CodebaseReport {
    /// The divergences over every scenario.
    #[must_use]
    pub fn divergences(&self) -> usize {
        self.scenarios
            .iter()
            .map(|(_, report)| report.divergences.len())
            .sum()
    }

    /// The fraction of the first progs' statements executed in any scenario (DIFF-12.5).
    #[must_use]
    pub fn coverage(&self) -> f64 {
        coverage(&self.executed, self.total_statements)
    }

    /// Whether the codebase meets the bar of DIFF-12.5: no divergence, and at least
    /// [`COVERAGE_BAR`] of the statements executed.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.divergences() == 0 && self.coverage() >= COVERAGE_BAR
    }

    /// The report's row of the results table (DIFF-12.30): the codebase, the oracle's progs and
    /// ours, the divergences, the statements executed, and whether it passes.
    #[must_use]
    pub fn summary_row(&self, codebase: &str, oracle: &str, ours: &str) -> String {
        format!(
            "| {codebase} | {oracle} | {ours} | {} | {} of {} ({:.1}%) | {} |\n",
            self.divergences(),
            self.executed.len(),
            self.total_statements,
            self.coverage() * 100.0,
            if self.passes() { "pass" } else { "fail" }
        )
    }
}

/// The engine the two progs run on: whose builtin rules the mock follows, the game whose
/// definition both are read under, and for QuakeWorld the game directory its server was given
/// (DIFF-12.31).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Engine {
    /// Whose builtin rules the mock follows (BUILTIN-18).
    pub profile: EngineProfile,
    /// The game whose definition both progs are read under (QW-1.2).
    pub game: Game,
    /// The game directory QuakeWorld's `gamedir` command set, in the serverinfo as `*gamedir`
    /// (QW-15.3); none by default.
    pub gamedir: Option<String>,
}

impl From<EngineProfile> for Engine {
    /// Quake's engine under `profile`'s rules.
    fn from(profile: EngineProfile) -> Self {
        Self {
            profile,
            ..Self::default()
        }
    }
}

impl Engine {
    /// The progs of `bytes`, read under the game's definition (QW-1.2).
    fn read<'b>(&self, bytes: &'b [u8]) -> Result<Progs<'b>, CallsError> {
        Progs::read_with(bytes, ReadOptions::of(self.game))
            .map_err(|e| CallsError::Refused(RunRefused::Progs(e.to_string())))
    }
}

/// The compiler that wrote the first progs, which says how the two progs' global definitions
/// must agree (DIFF-12.3, DIFF-12.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Oracle {
    /// id's `qcc`: the two progs name the same globals in the same order (DIFF-12.3).
    Qcc,
    /// The pinned FTEQCC, which leaves out definitions no statement uses: its named globals
    /// are found in ours in the same order, and ours may name more (DIFF-12.11).
    Fteqcc,
}

impl Oracle {
    /// Each named global of `theirs` paired with the global of `ours` it is compared with, as
    /// indices into the two programs' globals, or `None` when the definitions do not agree
    /// (DIFF-12.3, DIFF-12.11).
    fn pair_globals(
        self,
        theirs: &Program<'_, '_>,
        ours: &Program<'_, '_>,
    ) -> Option<Vec<(usize, usize)>> {
        match self {
            Self::Qcc => theirs
                .globals
                .iter()
                .map(|g| &g.0)
                .eq(ours.globals.iter().map(|g| &g.0))
                .then(|| (0..theirs.globals.len()).map(|i| (i, i)).collect()),
            Self::Fteqcc => {
                let mut pairs = Vec::with_capacity(theirs.globals.len());
                let mut rest = ours
                    .globals
                    .iter()
                    .enumerate()
                    .filter(|(_, global)| !ours.is_local(global));
                for (index, global) in theirs.globals.iter().enumerate() {
                    let (name, _, ofs) = global;
                    // FTEQCC's `QCC_FinaliseDef` gives a symbol nothing uses no slot, so its
                    // definition is left at slot 0, the null global; and `QCC_WriteData`
                    // names no local of a function whose locals it overlaps.
                    if *ofs == 0 || theirs.is_local(global) {
                        continue;
                    }
                    let (found, _) = rest.find(|(_, ours)| ours.0 == *name)?;
                    pairs.push((index, found));
                }
                Some(pairs)
            }
        }
    }
}

/// Runs [`run_calls`] on `theirs` and `ours` from each world of [`crate::runner::scenarios`]
/// for `codebase`, `rounds` rounds each (DIFF-12.20, DIFF-12.5); `oracle` compiled `theirs`.
/// `progress` is told a scenario's name, the functions it has called so far and the functions
/// it will call, after every `PROGRESS_EVERY` functions and at its end, from the scenario's
/// own thread.
///
/// # Errors
///
/// [`CallsError`] when a scenario cannot be read, a progs is refused or a world's setup fails.
pub fn run_codebase(
    codebase: &str,
    oracle: Oracle,
    theirs: &[u8],
    ours: &[u8],
    rounds: u32,
    engine: impl Into<Engine>,
    progress: &Progress<'_>,
) -> Result<CodebaseReport, CallsError> {
    run_scenarios(
        scenarios(codebase),
        oracle,
        (theirs, ours),
        (rounds, &engine.into()),
        Called::Every,
        progress,
    )
}

/// [`run_codebase`] from the worlds of `specs`, of the functions `called` names.
fn run_scenarios(
    specs: Vec<ScenarioSpec>,
    oracle: Oracle,
    (theirs, ours): (&[u8], &[u8]),
    (rounds, engine): (u32, &Engine),
    called: Called<'_>,
    progress: &Progress<'_>,
) -> Result<CodebaseReport, CallsError> {
    let mut worlds = Vec::new();
    for spec in specs {
        let text = format!("progs progs.dat\n{}", spec.directives);
        let scenario = scenario::read(text.as_bytes(), Path::new("."))
            .map_err(|e| CallsError::Scenario(format!("{}: {e}", spec.name)))?;
        worlds.push((spec.name, scenario, spec.entities.unwrap_or_default()));
    }
    // The scenarios share nothing, so each runs on its own thread; their reports are taken in
    // the scenarios' order, so the result is the same as one after another.
    let reports: Vec<(&'static str, Result<Report, CallsError>)> = std::thread::scope(|scope| {
        // Every scenario's thread is started before the first is joined.
        let mut handles = Vec::new();
        handles.extend(worlds.iter().map(|(name, scenario, entities)| {
            let handle = scope.spawn(move || {
                let report = |done, of| progress(name, done, of);
                run_calls_reporting(
                    oracle,
                    theirs,
                    ours,
                    (scenario, entities),
                    (rounds, engine),
                    called,
                    &report,
                )
            });
            (*name, handle)
        }));
        handles
            .into_iter()
            .map(|(name, handle)| {
                let report = handle
                    .join()
                    .unwrap_or_else(|_| Err(CallsError::Stopped(name.to_owned())));
                (name, report)
            })
            .collect()
    });
    let mut result = CodebaseReport {
        scenarios: Vec::new(),
        executed: BTreeSet::new(),
        total_statements: 0,
    };
    for (name, report) in reports {
        let report = report?;
        result.executed.extend(report.executed.iter().copied());
        result.total_statements = report.total_statements;
        result.scenarios.push((name, report));
    }
    Ok(result)
}

/// The functions of a per-function run (DIFF-15.9), named by `functions`, each called in
/// `rounds` rounds from the world of each scenario of [`crate::runner::scenarios`], in `theirs`
/// and `ours` as [`run_codebase`] calls every function.
///
/// # Errors
///
/// [`CallsError`] as [`run_codebase`].
pub fn run_functions(
    codebase: &str,
    oracle: Oracle,
    theirs: &[u8],
    ours: &[u8],
    rounds: u32,
    engine: impl Into<Engine>,
    functions: &BTreeSet<Vec<u8>>,
) -> Result<CodebaseReport, CallsError> {
    run_scenarios(
        scenarios(codebase),
        oracle,
        (theirs, ours),
        (rounds, &engine.into()),
        Called::Only(functions),
        &|_, _, _| {},
    )
}

/// The functions the world of each scenario of [`crate::runner::scenarios`] runs while it is
/// set up in the progs `bytes` (DIFF-12.20): the spawn functions of the map's entities, the
/// client functions and the frames' functions, each by its name, once (DIFF-15.8). A setup
/// that ends in an error gives the functions it ran before it.
///
/// # Errors
///
/// [`CallsError`] when a scenario cannot be read or the progs is refused.
pub fn setup_functions(
    codebase: &str,
    bytes: &[u8],
    engine: impl Into<Engine>,
) -> Result<BTreeSet<Vec<u8>>, CallsError> {
    let engine = engine.into();
    let progs = engine.read(bytes)?;
    let bodies = bodies(bytes)?;
    let mut names = BTreeSet::new();
    for spec in scenarios(codebase) {
        let text = format!("progs progs.dat\n{}", spec.directives);
        let scenario = scenario::read(text.as_bytes(), Path::new("."))
            .map_err(|e| CallsError::Scenario(format!("{}: {e}", spec.name)))?;
        let entities = spec.entities.unwrap_or_default();
        let executed = match World::new(&progs, &scenario, &entities, &engine) {
            Ok(world) => world.setup_executed,
            Err(CallsError::Setup(_)) => continue,
            Err(error) => return Err(error),
        };
        for (body, name) in &bodies {
            if body.clone().any(|s| executed.contains(&s)) {
                names.insert(name.clone());
            }
        }
    }
    Ok(names)
}

/// The functions a run calls.
#[derive(Clone, Copy, Debug)]
enum Called<'a> {
    /// Every function with a body (DIFF-12.2).
    Every,
    /// The functions of these names alone (DIFF-15.9).
    Only(&'a BTreeSet<Vec<u8>>),
}

/// Why a run could not start (DIFF-12.20).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallsError {
    /// A scenario of [`crate::runner::scenarios`] could not be read.
    Scenario(String),
    /// A progs was refused by the reader or the VM (DIFF-3.1).
    Refused(RunRefused),
    /// The world's setup ended in an error in a progs, so there is no world to call functions
    /// in (DIFF-12.20).
    Setup(String),
    /// The run of the scenario named here stopped before it gave a report.
    Stopped(String),
}

impl core::fmt::Display for CallsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Scenario(message) => write!(f, "bad scenario: {message}"),
            Self::Refused(refused) => write!(f, "progs refused: {refused}"),
            Self::Setup(message) => write!(f, "the world's setup failed: {message}"),
            Self::Stopped(name) => write!(f, "{name}: the run stopped before it finished"),
        }
    }
}

impl core::error::Error for CallsError {}

/// Calls every QuakeC function of `theirs`, which `oracle` compiled, and the function of the
/// same name in `ours`, in `rounds` rounds each, from the world `scenario` and `entities` set
/// up, and compares the two (DIFF-12).
///
/// # Errors
///
/// [`CallsError`] when a progs is refused or the world's setup fails in either.
pub fn run_calls(
    oracle: Oracle,
    theirs: &[u8],
    ours: &[u8],
    scenario: &Scenario,
    entities: &[u8],
    rounds: u32,
    engine: impl Into<Engine>,
) -> Result<Report, CallsError> {
    run_calls_reporting(
        oracle,
        theirs,
        ours,
        (scenario, entities),
        (rounds, &engine.into()),
        Called::Every,
        &|_, _| {},
    )
}

/// How often a scenario reports its progress: after every this many functions.
const PROGRESS_EVERY: usize = 250;

/// [`run_calls`] of the functions `called` names, the world that of `scenario` and `entities`,
/// `rounds` rounds each on `profile`'s engine, reporting to `progress` the functions called so
/// far and the functions to call after every `PROGRESS_EVERY` functions and at the end.
fn run_calls_reporting(
    oracle: Oracle,
    theirs: &[u8],
    ours: &[u8],
    (scenario, entities): (&Scenario, &[u8]),
    (rounds, engine): (u32, &Engine),
    called: Called<'_>,
    progress: &dyn Fn(usize, usize),
) -> Result<Report, CallsError> {
    let their_progs = engine.read(theirs)?;
    let our_progs = engine.read(ours)?;
    let total = u32::try_from(their_progs.statements().len())
        .unwrap_or(u32::MAX)
        .saturating_sub(1);
    // DIFF-12.20: a setup both progs end in the same error is compared as two calls are, and
    // agrees; one that only one ends, or that they end differently, stops the run.
    let (mut their_world, mut our_world) = match (
        World::new(&their_progs, scenario, entities, engine),
        World::new(&our_progs, scenario, entities, engine),
    ) {
        (Ok(theirs), Ok(ours)) => (theirs, ours),
        (Err(CallsError::Setup(a)), Err(CallsError::Setup(b))) if a == b => {
            return Ok(Report {
                calls: 0,
                divergences: Vec::new(),
                executed: BTreeSet::new(),
                total_statements: total,
                setup_error: Some(a),
            });
        }
        (Err(error), _) | (_, Err(error)) => return Err(error),
    };
    let mut pair = Pair::new(oracle, &their_world, &our_world);
    let mut report = Report {
        calls: 0,
        divergences: Vec::new(),
        executed: their_world.setup_executed.clone(),
        total_statements: total,
        setup_error: None,
    };
    if let Some(what) = pair.differ(
        &their_world,
        &their_world.setup,
        &our_world,
        &our_world.setup,
    ) {
        report.divergences.push(Divergence {
            function: None,
            round: 0,
            what,
        });
        return Ok(report);
    }

    let drawer = Drawer::new(&their_world);
    let mut seen: BTreeMap<&[u8], usize> = BTreeMap::new();
    let functions = their_progs.functions();
    let of = functions.iter().filter(|f| f.first_statement > 0).count();
    let mut done = 0_usize;
    for (index, function) in functions.iter().enumerate() {
        if function.first_statement > 0 {
            done = done.saturating_add(1);
            if done.checked_rem(PROGRESS_EVERY) == Some(0) || done == of {
                progress(done, of);
            }
        }
        let (Some(name), Ok(their_index)) =
            (their_progs.string(function.s_name), i32::try_from(index))
        else {
            continue;
        };
        if function.first_statement <= 0 {
            continue;
        }
        let occurrence = *seen
            .entry(name)
            .and_modify(|n| *n = n.saturating_add(1))
            .or_insert(0_usize);
        if let Called::Only(only) = called
            && !only.contains(name)
        {
            continue;
        }
        // DIFF-12.7: a function the second progs does not have is a divergence, not a skip.
        // A name both progs give several functions, FTEQCC's accessors of local arrays named
        // alike (`ArrayGet*tab`), pairs the k-th of the name in the first progs with the k-th
        // of it in the second, so each accessor meets its own.
        let Some(our_index) = our_world
            .program
            .functions
            .get(name)
            .and_then(|indices| indices.get(occurrence))
            .copied()
        else {
            report.divergences.push(Divergence {
                function: Some(name.to_vec()),
                round: 0,
                what: Difference::Missing,
            });
            continue;
        };
        // The function's own constants depend on it alone, so they are read once.
        let pools = drawer.pools(function);
        // DIFF-12.16: while its body has statements no call executed and the last batch of
        // rounds reached one more, the function is called in another batch, up to
        // `EXTRA_ROUNDS` times `rounds` in all.
        let body = function.first_statement..drawer.body_end(function.first_statement);
        let reached =
            |executed: &BTreeSet<i32>| body.clone().filter(|s| executed.contains(s)).count();
        let whole = usize::try_from(body.end.saturating_sub(body.start)).unwrap_or(0);
        let batch = rounds.checked_shr(2).unwrap_or(0).max(1);
        let cap = rounds.saturating_mul(EXTRA_ROUNDS);
        let mut limit = rounds;
        let mut before = reached(&report.executed);
        let mut round = 0;
        let mut compare = |context: &Context, round: u32, report: &mut Report| {
            let theirs = their_world.call(their_index, context);
            let ours = our_world.call(our_index, context);
            report.calls = report.calls.saturating_add(1);
            report
                .executed
                .extend(theirs.executed.iter().map(|e| e.statement));
            if let Some(what) = pair.differ(&their_world, &theirs, &our_world, &ours) {
                report.divergences.push(Divergence {
                    function: Some(name.to_vec()),
                    round,
                    what,
                });
            }
        };
        while round < limit {
            let mut rng = Rng::new(name, round);
            let context = drawer.draw(&mut rng, (function, &pools), round);
            compare(&context, round, &mut report);
            round = round.saturating_add(1);
            if round == limit && limit < cap {
                let now = reached(&report.executed);
                if now > before && now < whole {
                    limit = limit.saturating_add(batch).min(cap);
                }
                before = now;
            }
        }
        // DIFF-12.24: an accessor is also called once for every index of its array, each from
        // the context of a round past the cap, so each element's leaf of its tree runs.
        if is_accessor(name)
            && let Some(indexes) = drawer.accessor_indexes(function)
        {
            for (i, index) in indexes.into_iter().enumerate() {
                let round = cap.saturating_add(u32::try_from(i).unwrap_or(u32::MAX));
                let mut rng = Rng::new(name, round);
                let mut context = drawer.draw(&mut rng, (function, &pools), round);
                if let Some(first) = context.parms.first_mut() {
                    *first = Draw::Float(index);
                }
                compare(&context, round, &mut report);
            }
        }
    }
    Ok(report)
}

/// What is known of the two progs before any call (DIFF-12.3, DIFF-12.4).
struct Pair {
    /// Whether the two have the same statements, so the calls must execute the same ones.
    same_statements: bool,
    /// Whether the two have the same definitions, functions and strings, so two states agree
    /// when their slots hold the same bits.
    same_tables: bool,
    /// Each named global of the first progs with the one of the second it is compared with,
    /// as indices into [`Program::globals`], or `None` when the definitions do not agree.
    globals: Option<Vec<(usize, usize)>>,
    /// The compiler of the first progs.
    oracle: Oracle,
    /// What the calls before found to agree.
    known: Known,
}

/// The values found to agree while both worlds held, where the values are, the bits of the
/// worlds the calls are restored to (DIFF-12.2). Every named global and every field of every
/// edict in use is compared after every call (DIFF-12.3), a call writes few of them, and a
/// value that is not an engine string is read from its bits and from tables no call changes:
/// so where both worlds still hold those bits, what agreed before agrees now and is not read
/// again. An engine string's text is the engine's to change, and is read every time.
///
/// It is of the two worlds its [`Pair`] was made from, as they are restored: a world's
/// restored state is set once, when the world is made ([`World::new`]), and never again.
#[derive(Default)]
struct Known {
    /// By place in [`Pair::globals`].
    globals: Vec<bool>,
    /// By edict number: every field of the edict that is not a string.
    edicts: Vec<bool>,
}

impl Pair {
    fn new(oracle: Oracle, a: &World<'_, '_, '_>, b: &World<'_, '_, '_>) -> Self {
        let (theirs, ours) = (a.program.progs, b.program.progs);
        let their_names = theirs.functions().iter().map(|f| f.s_name);
        let globals = a
            .program
            .fields
            .keys()
            .eq(b.program.fields.keys())
            .then(|| oracle.pair_globals(&a.program, &b.program))
            .flatten();
        Self {
            oracle,
            globals,
            known: Known::default(),
            same_statements: theirs.statements().iter().eq(ours.statements().iter()),
            same_tables: theirs.global_defs().iter().eq(ours.global_defs().iter())
                && theirs.field_defs().iter().eq(ours.field_defs().iter())
                && theirs.strings() == ours.strings()
                && their_names.eq(ours.functions().iter().map(|f| f.s_name)),
        }
    }

    /// The first difference between the two calls just made, or `None` (DIFF-12.3, DIFF-12.4).
    fn differ(
        &mut self,
        their_world: &World<'_, '_, '_>,
        theirs: &Outcome,
        our_world: &World<'_, '_, '_>,
        ours: &Outcome,
    ) -> Option<Difference> {
        if theirs.error != ours.error {
            return Some(Difference::Ending(theirs.error.clone(), ours.error.clone()));
        }
        // DIFF-12.11: where a loop is stopped depends on how many statements each pass takes,
        // which another compiler's progs need not share.
        let runaway = |outcome: &Outcome| outcome.kind == Some(ErrorKind::Runaway);
        if self.oracle == Oracle::Fteqcc && runaway(theirs) && runaway(ours) {
            return None;
        }
        let builtins = |outcome: &Outcome| -> Vec<u32> {
            outcome.executed.iter().filter_map(|e| e.builtin).collect()
        };
        let (their_builtins, our_builtins) = (builtins(theirs), builtins(ours));
        if their_builtins != our_builtins {
            return Some(Difference::Builtins(their_builtins, our_builtins));
        }
        if self.same_statements && theirs.executed != ours.executed {
            return Some(Difference::Statements);
        }
        if their_world.host.builtins.engine() != our_world.host.builtins.engine() {
            return Some(Difference::Engine);
        }
        if self.same_tables && same_slots(&their_world.host.machine, &our_world.host.machine) {
            return None;
        }
        let Some(globals) = &self.globals else {
            return Some(Difference::Definitions);
        };
        return_difference(their_world, our_world)
            .or_else(|| state_difference(their_world, our_world, globals, &mut self.known))
    }
}

/// DIFF-12.7: the two calls' return values differ. The return slot's type is not in a version
/// 6 progs, so its first word is read as each type a function returns in one word, and the
/// two agree when any reading does: the same bits, the same text, the same edict or the same
/// function. A vector's other two words are compared only through the state they leave.
fn return_difference(a: &World<'_, '_, '_>, b: &World<'_, '_, '_>) -> Option<Difference> {
    (!first_word_agrees(a, OFS_RETURN, b, OFS_RETURN)).then(|| {
        Difference::Return(
            a.global(DefType::Known(Etype::Float), OFS_RETURN).value(),
            b.global(DefType::Known(Etype::Float), OFS_RETURN).value(),
        )
    })
}

/// DIFF-12.7: whether the word at `their_ofs` of `a` and at `our_ofs` of `b` agree under any
/// reading: the same bits, the same text, the same edict or the same function. Any word reads
/// as a string when its value is an offset into the string table, so a text reading alone
/// cannot be trusted over the bits: two different strings at one offset of two tables are
/// the accepted risk the statement records.
fn first_word_agrees(
    a: &World<'_, '_, '_>,
    their_ofs: usize,
    b: &World<'_, '_, '_>,
    our_ofs: usize,
) -> bool {
    a.readings(their_ofs)
        .iter()
        .zip(&b.readings(our_ofs))
        .any(|(t, o)| t == o && !matches!(t, Read::Text(None) | Read::Function(None)))
}

/// DIFF-12.23: FTEQCC's variadic buffer, the globals `__va_list[N]` (FTE-18.6), holds an
/// argument of any type in each element, typed as a vector; two elements agree when their
/// first word agrees under any reading, as a return value does (DIFF-12.7), and their other
/// two words hold the same bits.
fn variant_agrees(
    name: &[u8],
    a: &World<'_, '_, '_>,
    b: &World<'_, '_, '_>,
    their_ofs: usize,
    our_ofs: usize,
) -> bool {
    if !name.starts_with(b"__va_list[") {
        return false;
    }
    let first_agrees = first_word_agrees(a, their_ofs, b, our_ofs);
    let rest = |world: &World<'_, '_, '_>, ofs: usize| {
        [1_usize, 2].map(|i| {
            world
                .global(DefType::Known(Etype::Float), ofs.saturating_add(i))
                .value()
        })
    };
    first_agrees && rest(a, their_ofs) == rest(b, our_ofs)
}

/// Whether two machines hold the same bits in every global and in every edict's fields, with
/// the same edicts free.
fn same_slots(a: &Machine, b: &Machine) -> bool {
    let (ea, eb) = (a.edicts(), b.edicts());
    a.globals() == b.globals()
        && ea.num_edicts() == eb.num_edicts()
        && (0..ea.num_edicts()).all(|n| {
            ea.is_free(EdictNumber::new(n)) == eb.is_free(EdictNumber::new(n))
                && ea.fields(EdictNumber::new(n)) == eb.fields(EdictNumber::new(n))
        })
}

/// The first named global or field whose value differs between the two worlds, the globals
/// compared in the pairs `globals` gives (DIFF-12.3, DIFF-12.11). `known` is what the calls
/// before found to agree, and takes what this one finds.
fn state_difference(
    a: &World<'_, '_, '_>,
    b: &World<'_, '_, '_>,
    globals: &[(usize, usize)],
    known: &mut Known,
) -> Option<Difference> {
    let (pa, pb) = (&a.program, &b.program);
    known.globals.resize(globals.len(), false);
    for ((theirs, ours), agreed) in globals.iter().zip(&mut known.globals) {
        let (Some((name, their_type, their_ofs)), Some((_, our_type, our_ofs))) =
            (pa.globals.get(*theirs), pb.globals.get(*ours))
        else {
            return Some(Difference::Definitions);
        };
        let restored = a.global_is_restored(*their_type, *their_ofs)
            && b.global_is_restored(*our_type, *our_ofs);
        if restored && *agreed {
            continue;
        }
        let theirs = a.global(*their_type, *their_ofs);
        let ours = b.global(*our_type, *our_ofs);
        if theirs == ours {
            *agreed = restored;
        } else if !variant_agrees(name, a, b, *their_ofs, *our_ofs) {
            return Some(Difference::Global(
                name.clone(),
                theirs.value(),
                ours.value(),
            ));
        }
    }
    let (ea, eb) = (a.host.machine.edicts(), b.host.machine.edicts());
    let string = DefType::Known(Etype::String);
    for n in 0..ea.num_edicts().max(eb.num_edicts()) {
        let free = ea.is_free(EdictNumber::new(n));
        if free != eb.is_free(EdictNumber::new(n)) {
            return Some(Difference::Free(n));
        }
        if free != Some(false) {
            continue;
        }
        let restored = a.edict_is_restored(n) && b.edict_is_restored(n);
        let agreed = restored && known.edicts.get(n) == Some(&true);
        for ((name, (their_type, their_ofs)), (our_type, our_ofs)) in
            pa.fields.iter().zip(pb.fields.values())
        {
            if agreed && *their_type != string && *our_type != string {
                continue;
            }
            let theirs = a.field(n, *their_type, *their_ofs);
            let ours = b.field(n, *our_type, *our_ofs);
            if theirs != ours {
                return Some(Difference::Field(
                    n,
                    name.clone(),
                    theirs.value(),
                    ours.value(),
                ));
            }
        }
        if restored && !agreed {
            if known.edicts.len() <= n {
                known.edicts.resize(n.saturating_add(1), false);
            }
            if let Some(edict) = known.edicts.get_mut(n) {
                *edict = true;
            }
        }
    }
    None
}

/// One statement a call executed (DIFF-12.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Executed {
    function: i32,
    statement: i32,
    builtin: Option<u32>,
}

/// An observer that keeps the statements a call executes (DIFF-12.4).
#[derive(Default)]
struct Statements {
    executed: Vec<Executed>,
}

impl Observer for Statements {
    fn run(&mut self, _machine: &Machine, _function: i32) {}

    fn step(
        &mut self,
        _machine: &Machine,
        function: i32,
        statement: i32,
        _opcode: u16,
        builtin: Option<u32>,
    ) {
        self.executed.push(Executed {
            function,
            statement,
            builtin,
        });
    }

    fn exit(&mut self, _machine: &Machine) {}

    fn error(&mut self, _machine: &Machine, _error: &RunError) {}
}

/// A named global definition: its name, type and slot.
/// FTEQCC's `ev_struct` and `ev_union`, `progslib.h`'s `etype_t` (DIFF-12.10).
const EV_STRUCT: u16 = 14;
const EV_UNION: u16 = 15;

type Global = (Vec<u8>, DefType, usize);

/// A progs' named definitions and functions (DIFF-12.3).
struct Program<'a, 'p> {
    progs: &'a Progs<'p>,
    /// The named globals, in definition order.
    globals: Vec<Global>,
    /// The slot of each name a context writes by name: its first float, string or entity
    /// global outside every function's locals, else its first (DIFF-12.11, DIFF-12.27).
    /// Hashed: every call looks up each variable it writes, and nothing reads the order.
    global_slots: HashMap<Vec<u8>, usize>,
    /// The named fields, by name: the type and slot of the first definition of each.
    fields: BTreeMap<Vec<u8>, (DefType, usize)>,
    /// The name a field's slot is shown by: the first, in the order of the names, of the
    /// fields at it. Every global that holds a field is read through it after every call.
    field_names: BTreeMap<usize, Vec<u8>>,
    /// The QuakeC functions, by name: the index of the first of each name.
    functions: BTreeMap<Vec<u8>, Vec<i32>>,
    /// The slots of the QuakeC functions' parameters and locals, from `parm_start` for
    /// `locals` slots, as start and end.
    locals: Vec<(usize, usize)>,
}

impl<'a, 'p> Program<'a, 'p> {
    fn new(progs: &'a Progs<'p>) -> Self {
        let named = |def: &Def| {
            progs
                .string(def.s_name)
                .filter(|name| !name.is_empty() && *name != IMMEDIATE)
                .map(<[u8]>::to_vec)
                .zip(usize::try_from(def.ofs).ok())
        };
        let mut globals = Vec::new();
        for def in progs.global_defs().iter() {
            // DIFF-12.10: a struct or union element is compared by its members.
            if matches!(def.def_type(), DefType::Unknown(EV_STRUCT | EV_UNION)) {
                continue;
            }
            if let Some((name, ofs)) = named(&def) {
                globals.push((name, def.def_type(), ofs));
            }
        }
        let mut fields = BTreeMap::new();
        for def in progs.field_defs().iter() {
            if let Some((name, ofs)) = named(&def) {
                fields.entry(name).or_insert_with(|| (def.def_type(), ofs));
            }
        }
        let mut field_names = BTreeMap::new();
        for (name, (_, slot)) in &fields {
            field_names.entry(*slot).or_insert_with(|| name.clone());
        }
        let mut functions = BTreeMap::new();
        let mut locals = Vec::new();
        for function in progs.functions().iter() {
            if let (true, Ok(start), Ok(count)) = (
                function.first_statement > 0,
                usize::try_from(function.parm_start),
                usize::try_from(function.locals),
            ) {
                locals.push((start, start.saturating_add(count)));
            }
        }
        for (index, function) in progs.functions().iter().enumerate() {
            if let (Some(name), Ok(index)) = (progs.string(function.s_name), i32::try_from(index))
                && function.first_statement > 0
            {
                functions
                    .entry(name.to_vec())
                    .or_insert_with(Vec::new)
                    .push(index);
            }
        }
        let mut program = Self {
            progs,
            globals,
            global_slots: HashMap::new(),
            fields,
            field_names,
            functions,
            locals,
        };
        // DIFF-12.11: a context writes a global by name, a float, a string or an entity
        // (DIFF-12.27), to its first such definition outside every function's locals, else
        // to its first.
        let scalar = |g: &&Global| {
            matches!(
                g.1,
                DefType::Known(Etype::Float | Etype::String | Etype::Entity)
            )
        };
        let mut global_slots = HashMap::new();
        for global in program
            .globals
            .iter()
            .filter(scalar)
            .filter(|g| !program.is_local(g))
        {
            global_slots.entry(global.0.clone()).or_insert(global.2);
        }
        for (name, _, ofs) in program.globals.iter().filter(scalar) {
            global_slots.entry(name.clone()).or_insert(*ofs);
        }
        program.global_slots = global_slots;
        program
    }

    /// Whether `global` is a parameter or local of a QuakeC function: a global in its locals
    /// that is not the definition of a QuakeC function of its name, as a state's
    /// `[frame, next]` declares `next` while the body is compiled (QC-13.9), and as
    /// `qc-codegen` gives an `ArrayGet*NAME` made inside a body its slot among the body's
    /// locals; several functions may share the name, one for each `for` statement that
    /// subscripts a local array (FTEF-19.78), so the slot's own function is the one looked at
    /// (DIFF-12.11).
    fn is_local(&self, (name, def_type, ofs): &Global) -> bool {
        let declares_function = *def_type == DefType::Known(Etype::Function)
            && self.progs.globals().get(*ofs).is_some_and(|slot| {
                usize::try_from(slot.bits())
                    .ok()
                    .and_then(|index| self.progs.functions().get(index))
                    .is_some_and(|function| {
                        function.first_statement > 0
                            && self.progs.string(function.s_name) == Some(name.as_slice())
                    })
            });
        !declares_function
            && self
                .locals
                .iter()
                .any(|(start, end)| (*start..*end).contains(ofs))
    }
}

/// How one call went in one progs (DIFF-12.3, DIFF-12.4).
#[derive(Default)]
struct Outcome {
    /// The run error's message, or `None` when the call returned.
    error: Option<String>,
    /// The run error's kind, or `None` when the call returned.
    kind: Option<ErrorKind>,
    /// The statements it executed, in order.
    executed: Vec<Executed>,
}

/// One progs' world after the setup, kept to restore before each call (DIFF-12.20).
struct World<'a, 'p, 's> {
    program: Program<'a, 'p>,
    host: Host<'s>,
    machine: Machine,
    builtins: MockBuiltins,
    /// The statements the setup executed (DIFF-12.5).
    setup_executed: BTreeSet<i32>,
    /// How the setup went: the statements and builtins it executed, compared with the other
    /// progs' setup as two calls are (DIFF-12.20).
    setup: Outcome,
}

impl<'a, 'p, 's> World<'a, 'p, 's> {
    /// Loads `progs` and sets up the world of `scenario` and `entities`: the map spawned, the
    /// clients entered and the scenario's frames run with its inputs (DIFF-12.20).
    fn new(
        progs: &'a Progs<'p>,
        scenario: &'s Scenario,
        entities: &[u8],
        engine: &Engine,
    ) -> Result<Self, CallsError> {
        let profile = engine.profile;
        // The setup's records are read for the statements that ran alone, and a call's are
        // never read, so no change set is found.
        let mut host = Host::new(scenario, progs, Detail::Steps).map_err(CallsError::Refused)?;
        host.builtins.engine_mut().profile = profile;
        // DIFF-12.31: QuakeWorld's `gamedir` command, `Info_SetValueForStarKey (svs.info,
        // "*gamedir", dir, MAX_SERVERINFO_STRING);` (QW-15.3), before the map starts.
        if let Some(dir) = &engine.gamedir {
            let cvars = &mut host.builtins.engine_mut().cvars;
            let high = cvars.high_chars();
            cvars
                .info_mut()
                .set_value_for_star_key(InfoTable::Server, b"*gamedir", dir.as_bytes(), high)
                .map_err(|e| CallsError::Setup(format!("*gamedir {dir}: {e:?}")))?;
        }
        // LIMIT-4.3: the engine's runaway count while the world is set up, so a mod's long loop
        // runs as it does there.
        host.machine.set_runaway(profile.runaway());
        // DIFF-12.26: a builtin the profile lacks does nothing here, so a function a mod
        // compiles for another engine runs to its end.
        host.builtins.engine_mut().unimplemented = Unimplemented::ReturnsZero;
        host.start_map(progs, entities)
            .map_err(|e| CallsError::Setup(format!("{e:?}")))?;
        for slot in 0..scenario.clients {
            host.client_enters(progs, slot)
                .map_err(|e| CallsError::Setup(e.message()))?;
        }
        for frame in 1..=scenario.frames {
            host.server_frame(progs, scenario.frametime, frame)
                .map_err(|e| CallsError::Setup(e.message()))?;
        }
        let executed: Vec<Executed> = host
            .trace
            .records()
            .iter()
            .filter_map(|record| match record {
                qc_trace::Record::Step(step) => Some(Executed {
                    function: step.function,
                    statement: step.statement,
                    builtin: step.builtin,
                }),
                qc_trace::Record::Run { .. }
                | qc_trace::Record::Exit { .. }
                | qc_trace::Record::Error { .. }
                | qc_trace::Record::Frame { .. }
                | qc_trace::Record::String { .. } => None,
            })
            .collect();
        let setup_executed = executed.iter().map(|e| e.statement).collect();
        host.trace.clear();
        // DIFF-12.19: the drawn calls run under id's runaway count, the setup alone under the
        // engine's: a drawn argument often makes a loop that would run the engine's count out.
        host.machine.set_runaway(qc_vm::LIMIT_RUNAWAY);
        Ok(Self {
            machine: host.machine.clone(),
            builtins: host.builtins.clone(),
            program: Program::new(progs),
            host,
            setup_executed,
            setup: Outcome {
                error: None,
                kind: None,
                executed,
            },
        })
    }

    /// The edicts in use after the setup, the world first.
    fn in_use(&self) -> Vec<usize> {
        let edicts = self.machine.edicts();
        (0..edicts.num_edicts())
            .filter(|&n| edicts.is_free(EdictNumber::new(n)) == Some(false))
            .collect()
    }

    /// Restores the world, applies `context` and calls `function` (DIFF-12.2).
    fn call(&mut self, function: i32, context: &Context) -> Outcome {
        let (outcome, observer) = self.call_observed(function, context, Statements::default());
        Outcome {
            executed: observer.executed,
            ..outcome
        }
    }

    /// [`Self::call`] watched by `observer` too, which is returned with the outcome, whose
    /// executed statements are empty.
    fn call_observed<O: Observer>(
        &mut self,
        function: i32,
        context: &Context,
        mut observer: O,
    ) -> (Outcome, O) {
        self.host.machine.restore_from(&self.machine);
        self.host.builtins.clone_from(&self.builtins);
        // A call's trace records are never read; dropping them keeps a run's memory flat.
        self.host.trace.clear();
        context.apply(&mut self.host, &self.program);
        let result = self.host.machine.execute_program(
            self.program.progs,
            context.server,
            &mut self.host.builtins,
            &mut observer,
            function,
        );
        let outcome = Outcome {
            kind: result.as_ref().err().map(|e| e.kind.clone()),
            error: result.err().map(|e| e.message()),
            executed: Vec::new(),
        };
        (outcome, observer)
    }

    /// The value of the global of type `def_type` at slot `ofs` (DIFF-12.3).
    fn global(&self, def_type: DefType, ofs: usize) -> Read<'_> {
        let machine = &self.host.machine;
        self.value(def_type, ofs, |n| {
            i32::try_from(n)
                .ok()
                .and_then(|n| machine.global(n).ok())
                .unwrap_or(Slot::ZERO)
        })
    }

    /// Whether the global of type `def_type` at slot `ofs` holds the bits the world is
    /// restored to, and reads from them as it did then: an engine string, a negative value
    /// (EDICT-13.3), reads the text the engine now has for it, so it never does.
    fn global_is_restored(&self, def_type: DefType, ofs: usize) -> bool {
        let count = match def_type {
            DefType::Known(etype) => etype.slot_count(),
            DefType::Unknown(_) => 1,
        };
        let Some(end) = ofs.checked_add(count) else {
            return false;
        };
        let now = self.host.machine.globals().get(ofs..end);
        let progs_string = def_type != DefType::Known(Etype::String)
            || now
                .and_then(<[Slot]>::first)
                .is_some_and(|slot| slot.as_i32() >= 0);
        progs_string && now.is_some() && now == self.machine.globals().get(ofs..end)
    }

    /// Whether edict `edict`'s fields hold the bits the world is restored to.
    fn edict_is_restored(&self, edict: usize) -> bool {
        let number = EdictNumber::new(edict);
        self.host.machine.edicts().fields(number) == self.machine.edicts().fields(number)
    }

    /// The word at slot `ofs` read as each type a function returns in one word (DIFF-12.7).
    fn readings(&self, ofs: usize) -> [Read<'_>; 4] {
        [Etype::Float, Etype::String, Etype::Entity, Etype::Function]
            .map(|etype| self.global(DefType::Known(etype), ofs))
    }

    /// The value of edict `edict`'s field of type `def_type` at slot `ofs` (DIFF-12.3).
    fn field(&self, edict: usize, def_type: DefType, ofs: usize) -> Read<'_> {
        let edicts = self.host.machine.edicts();
        self.value(def_type, ofs, |n| {
            edicts
                .field(EdictNumber::new(edict), n)
                .unwrap_or(Slot::ZERO)
        })
    }

    /// The value of type `def_type` starting at slot `ofs` of `slot` (DIFF-12.3): a string by
    /// its text, an engine string's or the progs', a function by its name, a vector by its
    /// three slots, anything else by its bits.
    fn value(&self, def_type: DefType, ofs: usize, slot: impl Fn(usize) -> Slot) -> Read<'_> {
        let progs = self.program.progs;
        match def_type {
            DefType::Known(Etype::String) => {
                let value = slot(ofs).as_i32();
                let text = self
                    .host
                    .builtins
                    .engine()
                    .strings
                    .text(value)
                    .or_else(|| progs.string(value));
                Read::Text(text)
            }
            DefType::Known(Etype::Function) => Read::Function(
                usize::try_from(slot(ofs).as_i32())
                    .ok()
                    .filter(|&n| n != 0)
                    .and_then(|n| progs.functions().get(n))
                    .and_then(|f| progs.string(f.s_name)),
            ),
            DefType::Known(Etype::Vector) => Read::Vector([
                slot(ofs).bits(),
                slot(ofs.saturating_add(1)).bits(),
                slot(ofs.saturating_add(2)).bits(),
            ]),
            DefType::Known(Etype::Entity) => {
                let bits = slot(ofs).bits();
                let size = self.host.machine.edicts().layout().edict_size();
                usize::try_from(i32::from_ne_bytes(bits.to_ne_bytes()))
                    .ok()
                    .zip(usize::try_from(size).ok().filter(|&size| size > 0))
                    .filter(|(value, size)| value.checked_rem(*size) == Some(0))
                    .and_then(|(value, size)| value.checked_div(size))
                    .map_or(Read::Bits(bits), Read::Entity)
            }
            DefType::Known(Etype::Field) => {
                let bits = slot(ofs).bits();
                usize::try_from(bits)
                    .ok()
                    .and_then(|slot| self.program.field_names.get(&slot))
                    .map_or(Read::Bits(bits), |name| Read::FieldName(name))
            }
            DefType::Known(Etype::Void | Etype::Float | Etype::Pointer) | DefType::Unknown(_) => {
                Read::Bits(slot(ofs).bits())
            }
        }
    }
}

#[cfg(test)]
mod tests;
