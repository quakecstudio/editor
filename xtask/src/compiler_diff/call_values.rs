// SPDX-License-Identifier: GPL-3.0-or-later

//! The statements that copy a call's value (DIFF-14.15): one program with two calls in one
//! expression for each type a function returns, compiled by the pinned FTEQCC and by
//! `qc-codegen`, which must write the same opcodes that use the return global alike.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use qc_progs::{Progs, ReadOptions, Statement};

use super::{fteqcc_in, write};
use crate::oracles::Oracles;
use crate::oracles::codegen::{self, Profile};

/// The program, relative to the repository.
const PROGRAM: &str = "docs/spec/vectors/dialect-fteqcc-rerelease/call-values.qc";

/// The targets it is compiled for, the first the one it names: one with the 64-bit opcodes and
/// one without.
const TARGETS: [&str; 2] = ["fte_5768", "id"];

/// The words of the return global, `OFS_RETURN` and the two after it.
const RETURN_WORDS: std::ops::RangeInclusive<i32> = 1..=3;

/// What is compared of a statement: its opcode and, of each operand, the word of the return
/// global it names. The compilers lay out every other global differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Compared {
    op: u32,
    return_words: [Option<i32>; 3],
}

impl From<Statement> for Compared {
    fn from(statement: Statement) -> Self {
        Self {
            op: statement.op,
            return_words: [statement.a, statement.b, statement.c]
                .map(|operand| Some(operand).filter(|word| RETURN_WORDS.contains(word))),
        }
    }
}

/// Each function's statements, by its name.
type Functions = BTreeMap<String, Vec<Compared>>;

/// Compiles [`PROGRAM`] with both compilers for each of [`TARGETS`], under `work`, and compares
/// them; prints each function whose statements differ.
pub(super) fn check(root: &Path, oracles: &Oracles, work: &Path) -> Result<bool, String> {
    let source = fs::read_to_string(root.join(PROGRAM)).map_err(|e| format!("{PROGRAM}: {e}"))?;
    let [named, _] = TARGETS;
    let pragma = |target| format!("#pragma target {target}\n");
    if !source.contains(&pragma(named)) {
        return Err(format!("{PROGRAM} does not name the target {named}"));
    }
    let mut same = true;
    for target in TARGETS {
        let source = source.replace(&pragma(named), &pragma(target));
        same &= check_target(target, &source, oracles, &work.join(target))?;
    }
    Ok(same)
}

/// Compiles `source`, for `target`, with both compilers in `dir` and compares them.
fn check_target(target: &str, source: &str, oracles: &Oracles, dir: &Path) -> Result<bool, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    write(&dir.join("t.qc"), source.as_bytes())?;
    write(&dir.join("progs.src"), b"progs.dat\nt.qc\n")?;
    let theirs = dir.join("progs.dat");
    // A progs an earlier run left must not stand for a compile that failed.
    if theirs.exists() {
        fs::remove_file(&theirs).map_err(|e| format!("{}: {e}", theirs.display()))?;
    }
    let log = fteqcc_in(oracles, &oracles.fteqcc, dir)?;
    let theirs = fs::read(&theirs).map_err(|e| format!("{}: {e}\n{log}", theirs.display()))?;
    let compiled = codegen::compile_codebase(dir, Profile::Fteqcc { autoproto: false })?;
    let (theirs, ours) = (functions(&theirs)?, functions(&codegen::bytes(&compiled)?)?);
    let different = differing(&theirs, &ours);
    for name in &different {
        eprintln!(
            "FAIL  call-values for {target}: {name}: FTEQCC {:?}, ours {:?}",
            theirs.get(name),
            ours.get(name)
        );
    }
    eprintln!(
        "compiler-diff: call-values for {target}: {} functions, {} differ",
        theirs.len(),
        different.len()
    );
    Ok(different.is_empty())
}

/// The statements of each function of `progs` that has any, each up to the next function's.
fn functions(progs: &[u8]) -> Result<Functions, String> {
    let progs = Progs::read_with(progs, ReadOptions::UNCHECKED)
        .map_err(|e| format!("the progs does not load: {e:?}"))?;
    let bytes = |offset| progs.string(offset).unwrap_or_default();
    let file = progs.to_file();
    let starts: BTreeMap<usize, String> = (file.functions.iter())
        .filter_map(|function| {
            let start = usize::try_from(function.first_statement).ok()?;
            let name = String::from_utf8_lossy(bytes(function.s_name)).into_owned();
            (start > 0).then_some((start, name))
        })
        .collect();
    let ends = (starts.keys().copied().skip(1)).chain([file.statements.len()]);
    Ok((starts.iter().zip(ends))
        .map(|((&start, name), end)| {
            let body = file.statements.get(start..end).unwrap_or_default();
            (
                name.clone(),
                body.iter().copied().map(Compared::from).collect(),
            )
        })
        .collect())
}

/// The functions the two programs do not both have with the same statements.
fn differing(theirs: &Functions, ours: &Functions) -> Vec<String> {
    let mut names: Vec<&String> = theirs.keys().chain(ours.keys()).collect();
    names.sort_unstable();
    names.dedup();
    (names.into_iter())
        .filter(|&name| theirs.get(name) != ours.get(name))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compared(op: u32, a: i32) -> Compared {
        Statement { op, a, b: 40, c: 0 }.into()
    }

    // spec DIFF-14.15: two statements are the same when their opcodes are and they name the same
    // words of the return global, wherever their other operands are
    #[test]
    fn statements_are_compared_by_their_use_of_the_return_global() {
        let functions = |statement| Functions::from([("f".to_owned(), vec![statement])]);
        let theirs = functions(compared(31, 1));
        assert!(differing(&theirs, &functions(compared(31, 1))).is_empty());
        for other in [compared(32, 1), compared(31, 2), compared(31, 4)] {
            assert_eq!(differing(&theirs, &functions(other)), ["f"]);
        }
        assert_eq!(compared(31, 4), compared(31, 50));
        assert_eq!(differing(&theirs, &Functions::new()), ["f"]);
        assert_eq!(differing(&Functions::new(), &theirs), ["f"]);
    }
}
