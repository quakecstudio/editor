// SPDX-License-Identifier: GPL-3.0-or-later

//! A mod's `descript.ion` and `bindlist.lst` (L-98, MODF): the mod's name in the engines'
//! Mods menu and its actions in their key setup menu, written from the project file's `title`
//! and `[[action]]` tables (PRJ-2.15, PRJ-2.16) into the build output, where `project.export`
//! finds them; and the warning of an action whose impulse the server program never tests.

use std::fmt::Write as _;
use std::path::Path;

use qc_ide::ModFiles;
use qc_progs::{Op, Progs, ReadOptions};
use qc_project::{Action, Binding, Impulse};
use qc_types::Slot;

use crate::build::{Gravity, Reported};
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
        let options = ReadOptions {
            check_header_crc: false,
        };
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

/// The impulses a server program tests (MODF-3.3): each it compares a value of the `impulse`
/// field with, and the ranges between a lower and an upper bound one function compares such a
/// value with, or a `switch` on one cases.
#[derive(Debug, Default)]
struct TestedImpulses {
    exact: Vec<f32>,
    /// Each range, its ends inclusive or not.
    ranges: Vec<(Bound, Bound)>,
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

impl TestedImpulses {
    /// What `progs` tests; nothing when it has no `impulse` field.
    fn of(progs: &Progs<'_>) -> Self {
        let mut out = Self::default();
        let Some(field) = progs.ed_find_field(IMPULSE_FIELD) else {
            return out;
        };
        let globals = progs.globals();
        let value = |operand: i32| {
            usize::try_from(operand)
                .ok()
                .and_then(|index| globals.get(index))
                .map(Slot::as_f32)
        };
        let field_global = |operand: i32| {
            usize::try_from(operand)
                .ok()
                .and_then(|index| globals.get(index))
                .is_some_and(|slot| u32::try_from(slot.as_i32()).ok() == Some(field.ofs))
        };
        let statements: Vec<_> = progs.statements().into_iter().collect();
        let mut starts: Vec<usize> = progs
            .functions()
            .into_iter()
            .filter_map(|function| usize::try_from(function.first_statement).ok())
            .filter(|&first| first > 0)
            .collect();
        starts.sort_unstable();
        starts.dedup();
        for (i, &first) in starts.iter().enumerate() {
            let last = starts
                .get(i.saturating_add(1))
                .copied()
                .unwrap_or(statements.len());
            let body = statements.get(first..last).unwrap_or_default();
            out.read_function(body, &value, &field_global);
        }
        out
    }

    /// What one function's `body` tests, a global's value given by `value`, and whether it
    /// holds the `impulse` field's offset by `field_global`.
    fn read_function(
        &mut self,
        body: &[qc_progs::Statement],
        value: &dyn Fn(i32) -> Option<f32>,
        field_global: &dyn Fn(i32) -> bool,
    ) {
        let op = |number: u32| {
            usize::try_from(number)
                .ok()
                .and_then(|n| Op::ALL.get(n).copied())
                .filter(|op| u32::try_from(op.number()).ok() == Some(number))
        };
        let mut read: Vec<i32> = Vec::new();
        let mut lower = Vec::new();
        let mut upper = Vec::new();
        let mut switched = false;
        for statement in body {
            let Some(op) = op(statement.op) else {
                continue;
            };
            if op == Op::LoadF && field_global(statement.b) {
                read.push(statement.c);
                continue;
            }
            let is_read = |operand: i32| read.contains(&operand);
            // The other operand's value, when the comparison is of a read impulse; which side the
            // read is on.
            let compared = if is_read(statement.a) {
                value(statement.b).map(|v| (v, Side::Left))
            } else if is_read(statement.b) {
                value(statement.a).map(|v| (v, Side::Right))
            } else {
                None
            };
            match (op, compared) {
                (Op::EqF, Some((v, _))) => self.exact.push(v),
                (Op::GeF, Some((v, Side::Left))) | (Op::LeF, Some((v, Side::Right))) => {
                    lower.push(Bound::Inclusive(v));
                }
                (Op::GtF, Some((v, Side::Left))) | (Op::LtF, Some((v, Side::Right))) => {
                    lower.push(Bound::Exclusive(v));
                }
                (Op::LeF, Some((v, Side::Left))) | (Op::GeF, Some((v, Side::Right))) => {
                    upper.push(Bound::Inclusive(v));
                }
                (Op::LtF, Some((v, Side::Left))) | (Op::GtF, Some((v, Side::Right))) => {
                    upper.push(Bound::Exclusive(v));
                }
                (Op::SwitchF, _) if is_read(statement.a) => switched = true,
                (Op::Case, _) if switched => self.exact.extend(value(statement.a)),
                (Op::Caserange, _) if switched => {
                    if let (Some(low), Some(high)) = (value(statement.a), value(statement.b)) {
                        self.ranges
                            .push((Bound::Inclusive(low), Bound::Inclusive(high)));
                    }
                }
                _ => {}
            }
        }
        for &low in &lower {
            for &high in &upper {
                self.ranges.push((low, high));
            }
        }
    }

    /// Whether `impulse` is tested.
    fn tests(&self, impulse: Impulse) -> bool {
        let value = f32::from(impulse.get());
        self.exact.contains(&value)
            || self
                .ranges
                .iter()
                .any(|&(low, high)| low.below(value) && high.above(value))
    }
}

/// Which operand of a comparison the read impulse is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    /// The first: `impulse <op> value`.
    Left,
    /// The second: `value <op> impulse`.
    Right,
}

#[cfg(test)]
mod tests;
