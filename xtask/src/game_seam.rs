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
/// The fixture's workspace: one crate, qc-progs.
const FIXTURE_LAYERS: &str = "[crates]\nqc-progs = \"L0\"\n";
const FIXTURE_MANIFEST: &str = "[package]\nname = \"qc-progs\"\n";
/// The fixture's branches, at the top of its `lib.rs`: a comparison, and a `match` whose last
/// arm takes any game by a binding. The game types follow, from the script's own list.
const FIXTURE_BRANCHES: &str = "pub fn hexen2(game: Game) -> bool {\n    game == Game::Hexen2\n}\n\n\
    pub fn class(game: Game) -> u8 {\n    match game {\n        Game::Hexen2 => 1,\n        \
    other => 0,\n    }\n}\n";
/// What the check must print for the fixture's two branches.
const FIXTURE_FINDINGS: [&str; 2] = [
    "crates/qc-progs/src/lib.rs:2 compare Game",
    "crates/qc-progs/src/lib.rs:6 match Game with a `_` arm",
];
/// `Game`'s variants, the ones the fixture's branches name; another type has one stub variant.
const GAME_ENUM: &str = "pub enum Game {\n    Quake,\n    QuakeWorld,\n    Hexen2,\n}\n";

/// The fixture's `lib.rs`: its branches, then every qc-progs game type the script lists.
fn fixture_lib(root: &Path) -> Result<String, String> {
    let script = fs::read_to_string(root.join(SCRIPT)).map_err(|e| format!("{SCRIPT}: {e}"))?;
    let mut lib = FIXTURE_BRANCHES.to_owned();
    for name in script
        .split("(\"qc-progs\", \"")
        .skip(1)
        .filter_map(|rest| rest.split_once("\")").map(|(name, _)| name))
    {
        lib.push('\n');
        if name == "Game" {
            lib.push_str(GAME_ENUM);
        } else {
            lib.push_str("pub enum ");
            lib.push_str(name);
            lib.push_str(" {\n    Stub,\n}\n");
        }
    }
    Ok(lib)
}

/// Records whether the check refuses the fixture, then each branch it finds in `root`.
pub(crate) fn check(root: &Path, report: &mut Report) -> Result<(), String> {
    let fixture = root.join(FIXTURE);
    if fixture.exists() {
        fs::remove_dir_all(&fixture).map_err(|e| format!("{FIXTURE}: {e}"))?;
    }
    let lib = fixture_lib(root)?;
    let files = [
        ("layers.toml", FIXTURE_LAYERS),
        ("crates/qc-progs/Cargo.toml", FIXTURE_MANIFEST),
        ("crates/qc-progs/src/lib.rs", lib.as_str()),
    ];
    for (path, text) in files {
        let file = fixture.join(path);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let (refused, found) = run(root, &fixture)?;
    report.record(
        refused
            && FIXTURE_FINDINGS
                .iter()
                .all(|want| found.iter().any(|line| line == want)),
        format!("{SCRIPT} --check refuses a comparison and a catch-all arm over Game"),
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
