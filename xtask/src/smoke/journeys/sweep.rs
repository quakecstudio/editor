// SPDX-License-Identifier: GPL-3.0-or-later

//! The sweep: every command of the registry called once on MCP and once on the command line,
//! with the least parameters its schema takes, after the journeys. So a command no journey uses is still touched, and a new
//! command is swept with no table to keep.
//!
//! The server opens the id 1.01 project, made a git repository of its own, with a generated
//! level open and the game running and paused. Each command then runs in the state the ones
//! before it left. A call passes when the command answers or refuses: a precondition not met
//! or a parameter it cannot use is a refusal. A call fails when the server stops, breaks the
//! protocol or gives no answer in time; the server is started again for the commands after it.
//!
//! With `--on-screen` the sweep runs in the desktop app too, over its socket, which serves the
//! app window's own commands besides.
//!
//! On the command line each command runs in a process of its own over the project, so nothing
//! carries between calls. A call fails there when the process panics or is killed, or runs past
//! its time.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::super::cli::Cli;
use super::super::mcp::Mcp;
use super::super::report::{Row, Verdict};
use super::super::socket::Socket;
use super::super::surface::{CallError, Surface};
use super::super::{Journey, Project, Run, Setup, Via, fail_start};
use crate::commands;

/// How long one command may take: the ones that build a project or compile a level take the
/// longest.
const WAIT: Duration = Duration::from_secs(120);
/// How long the setup's commands may take.
const SETUP_WAIT: Duration = Duration::from_secs(900);
/// Commands that reach outside the machine, never called: one asks the release feed over the
/// network, the others open a web page in the user's browser.
const OUTSIDE: [&str; 3] = [
    "help.check_for_updates",
    "help.report_issue",
    "help.user_guide",
];
/// Commands that stop what the others need, called last, in this order.
const LAST: [&str; 1] = ["preview.stop"];
/// The seed of the level the sweep opens.
const SEED: u64 = 1;

/// Sweeps every command over the id 1.01 project, on MCP and then on the command line, and adds
/// a row for each call.
pub(crate) fn run(run: &mut Run, assets: &Path) -> Result<(), String> {
    let commands = registered()?;
    let Some(setup) = Setup::new(run, Journey::Sweep, Project::Id1, assets) else {
        return Ok(());
    };
    if let Err(why) = git_init(&setup.project) {
        fail_start(run, &setup.label, why);
        return Ok(());
    }
    let fixtures = Fixtures::of(&setup.project);
    on_mcp(run, &setup, &commands, &fixtures);
    on_cli(run, &setup, &commands, &fixtures);
    Ok(())
}

/// The sweep on MCP, in the state `open` readies; the commands only it touched are reported.
fn on_mcp(run: &mut Run, setup: &Setup, commands: &[(String, Value)], fixtures: &Fixtures) {
    let mut server = match open(run, setup) {
        Ok(server) => server,
        Err(why) => return fail_start(run, &setup.label, why),
    };
    let offered = match server.tools() {
        Ok(tools) => tools,
        Err(why) => return fail_start(run, &setup.label, format!("tools/list: {why}")),
    };
    let swept = sweep(
        run,
        Via::Mcp.name(),
        commands,
        &offered,
        fixtures,
        &mut server,
        &mut |run| open(run, setup),
    );
    run.report.swept_only = offered.difference(&run.used).cloned().collect();
    match swept {
        Ok(()) => setup.stop(run, server),
        Err(why) => fail_start(run, &setup.label, why),
    }
}

/// The sweep on the command line, each command in a process of its own over the project.
fn on_cli(run: &mut Run, setup: &Setup, commands: &[(String, Value)], fixtures: &Fixtures) {
    let mut cli = Cli::new(&run.exe, &setup.project, &setup.install, setup.home());
    let offered = match cli.commands(WAIT) {
        Ok(offered) => offered,
        Err(why) => {
            return fail_start(run, &setup.label, format!("quakec-ide commands: {why}"));
        }
    };
    let home = setup.home().to_path_buf();
    let (exe, project, install) = (
        run.exe.clone(),
        setup.project.clone(),
        setup.install.clone(),
    );
    if let Err(why) = sweep(
        run,
        Via::Cli.name(),
        commands,
        &offered,
        fixtures,
        &mut cli,
        &mut |_| Ok(Cli::new(&exe, &project, &install, &home)),
    ) {
        fail_start(run, &setup.label, why);
    }
}

