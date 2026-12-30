// SPDX-License-Identifier: GPL-3.0-or-later

//! Debugging a world's QuakeC (WORLD-9): breakpoints at statements, the rules that step from
//! where a run stopped, and where a statement is in the source. The [`Debugger`] is the VM's
//! observer during a frame and stops the run before a statement (VM-20.1); a host replays the
//! frame from a snapshot of the world taken before it, with a rule that skips the statements
//! already run, to step or to go on (WORLD-9.2).

use std::collections::BTreeSet;

use qc_progs::Progs;
use qc_vm::{Machine, Observer, RunError, StackEntry};

use crate::world::Tracer;

/// Whether [`Debugger::set_breakpoint`] sets the breakpoint or clears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakpointEdit {
    /// Stop before the statement.
    Set,
    /// Stop there no more.
    Clear,
}

/// How far a step goes from where the run stopped (BRIDGE-4.9, WORLD-9.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// One statement.
    Statement,
    /// To the next line, into a function the line calls.
    In,
    /// To the next line of this function or its callers, over the calls.
    Over,
    /// To the caller.
    Out,
}

/// When a frame's run stops (WORLD-9.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// At a breakpoint, after the first `skip` statements.
    Breakpoints { skip: u64 },
    /// As `kind` says from the statement `skip` stopped at, `depth` deep on `line` in the
    /// frame's `run`th run, or at a breakpoint on the way for every kind but a single
    /// statement.
    Step {
        kind: StepKind,
        skip: u64,
        depth: usize,
        line: Option<i32>,
        run: u64,
    },
    /// Never: the frame runs to its end.
    Finish,
}

/// Where a run stopped (WORLD-9.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stop {
    /// The statements asked about in the frame up to and including this one, the replay's
    /// `skip` (WORLD-9.2).
    pub count: u64,
    /// The function it is in.
    pub function: i32,
    /// The statement that would run next.
    pub statement: i32,
    /// The call depth.
    pub depth: usize,
    /// Which of the frame's runs, counted from 1, the engine started (WORLD-9.3).
    pub run: u64,
    /// The breakpoint it stopped at, when it did.
    pub breakpoint: Option<i32>,
}

/// The VM's observer while a host debugs: the breakpoints, the rule of this frame's run and
/// where it stopped (WORLD-9).
#[derive(Clone, Debug)]
pub struct Debugger {
    breakpoints: BTreeSet<i32>,
    lines: Vec<i32>,
    rule: Rule,
    count: u64,
    runs: u64,
    stop: Option<Stop>,
}

impl Debugger {
    /// A debugger with no breakpoints over a progs whose `.lno` gives `lines`, the source line
    /// of each statement; empty without one, each statement then its own line.
    #[must_use]
    pub fn new(lines: Vec<i32>) -> Self {
        Self {
            breakpoints: BTreeSet::new(),
            lines,
            rule: Rule::Breakpoints { skip: 0 },
            count: 0,
            runs: 0,
            stop: None,
        }
    }

    /// Sets or clears a breakpoint before `statement`.
    pub fn set_breakpoint(&mut self, statement: i32, edit: BreakpointEdit) {
        match edit {
            BreakpointEdit::Set => {
                self.breakpoints.insert(statement);
            }
            BreakpointEdit::Clear => {
                self.breakpoints.remove(&statement);
            }
        }
    }

    /// Whether the next frame may stop, at a breakpoint or a step: a host snapshots a frame
    /// only then (WORLD-9.2).
    #[must_use]
    pub fn may_stop(&self) -> bool {
        match self.rule {
            Rule::Step { .. } => true,
            Rule::Breakpoints { .. } => !self.breakpoints.is_empty(),
            Rule::Finish => false,
        }
    }

    /// The next frame stops at a breakpoint after the first `skip` statements: 0 for a new
    /// frame, a stop's count to go on from it (WORLD-9.2).
    pub const fn run_to_breakpoint(&mut self, skip: u64) {
        self.rule = Rule::Breakpoints { skip };
    }

    /// The next frame stops as `kind` steps from `from` (WORLD-9.3).
    pub fn step_from(&mut self, kind: StepKind, from: &Stop) {
        self.rule = Rule::Step {
            kind,
            skip: from.count,
            depth: from.depth,
            line: self.line_of(from.statement),
            run: from.run,
        };
    }

