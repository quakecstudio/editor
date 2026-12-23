// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory budgets beside the time budgets (TEST-13): the table between the `memory-budgets`
//! markers of `docs/perf-budgets.md`, measured by `crates/qs-bench/benches/memory.rs`, a process
//! to a row.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{
    BUDGETS_DOC, Machine, Outcome, REGRESSION_RATIO, Row, Run, Status, cargo_bench, rows_between,
};

/// The benchmark source that must take every row's measurement.
pub(crate) const MEMORY_SOURCE: &str = "crates/qs-bench/benches/memory.rs";
const TABLE_START: &str = "<!-- memory-budgets -->";
const TABLE_END: &str = "<!-- /memory-budgets -->";
/// The benchmark target of the measurements.
const TARGET: &str = "memory";
/// Where a measurement writes what it counted.
const OUT_DIR: &str = "target/xtask/bench/memory";
/// The bytes of a kibibyte and of a mebibyte.
const KIB: f64 = 1024.0;
const MIB: f64 = KIB * KIB;

/// Which bytes a row holds to its budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Statistic {
    /// The most heap held at once.
    Peak,
    /// The heap gained from the tenth round of a soak to its last.
    Growth,
    /// The same over each round between them, for an operation that is meant to keep something.
    #[serde(rename = "growth per round")]
    GrowthPerRound,
}

impl Statistic {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "peak" => Some(Self::Peak),
            "growth" => Some(Self::Growth),
            "growth per round" => Some(Self::GrowthPerRound),
            _ => None,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Peak => "peak",
            Self::Growth => "growth",
            Self::GrowthPerRound => "growth per round",
        }
    }

    /// Whether a soak is what counts it.
    const fn is_soak(self) -> bool {
        match self {
            Self::Peak => false,
            Self::Growth | Self::GrowthPerRound => true,
        }
    }
}

/// One row of the memory table.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MemoryBudget {
    pub(crate) name: String,
    pub(crate) bytes: f64,
    pub(crate) statistic: Statistic,
    pub(crate) status: Status,
}

/// What a measurement counted, as the benchmark writes it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Counted {
    /// The most held at once, and what was left when the operation ended.
    Peak { peak: f64, left: f64 },
    /// What was held after the soak's tenth round and after its last, the `rounds`th.
    Growth { early: f64, last: f64, rounds: f64 },
}

/// The round a soak's growth is counted from, as the benchmark counts it.
const WARM: f64 = 10.0;

impl Counted {
    /// The bytes that `statistic` holds to a budget, `None` when this counts another. A soak that
    /// ends with less than it had has gained none.
    fn bytes(self, statistic: Statistic) -> Option<f64> {
        match (self, statistic) {
            (Self::Peak { peak, .. }, Statistic::Peak) => Some(peak),
            (Self::Growth { early, last, .. }, Statistic::Growth) => Some((last - early).max(0.0)),
            (
                Self::Growth {
                    early,
                    last,
                    rounds,
                },
                Statistic::GrowthPerRound,
            ) => (rounds > WARM).then(|| (last - early).max(0.0) / (rounds - WARM)),
            (Self::Peak { .. }, Statistic::Growth | Statistic::GrowthPerRound)
            | (Self::Growth { .. }, Statistic::Peak) => None,
        }
    }

    const fn left(self) -> Option<f64> {
        match self {
            Self::Peak { left, .. } => Some(left),
            Self::Growth { .. } => None,
        }
    }
}

/// One measurement in a run of the history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct MemoryResult {
    pub(crate) benchmark: String,
    pub(crate) status: Status,
    pub(crate) statistic: Statistic,
    pub(crate) budget_bytes: f64,
    /// `None` for a row that needs a game this run was given none of.
    pub(crate) bytes: Option<f64>,
    /// The bytes an operation left behind, for a peak.
    pub(crate) left_bytes: Option<f64>,
}

