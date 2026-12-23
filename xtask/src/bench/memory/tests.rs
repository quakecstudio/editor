// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::super::tests::{root, run};
use super::*;
use crate::bench::GAME_BUDGETS;
use crate::repo;

fn table(rows: &str) -> String {
    format!(
        "{TABLE_START}\n| Benchmark | Requirement | Budget | Statistic | Filled in by | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n{rows}{TABLE_END}\n"
    )
}

/// An active row's result of `bytes`, budgeted at 100 MiB.
fn result(statistic: Statistic, bytes: f64) -> MemoryResult {
    MemoryResult {
        benchmark: "a".to_owned(),
        status: Status::Active,
        statistic,
        budget_bytes: 100.0 * MIB,
        bytes: Some(bytes),
        left_bytes: None,
    }
}

fn judged(results: &[MemoryResult], baseline: Option<&Run>, machine: Machine) -> Outcome {
    let mut outcome = Outcome::default();
    judge(results, baseline, machine, &mut outcome);
    outcome
}

// No spec statement: TEST-13, every row of the memory table has a measurement of its name, and
// every measurement a row
#[test]
fn every_memory_budget_has_a_named_measurement() {
    let budgets = parse_budgets(&repo::read(&root(), BUDGETS_DOC).unwrap()).unwrap();
    let source = repo::read(&root(), MEMORY_SOURCE).unwrap();
    let (_, listed) = source.split_once("const MEASUREMENTS").unwrap();
    let (listed, _) = listed.split_once("];").unwrap();
    for budget in &budgets {
        assert!(
            listed.contains(&format!("\"{}\"", budget.name)),
            "{MEMORY_SOURCE} takes no measurement named {}",
            budget.name
        );
    }
    let named = listed.matches("\"peak_").count() + listed.matches("\"soak_").count();
    assert_eq!(named, budgets.len());
}

// No spec statement: TEST-13, a row measured in a game is judged pending without one, so it is
// listed with its game
#[test]
fn a_loaded_map_is_listed_with_its_game() {
    let budgets = parse_budgets(&repo::read(&root(), BUDGETS_DOC).unwrap()).unwrap();
    let source = repo::read(&root(), MEMORY_SOURCE).unwrap();
    for budget in &budgets {
        let listed = GAME_BUDGETS.iter().find(|(name, _)| *name == budget.name);
        assert_eq!(
            budget.name.starts_with("peak_loaded_"),
            listed.is_some(),
            "{}",
            budget.name
        );
        if let Some((_, variable)) = listed {
            assert!(source.contains(&format!("\"{variable}\"")), "{variable}");
        }
    }
}

#[test]
fn a_row_parses_into_a_memory_budget() {
    let rows = "| `a` | TEST-13 | 1.5 KiB | peak | #1 | active |\n\
                | `b` | TEST-13 | 0 B | growth | #1 | pending |\n";
    let budgets = parse_budgets(&table(rows)).unwrap();
    assert_eq!(
        budgets,
        [
            MemoryBudget {
                name: "a".to_owned(),
                bytes: 1536.0,
                statistic: Statistic::Peak,
                status: Status::Active,
            },
            MemoryBudget {
                name: "b".to_owned(),
                bytes: 0.0,
                statistic: Statistic::Growth,
                status: Status::Pending,
            },
        ]
    );
    let bad_size = table("| `a` | TEST-13 | 1 s | peak | #1 | active |\n");
    assert!(parse_budgets(&bad_size).unwrap_err().contains("not a size"));
    let bad_statistic = table("| `a` | TEST-13 | 1 B | median | #1 | active |\n");
    let error = parse_budgets(&bad_statistic).unwrap_err();
    assert!(
        error.contains("not peak, growth or growth per round"),
        "{error}"
    );
}

#[test]
fn sizes_parse_in_every_unit_and_reject_the_rest() {
    assert_eq!(parse_size("0 B"), Some(0.0));
    assert_eq!(parse_size("2 KiB"), Some(2048.0));
    assert_eq!(parse_size("1 MiB"), Some(MIB));
    for bad in ["1", "1 MB", "x MiB", "-1 B", "inf B", "NaN B", ""] {
        assert_eq!(parse_size(bad), None, "{bad}");
    }
}

// No spec statement: TEST-13, a recorded run over its memory budget fails on a reference machine,
// and a soak that grew past its budget on any
#[test]
fn a_run_over_its_memory_budget_fails() {
    let at = result(Statistic::Peak, 100.0 * MIB);
    assert!(judged(&[at], None, Machine::Reference).failures.is_empty());
    let over = result(Statistic::Peak, 101.0 * MIB);
    assert_eq!(
        judged(std::slice::from_ref(&over), None, Machine::Reference).failures,
        ["a: peak 101.0 MiB is over the budget of 100.0 MiB"]
    );
    assert!(judged(&[over], None, Machine::Other).failures.is_empty());
    let mut grown = result(Statistic::Growth, 1.0);
    grown.budget_bytes = 0.0;
    assert_eq!(
        judged(&[grown], None, Machine::Other).failures,
        ["a: growth 1 B is over the budget of 0 B"]
    );
}