    /// The next frame stops at its first statement, the start of a step from between two
    /// frames.
    pub const fn stop_at_first(&mut self) {
        self.rule = Rule::Step {
            kind: StepKind::Statement,
            skip: 0,
            depth: 0,
            line: None,
            run: 0,
        };
    }

    /// The next frame runs to its end.
    pub const fn finish(&mut self) {
        self.rule = Rule::Finish;
    }

    /// Where the last run stopped, `None` when it ran to its end.
    #[must_use]
    pub const fn stopped(&self) -> Option<Stop> {
        self.stop
    }

    /// A frame starts: its statements are counted from 0 (WORLD-9.2).
    pub(crate) const fn begin_frame(&mut self) {
        self.count = 0;
        self.runs = 0;
        self.stop = None;
    }

    /// The engine starts a run of `depth` 0, not one a builtin nests (VM-18).
    pub(crate) fn begin_run(&mut self, depth: usize) {
        if depth == 0 {
            self.runs = self.runs.saturating_add(1);
        }
    }

    /// The source line of `statement`, `None` without a `.lno`.
    fn line_of(&self, statement: i32) -> Option<i32> {
        usize::try_from(statement)
            .ok()
            .and_then(|s| self.lines.get(s))
            .copied()
    }

    /// WORLD-9.3: whether the rule stops before `statement`, `depth` deep.
    fn stops(&self, statement: i32, depth: usize) -> bool {
        let breakpoint = self.breakpoints.contains(&statement);
        match self.rule {
            Rule::Finish => false,
            Rule::Breakpoints { skip } => self.count > skip && breakpoint,
            Rule::Step {
                kind,
                skip,
                depth: from,
                line,
                run,
            } => {
                if self.count <= skip {
                    return false;
                }
                // Without a .lno every statement is a line of its own.
                let other_line = line.is_none() || self.line_of(statement) != line;
                // Over and out stay in the run they started in: past its end the engine runs
                // other functions, which are not this one's callers.
                let same_run = self.runs == run;
                match kind {
                    StepKind::Statement => true,
                    StepKind::In => breakpoint || depth != from || other_line,
                    StepKind::Over => {
                        breakpoint || (same_run && (depth < from || (depth == from && other_line)))
                    }
                    StepKind::Out => breakpoint || (same_run && depth < from),
                }
            }
        }
    }
}

impl Observer for Debugger {
    fn run(&mut self, machine: &Machine, _function: i32) {
        self.begin_run(machine.depth());
    }

    fn step(&mut self, _m: &Machine, _f: i32, _s: i32, _o: u16, _b: Option<u32>) {}

    fn exit(&mut self, _machine: &Machine) {}

    fn error(&mut self, _machine: &Machine, _error: &RunError) {}

    fn stop_before(&mut self, machine: &Machine, function: i32, statement: i32) -> bool {
        self.count = self.count.saturating_add(1);
        let depth = machine.depth();
        if !self.stops(statement, depth) {
            return false;
        }
        self.stop = Some(Stop {
            count: self.count,
            function,
            statement,
            depth,
            run: self.runs,
            breakpoint: self.breakpoints.contains(&statement).then_some(statement),
        });
        true
    }
}

/// Where a statement is in the source (BRIDGE-3.4): its function's name and, with a `.lno`,
/// the function's file and the statement's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// The function's name.
    pub function: String,
    /// The file the function is in, and the line, when the progs has a `.lno`.
    pub source: Option<(String, i32)>,
    /// The statement's index.
    pub statement: i32,
}

impl Location {
    /// Where a run was in `entry` of its stack, with the first program's `lines` (BRIDGE-3.4,
    /// WORLD-9.4).
    #[must_use]
    pub fn of(entry: &StackEntry, lines: &[i32]) -> Self {
        let line = usize::try_from(entry.statement).ok();
        let line = line.and_then(|statement| lines.get(statement));
        Self {
            function: entry.name.clone(),
            source: line.map(|line| (entry.file.clone(), *line)),
            statement: entry.statement,
        }
    }
}

/// How many statements each function has run, as id's `profile` of a `dfunction_t` counts them
/// (PHYS-13.7).
#[derive(Clone, Debug, Default)]
pub(crate) struct Profile {
    /// For each program, the counts of its functions.
    programs: Vec<Vec<u64>>,
}

