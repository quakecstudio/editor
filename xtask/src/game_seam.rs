// SPDX-License-Identifier: GPL-3.0-or-later

//! The game-branch rule of `cargo xtask conventions` (ADR-0033, `docs/conventions.md`): every
//! branch on a game type outside that type's own `impl` is a `match` naming every variant, so a
//! new game is a list of compile errors. `scripts/game-seam.py --check` finds the others; it is
//! run first on a fixture holding `game == Game::Hexen2`, which it must refuse, so a check that
//! finds nothing has been seen to find something.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::Report;

const SCRIPT: &str = "scripts/game-seam.py";
/// Where the fixture is written, under the build directory.
const FIXTURE: &str = "target/game-seam-fixture";
/// The fixture: a workspace of one crate, qc-progs, declaring its game types and comparing a
/// `Game` outside its `impl`.
const FIXTURE_FILES: [(&str, &str); 3] = [
    ("layers.toml", "[crates]\nqc-progs = \"L0\"\n"),
    (
        "crates/qc-progs/Cargo.toml",
        "[package]\nname = \"qc-progs\"\n",
    ),
    (
        "crates/qc-progs/src/lib.rs",
        "pub enum Game {\n    Quake,\n    QuakeWorld,\n    Hexen2,\n}\n\n\
         pub enum Definitions {\n    Id,\n}\n\n\
         pub enum TargetFormat {\n    Standard,\n}\n\n\
         pub enum Format {\n    V6,\n}\n\n\
         pub fn hexen2(game: Game) -> bool {\n    game == Game::Hexen2\n}\n",
    ),
];
/// The line the fixture's comparison is reported on.
const FIXTURE_FINDING: &str = "crates/qc-progs/src/lib.rs:20 compare Game";

/// Records whether the check refuses the fixture, then each branch it finds in `root`.
pub(crate) fn check(root: &Path, report: &mut Report) -> Result<(), String> {
    let fixture = root.join(FIXTURE);
    if fixture.exists() {
        fs::remove_dir_all(&fixture).map_err(|e| format!("{FIXTURE}: {e}"))?;
    }
    for (path, text) in FIXTURE_FILES {
        let file = fixture.join(path);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let (refused, found) = run(root, &fixture)?;
    report.record(
        refused && found.iter().any(|line| line == FIXTURE_FINDING),
        format!("{SCRIPT} --check refuses `game == Game::Hexen2` outside Game's impl"),
    );
    let (refused, found) = run(root, root)?;
    if !refused {
        report.record(
            true,
            "every branch on a game is a match naming every variant (ADR-0033)".to_owned(),
        );
    }
    for line in found {
        report.record(false, format!("{line}: a new game would pass it silently"));
    }
    Ok(())
}

/// Runs the check on `tree`: whether it failed, and each branch it printed.
fn run(root: &Path, tree: &Path) -> Result<(bool, Vec<String>), String> {
    let output = Command::new("python3")
        .arg(SCRIPT)
        .arg("--check")
        .arg(tree)
        .current_dir(root)
        .output()
        .map_err(|e| format!("python3 {SCRIPT}: {e}"))?;
    let found: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    if !output.status.success() && found.is_empty() {
        return Err(format!(
            "python3 {SCRIPT} --check {}: {}",
            tree.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok((!output.status.success(), found))
}