/// Reads the memory table.
pub(crate) fn parse_budgets(doc: &str) -> Result<Vec<MemoryBudget>, String> {
    rows_between(doc, (TABLE_START, TABLE_END))?
        .into_iter()
        .map(|row| {
            let Row {
                name,
                budget,
                statistic,
                status,
            } = row;
            let bytes = parse_size(&budget)
                .ok_or_else(|| format!("{BUDGETS_DOC}: {name}: {budget:?} is not a size"))?;
            let statistic = Statistic::parse(&statistic).ok_or_else(|| {
                format!("{BUDGETS_DOC}: {name}: statistic {statistic:?} is not peak, growth or growth per round")
            })?;
            Ok(MemoryBudget {
                name,
                bytes,
                statistic,
                status,
            })
        })
        .collect()
}

/// Parses `512 MiB` into bytes. A growth may be budgeted at 0.
fn parse_size(text: &str) -> Option<f64> {
    let (number, unit) = text.split_once(' ')?;
    let value: f64 = number.parse().ok()?;
    let scale = match unit {
        "B" => 1.0,
        "KiB" => KIB,
        "MiB" => MIB,
        _ => return None,
    };
    let bytes = value * scale;
    (bytes.is_finite() && bytes >= 0.0).then_some(bytes)
}

/// Formats bytes with a unit that keeps the number readable.
fn format_size(bytes: f64) -> String {
    if bytes < KIB {
        format!("{bytes:.0} B")
    } else if bytes < MIB {
        format!("{:.1} KiB", bytes / KIB)
    } else {
        format!("{:.1} MiB", bytes / MIB)
    }
}

/// Takes each measurement of `budgets` whose game, if it needs one, `needs` finds set.
pub(crate) fn measure(
    root: &Path,
    budgets: &[MemoryBudget],
    env: &[(&str, &Path)],
    missing_game: impl Fn(&str) -> bool,
) -> Result<Vec<MemoryResult>, String> {
    let dir = root.join(OUT_DIR);
    fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let mut results = Vec::with_capacity(budgets.len());
    for budget in budgets {
        if missing_game(&budget.name) {
            results.push(MemoryResult::of(budget, Status::Pending, None));
            continue;
        }
        let counted = take(root, budget, env, ("bench", &[]), &dir)?;
        results.push(MemoryResult::of(budget, budget.status, Some(counted)));
    }
    Ok(results)
}

/// Runs each soak of `budgets` for `rounds` rounds and holds it to its row, then runs it again
/// keeping something of every round, which must fail its row: a soak that cannot fail proves
/// nothing.
pub(crate) fn soak(
    root: &Path,
    budgets: &[MemoryBudget],
    env: &[(&str, &Path)],
    (rounds, profile): (u32, &str),
) -> Result<bool, String> {
    let dir = root.join(OUT_DIR);
    fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let soaks = budgets
        .iter()
        .filter(|budget| budget.statistic.is_soak() && budget.status == Status::Active);
    let rounds = rounds.to_string();
    let mut passed = true;
    for budget in soaks {
        for leaking in [false, true] {
            let mut args = vec!["--rounds", &rounds];
            if leaking {
                args.push("--leaking");
            }
            let counted = take(root, budget, env, (profile, &args), &dir)?;
            let (line, held) = soak_verdict(budget, counted, leaking);
            println!("{line}");
            passed &= held;
        }
    }
    Ok(passed)
}

/// What a soak's count says of it: a line, and whether it is as it should be.
fn soak_verdict(budget: &MemoryBudget, counted: Counted, leaking: bool) -> (String, bool) {
    let bytes = counted.bytes(budget.statistic).unwrap_or(f64::INFINITY);
    let over = bytes > budget.bytes;
    let held = over == leaking;
    let verdict = if held { "ok" } else { "FAIL" };
    let how = if leaking { "leaking on purpose, " } else { "" };
    let line = format!(
        "{verdict:<5} {}: {how}{} {} of {}",
        budget.name,
        budget.statistic.name(),
        format_size(bytes),
        format_size(budget.bytes)
    );
    (line, held)
}