impl Profile {
    /// Counts a statement of `function`, whose top byte is its program's number.
    fn count(&mut self, function: i32) {
        let [low, middle, high, program] = function.to_le_bytes();
        let Ok(index) = usize::try_from(i32::from_le_bytes([low, middle, high, 0])) else {
            return;
        };
        let program = usize::from(program);
        if self.programs.len() <= program {
            self.programs
                .resize_with(program.saturating_add(1), Vec::new);
        }
        let Some(counts) = self.programs.get_mut(program) else {
            return;
        };
        if counts.len() <= index {
            counts.resize(index.saturating_add(1), 0);
        }
        if let Some(count) = counts.get_mut(index) {
            *count = count.saturating_add(1);
        }
    }

    /// The count of each function that has run, with the function; every count is then 0.
    pub(crate) fn take(&mut self) -> Vec<(u64, i32)> {
        let mut all = Vec::new();
        for (program, counts) in (0_u8..).zip(&mut self.programs) {
            for (index, count) in (0_i32..).zip(counts) {
                let count = core::mem::take(count);
                if count > 0 {
                    let [low, middle, high, _] = index.to_le_bytes();
                    all.push((count, i32::from_le_bytes([low, middle, high, program])));
                }
            }
        }
        all
    }
}

/// The statement a breakpoint at `line` of `file` stops before (BRIDGE-4.9, WORLD-9.4): the
/// first, in statement order, of a function whose file is `file` (or ends with `/` and it,
/// or is its last component) whose `.lno` line is `line`.
#[must_use]
pub fn resolve(progs: &Progs<'_>, lines: &[i32], file: &str, line: i32) -> Option<i32> {
    let functions: Vec<_> = progs.functions().iter().collect();
    let mut starts: Vec<i32> = functions
        .iter()
        .map(|f| f.first_statement)
        .filter(|&s| s > 0)
        .collect();
    starts.sort_unstable();
    // A Windows client's separators are the compiler's `/`.
    let file = file.replace('\\', "/");
    let file = file.as_str();
    let matches_file = |name: &[u8]| {
        let name = String::from_utf8_lossy(name).replace('\\', "/");
        name == file || file.ends_with(&format!("/{name}")) || name.ends_with(&format!("/{file}"))
    };
    let mut best: Option<i32> = None;
    for function in &functions {
        let first = function.first_statement;
        if first <= 0 || !progs.string(function.s_file).is_some_and(matches_file) {
            continue;
        }
        let end = starts
            .iter()
            .copied()
            .find(|&s| s > first)
            .unwrap_or_else(|| i32::try_from(lines.len()).unwrap_or(i32::MAX));
        let found = (first..end).find(|&s| {
            usize::try_from(s)
                .ok()
                .and_then(|i| lines.get(i))
                .is_some_and(|&l| l == line)
        });
        if let Some(found) = found {
            best = Some(best.map_or(found, |b| b.min(found)));
        }
    }
    best
}

/// The observer of a frame's runs (WORLD-9.6, PHYS-13.7): each statement counted against its
/// function, as id's `pr_xfunction->profile++` counts it, then the debugger asked, when there
/// is one.
pub(crate) struct Watch<'a, 'p> {
    pub(crate) debugger: Option<&'a mut Debugger>,
    pub(crate) profile: &'a mut Profile,
    /// The recorder of a firing, when one is traced (FIRE-2).
    pub(crate) tracer: Option<&'a mut Tracer>,
    /// The progs the runs execute, whose statements the recorder reads.
    pub(crate) progs: &'a Progs<'p>,
}

impl Observer for Watch<'_, '_> {
    fn run(&mut self, machine: &Machine, _function: i32) {
        if let Some(debugger) = self.debugger.as_mut() {
            debugger.begin_run(machine.depth());
        }
        if let Some(tracer) = self.tracer.as_mut() {
            tracer.run();
        }
    }

    fn step(&mut self, machine: &Machine, _f: i32, statement: i32, opcode: u16, b: Option<u32>) {
        if let Some(tracer) = self.tracer.as_mut() {
            tracer.step(machine, self.progs, statement, opcode, b);
        }
    }

    fn exit(&mut self, _machine: &Machine) {}

    fn error(&mut self, _machine: &Machine, _error: &RunError) {}

    fn stop_before(&mut self, machine: &Machine, function: i32, statement: i32) -> bool {
        self.profile.count(function);
        if let Some(tracer) = self.tracer.as_mut() {
            tracer.before(machine, function);
        }
        self.debugger
            .as_mut()
            .is_some_and(|debugger| debugger.stop_before(machine, function, statement))
    }
}
