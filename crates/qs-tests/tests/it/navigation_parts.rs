// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of `qs-nav` are in an order, and each uses only those before it
//! (`docs/design/navigation.md`).

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::path::{Path, PathBuf};

/// The parts, the lowest first.
const PARTS: [&str; 6] = [
    "areas",
    "moving",
    "reachability",
    "motion",
    "route",
    "explore",
];
/// How the crate's code names one of its parts.
const FROM_CRATE: &str = "crate::";

/// The number of the part that `name` is.
fn part(name: &str) -> Option<usize> {
    PARTS.iter().position(|&part| part == name)
}

/// The parts that `source` names and that come after the part `own`, each with its line.
fn higher_parts(own: usize, source: &str) -> Vec<(usize, &str)> {
    let mut higher = Vec::new();
    for (line, text) in (1..).zip(source.lines()) {
        for rest in text.split(FROM_CRATE).skip(1) {
            let mut words = rest.split(|c: char| !(c.is_alphanumeric() || c == '_'));
            let name = words.next().unwrap_or_default();
            if part(name).is_some_and(|used| used > own) {
                higher.push((line, name));
            }
        }
    }
    higher
}

/// The Rust files in `dir` and the directories in it.
fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(sources(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_part_uses_only_those_before_it() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../qs-nav/src");
    let mut files = 0;
    for path in sources(&src) {
        let inside = path.strip_prefix(&src).unwrap();
        let name = inside.iter().next().unwrap().to_str().unwrap();
        let name = name.trim_end_matches(".rs");
        // The tests of a part may look at it through a higher one.
        if name == "lib" || path.ends_with("tests.rs") {
            continue;
        }
        let own = part(name);
        assert!(own.is_some(), "{} is in no part", inside.display());
        let source = std::fs::read_to_string(&path).unwrap();
        let higher = higher_parts(own.unwrap(), &source);
        assert!(higher.is_empty(), "{}: {higher:?}", inside.display());
        files += 1;
    }
    assert!(files > PARTS.len(), "only {files} files were read");
}

#[test]
fn a_higher_part_is_found_wherever_it_is_named() {
    let moves = part("reachability").unwrap();
    let source = "use crate::areas::PlaceId;\nuse crate::route::planner::Planner;\n\
                  let me = crate::motion::player::Player::of(crate::reachability::X);";
    assert_eq!(higher_parts(moves, source), [(2, "route"), (3, "motion")]);
}
