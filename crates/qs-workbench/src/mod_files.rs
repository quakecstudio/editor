// SPDX-License-Identifier: GPL-3.0-or-later

//! A mod's `descript.ion` and `bindlist.lst` (L-98, MODF): the mod's name in the engines'
//! Mods menu and its actions in their key setup menu, written from the project file's `title`
//! and `[[action]]` tables (PRJ-2.15, PRJ-2.16) into the build output, where `project.export`
//! finds them; and the warning of an action whose impulse the server program never tests.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use qc_ide::ModFiles;
use qc_progs::{CallPassing, Op, Progs, ReadOptions, Statement};
use qc_project::{Action, Binding, Impulse};
use qc_types::{PROGS_OFS_PARM0, PROGS_OFS_RETURN, PROGS_PARM_SLOTS, PROGS_RESERVED_OFS, Slot};

use crate::build::{Gravity, PlaceForm, Reported};
use crate::commands::Place;
use crate::{Location, WorkbenchError};

/// The file naming the mod in the Mods menu (MODF-1).
pub(crate) const DESCRIPT_ION: &str = "descript.ion";
/// The file listing the mod's actions for the key setup menu (MODF-2).
pub(crate) const BINDLIST: &str = "bindlist.lst";
/// Ironwail's `default_keybinds` marked `MBF_REQUIRED`, in its order, with its labels: a
/// `bindlist.lst` without each of them is ignored (MODF-2.3).
const IRONWAIL_REQUIRED: [(&str, &str); 16] = [
    ("+forward", "Move forward"),
    ("+back", "Move backward"),
    ("+moveleft", "Move left"),
    ("+moveright", "Move right"),
    ("+jump", "Jump / swim up"),
    ("+moveup", "Swim up"),
    ("+movedown", "Swim down"),
    ("+speed", "Run"),
    ("+strafe", "Sidestep"),
    ("+left", "Turn left"),
    ("+right", "Turn right"),
    ("+lookup", "Look up"),
    ("+lookdown", "Look down"),
    ("centerview", "Center view"),
    ("messagemode", "Text chat"),
    ("+voip", "Voice chat"),
];
/// The entries of QSS's own `quakebindnames` that are neither required by Ironwail nor
/// deprecated there, with Ironwail's labels, so QSS still lists them when the file replaces
/// its list (MODF-2.4).
const QSS_KEPT: [(&str, &str); 3] = [
    ("+attack", "Attack"),
    ("impulse 10", "Next weapon"),
    ("impulse 12", "Previous weapon"),
];
/// The separator entry, `"-" ""` (MODF-2.3).
const SEPARATOR: (&str, &str) = ("-", "");
/// The field a key's impulse arrives in, id's `.float impulse` (MODF-3.3).
const IMPULSE_FIELD: &[u8] = b"impulse";
/// The code of the warning of an impulse no QuakeC tests (MODF-3.3).
const UNTESTED_IMPULSE: &str = "impulse";

/// The mod's own files as the project file gives them (MODF-1.2, MODF-2.4).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ModFileTexts<'a>(pub(crate) &'a ModFiles);