// No spec statement: TEST-13, a peak more than 10% above the last passing run's fails on any
// machine, unless the run is accepted
#[test]
fn a_peak_more_than_ten_percent_above_the_last_run_regresses() {
    let mut before = run("h", true, Vec::new());
    before.memory = vec![result(Statistic::Peak, 10.0 * MIB)];
    let within = result(Statistic::Peak, 11.0 * MIB);
    let outcome = judged(&[within], Some(&before), Machine::Other);
    assert!(outcome.passed(false));
    let above = result(Statistic::Peak, 11.1 * MIB);
    let outcome = judged(&[above], Some(&before), Machine::Other);
    assert_eq!(
        outcome.regressions,
        ["a: peak 11.1 MiB is more than 10% above 10.0 MiB in the last passing run"]
    );
    assert!(!outcome.passed(false) && outcome.passed(true));
}

// No spec statement: TEST-13, a row whose game is missing, and one that is pending, are not judged,
// now or as the run compared with
#[test]
fn a_pending_row_is_not_judged() {
    let mut pending = result(Statistic::Peak, 1000.0 * MIB);
    pending.status = Status::Pending;
    assert!(judged(std::slice::from_ref(&pending), None, Machine::Reference).passed(false));
    let mut before = run("h", true, Vec::new());
    pending.bytes = Some(1.0);
    before.memory = vec![pending];
    let now = result(Statistic::Peak, 50.0 * MIB);
    assert!(judged(&[now], Some(&before), Machine::Reference).passed(false));
}

#[test]
fn what_a_measurement_counted_is_read_and_held_to_its_statistic() {
    let mut budget = MemoryBudget {
        name: "a".to_owned(),
        bytes: 0.0,
        statistic: Statistic::Peak,
        status: Status::Active,
    };
    let peak = r#"{"peak":{"peak":7,"left":2}}"#;
    let counted = read_counted(&budget, peak).unwrap();
    assert_eq!(counted.bytes(Statistic::Peak), Some(7.0));
    assert_eq!(counted.left(), Some(2.0));
    let growth = |early: u32, last: u32| {
        format!(r#"{{"growth":{{"early":{early},"last":{last},"rounds":14}}}}"#)
    };
    let mismatch = read_counted(&budget, &growth(1, 9)).unwrap_err();
    assert!(mismatch.contains("counts something else"), "{mismatch}");
    assert!(read_counted(&budget, "{").is_err());
    budget.statistic = Statistic::Growth;
    let grown = read_counted(&budget, &growth(1, 9)).unwrap();
    assert_eq!(
        (grown.bytes(Statistic::Growth), grown.left()),
        (Some(8.0), None)
    );
    assert_eq!(grown.bytes(Statistic::GrowthPerRound), Some(2.0));
    let shrunk = read_counted(&budget, &growth(9, 1)).unwrap();
    assert_eq!(shrunk.bytes(Statistic::Growth), Some(0.0));
}

// No spec statement: TEST-13, a run recorded before there were memory budgets still reads
#[test]
fn a_run_with_no_memory_reads() {
    let recorded = r#"{"unix_time":0,"commit":null,"host":{"key":"h","os":"o","arch":"a","cpu":null,
        "cores":null},"passed":true,"accepted":false,"results":[]}"#;
    let run: Run = serde_json::from_str(recorded).unwrap();
    assert!(run.memory.is_empty());
}

// No spec statement: TEST-13, a soak passes within its row and, leaking on purpose, only past it
#[test]
fn a_soak_that_leaks_on_purpose_must_fail_its_row() {
    let budget = MemoryBudget {
        name: "a".to_owned(),
        bytes: KIB,
        statistic: Statistic::Growth,
        status: Status::Active,
    };
    let grew = |bytes| Counted::Growth {
        early: 0.0,
        last: bytes,
        rounds: 20.0,
    };
    for (bytes, leaking, held) in [
        (KIB, false, true),
        (KIB + 1.0, false, false),
        (KIB, true, false),
        (KIB + 1.0, true, true),
    ] {
        let (line, ok) = soak_verdict(&budget, grew(bytes), leaking);
        assert_eq!(ok, held, "{line}");
        assert_eq!(line.starts_with("FAIL"), !held, "{line}");
    }
}

#[test]
fn a_result_is_listed_beside_its_budget() {
    let mut absent = result(Statistic::Peak, 0.0);
    absent.status = Status::Pending;
    absent.bytes = None;
    let mut counted = result(Statistic::Peak, 2.0 * MIB);
    counted.left_bytes = Some(12.0);
    let listed = format_results(&[counted, absent]);
    let lines: Vec<Vec<&str>> = listed
        .lines()
        .map(|line| line.split_whitespace().collect())
        .collect();
    let words = |text: &'static str| text.split(' ').collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            words("a active peak 2.0 MiB budget 100.0 MiB left 12 B"),
            words("a pending peak none budget 100.0 MiB left none"),
        ]
    );
}
