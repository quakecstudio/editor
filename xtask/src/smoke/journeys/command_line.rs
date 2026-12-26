// SPDX-License-Identifier: GPL-3.0-or-later

//! The command-line journey: a modder who never opens the app. In order, each a `quakec-ide`
//! process of its own:
//!
//! 1. `new id1 --from <id 1.01>` makes a project from id's QuakeC.
//! 2. `build` compiles it.
//! 3. `check` lists no error.
//! 4. `test` runs the project's tests, which pass.
//! 5. `doctor --require-game` finds the game and starts the preview host on it.
//! 6. `run map.generate` writes a level into the project.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::smoke::cli::Cli;
use crate::smoke::report::{Row, Verdict};
use crate::smoke::surface::Surface;
use crate::smoke::{Game, Journey, Project, Run, Via};

/// How long one program may take.
const WAIT: Duration = Duration::from_secs(600);
/// The project's folder, under the journey's own.
const PROJECT: &str = "fromcli";

/// Runs the journey over the Quake install and adds its row.
pub(crate) fn run(run: &mut Run, assets: &Path) {
    let started = Instant::now();
    let Some((install, _)) = run.install(Game::Quake) else {
        return run.not_run(
            Journey::Cli,
            "new, build, check, test, doctor, run",
            "no quake install: give --game quake=<dir>".to_owned(),
        );
    };
    let install = install.to_path_buf();
    let work = run.dir.join(Journey::Cli.name());
    let project = work.join(PROJECT);
    let mut cli = Cli::new(&run.exe, &project, &install, &work.join("home"));
    let source = assets.join("codebase").join(Project::Id1.codebase());
    let (verdict, detail) = match journey(&mut cli, &project, &source, &install) {
        Ok(detail) => (Verdict::Pass, detail),
        Err(why) => (Verdict::Fail, why),
    };
    run.add(Row {
        journey: Journey::Cli.name().to_owned(),
        case: "new, build, check, test, doctor, run".to_owned(),
        surface: Via::Cli.name().to_owned(),
        verdict,
        detail,
        secs: started.elapsed().as_secs_f64(),
        finished: None,
    });
}

fn journey(cli: &mut Cli, project: &Path, source: &Path, install: &Path) -> Result<String, String> {
    let (project_arg, source_arg, install_arg) = (
        project.display().to_string(),
        source.display().to_string(),
        install.display().to_string(),
    );
    let step = |cli: &Cli, args: &[&str]| -> Result<String, String> {
        let ran = cli
            .exec(args, WAIT)
            .map_err(|e| format!("quakec-ide {}: {e}", args.join(" ")))?;
        if ran.status.success() {
            Ok(ran.stdout)
        } else {
            Err(format!(
                "quakec-ide {}: {}: {}{}",
                args.join(" "),
                ran.status,
                ran.stdout.trim(),
                ran.stderr.trim()
            ))
        }
    };
    step(cli, &["new", "id1", &project_arg, "--from", &source_arg])?;
    step(cli, &["build", &project_arg])?;
    let checked = step(cli, &["check", &project_arg])?;
    let tally = checked.lines().last().unwrap_or_default();
    if !tally.starts_with("0 errors") {
        return Err(format!("quakec-ide check: {tally}"));
    }
    let tested = step(cli, &["test", &project_arg, "--game", &install_arg])?;
    step(
        cli,
        &[
            "doctor",
            "--check",
            "games",
            "--check",
            "host",
            "--game",
            &install_arg,
            "--require-game",
        ],
    )?;
    let made = cli
        .call("map.generate", json!({ "size": "small", "seed": 1 }), WAIT)
        .map_err(|e| format!("quakec-ide run map.generate: {e}"))?;
    let map = made
        .get("path")
        .and_then(Value::as_str)
        .ok_or("quakec-ide run map.generate: no path in its answer")?;
    if !Path::new(map).is_file() {
        return Err(format!(
            "quakec-ide run map.generate: {map} was not written"
        ));
    }
    Ok(format!(
        "made, built, checked, tested ({}) and a level generated",
        tested.lines().last().unwrap_or_default().trim()
    ))
}
