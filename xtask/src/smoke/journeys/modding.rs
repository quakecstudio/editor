// SPDX-License-Identifier: GPL-3.0-or-later

//! Journey 3: a modder edits QuakeC, builds it and sees the change in the game. On the id 1.01
//! project, which is made a git repository of its own, in order:
//!
//! 1. `checkpoint.create` records the project as it came.
//! 2. `file.replace_range` changes the player's starting health in `PutClientInServer`, and
//!    `file.save` writes it.
//! 3. A field misspelled after it: `project.check` reports the error, `code.actions` offers a
//!    fix, `code.fix` takes it and `project.check` reports no error.
//! 4. `edit.undo` brings the misspelling back and `edit.redo` the fix.
//! 5. `preview.play` builds the project and starts e1m1; `engine.inspect` reads the new health.
//! 6. `git.stage` and `git.commit` commit the change; `git.log` shows the commit.
//! 7. `checkpoint.restore` puts the project back: the health is id's again.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::report::{Row, Verdict};
use super::super::surface::Surface;
use super::super::{Journey, Project, Run, on_mcp};

/// How long a command that builds may take.
const BUILD_WAIT: Duration = Duration::from_secs(900);
/// The file the journey edits.
const FILE: &str = "client.qc";
/// The function whose starting health is changed.
const FUNCTION: &str = "void() PutClientInServer";
/// The statement that gives the player its starting health in id 1.01.
const HEALTH: &str = "self.health = 100;";
/// The health the journey gives instead, and id's.
const NEW_HEALTH: &str = "77";
const OLD_HEALTH: &str = "100";
/// The field misspelled, and the misspelling.
const FIELD: &str = "self.takedamage";
const TYPO: &str = "self.takedamaje";
/// The commit message.
const MESSAGE: &str = "Start the player with 77 health";
/// The frames the game is given to load.
const LOAD_FRAMES: u64 = 36;

/// Runs the journey on the id 1.01 project and adds its row.
pub(crate) fn run(run: &mut Run, assets: &Path) {
    on_mcp(
        run,
        Journey::Mod,
        Project::Id1,
        assets,
        &mut |run, surface, project| {
            let started = Instant::now();
            let (verdict, detail) = match journey(surface, project) {
                Ok(detail) => (Verdict::Pass, detail),
                Err(why) => (Verdict::Fail, why),
            };
            run.add(Row {
                journey: Journey::Mod.name().to_owned(),
                case: "edit, check, fix, play, commit, restore".to_owned(),
                surface: "mcp".to_owned(),
                verdict,
                detail,
                secs: started.elapsed().as_secs_f64(),
                finished: None,
            });
        },
    );
}

fn call(surface: &mut dyn Surface, command: &str, params: Value) -> Result<Value, String> {
    surface
        .call(command, params, BUILD_WAIT)
        .map_err(|e| format!("{command}: {e}"))
}