/// Calls each of `commands` that `offered` lists on `surface`, adding a row for each. After a
/// call that broke the surface, `restart` makes a new one for the calls after it.
fn sweep<S: Surface>(
    run: &mut Run,
    name: &str,
    commands: &[(String, Value)],
    offered: &BTreeSet<String>,
    fixtures: &Fixtures,
    surface: &mut S,
    restart: &mut dyn FnMut(&Run) -> Result<S, String>,
) -> Result<(), String> {
    for (id, schema) in commands {
        let started = Instant::now();
        let mut state = Usable::Yes;
        let (verdict, detail) = if OUTSIDE.contains(&id.as_str()) {
            (Verdict::NotRun, "reaches outside the machine".to_owned())
        } else if !offered.contains(id) {
            (Verdict::NotRun, format!("{name} does not offer it"))
        } else {
            let params = fixtures.params(id, schema);
            match surface.call(id, params.clone(), WAIT) {
                Ok(_) => (Verdict::Pass, "answered".to_owned()),
                Err(CallError::Refused(why)) => (Verdict::Pass, format!("refused: {}", line(&why))),
                Err(broken) => {
                    state = Usable::No;
                    (Verdict::Fail, format!("{broken}, with {params}"))
                }
            }
        };
        run.add(Row {
            journey: Journey::Sweep.name().to_owned(),
            case: id.clone(),
            surface: name.to_owned(),
            verdict,
            detail,
            secs: started.elapsed().as_secs_f64(),
            finished: None,
        });
        // After its row, so a surface that does not start again hides no failure.
        if state == Usable::No {
            surface.stop();
            *surface = restart(run)?;
        }
    }
    Ok(())
}

/// Whether the surface can take the calls after this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Usable {
    Yes,
    /// The call broke it, or left its session in part of a change.
    No,
}

/// The commands in id order, the ones of `LAST` moved to the end.
fn order(mut commands: Vec<(String, Value)>) -> Vec<(String, Value)> {
    commands.sort_by_key(|(id, _)| {
        (
            LAST.iter()
                .position(|last| last == id)
                .map_or(0, |at| at.saturating_add(1)),
            id.clone(),
        )
    });
    commands
}

/// The first line of a refusal, for the report.
fn line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

/// Starts the server and readies the state the sweep runs in.
fn open(run: &Run, setup: &Setup) -> Result<Mcp, String> {
    let mut server = setup.start(run).map_err(|e| e.to_string())?;
    ready(&mut server, &setup.project)?;
    Ok(server)
}

/// A map file `project` has none of yet: the state is readied again after a call that broke the
/// surface, and `map.generate` refuses a file that is there.
fn free_map(project: &Path) -> String {
    (1_u32..)
        .map(|n| format!("maps/sweep_{n}.map"))
        .find(|map| !project.join(map).exists())
        .unwrap_or_default()
}

/// Readies the state the sweep runs in: a generated level open and compiled, and the game
/// running on it, paused.
fn ready(surface: &mut dyn Surface, project: &Path) -> Result<(), String> {
    let made = surface
        .call(
            "map.generate",
            json!({ "size": "small", "seed": SEED, "path": free_map(project) }),
            SETUP_WAIT,
        )
        .map_err(|e| format!("map.generate: {e}"))?;
    let map = made
        .get("path")
        .and_then(Value::as_str)
        .ok_or("map.generate: no path in its answer")?
        .to_owned();
    for (command, params) in [
        ("map.compile", json!({})),
        ("preview.play", json!({ "map": map })),
        ("preview.pause", json!({})),
    ] {
        surface
            .call(command, params, SETUP_WAIT)
            .map_err(|e| format!("{command}: {e}"))?;
    }
    Ok(())
}

