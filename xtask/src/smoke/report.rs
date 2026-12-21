// SPDX-License-Identifier: GPL-3.0-or-later

//! The smoke test's report: one row for each case a journey ran on a surface, written as
//! Markdown and JSON, and compared with the last run's.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// A step this many times slower than in the last run is reported.
const SLOWER: f64 = 2.0;
/// A step faster than this in the last run is not compared for time: its time is noise.
const TIMED_FROM_SECS: f64 = 5.0;

/// How a case ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Verdict {
    /// Every check held.
    Pass,
    /// A check failed.
    Fail,
    /// Not run, for want of something the run was not given, such as a game install.
    NotRun,
}

impl Verdict {
    const fn name(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "FAIL",
            Self::NotRun => "not run",
        }
    }
}

/// One case's result.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Row {
    /// The journey: generated, real, mod, map, agent or sweep.
    pub(crate) journey: String,
    /// The case within it, such as `quake small 7`.
    pub(crate) case: String,
    /// The surface it ran on.
    pub(crate) surface: String,
    /// How it ended.
    pub(crate) verdict: Verdict,
    /// What failed, or what was measured.
    pub(crate) detail: String,
    /// Wall-clock seconds.
    pub(crate) secs: f64,
    /// Whether the reported run (no cheats) finished the level, for a level played.
    #[serde(default)]
    pub(crate) finished: Option<bool>,
}

impl Row {
    /// The row's key across runs.
    fn key(&self) -> String {
        format!("{} / {} / {}", self.journey, self.case, self.surface)
    }
}

/// Every row of a run.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Report {
    /// The rows, in the order they ran.
    pub(crate) rows: Vec<Row>,
    /// The commands only the sweep called, which no journey used: where new journeys should
    /// come from.
    #[serde(default)]
    pub(crate) swept_only: Vec<String>,
}

impl Report {
    /// Whether no row failed.
    pub(crate) fn passed(&self) -> bool {
        self.rows.iter().all(|row| row.verdict != Verdict::Fail)
    }

    /// What changed for the worse since `last`: a case that passed and now fails, a level the
    /// reported run finished and now does not, and a step more than twice as slow.
    pub(crate) fn regressions(&self, last: &Self) -> Vec<String> {
        let before: BTreeMap<String, &Row> = last.rows.iter().map(|row| (row.key(), row)).collect();
        let mut found = Vec::new();
        for row in &self.rows {
            let Some(was) = before.get(&row.key()) else {
                continue;
            };
            if was.verdict == Verdict::Pass && row.verdict == Verdict::Fail {
                found.push(format!("{}: passed in the last run, fails now", row.key()));
            }
            if was.finished == Some(true) && row.finished == Some(false) {
                found.push(format!(
                    "{}: the reported run finished the level last time, not now",
                    row.key()
                ));
            }
            if was.secs >= TIMED_FROM_SECS && row.secs > was.secs * SLOWER {
                found.push(format!(
                    "{}: {:.1} s, against {:.1} s in the last run",
                    row.key(),
                    row.secs,
                    was.secs
                ));
            }
        }
        found
    }

