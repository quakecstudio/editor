// SPDX-License-Identifier: GPL-3.0-or-later

//! The game-branch rule of `cargo xtask conventions` (ADR-0033, `docs/conventions.md`): every
//! branch on a game type outside that type's own `impl` is a `match` naming every variant, so a
//! new game or engine is a list of compile errors. `scripts/game-seam.py --check` finds the
//! others. It is run first on a fixture that holds each kind of silent branch over a game, an
//! engine and a profile, each of which it must refuse. So a check that finds nothing has been
//! seen to find something.

use std::collections::BTreeSet;
use std::fmt::Write as _;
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
/// The types whose silent branches the fixture holds: each type's name, what a branch compares
/// with, the pattern it matches, and the types the check then names.
const FIXTURE_TYPES: [(&str, &str, &str, &str); 3] = [
    ("Game", "Game::Hexen2", "Game::Hexen2", "Game"),
    ("Engine", "Engine::Fteqw", "Engine::Fteqw", "Engine"),
    (
        "GameProfile",
        "GameProfile::default()",
        "GameProfile { .. }",
        "GameProfile",
    ),
];
/// The types the fixture's branches name, as qc-progs declares them; another type has one stub
/// variant.
const DECLARED: [(&str, &str); 3] = [
    (
        "Game",
        "pub enum Game {\n    Quake,\n    QuakeWorld,\n    Hexen2,\n}\n",
    ),
    ("Engine", "pub enum Engine {\n    Vanilla,\n    Fteqw,\n}\n"),
    (
        "GameProfile",
        "pub struct GameProfile {\n    game: Game,\n    engine: Engine,\n}\n\n\
         impl Default for GameProfile {\n    fn default() -> Self {\n        todo!()\n    }\n}\n",
    ),
];

/// A crate the check must refuse, and what it must print for it.
struct Fixture {
    lib: String,
    findings: Vec<String>,
}

impl Fixture {
    /// One function for each kind of silent branch over each of [`FIXTURE_TYPES`], then every
    /// qc-progs game type the script lists.
    fn new(root: &Path) -> Result<Self, String> {
        let script = fs::read_to_string(root.join(SCRIPT)).map_err(|e| format!("{SCRIPT}: {e}"))?;
        let mut fixture = Self {
            lib: String::new(),
            findings: Vec::new(),
        };
        for (name, value, pattern, read) in FIXTURE_TYPES {
            fixture.branch(name, &format!("a == {value}"), &format!("compare {read}"));
            fixture.branch(
                name,
                &format!("matches!(a, {pattern})"),
                &format!("matches! {read}"),
            );
            fixture.branch(
                name,
                &format!("if let {pattern} = a {{ true }} else {{ false }}"),
                &format!("let {read}"),
            );
            for rest in ["_", "other"] {
                fixture.branch(
                    name,
                    &format!("match a {{ {pattern} => true, {rest} => false }}"),
                    &format!("match {read} with a `_` arm"),
                );
            }
        }
        let listed: BTreeSet<&str> = script
            .split("(\"qc-progs\", \"")
            .skip(1)
            .filter_map(|rest| rest.split_once("\")").map(|(name, _)| name))
            .collect();
        for name in listed {
            let declared = DECLARED.iter().find(|(declared, _)| *declared == name);
            match declared {
                Some((_, text)) => fixture.lib.push_str(text),
                None => {
                    _ = writeln!(fixture.lib, "pub enum {name} {{\n    Stub,\n}}");
                }
            }
        }
        Ok(fixture)
    }

    /// Adds a function over an `a` of type `name` whose body is `body`, which the check must
    /// report as `finding`.
    fn branch(&mut self, name: &str, body: &str, finding: &str) {
        let above = self.lib.lines().count();
        _ = writeln!(
            self.lib,
            "pub fn f{above}(a: {name}) -> bool {{\n    {body}\n}}"
        );
        let line = above.saturating_add(2);
        self.findings
            .push(format!("crates/qc-progs/src/lib.rs:{line} {finding}"));
    }
}

/// Records whether the check refuses the fixture, then each branch it finds in `root`.
pub(crate) fn check(root: &Path, report: &mut Report) -> Result<(), String> {
    let fixture = root.join(FIXTURE);
    if fixture.exists() {
        fs::remove_dir_all(&fixture).map_err(|e| format!("{FIXTURE}: {e}"))?;
    }
    let Fixture { lib, findings } = Fixture::new(root)?;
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
        refused && found == findings,
        format!(
            "{SCRIPT} --check refuses a comparison, a matches!, an if let and a catch-all arm over \
             Game, Engine and GameProfile"
        ),
    );
    let (refused, found) = run(root, root)?;
    if !refused {
        report.record(
            true,
            "every branch on a game or an engine is a match naming every variant (ADR-0033)"
                .to_owned(),
        );
    }
    for line in found {
        report.record(
            false,
            format!("{line}: a new game or engine would pass it silently"),
        );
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