/// The sweep in the desktop app, over its socket, which serves the app window's own commands
/// too: the views, the editor's folds and the settings.
pub(crate) fn on_app(run: &mut Run, assets: &Path) -> Result<(), String> {
    let commands = registered()?;
    let Some(setup) = Setup::new(run, Journey::Sweep, Project::Id1, assets) else {
        return Ok(());
    };
    if let Err(why) = git_init(&setup.project) {
        fail_start(run, &setup.label, why);
        return Ok(());
    }
    let open_app = |run: &Run| -> Result<Socket, String> {
        let mut app = setup.open_app(run)?;
        ready(&mut app, &setup.project)?;
        Ok(app)
    };
    let mut app = match open_app(run) {
        Ok(app) => app,
        Err(why) => {
            fail_start(run, &setup.label, why);
            return Ok(());
        }
    };
    let offered = app.commands().clone();
    let fixtures = Fixtures::of(&setup.project);
    let swept = sweep(
        run,
        Via::Socket.name(),
        &commands,
        &offered,
        &fixtures,
        &mut app,
        &mut |run| open_app(run),
    );
    if let Err(why) = swept {
        fail_start(run, &setup.label, why);
    }
    Ok(())
}

/// Every command of the registry with its parameters' schema, in the order the sweep calls
/// them.
fn registered() -> Result<Vec<(String, Value)>, String> {
    let registry = commands::registry()?;
    Ok(order(
        registry
            .commands()
            .map(|info| (info.id().as_str().to_owned(), info.params().clone()))
            .collect(),
    ))
}

/// Makes the project a git repository of its own, so the git commands never reach the one
/// around it.
fn git_init(project: &Path) -> Result<(), String> {
    let made = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(project)
        .status();
    if made.is_ok_and(|status| status.success()) {
        Ok(())
    } else {
        Err(format!("git init in {} failed", project.display()))
    }
}

/// The files a parameter that names one is given.
struct Fixtures {
    /// A QuakeC source of the project.
    source: String,
    /// The project's folder.
    project: String,
}

impl Fixtures {
    fn of(project: &Path) -> Self {
        Self {
            source: project.join("client.qc").display().to_string(),
            project: project.display().to_string(),
        }
    }

    /// The least parameters `schema` takes: each required property, with the least value its
    /// own schema takes.
    fn params(&self, id: &str, schema: &Value) -> Value {
        let defs = schema.get("$defs").cloned().unwrap_or(Value::Null);
        Least {
            fixtures: self,
            defs: &defs,
            id,
        }
        .value(schema, "")
    }
}

/// Builds the least value of a schema, its references read from `defs`.
struct Least<'a> {
    fixtures: &'a Fixtures,
    defs: &'a Value,
    id: &'a str,
}

impl Least<'_> {
    fn value(&self, schema: &Value, name: &str) -> Value {
        if let Some(target) = schema.get("$ref").and_then(Value::as_str) {
            let resolved = target
                .strip_prefix("#/$defs/")
                .and_then(|def| self.defs.get(def));
            return resolved.map_or(Value::Null, |schema| self.value(schema, name));
        }
        if let Some(constant) = schema.get("const") {
            return constant.clone();
        }
        if let Some(first) = schema
            .get("enum")
            .and_then(Value::as_array)
            .and_then(|values| values.first())
        {
            return first.clone();
        }
        for choice in ["oneOf", "anyOf"] {
            if let Some(members) = schema.get(choice).and_then(Value::as_array) {
                return members
                    .iter()
                    .find(|member| member.get("type").and_then(Value::as_str) != Some("null"))
                    .map_or(Value::Null, |member| self.value(member, name));
            }
        }
        match kind(schema) {
            Some("object") => self.object(schema),
            Some("array") => {
                let count = schema.get("minItems").and_then(Value::as_u64).unwrap_or(0);
                let item = schema.get("items").cloned().unwrap_or(Value::Null);
                Value::Array((0..count).map(|_| self.value(&item, name)).collect())
            }
            Some("string") => Value::String(self.string(name)),
            Some("integer") => json!(schema.get("minimum").and_then(Value::as_u64).unwrap_or(0)),
            Some("number") => json!(schema.get("minimum").and_then(Value::as_f64).unwrap_or(0.0)),
            Some("boolean") => Value::Bool(false),
            _ => Value::Null,
        }
    }

    fn object(&self, schema: &Value) -> Value {
        let properties = schema.get("properties");
        let mut object = Map::new();
        for required in schema
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let property = properties
                .and_then(|properties| properties.get(required))
                .cloned()
                .unwrap_or(Value::Null);
            object.insert(required.to_owned(), self.value(&property, required));
        }
        Value::Object(object)
    }

    /// A string by what the property is called: a file of the project for a path, the
    /// project for a folder, else a word.
    fn string(&self, name: &str) -> String {
        match name {
            "path" | "file" | "uri" if !self.id.starts_with("map.") => self.fixtures.source.clone(),
            "folder" | "dir" | "install" | "project" => self.fixtures.project.clone(),
            _ => "smoke".to_owned(),
        }
    }
}