impl ModFileTexts<'_> {
    /// `descript.ion`'s text: the title and a newline; none without a title (MODF-1.2).
    pub(crate) fn descript(self) -> Option<String> {
        self.0.title.as_ref().map(|title| format!("{title}\n"))
    }

    /// `bindlist.lst`'s text: Ironwail's required entries, QSS's kept ones, a separator and the
    /// actions; none without an action (MODF-2.4).
    pub(crate) fn bindlist(self) -> Option<String> {
        if self.0.actions.is_empty() {
            return None;
        }
        let mut out = String::new();
        let fixed = IRONWAIL_REQUIRED
            .iter()
            .chain(&QSS_KEPT)
            .chain(core::iter::once(&SEPARATOR));
        for &(command, label) in fixed {
            let _infallible = writeln!(out, "\"{command}\" \"{label}\"");
        }
        for action in &self.0.actions {
            let _infallible =
                writeln!(out, "\"{}\" \"{}\"", action.binding.command(), action.label);
        }
        Some(out)
    }

    /// Writes each file the project gives into `folder`, the mod's folder of the build output,
    /// and removes each it gives nothing for (MODF-3.1).
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::Save`] when a file cannot be written or removed.
    pub(crate) fn write(self, folder: &Path) -> Result<(), WorkbenchError> {
        let save = |path: &Path, error: std::io::Error| WorkbenchError::Save {
            path: path.to_path_buf(),
            error,
        };
        for (name, text) in [(DESCRIPT_ION, self.descript()), (BINDLIST, self.bindlist())] {
            let path = folder.join(name);
            match text {
                Some(text) => {
                    std::fs::create_dir_all(folder).map_err(|e| save(folder, e))?;
                    std::fs::write(&path, text).map_err(|e| save(&path, e))?;
                }
                None => match std::fs::remove_file(&path) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(save(&path, error));
                    }
                    Ok(()) | Err(_) => {}
                },
            }
        }
        Ok(())
    }

    /// The warning of each action whose impulse `progs`, the server program, never tests,
    /// placed on its table's line of the project file whose text is `manifest` at `path`
    /// (MODF-3.3); none when the program does not read.
    pub(crate) fn untested(self, progs: &[u8], path: &Path, manifest: &[u8]) -> Vec<Reported> {
        // Whatever its header CRC: a mod's own system definitions change it (PROGS-15.8).
        let options = ReadOptions::UNCHECKED;
        let Ok(progs) = Progs::read_with(progs, options) else {
            return Vec::new();
        };
        let tested = TestedImpulses::of(&progs);
        self.0
            .actions
            .iter()
            .filter_map(|action| {
                let Binding::Impulse(impulse) = action.binding else {
                    return None;
                };
                (!tested.tests(impulse)).then(|| Self::warning(action, impulse, path, manifest))
            })
            .collect()
    }

    /// The warning of `action`, whose `impulse` nothing tests.
    fn warning(action: &Action, impulse: Impulse, path: &Path, manifest: &[u8]) -> Reported {
        let mut start = 0_usize;
        for _ in 1..action.line {
            let Some(at) = manifest
                .get(start..)
                .and_then(|rest| rest.iter().position(|&b| b == b'\n'))
            else {
                break;
            };
            start = start.saturating_add(at).saturating_add(1);
        }
        let end = manifest
            .get(start..)
            .and_then(|rest| rest.iter().position(|&b| b == b'\n'))
            .map_or(manifest.len(), |at| start.saturating_add(at));
        Reported {
            form: PlaceForm::Gnu,
            place: Some(Place {
                path: path.to_path_buf(),
                start,
                end,
                location: Location::of(manifest, start),
            }),
            gravity: Gravity::Warning,
            code: UNTESTED_IMPULSE.to_owned(),
            message: format!(
                "action \"{}\" binds impulse {}, which no QuakeC of the project tests: a key \
                 bound to it does nothing",
                action.label,
                impulse.get()
            ),
        }
    }
}

/// One end of a range of impulses.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bound {
    /// The value itself is in the range.
    Inclusive(f32),
    /// The value itself is not.
    Exclusive(f32),
}

impl Bound {
    /// Whether `value` is above this lower end.
    fn below(self, value: f32) -> bool {
        match self {
            Self::Inclusive(end) => value >= end,
            Self::Exclusive(end) => value > end,
        }
    }

    /// Whether `value` is below this upper end.
    fn above(self, value: f32) -> bool {
        match self {
            Self::Inclusive(end) => value <= end,
            Self::Exclusive(end) => value < end,
        }
    }
}

/// Which operand of a comparison the impulse is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    /// The first: `impulse <op> value`.
    Left,
    /// The second: `value <op> impulse`.
    Right,
}

/// Which operand an opcode writes, read from its `pr_opcodes[]` name: a store its second, a
/// store through a pointer, a jump, a call, a return or a state change none the analysis
/// follows, and any other its third.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Writes {
    Second,
    Third,
    Nothing,
}

impl Writes {
    /// What `op` writes.
    fn of(op: Op) -> Self {
        let name = op.name();
        if name.contains("STOREP") {
            Self::Nothing
        } else if name.contains("STORE") {
            Self::Second
        } else if [
            "IF",
            "GOTO",
            "RETURN",
            "DONE",
            "CALL",
            "SWITCH",
            "CASE",
            "BOUNDCHECK",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
            || name.contains("STATE")
        {
            Self::Nothing
        } else {
            Self::Third
        }
    }

    /// The global `statement` writes, by this.
    const fn global(self, statement: &Statement) -> Option<i32> {
        match self {
            Self::Second => Some(statement.b),
            Self::Third => Some(statement.c),
            Self::Nothing => None,
        }
    }
}

/// What the analysis knows of one comparison's other operand.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Operand {
    /// A value no statement writes: an immediate or a named constant.
    Constant(f32),
    /// A value the program changes, which the analysis cannot read.
    Unknown,
}

/// A server program's functions and globals as the impulse analysis reads them (MODF-3.3).
struct Program {
    /// Each statement and its opcode, when the number is one.
    statements: Vec<(Option<Op>, Statement)>,
    /// Each global's value as the file holds it.
    values: Vec<Slot>,
    /// The globals some statement or call writes, which hold no constant.
    written: BTreeSet<i32>,
    /// The `impulse` field's offset.
    field: u32,
    /// Each function with a body: its first statement, the statement after its last, and the
    /// global each parameter arrives in.
    functions: Vec<(usize, usize, Vec<i32>)>,
}

/// The impulses a server program tests (MODF-3.3): each a value of the `impulse` field is
/// compared with, the ranges between a lower and an upper bound one function compares such a
/// value with, and the cases of a `switch` on one; or every impulse, when such a value is
/// compared with something the analysis cannot read.
#[derive(Debug, Default)]
struct TestedImpulses {
    exact: Vec<f32>,
    /// Each range, its ends inclusive or not.
    ranges: Vec<(Bound, Bound)>,
    /// Whether a value of the field is compared with one the analysis cannot read, so any
    /// impulse may be tested.
    unknown: bool,
}

impl Program {
    /// `progs` as the analysis reads it; none when it has no `impulse` field.
    fn of(progs: &Progs<'_>) -> Option<Self> {
        let field = progs.ed_find_field(IMPULSE_FIELD)?.ofs;
        let statements: Vec<(Option<Op>, Statement)> = progs
            .statements()
            .into_iter()
            .map(|statement| {
                let op = usize::try_from(statement.op)
                    .ok()
                    .and_then(|n| Op::ALL.get(n).copied())
                    .filter(|op| u32::try_from(op.number()).ok() == Some(statement.op));
                (op, statement)
            })
            .collect();
        let mut starts: Vec<(usize, Vec<i32>)> = Vec::new();
        for function in progs.functions() {
            let Some(first) = usize::try_from(function.first_statement)
                .ok()
                .filter(|&first| first > 0)
            else {
                continue;
            };
            let mut params = Vec::new();
            let mut at = function.parm_start;
            let count = usize::try_from(function.numparms).unwrap_or(0);
            for size in function.parm_size.iter().take(count) {
                params.push(at);
                at = at.saturating_add(i32::from(*size));
            }
            starts.push((first, params));
        }
        starts.sort_by_key(|(first, _)| *first);
        let mut functions = Vec::new();
        for (i, (first, params)) in starts.iter().enumerate() {
            let end = starts
                .get(i.saturating_add(1))
                .map_or(statements.len(), |(next, _)| *next);
            functions.push((*first, end, params.clone()));
        }
        let mut written: BTreeSet<i32> = statements
            .iter()
            .filter_map(|(op, statement)| op.and_then(|op| Writes::of(op).global(statement)))
            .collect();
        written.extend(
            functions
                .iter()
                .flat_map(|(_, _, params)| params.iter().copied()),
        );
        Some(Self {
            statements,
            values: progs.globals().into_iter().collect(),
            written,
            field,
            functions,
        })
    }

    /// What the global `operand` holds, as a comparison's other side.
    fn operand(&self, operand: i32) -> Operand {
        let reserved = i32::from(PROGS_RESERVED_OFS);
        let value = usize::try_from(operand)
            .ok()
            .and_then(|index| self.values.get(index));
        match value {
            Some(slot) if operand >= reserved && !self.written.contains(&operand) => {
                Operand::Constant(slot.as_f32())
            }
            _ => Operand::Unknown,
        }
    }

    /// Whether `global` holds the `impulse` field's offset, as `LOAD_F`'s second operand does.
    fn is_field(&self, global: i32) -> bool {
        usize::try_from(global)
            .ok()
            .and_then(|index| self.values.get(index))
            .is_some_and(|slot| u32::try_from(slot.as_i32()).ok() == Some(self.field))
    }

    /// The function whose body starts at the statement the global `operand` names, as a
    /// call's first operand does; its index among the functions.
    fn callee(&self, operand: i32, progs_functions: &[usize]) -> Option<usize> {
        let number = usize::try_from(operand)
            .ok()
            .and_then(|index| self.values.get(index))
            .and_then(|slot| usize::try_from(slot.as_i32()).ok())?;
        let first = progs_functions.get(number)?;
        self.functions
            .iter()
            .position(|(start, _, _)| start == first)
    }

    /// The globals each function's parameters arrive holding an impulse in, followed through
    /// every call until nothing changes; and what is tested.
    fn tested(&self, progs_functions: &[usize]) -> TestedImpulses {
        let mut entry: Vec<BTreeSet<i32>> = vec![BTreeSet::new(); self.functions.len()];
        // Each pass can only add a parameter, so the passes end.
        loop {
            let mut changed = false;
            for index in 0..self.functions.len() {
                let mut out = TestedImpulses::default();
                for (callee, param) in self.walk(index, &entry, &mut out, progs_functions) {
                    if let Some(set) = entry.get_mut(callee) {
                        changed |= set.insert(param);
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut out = TestedImpulses::default();
        for index in 0..self.functions.len() {
            self.walk(index, &entry, &mut out, progs_functions);
        }
        out
    }

    /// Walks the function at `index` with the globals of `entry` holding an impulse on entry,
    /// adding what it tests to `out`; each (callee, parameter global) a call passes an impulse
    /// to.
    fn walk(
        &self,
        index: usize,
        entry: &[BTreeSet<i32>],
        out: &mut TestedImpulses,
        progs_functions: &[usize],
    ) -> Vec<(usize, i32)> {
        let mut passed = Vec::new();
        let Some((first, end, _)) = self.functions.get(index) else {
            return passed;
        };
        let mut held: BTreeSet<i32> = entry.get(index).cloned().unwrap_or_default();
        let mut lower = Vec::new();
        let mut upper = Vec::new();
        for at in *first..*end {
            let Some(&(Some(op), statement)) = self.statements.get(at) else {
                continue;
            };
            if op == Op::LoadF && self.is_field(statement.b) {
                held.insert(statement.c);
                continue;
            }
            // A plain store copies its first operand into its second, as a float, or as a
            // vector whose first slot it is (an argument is passed with `STORE_V`).
            if op.name().starts_with("STORE_") {
                if held.contains(&statement.a) {
                    held.insert(statement.b);
                } else {
                    held.remove(&statement.b);
                }
                continue;
            }
            if let Some((count, passing)) = op.call() {
                for k in 0..count {
                    let slot = match (passing, k) {
                        (CallPassing::Operands, 0) => statement.b,
                        (CallPassing::Operands, 1) => statement.c,
                        _ => i32::from(PROGS_OFS_PARM0).saturating_add(
                            i32::from(PROGS_PARM_SLOTS)
                                .saturating_mul(i32::try_from(k).unwrap_or(i32::MAX)),
                        ),
                    };
                    let callee = self.callee(statement.a, progs_functions);
                    let param = callee.and_then(|callee| {
                        self.functions
                            .get(callee)
                            .and_then(|(_, _, params)| params.get(k).copied())
                            .map(|param| (callee, param))
                    });
                    if let (true, Some(found)) = (held.contains(&slot), param) {
                        passed.push(found);
                    }
                }
                held.remove(&i32::from(PROGS_OFS_RETURN));
                continue;
            }
            let side = if held.contains(&statement.a) {
                Some((self.operand(statement.b), Side::Left))
            } else if held.contains(&statement.b) {
                Some((self.operand(statement.a), Side::Right))
            } else {
                None
            };
            match (op, side) {
                (
                    Op::EqF | Op::NeF | Op::LeF | Op::GeF | Op::LtF | Op::GtF,
                    Some((Operand::Unknown, _)),
                ) => {
                    out.unknown = true;
                }
                (Op::EqF | Op::NeF, Some((Operand::Constant(v), _))) => out.exact.push(v),
                (Op::GeF, Some((Operand::Constant(v), Side::Left)))
                | (Op::LeF, Some((Operand::Constant(v), Side::Right))) => {
                    lower.push(Bound::Inclusive(v));
                }
                (Op::GtF, Some((Operand::Constant(v), Side::Left)))
                | (Op::LtF, Some((Operand::Constant(v), Side::Right))) => {
                    lower.push(Bound::Exclusive(v));
                }
                (Op::LeF, Some((Operand::Constant(v), Side::Left)))
                | (Op::GeF, Some((Operand::Constant(v), Side::Right))) => {
                    upper.push(Bound::Inclusive(v));
                }
                (Op::LtF, Some((Operand::Constant(v), Side::Left)))
                | (Op::GtF, Some((Operand::Constant(v), Side::Right))) => {
                    upper.push(Bound::Exclusive(v));
                }
                (Op::SwitchF, _) if held.contains(&statement.a) => {
                    self.read_cases(at, statement.b, out);
                }
                _ => {}
            }
            if let Some(global) = Writes::of(op).global(&statement) {
                held.remove(&global);
            }
        }
        for &low in &lower {
            for &high in &upper {
                out.ranges.push((low, high));
            }
        }
        passed
    }

    /// The cases of the `switch` at statement `at`, whose table is `jump` statements on: each
    /// `CASE` and `CASERANGE` from there to the first other statement.
    fn read_cases(&self, at: usize, jump: i32, out: &mut TestedImpulses) {
        let Some(table) = isize::try_from(jump)
            .ok()
            .and_then(|jump| at.checked_add_signed(jump))
        else {
            return;
        };
        for &(op, statement) in self.statements.iter().skip(table) {
            match op {
                Some(Op::Case) => match self.operand(statement.a) {
                    Operand::Constant(v) => out.exact.push(v),
                    Operand::Unknown => out.unknown = true,
                },
                Some(Op::Caserange) => match (self.operand(statement.a), self.operand(statement.b))
                {
                    (Operand::Constant(low), Operand::Constant(high)) => out
                        .ranges
                        .push((Bound::Inclusive(low), Bound::Inclusive(high))),
                    _ => out.unknown = true,
                },
                _ => break,
            }
        }
    }
}

impl TestedImpulses {
    /// What `progs` tests; nothing when it has no `impulse` field.
    fn of(progs: &Progs<'_>) -> Self {
        let Some(program) = Program::of(progs) else {
            return Self::default();
        };
        let firsts: Vec<usize> = progs
            .functions()
            .into_iter()
            .map(|function| usize::try_from(function.first_statement).unwrap_or(0))
            .collect();
        program.tested(&firsts)
    }

    /// Whether `impulse` is tested, or may be.
    fn tests(&self, impulse: Impulse) -> bool {
        let value = f32::from(impulse.get());
        self.unknown
            || self.exact.contains(&value)
            || self
                .ranges
                .iter()
                .any(|&(low, high)| low.below(value) && high.above(value))
    }
}

#[cfg(test)]
mod tests;