/// Takes the measurement of `budget` with `args` after its own, built with `profile`, and reads what
/// it wrote in `dir`.
fn take(
    root: &Path,
    budget: &MemoryBudget,
    env: &[(&str, &Path)],
    (profile, args): (&str, &[&str]),
    dir: &Path,
) -> Result<Counted, String> {
    let out = dir.join(format!("{}.json", budget.name));
    let mut command = cargo_bench(root, TARGET, env);
    command
        .args(["--profile", profile, "--", "--measure", &budget.name])
        .args(args)
        .arg("--out")
        .arg(&out);
    let status = command
        .status()
        .map_err(|error| format!("cannot run cargo bench: {error}"))?;
    if !status.success() {
        return Err(format!("{}: cargo bench failed: {status}", budget.name));
    }
    let text = fs::read_to_string(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    read_counted(budget, &text)
}

/// What the benchmark counted for `budget`, from the JSON it wrote.
fn read_counted(budget: &MemoryBudget, text: &str) -> Result<Counted, String> {
    let counted: Counted =
        serde_json::from_str(text).map_err(|error| format!("{}: {error}", budget.name))?;
    if counted.bytes(budget.statistic).is_some() {
        Ok(counted)
    } else {
        Err(format!(
            "{}: the table says {} and {MEMORY_SOURCE} counts something else",
            budget.name,
            budget.statistic.name()
        ))
    }
}

impl MemoryResult {
    fn of(budget: &MemoryBudget, status: Status, counted: Option<Counted>) -> Self {
        Self {
            benchmark: budget.name.clone(),
            status,
            statistic: budget.statistic,
            budget_bytes: budget.bytes,
            bytes: counted.and_then(|counted| counted.bytes(budget.statistic)),
            left_bytes: counted.and_then(Counted::left),
        }
    }

    /// The bytes held to the budget, for a row that is.
    fn judged(&self) -> Option<f64> {
        match self.status {
            Status::Active => self.bytes,
            Status::Pending => None,
        }
    }
}

/// Judges each active row as the time budgets are judged, into `outcome`: over its budget fails on
/// a reference machine, and more than 10% above the last passing run fails on any. A growth over
/// its budget fails on every machine, since what an operation keeps does not depend on how fast the
/// machine is.
pub(crate) fn judge(
    results: &[MemoryResult],
    baseline: Option<&Run>,
    machine: Machine,
    outcome: &mut Outcome,
) {
    for result in results {
        let Some(bytes) = result.judged() else {
            continue;
        };
        let name = &result.benchmark;
        let statistic = result.statistic.name();
        let held = machine == Machine::Reference || result.statistic.is_soak();
        if held && bytes > result.budget_bytes {
            outcome.failures.push(format!(
                "{name}: {statistic} {} is over the budget of {}",
                format_size(bytes),
                format_size(result.budget_bytes)
            ));
        }
        let before = baseline
            .and_then(|run| run.memory.iter().find(|old| old.benchmark == *name))
            .and_then(MemoryResult::judged);
        if result.statistic == Statistic::Peak
            && let Some(before) = before
            && bytes > before * REGRESSION_RATIO
        {
            outcome.regressions.push(format!(
                "{name}: {statistic} {} is more than 10% above {} in the last passing run",
                format_size(bytes),
                format_size(before)
            ));
        }
    }
}

/// The results as lines, each beside its budget.
pub(crate) fn format_results(results: &[MemoryResult]) -> String {
    let mut out = String::new();
    for result in results {
        let size = |bytes: Option<f64>| bytes.map_or_else(|| "none".to_owned(), format_size);
        _ = writeln!(
            out,
            "{:<24} {:<8} {:<6} {:>10}  budget {:>10}  left {:>10}",
            result.benchmark,
            result.status.name(),
            result.statistic.name(),
            size(result.bytes),
            format_size(result.budget_bytes),
            size(result.left_bytes),
        );
    }
    out
}

#[cfg(test)]
mod tests;