fn journey(surface: &mut dyn Surface, project: &Path) -> Result<String, String> {
    let made = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(project)
        .status();
    if !made.is_ok_and(|status| status.success()) {
        return Err(format!("git init in {} failed", project.display()));
    }
    let path = project.join(FILE).display().to_string();
    let checkpoint = call(surface, "checkpoint.create", json!({ "label": "smoke" }))?;
    let number = checkpoint
        .get("number")
        .and_then(Value::as_u64)
        .ok_or("checkpoint.create: no number in its answer")?;

    let text = read(surface, &path)?;
    let health = health_at(&text).ok_or_else(|| format!("{FILE}: no `{HEALTH}` in {FUNCTION}"))?;
    replace(surface, &path, health, OLD_HEALTH.len(), NEW_HEALTH)?;
    call(surface, "file.save", json!({ "path": path }))?;
    let before = errors(surface)?;
    if !before.is_empty() {
        return Err(format!("project.check after the edit: {before:?}"));
    }

    let text = read(surface, &path)?;
    let field = text
        .get(health..)
        .and_then(|rest| rest.find(FIELD))
        .and_then(|at| at.checked_add(health))
        .ok_or_else(|| format!("{FILE}: no `{FIELD}` after the health"))?;
    replace(surface, &path, field, FIELD.len(), TYPO)?;
    let misspelt = errors(surface)?;
    if !misspelt.iter().any(|error| error.contains(FILE)) {
        return Err(format!(
            "project.check found no error in {FILE} for `{TYPO}`: {misspelt:?}"
        ));
    }
    // The place of the fix is the misspelt word, after `self.`.
    let place = json!({ "path": path, "offset": field.saturating_add(TYPO.rfind('.').map_or(0, |dot| dot.saturating_add(1))) });
    let actions = call(surface, "code.actions", place.clone())?;
    if actions.as_array().is_none_or(Vec::is_empty) {
        return Err(format!("code.actions offered no fix for `{TYPO}`"));
    }
    call(surface, "code.fix", place)?;
    let fixed = errors(surface)?;
    if !fixed.is_empty() {
        return Err(format!("project.check after code.fix: {fixed:?}"));
    }
    call(surface, "edit.undo", json!({}))?;
    if !read(surface, &path)?.contains(TYPO) {
        return Err("edit.undo did not bring the misspelling back".to_owned());
    }
    call(surface, "edit.redo", json!({}))?;
    if read(surface, &path)?.contains(TYPO) {
        return Err("edit.redo did not fix the misspelling again".to_owned());
    }
    call(surface, "file.save", json!({ "path": path }))?;

    call(surface, "preview.play", json!({ "map": "e1m1" }))?;
    call(surface, "preview.pause", json!({}))?;
    call(
        surface,
        "game.act",
        json!({ "buttons": [], "frames": LOAD_FRAMES }),
    )?;
    let player = call(
        surface,
        "engine.inspect",
        json!({ "what": "edict", "edict": 1 }),
    )?;
    let played = field_value(&player, "health").and_then(Value::as_f64);
    if played.map(|health| health.to_string()).as_deref() != Some(NEW_HEALTH) {
        return Err(format!(
            "the player's health in the game is {played:?}, not {NEW_HEALTH}"
        ));
    }
    call(surface, "preview.stop", json!({}))?;

    call(surface, "git.stage", json!({ "path": FILE }))?;
    call(surface, "git.commit", json!({ "message": MESSAGE }))?;
    let log = call(surface, "git.log", json!({ "limit": 1 }))?;
    if log.pointer("/0/summary").and_then(Value::as_str) != Some(MESSAGE) {
        return Err(format!("git.log does not show the commit: {log}"));
    }

    call(surface, "checkpoint.restore", json!({ "number": number }))?;
    let restored = read(surface, &path)?;
    if health_at(&restored).is_none() {
        return Err(format!(
            "checkpoint.restore did not put back `{HEALTH}` in {FILE}"
        ));
    }
    Ok(format!(
        "health {NEW_HEALTH} in the game, the misspelling fixed, committed and restored"
    ))
}

/// A file's text as the editor holds it.
fn read(surface: &mut dyn Surface, path: &str) -> Result<String, String> {
    call(surface, "file.read", json!({ "path": path }))?
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("file.read: no text for {path}"))
}

/// Replaces `len` bytes at `at` with `text`.
fn replace(
    surface: &mut dyn Surface,
    path: &str,
    at: usize,
    len: usize,
    text: &str,
) -> Result<(), String> {
    call(
        surface,
        "file.replace_range",
        json!({ "path": path, "start": at, "end": at.saturating_add(len), "text": text }),
    )
    .map(drop)
}

/// The byte offset of id's starting health, `100`, in `PutClientInServer`.
fn health_at(text: &str) -> Option<usize> {
    let function = text.find(FUNCTION)?;
    let statement = text.get(function..)?.find(HEALTH)?;
    let number = HEALTH.find(OLD_HEALTH)?;
    function.checked_add(statement)?.checked_add(number)
}

/// The errors `project.check` lists, each as its path and message.
fn errors(surface: &mut dyn Surface) -> Result<Vec<String>, String> {
    let listed = call(surface, "project.check", json!({}))?;
    Ok(listed
        .as_array()
        .into_iter()
        .flatten()
        .filter(|diagnostic| diagnostic.get("gravity").and_then(Value::as_str) == Some("error"))
        .map(|diagnostic| {
            format!(
                "{}: {}",
                diagnostic
                    .pointer("/place/path")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                diagnostic
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            )
        })
        .collect())
}

/// A field's value in an answer of `engine.inspect` for one edict.
fn field_value<'a>(answer: &'a Value, name: &str) -> Option<&'a Value> {
    answer
        .get("fields")?
        .as_array()?
        .iter()
        .find(|field| field.get("name").and_then(Value::as_str) == Some(name))?
        .pointer("/value/value")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_health_is_found_in_put_client_in_server_only() {
        let text = "void() a = { self.health = 100; };\nvoid() PutClientInServer =\n{\n\tself.health = 100;\n};";
        let at = health_at(text).unwrap_or_default();
        assert_eq!(text.get(at..at + 3), Some("100"));
        assert!(at > text.find(FUNCTION).unwrap_or_default());
        assert_eq!(
            health_at("void() PutClientInServer = { self.health = 50; };"),
            None
        );
        assert_eq!(health_at("self.health = 100;"), None);
    }
}