    /// The report as Markdown, with the regressions found against the last run.
    pub(crate) fn markdown(&self, regressions: &[String]) -> String {
        let mut text = String::from("# Smoke test\n\n");
        let count = |verdict: Verdict| {
            self.rows
                .iter()
                .filter(|row| row.verdict == verdict)
                .count()
        };
        let _infallible = writeln!(
            text,
            "{} passed, {} failed, {} not run.\n",
            count(Verdict::Pass),
            count(Verdict::Fail),
            count(Verdict::NotRun)
        );
        if !regressions.is_empty() {
            text.push_str("## Regressions since the last run\n\n");
            for regression in regressions {
                let _infallible = writeln!(text, "- {regression}");
            }
            text.push('\n');
        }
        text.push_str("| Journey | Case | Surface | Result | Seconds | Detail |\n");
        text.push_str("| --- | --- | --- | --- | --- | --- |\n");
        for row in &self.rows {
            let _infallible = writeln!(
                text,
                "| {} | {} | {} | {} | {:.1} | {} |",
                row.journey,
                row.case,
                row.surface,
                row.verdict.name(),
                row.secs,
                row.detail.replace('|', "\\|").replace('\n', " ")
            );
        }
        if !self.swept_only.is_empty() {
            let _infallible = writeln!(
                text,
                "\n## Commands only the sweep called\n\nNo journey used these {}: each is a \
                 journey still to write.\n\n{}",
                self.swept_only.len(),
                self.swept_only
                    .iter()
                    .map(|id| format!("`{id}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        text
    }

    /// Writes `report.md` and `report.json` into `dir`.
    pub(crate) fn write(&self, dir: &Path, regressions: &[String]) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(dir.join("report.json"), json).map_err(|e| format!("report.json: {e}"))?;
        fs::write(dir.join("report.md"), self.markdown(regressions))
            .map_err(|e| format!("report.md: {e}"))
    }

    /// The report kept at `path`; an empty one when there is none.
    pub(crate) fn read(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(case: &str, verdict: Verdict, secs: f64, finished: Option<bool>) -> Row {
        Row {
            journey: "generated".to_owned(),
            case: case.to_owned(),
            surface: "mcp".to_owned(),
            verdict,
            detail: String::new(),
            secs,
            finished,
        }
    }

    #[test]
    fn a_pass_that_now_fails_is_a_regression() {
        let last = Report {
            swept_only: Vec::new(),
            rows: vec![row("a", Verdict::Pass, 1.0, None)],
        };
        let now = Report {
            swept_only: Vec::new(),
            rows: vec![row("a", Verdict::Fail, 1.0, None)],
        };
        assert_eq!(now.regressions(&last).len(), 1);
        assert!(!now.passed());
    }

    #[test]
    fn a_failure_that_still_fails_or_a_new_case_is_none() {
        let last = Report {
            swept_only: Vec::new(),
            rows: vec![row("a", Verdict::Fail, 1.0, None)],
        };
        let now = Report {
            swept_only: Vec::new(),
            rows: vec![
                row("a", Verdict::Fail, 1.0, None),
                row("b", Verdict::Fail, 1.0, None),
            ],
        };
        assert!(now.regressions(&last).is_empty());
    }

    #[test]
    fn a_level_no_longer_finished_is_a_regression() {
        let last = Report {
            swept_only: Vec::new(),
            rows: vec![row("a", Verdict::Pass, 1.0, Some(true))],
        };
        let now = Report {
            swept_only: Vec::new(),
            rows: vec![row("a", Verdict::Pass, 1.0, Some(false))],
        };
        assert_eq!(now.regressions(&last).len(), 1);
    }

    #[test]
    fn only_a_timed_step_more_than_twice_as_slow_is_a_regression() {
        let last = Report {
            swept_only: Vec::new(),
            rows: vec![
                row("slow", Verdict::Pass, 10.0, None),
                row("same", Verdict::Pass, 10.0, None),
                row("short", Verdict::Pass, 1.0, None),
            ],
        };
        let now = Report {
            swept_only: Vec::new(),
            rows: vec![
                row("slow", Verdict::Pass, 20.5, None),
                row("same", Verdict::Pass, 20.0, None),
                row("short", Verdict::Pass, 4.0, None),
            ],
        };
        let found = now.regressions(&last);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found.iter().all(|line| line.contains("slow")));
    }

    #[test]
    fn not_run_is_not_a_failure() {
        let now = Report {
            swept_only: Vec::new(),
            rows: vec![row("a", Verdict::NotRun, 0.0, None)],
        };
        assert!(now.passed());
        assert!(now.markdown(&[]).contains("not run"));
    }

    #[test]
    fn a_missing_or_unreadable_report_reads_as_empty() {
        let dir = std::env::temp_dir().join(format!("smoke-report-{}", std::process::id()));
        assert!(Report::read(&dir.join("absent.json")).rows.is_empty());
    }
}
