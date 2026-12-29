// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_FindBestInclude, QCC_JoinPaths, QCC_PR_AddIncludePath

//! The names an `#include` tries, and the names of include directories.

/// `QCC_JoinPaths(fullname, size, name, base)`: `name` after the last `/` or `\` of `base`, or
/// `name` itself when it starts with one (FTEF-14.40, PRJ-6.7).
#[must_use]
pub fn join_paths(name: &[u8], base: &[u8]) -> Vec<u8> {
    if name.first().is_some_and(|&b| b == b'/' || b == b'\\') {
        return name.to_vec();
    }
    let dir = base
        .iter()
        .rposition(|&b| b == b'/' || b == b'\\')
        .map_or(0, |last| last.saturating_add(1));
    let mut joined = base.get(..dir).unwrap_or_default().to_vec();
    joined.extend_from_slice(name);
    joined
}

/// `name` with each `.`, each empty part after the first and each `..` after a directory taken
/// out, as the file it reaches is named (PRJ-5.17): `a/b/../c.qh` and `a//b/../c.qh` are
/// `a/c.qh`, `/../c.qh` is `/c.qh`. A `..` with no directory before it is kept.
pub(super) fn lexical_name(name: &[u8]) -> Vec<u8> {
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in name.split(|&b| b == b'/' || b == b'\\') {
        match (part, parts.last()) {
            (b".", _) => {}
            // The root, the empty part before a leading `/`, is kept; any later is no part.
            (b"", Some(_)) => {}
            (b"..", Some(&b"")) => {}
            (b"..", Some(last)) if *last != b"..".as_slice() => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join(b"/".as_slice())
}

/// `QCC_FindBestInclude`'s names for `name`, in the order it tries them: joined to `compiling`,
/// the name of the file being compiled, and then to each include directory (FTEF-14.40).
pub(crate) fn include_candidates(name: &[u8], compiling: &[u8], dirs: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut names = vec![join_paths(name, compiling)];
    names.extend(dirs.iter().map(|dir| join_paths(name, dir)));
    names
}

/// The name `QCC_PR_AddIncludePath(new)` keeps for the include directory `new`: `.` for an empty
/// one, and a `/` after it unless it ends in `/` or `\` (FTEF-14.70, PRJ-6.7).
#[must_use]
pub fn include_dir_name(new: &[u8]) -> Vec<u8> {
    let mut dir = if new.is_empty() {
        b".".to_vec()
    } else {
        new.to_vec()
    };
    if dir.last().is_some_and(|&b| b != b'/' && b != b'\\') {
        dir.push(b'/');
    }
    dir
}

/// The directory `#pragma includedir TOKEN` names in a file being compiled as `compiling`
/// (FTEF-14.70, PRJ-6.7): `TOKEN` with a `/` after it unless it is empty or ends in `/` or `\`
/// (`if (*qcc_token)`), joined to `compiling` (`QCC_JoinPaths(newinc, sizeof(newinc),
/// qcc_token, compilingfile);`).
#[must_use]
pub fn pragma_include_dir(token: &[u8], compiling: &[u8]) -> Vec<u8> {
    let mut dir = token.to_vec();
    if dir.last().is_some_and(|&b| b != b'/' && b != b'\\') {
        dir.push(b'/');
    }
    join_paths(&dir, compiling)
}