/// A schema's type, the first that is not null when it lists several.
fn kind(schema: &Value) -> Option<&str> {
    match schema.get("type")? {
        Value::String(kind) => Some(kind),
        Value::Array(kinds) => kinds
            .iter()
            .filter_map(Value::as_str)
            .find(|kind| *kind != "null"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> Fixtures {
        Fixtures::of(Path::new("/p"))
    }

    #[test]
    fn only_required_properties_are_filled() {
        let schema = json!({
            "type": "object",
            "properties": {
                "what": { "$ref": "#/$defs/Inspected" },
                "edict": { "anyOf": [{ "type": "integer" }, { "type": "null" }] },
            },
            "required": ["what"],
            "$defs": { "Inspected": { "oneOf": [
                { "const": "entities", "type": "string" },
                { "const": "edict", "type": "string" },
            ]}},
        });
        assert_eq!(
            fixtures().params("engine.inspect", &schema),
            json!({ "what": "entities" })
        );
    }

    #[test]
    fn each_type_takes_its_least_value() {
        let schema = json!({
            "type": "object",
            "properties": {
                "frames": { "type": "integer", "minimum": 1 },
                "radius": { "type": "number" },
                "on": { "type": "boolean" },
                "names": { "type": "array", "items": { "type": "string" }, "minItems": 2 },
                "text": { "type": ["string", "null"] },
                "kind": { "enum": ["a", "b"] },
                "inner": {
                    "type": "object",
                    "properties": { "x": { "type": "integer" } },
                    "required": ["x"],
                },
            },
            "required": ["frames", "radius", "on", "names", "text", "kind", "inner"],
        });
        assert_eq!(
            fixtures().params("game.act", &schema),
            json!({
                "frames": 1,
                "radius": 0.0,
                "on": false,
                "names": ["smoke", "smoke"],
                "text": "smoke",
                "kind": "a",
                "inner": { "x": 0 },
            })
        );
    }

    #[test]
    fn a_path_names_a_source_except_in_the_map_editor() {
        let schema = json!({
            "type": "object",
            "properties": { "path": { "type": "string" }, "install": { "type": "string" } },
            "required": ["path", "install"],
        });
        assert_eq!(
            fixtures().params("file.open", &schema),
            json!({ "path": "/p/client.qc", "install": "/p" })
        );
        assert_eq!(
            fixtures().params("map.open", &schema),
            json!({ "path": "smoke", "install": "/p" })
        );
    }

    #[test]
    fn a_missing_reference_is_null() {
        assert_eq!(
            fixtures().params("x.y", &json!({ "$ref": "#/$defs/Gone" })),
            Value::Null
        );
    }

    #[test]
    fn the_commands_that_stop_the_game_come_last() {
        let commands = ["preview.stop", "a.b", "z.z"]
            .map(|id| (id.to_owned(), Value::Null))
            .to_vec();
        let ids: Vec<String> = order(commands).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["a.b", "z.z", "preview.stop"]);
    }

    // No spec statement: L-254, the sweep's state is readied again after a call that broke the
    // surface, though the level of the time before is still there
    #[test]
    fn a_level_made_before_is_not_made_again() {
        let project = std::env::temp_dir().join(format!("qs-sweep-{}", std::process::id()));
        let maps = project.join("maps");
        assert!(std::fs::create_dir_all(&maps).is_ok());
        assert_eq!(free_map(&project), "maps/sweep_1.map");
        assert!(std::fs::write(maps.join("sweep_1.map"), b"").is_ok());
        assert_eq!(free_map(&project), "maps/sweep_2.map");
        let _gone = std::fs::remove_dir_all(&project);
    }
}
