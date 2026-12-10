// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap is a failed test, and the guard tests panic on purpose"
)]

use std::collections::BTreeMap;
use std::fmt;

use proptest::prelude::*;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

mod preconditions;
mod prompts;
mod remote;

use crate::{
    BUILTIN_IDS, BoxError, Command, CommandError, CommandId, IdError, MAX_ID_LEN, NoParams,
    Outcome, RegisterError, Registry, Session, UndoStep,
};

/// The context the test commands work on.
#[derive(Debug, Default, PartialEq, Eq)]
struct Doc {
    text: String,
    /// How many times `doc.mark` ran.
    marks: usize,
}

impl crate::Preconditions for Doc {
    fn is_met(&self, _: crate::Precondition) -> bool {
        false
    }
}

/// What the test session starts with.
#[derive(Default)]
struct SessionSpec {
    text: &'static str,
}

/// A session over a `Doc` holding `spec.text`, with every test command registered.
fn session(spec: &SessionSpec) -> Session<Doc> {
    let mut registry = Registry::new();
    registry.register(Append).unwrap();
    registry.register(Len).unwrap();
    registry.register(Fail).unwrap();
    registry.register(Boom).unwrap();
    registry.register(Flaky).unwrap();
    registry.register(BoomOnUndo).unwrap();
    registry.register(BadOutput).unwrap();
    Session::new(
        Doc {
            text: spec.text.to_owned(),
            ..Doc::default()
        },
        registry,
    )
}

#[derive(Debug)]
struct TestError;

impl fmt::Display for TestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the test command refused")
    }
}

impl std::error::Error for TestError {}

/// Undoes an append of `len` bytes by truncating, and redoes it by appending `text`.
struct Truncate {
    text: String,
    /// Undo or redo calls left that fail before one succeeds.
    fails_left: u32,
    /// Whether undo panics instead.
    panics: bool,
}

impl Truncate {
    fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            fails_left: 0,
            panics: false,
        }
    }

    fn refuse(&mut self) -> Result<(), BoxError> {
        if self.fails_left > 0 {
            self.fails_left -= 1;
            return Err(Box::new(TestError));
        }
        Ok(())
    }
}

impl UndoStep<Doc> for Truncate {
    fn undo(&mut self, context: &mut Doc) -> Result<(), BoxError> {
        if self.panics {
            context.text.push_str("half-undone");
            panic!("undo step exploded");
        }
        self.refuse()?;
        let keep = context.text.len() - self.text.len();
        context.text.truncate(keep);
        Ok(())
    }

    fn redo(&mut self, context: &mut Doc) -> Result<(), BoxError> {
        self.refuse()?;
        context.text.push_str(&self.text);
        Ok(())
    }
}

/// The parameters of `doc.append`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppendParams {
    /// The text to add at the end.
    text: String,
}

struct Append;

impl Command<Doc> for Append {
    const ID: &'static str = "doc.append";
    const SUMMARY: &'static str = "Appends text.";
    type Params = AppendParams;
    type Output = usize;
    type Error = TestError;

    fn run(
        &self,
        context: &mut Doc,
        params: AppendParams,
    ) -> Result<Outcome<usize, Doc>, TestError> {
        context.text.push_str(&params.text);
        Ok(Outcome::undoable(
            context.text.len(),
            Truncate::new(&params.text),
        ))
    }
}

struct Len;

impl Command<Doc> for Len {
    const ID: &'static str = "doc.len";
    const SUMMARY: &'static str = "Returns the length.";
    type Params = NoParams;
    type Output = usize;
    type Error = TestError;

    fn run(&self, context: &mut Doc, _: NoParams) -> Result<Outcome<usize, Doc>, TestError> {
        Ok(Outcome::unchanged(context.text.len()))
    }
}

/// Counts a mark on the document, a change undo does not walk back through.
struct Mark;

impl Command<Doc> for Mark {
    const ID: &'static str = "doc.mark";
    const SUMMARY: &'static str = "Marks the document, outside the history.";
    type Params = NoParams;
    type Output = ();
    type Error = TestError;

    fn run(&self, context: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
        context.marks += 1;
        Ok(Outcome::outside_history(()))
    }
}

struct Fail;

impl Command<Doc> for Fail {
    const ID: &'static str = "doc.fail";
    const SUMMARY: &'static str = "Always fails.";
    type Params = NoParams;
    type Output = ();
    type Error = TestError;

    fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
        Err(TestError)
    }
}

struct Boom;

impl Command<Doc> for Boom {
    const ID: &'static str = "doc.boom";
    const SUMMARY: &'static str = "Changes the text, then panics.";
    type Params = NoParams;
    type Output = ();
    type Error = TestError;

    fn run(&self, context: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
        context.text.push_str("partial");
        let index: usize = context.text.len() + 10;
        // An out-of-bounds index, the kind of bug the guard is for.
        let _ = context.text.as_bytes()[index];
        Ok(Outcome::unchanged(()))
    }
}

/// The parameters of `doc.flaky`.
#[derive(Deserialize, JsonSchema)]
struct FlakyParams {
    /// How many undo or redo calls fail before one succeeds.
    fails: u32,
}

struct Flaky;

impl Command<Doc> for Flaky {
    const ID: &'static str = "doc.flaky";
    const SUMMARY: &'static str = "Appends x with a step that fails some times.";
    type Params = FlakyParams;
    type Output = ();
    type Error = TestError;

    fn run(&self, context: &mut Doc, params: FlakyParams) -> Result<Outcome<(), Doc>, TestError> {
        context.text.push('x');
        let mut step = Truncate::new("x");
        step.fails_left = params.fails;
        Ok(Outcome::undoable((), step))
    }
}

struct BoomOnUndo;

impl Command<Doc> for BoomOnUndo {
    const ID: &'static str = "doc.boom_on_undo";
    const SUMMARY: &'static str = "Appends y with a step that panics.";
    type Params = NoParams;
    type Output = ();
    type Error = TestError;

    fn run(&self, context: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
        context.text.push('y');
        let mut step = Truncate::new("y");
        step.panics = true;
        Ok(Outcome::undoable((), step))
    }
}

struct BadOutput;

impl Command<Doc> for BadOutput {
    const ID: &'static str = "doc.bad_output";
    const SUMMARY: &'static str = "Appends z and returns a map JSON cannot hold.";
    type Params = NoParams;
    type Output = BTreeMap<(u8, u8), u8>;
    type Error = TestError;

    fn run(
        &self,
        context: &mut Doc,
        _: NoParams,
    ) -> Result<Outcome<BTreeMap<(u8, u8), u8>, Doc>, TestError> {
        context.text.push('z');
        Ok(Outcome::undoable(
            BTreeMap::from([((1, 2), 3)]),
            Truncate::new("z"),
        ))
    }
}

fn append(session: &mut Session<Doc>, text: &str) -> Value {
    session
        .execute("doc.append", json!({ "text": text }))
        .unwrap()
}

fn text(session: &Session<Doc>) -> &str {
    &session.context().text
}

// The guard (PRIN-7). CI runs this crate's tests under `--profile release` as well, so these
// prove the release build catches the panic too.

#[test]
fn a_panicking_command_is_an_error_and_the_session_continues() {
    let mut session = session(&SessionSpec::default());
    append(&mut session, "ab");

    let error = session.execute("doc.boom", json!({})).unwrap_err();

    let CommandError::Panicked { command, message } = &error else {
        panic!("expected a caught panic, got {error:?}");
    };
    assert_eq!(command.as_str(), "doc.boom");
    assert!(message.contains("out of bounds"), "{message}");
    assert!(
        error
            .to_string()
            .starts_with("doc.boom hit an internal error")
    );
    // The partial change stays, and the history that no longer matches it is gone.
    assert_eq!(text(&session), "abpartial");
    assert_eq!(session.undo_depth(), 0);
    assert!(matches!(session.undo(), Err(CommandError::NothingToUndo)));
    // The session goes on running commands.
    assert_eq!(append(&mut session, "c"), json!(10));
    assert_eq!(session.execute("doc.len", json!({})).unwrap(), json!(10));
    session.undo().unwrap();
    assert_eq!(text(&session), "abpartial");
}

#[test]
fn a_panic_with_a_string_payload_keeps_its_message() {
    let mut session = session(&SessionSpec::default());
    session.execute("doc.boom_on_undo", json!({})).unwrap();

    let error = session.undo().unwrap_err();

    let CommandError::Panicked { command, message } = error else {
        panic!("expected a caught panic");
    };
    assert_eq!(command.as_str(), "doc.boom_on_undo");
    assert_eq!(message, "undo step exploded");
}

#[test]
fn a_panic_with_another_payload_still_has_a_message() {
    struct AnyPanic;
    impl Command<Doc> for AnyPanic {
        const ID: &'static str = "doc.any_panic";
        const SUMMARY: &'static str = "Panics with a payload that is not text.";
        type Params = NoParams;
        type Output = ();
        type Error = TestError;
        fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
            std::panic::panic_any(42_u8)
        }
    }
    let mut registry = Registry::new();
    registry.register(AnyPanic).unwrap();
    let mut session = Session::new(Doc::default(), registry);

    let error = session.execute("doc.any_panic", json!({})).unwrap_err();

    assert!(
        matches!(&error, CommandError::Panicked { message, .. } if message == "a panic with no message"),
        "{error:?}"
    );
}

#[test]
fn a_panicking_undo_step_clears_both_histories_and_the_session_continues() {
    let mut session = session(&SessionSpec::default());
    append(&mut session, "a");
    append(&mut session, "b");
    session.undo().unwrap();
    session.execute("doc.boom_on_undo", json!({})).unwrap();
    assert_eq!((session.undo_depth(), session.redo_depth()), (2, 0));

    let error = session.execute("edit.undo", json!({})).unwrap_err();

    assert!(matches!(error, CommandError::Panicked { .. }), "{error:?}");
    assert_eq!(text(&session), "ayhalf-undone");
    assert_eq!((session.undo_depth(), session.redo_depth()), (0, 0));
    append(&mut session, "c");
    assert_eq!(text(&session), "ayhalf-undonec");
}

#[test]
fn a_panicking_redo_step_clears_the_history() {
    struct PanicOnRedo;
    impl UndoStep<Doc> for PanicOnRedo {
        fn undo(&mut self, _: &mut Doc) -> Result<(), BoxError> {
            Ok(())
        }
        fn redo(&mut self, _: &mut Doc) -> Result<(), BoxError> {
            panic!("redo step exploded")
        }
    }
    struct Once;
    impl Command<Doc> for Once {
        const ID: &'static str = "doc.once";
        const SUMMARY: &'static str = "Changes nothing, with a step whose redo panics.";
        type Params = NoParams;
        type Output = ();
        type Error = TestError;
        fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
            Ok(Outcome::undoable((), PanicOnRedo))
        }
    }
    let mut registry = Registry::new();
    registry.register(Once).unwrap();
    let mut session = Session::new(Doc::default(), registry);
    session.execute("doc.once", json!({})).unwrap();
    session.execute("doc.once", json!({})).unwrap();
    session.undo().unwrap();

    let error = session.redo().unwrap_err();

    assert!(
        matches!(&error, CommandError::Panicked { message, .. } if message == "redo step exploded"),
        "{error:?}"
    );
    assert_eq!((session.undo_depth(), session.redo_depth()), (0, 0));
}

// Running commands.

#[test]
fn a_command_runs_with_typed_params_and_returns_json() {
    let mut session = session(&SessionSpec { text: "ab" });
    assert_eq!(append(&mut session, "cd"), json!(4));
    assert_eq!(text(&session), "abcd");
    assert_eq!(session.execute("doc.len", json!({})).unwrap(), json!(4));
}

#[test]
fn an_unknown_id_is_an_error() {
    let mut session = session(&SessionSpec::default());
    for id in ["doc.nope", "", "DOC.APPEND", "doc.append "] {
        let error = session.execute(id, json!({})).unwrap_err();
        assert!(
            matches!(&error, CommandError::Unknown { id: sent } if sent == id),
            "{error:?}"
        );
    }
    assert_eq!(
        session
            .execute("doc.nope", json!({}))
            .unwrap_err()
            .to_string(),
        "no command has the id \"doc.nope\""
    );
}

#[test]
fn arguments_that_do_not_match_the_schema_are_an_error_and_change_nothing() {
    let mut session = session(&SessionSpec { text: "ab" });
    for params in [
        json!({}),
        json!({ "text": 3 }),
        json!({ "text": "x", "extra": 1 }),
    ] {
        let error = session.execute("doc.append", params).unwrap_err();
        assert!(
            matches!(&error, CommandError::InvalidParams { command, .. } if command.as_str() == "doc.append"),
            "{error:?}"
        );
        assert!(std::error::Error::source(&error).is_some());
    }
    // A derived struct deserialiser takes an array too, binding items to fields in order; the
    // session refuses anything that is not an object first.
    for params in [
        json!(["x"]),
        json!([]),
        json!(null),
        json!("x"),
        json!(1),
        json!(true),
    ] {
        for id in ["doc.append", "doc.len"].into_iter().chain(BUILTIN_IDS) {
            let error = session.execute(id, params.clone()).unwrap_err();
            assert!(
                matches!(&error, CommandError::ParamsNotObject { command } if command.as_str() == id),
                "{id} {params}: {error:?}"
            );
            assert!(std::error::Error::source(&error).is_none());
        }
    }
    assert_eq!(
        session
            .execute("doc.append", json!(["x"]))
            .unwrap_err()
            .to_string(),
        "the arguments to doc.append are not a JSON object"
    );
    for builtin in BUILTIN_IDS {
        let error = session.execute(builtin, json!({ "x": 1 })).unwrap_err();
        assert!(
            matches!(error, CommandError::InvalidParams { .. }),
            "{error:?}"
        );
    }
    assert_eq!(text(&session), "ab");
    assert_eq!(session.undo_depth(), 0);
}

#[test]
fn a_failing_command_is_an_error_and_keeps_the_history() {
    let mut session = session(&SessionSpec::default());
    append(&mut session, "a");
    session.undo().unwrap();

    let error = session.execute("doc.fail", json!({})).unwrap_err();

    assert!(
        matches!(&error, CommandError::Failed { command, .. } if command.as_str() == "doc.fail"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "doc.fail failed: the test command refused"
    );
    assert!(std::error::Error::source(&error).is_some());
    assert_eq!((session.undo_depth(), session.redo_depth()), (0, 1));
}

#[test]
fn output_that_is_not_json_is_an_error_but_the_change_can_be_undone() {
    let mut session = session(&SessionSpec::default());

    let error = session.execute("doc.bad_output", json!({})).unwrap_err();

    assert!(
        matches!(&error, CommandError::Output { command, .. } if command.as_str() == "doc.bad_output"),
        "{error:?}"
    );
    assert!(std::error::Error::source(&error).is_some());
    assert_eq!(text(&session), "z");
    session.undo().unwrap();
    assert_eq!(text(&session), "");
}

// Undo and redo (PRIN-3).

// PRIN-3: a change made outside the history records no undo step and leaves the history
// alone, so undo takes back the edit before it
#[test]
fn a_change_outside_the_history_is_passed_by() {
    let mut registry = Registry::new();
    registry.register(Append).unwrap();
    registry.register(Mark).unwrap();
    let mut session = Session::new(Doc::default(), registry);
    session
        .execute("doc.append", json!({ "text": "ab" }))
        .unwrap();
    session.execute("doc.mark", json!({})).unwrap();
    assert_eq!(session.undo().unwrap().as_str(), "doc.append");
    assert_eq!(
        (session.context().text.as_str(), session.context().marks),
        ("", 1)
    );
    // A change outside the history keeps the redo history too.
    session.execute("doc.mark", json!({})).unwrap();
    assert_eq!(session.redo().unwrap().as_str(), "doc.append");
    assert_eq!(
        (session.context().text.as_str(), session.context().marks),
        ("ab", 2)
    );
}

#[test]
fn undo_and_redo_walk_the_history() {
    let mut session = session(&SessionSpec { text: ">" });
    append(&mut session, "a");
    append(&mut session, "b");
    session.execute("doc.len", json!({})).unwrap();
    assert_eq!((session.undo_depth(), session.redo_depth()), (2, 0));

    assert_eq!(
        session.execute("edit.undo", json!({})).unwrap(),
        json!({ "command": "doc.append" })
    );
    assert_eq!(text(&session), ">a");
    assert_eq!(session.undo().unwrap().as_str(), "doc.append");
    assert_eq!(text(&session), ">");
    assert!(matches!(session.undo(), Err(CommandError::NothingToUndo)));
    assert_eq!((session.undo_depth(), session.redo_depth()), (0, 2));

    assert_eq!(
        session.execute("edit.redo", json!({})).unwrap(),
        json!({ "command": "doc.append" })
    );
    assert_eq!(text(&session), ">a");
    session.redo().unwrap();
    assert_eq!(text(&session), ">ab");
    assert!(matches!(session.redo(), Err(CommandError::NothingToRedo)));
    assert_eq!(
        session
            .execute("edit.redo", json!({}))
            .unwrap_err()
            .to_string(),
        "nothing to redo"
    );
    session.undo().unwrap();
    session.undo().unwrap();
    assert_eq!(
        session
            .execute("edit.undo", json!({}))
            .unwrap_err()
            .to_string(),
        "nothing to undo"
    );
}

#[test]
fn a_new_change_empties_the_redo_history_and_a_read_does_not() {
    let mut session = session(&SessionSpec::default());
    append(&mut session, "a");
    append(&mut session, "b");
    session.undo().unwrap();
    session.execute("doc.len", json!({})).unwrap();
    session.execute("commands.list", json!({})).unwrap();
    assert_eq!(session.redo_depth(), 1);

    append(&mut session, "c");

    assert_eq!((session.undo_depth(), session.redo_depth()), (2, 0));
    assert!(matches!(session.redo(), Err(CommandError::NothingToRedo)));
    session.undo().unwrap();
    session.undo().unwrap();
    assert_eq!(text(&session), "");
}

#[test]
fn a_failing_step_stays_in_line_and_can_be_retried() {
    let mut session = session(&SessionSpec::default());
    session.execute("doc.flaky", json!({ "fails": 1 })).unwrap();

    let error = session.undo().unwrap_err();
    assert!(
        matches!(&error, CommandError::UndoFailed { command, .. } if command.as_str() == "doc.flaky"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "cannot undo doc.flaky: the test command refused"
    );
    assert!(std::error::Error::source(&error).is_some());
    assert_eq!((text(&session), session.undo_depth()), ("x", 1));
    session.undo().unwrap();
    assert_eq!((text(&session), session.redo_depth()), ("", 1));

    session.execute("doc.flaky", json!({ "fails": 2 })).unwrap();
    session.undo().unwrap_err();
    session.undo().unwrap_err();
    session.undo().unwrap();
    // The step failed twice, so its first redo succeeds.
    session.redo().unwrap();
    assert_eq!(text(&session), "x");
}

#[test]
fn a_failing_redo_step_stays_in_line() {
    struct FailRedo;
    impl UndoStep<Doc> for FailRedo {
        fn undo(&mut self, _: &mut Doc) -> Result<(), BoxError> {
            Ok(())
        }
        fn redo(&mut self, _: &mut Doc) -> Result<(), BoxError> {
            Err(Box::new(TestError))
        }
    }
    struct Once;
    impl Command<Doc> for Once {
        const ID: &'static str = "doc.once";
        const SUMMARY: &'static str = "Changes nothing, with a step whose redo fails.";
        type Params = NoParams;
        type Output = ();
        type Error = TestError;
        fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
            Ok(Outcome::undoable((), FailRedo))
        }
    }
    let mut registry = Registry::new();
    registry.register(Once).unwrap();
    let mut session = Session::new(Doc::default(), registry);
    session.execute("doc.once", json!({})).unwrap();
    session.undo().unwrap();

    let error = session.redo().unwrap_err();

    assert!(
        matches!(&error, CommandError::RedoFailed { command, .. } if command.as_str() == "doc.once"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "cannot redo doc.once: the test command refused"
    );
    assert!(std::error::Error::source(&error).is_some());
    assert_eq!((session.undo_depth(), session.redo_depth()), (0, 1));
}

// The registry: every command is listable with its schema.

#[test]
fn every_command_is_listed_with_its_schema() {
    let mut session = session(&SessionSpec::default());
    let listed = session.execute("commands.list", json!({})).unwrap();
    let listed = listed.as_array().unwrap();

    let ids: Vec<&str> = listed.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "commands.list",
            "doc.append",
            "doc.bad_output",
            "doc.boom",
            "doc.boom_on_undo",
            "doc.fail",
            "doc.flaky",
            "doc.len",
            "edit.redo",
            "edit.repeat",
            "edit.undo",
        ]
    );
    let registry_ids: Vec<&str> = session
        .registry()
        .commands()
        .map(|c| c.id().as_str())
        .collect();
    assert_eq!(ids, registry_ids);
    for command in listed {
        assert_eq!(command["params"]["type"], "object", "{command}");
        assert_eq!(
            command["params"]["$schema"], "https://json-schema.org/draft/2020-12/schema",
            "{command}"
        );
        assert!(!command["summary"].as_str().unwrap().is_empty());
    }
    let append = &listed[1];
    assert_eq!(append["summary"], "Appends text.");
    assert_eq!(append["params"]["required"], json!(["text"]));
    assert_eq!(append["params"]["additionalProperties"], json!(false));
    assert_eq!(
        append["params"]["properties"]["text"],
        json!({ "type": "string", "description": "The text to add at the end." })
    );
}

#[test]
fn no_params_is_the_schema_mcp_recommends() {
    let registry = Registry::<Doc>::new();
    for id in BUILTIN_IDS {
        let info = registry.get(id).unwrap();
        assert_eq!(info.id().as_str(), id);
        assert_eq!(info.params()["type"], "object");
        assert_eq!(info.params()["additionalProperties"], json!(false));
        assert!(!info.summary().is_empty());
    }
    assert!(registry.get("doc.append").is_none());
}

#[test]
fn a_new_registry_holds_the_builtins_in_id_order() {
    let registry = Registry::<Doc>::default();
    let ids: Vec<&str> = registry.commands().map(|c| c.id().as_str()).collect();
    assert_eq!(ids, BUILTIN_IDS);
    let summaries: Vec<&str> = registry.commands().map(|c| c.summary()).collect();
    assert_eq!(
        summaries,
        [
            "Lists every command with its id, summary and parameter schema.",
            "Makes the most recently undone change again.",
            "Makes the most recent map edit once more: same command, same arguments.",
            "Takes back the most recent change that has not been undone.",
        ]
    );
    for id in BUILTIN_IDS {
        assert_eq!(CommandId::new(id).unwrap().as_str(), id);
    }
}

#[test]
fn registering_a_taken_id_fails_and_keeps_the_first() {
    let mut registry = Registry::<Doc>::new();
    registry.register(Append).unwrap();
    struct Impostor;
    impl Command<Doc> for Impostor {
        const ID: &'static str = "doc.append";
        const SUMMARY: &'static str = "Not the real one.";
        type Params = NoParams;
        type Output = ();
        type Error = TestError;
        fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
            Ok(Outcome::unchanged(()))
        }
    }

    let error = registry.register(Impostor).unwrap_err();

    assert!(
        matches!(&error, RegisterError::Duplicate(id) if id.as_str() == "doc.append"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "command doc.append is already registered"
    );
    assert!(std::error::Error::source(&error).is_none());
    assert_eq!(
        registry.get("doc.append").unwrap().summary(),
        "Appends text."
    );
}

#[test]
fn a_builtin_id_cannot_be_registered_again() {
    struct Undo;
    impl Command<Doc> for Undo {
        const ID: &'static str = "edit.undo";
        const SUMMARY: &'static str = "Not the real one.";
        type Params = NoParams;
        type Output = ();
        type Error = TestError;
        fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
            Ok(Outcome::unchanged(()))
        }
    }
    let mut registry = Registry::<Doc>::new();
    assert!(matches!(
        registry.register(Undo),
        Err(RegisterError::Duplicate(_))
    ));
}

#[test]
fn a_malformed_id_cannot_be_registered() {
    struct Shouty;
    impl Command<Doc> for Shouty {
        const ID: &'static str = "Doc.Append";
        const SUMMARY: &'static str = "Badly named.";
        type Params = NoParams;
        type Output = ();
        type Error = TestError;
        fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
            Ok(Outcome::unchanged(()))
        }
    }
    let mut registry = Registry::<Doc>::new();

    let error = registry.register(Shouty).unwrap_err();

    assert!(
        matches!(
            error,
            RegisterError::InvalidId {
                id: "Doc.Append",
                error: IdError::BadSegmentStart { found: 'D' }
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "invalid command id \"Doc.Append\": a command id segment starts with a lowercase \
         letter, not 'D'"
    );
    assert!(std::error::Error::source(&error).is_some());
    assert_eq!(registry.commands().count(), BUILTIN_IDS.len());
}

#[test]
fn parameters_that_are_not_an_object_cannot_be_registered() {
    struct Scalar;
    impl Command<Doc> for Scalar {
        const ID: &'static str = "doc.scalar";
        const SUMMARY: &'static str = "Takes a bare number.";
        type Params = u32;
        type Output = ();
        type Error = TestError;
        fn run(&self, _: &mut Doc, _: u32) -> Result<Outcome<(), Doc>, TestError> {
            Ok(Outcome::unchanged(()))
        }
    }
    let mut registry = Registry::<Doc>::new();

    let error = registry.register(Scalar).unwrap_err();

    assert!(
        matches!(&error, RegisterError::ParamsNotObject(id) if id.as_str() == "doc.scalar"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "the parameters of command doc.scalar are not a JSON object"
    );
    assert!(registry.get("doc.scalar").is_none());
}

#[test]
fn the_reference_lists_every_command_with_its_schema() {
    let session = session(&SessionSpec::default());
    let markdown = session.registry().markdown();

    assert!(markdown.starts_with("<!-- Generated by `cargo xtask commands`"));
    for info in session.registry().commands() {
        let id = info.id();
        let anchor = id.as_str().replace('.', "");
        assert!(markdown.contains(&format!("| [`{id}`](#{anchor}) | {} |\n", info.summary())));
        let schema = serde_json::to_string_pretty(info.params()).unwrap();
        assert!(markdown.contains(&format!(
            "\n## `{id}`\n\n{}\n\nParameters:\n\n```json\n{schema}\n```\n",
            info.summary()
        )));
    }
    let table = markdown.find("| [`commands.list`]").unwrap();
    let first = markdown.find("## `commands.list`").unwrap();
    let last = markdown.find("## `edit.undo`").unwrap();
    assert!(table < first && first < last);
}

/// Registers a command named `$id` with summary `$summary` that does nothing.
macro_rules! register_noop {
    ($registry:expr, $name:ident, $id:literal, $summary:literal) => {{
        struct $name;
        impl Command<Doc> for $name {
            const ID: &'static str = $id;
            const SUMMARY: &'static str = $summary;
            type Params = NoParams;
            type Output = ();
            type Error = TestError;
            fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
                Ok(Outcome::unchanged(()))
            }
        }
        $registry.register($name).unwrap();
    }};
}

#[test]
fn the_reference_links_each_row_to_its_own_heading() {
    let mut registry = Registry::<Doc>::new();
    register_noop!(registry, AbC, "ab.c", "First.");
    register_noop!(registry, ABc, "a.bc", "Second.");
    register_noop!(registry, Commands, "commands", "Named like the page.");

    let markdown = registry.markdown();

    // GitHub gives `## `ab.c`` and `## `a.bc`` the same text, so the later one gets `-1`, and
    // `# Commands` already took `commands`.
    for row in [
        "| [`a.bc`](#abc) | Second. |\n",
        "| [`ab.c`](#abc-1) | First. |\n",
        "| [`commands`](#commands-1) | Named like the page. |\n",
        "| [`commands.list`](#commandslist) |",
    ] {
        assert!(markdown.contains(row), "{row}");
    }
}

#[test]
fn a_summary_cannot_break_the_reference_table() {
    let mut registry = Registry::<Doc>::new();
    register_noop!(
        registry,
        Piped,
        "map.run",
        "Runs the BSP | LIT pair,\nthen stops."
    );

    let markdown = registry.markdown();

    assert!(
        markdown.contains("| [`map.run`](#maprun) | Runs the BSP \\| LIT pair, then stops. |\n")
    );
    assert!(markdown.contains("\n## `map.run`\n\nRuns the BSP | LIT pair,\nthen stops.\n"));
}

#[test]
fn a_step_that_panics_when_dropped_does_not_end_the_session() {
    struct DropBomb;
    impl UndoStep<Doc> for DropBomb {
        fn undo(&mut self, _: &mut Doc) -> Result<(), BoxError> {
            Ok(())
        }
        fn redo(&mut self, _: &mut Doc) -> Result<(), BoxError> {
            Ok(())
        }
    }
    impl Drop for DropBomb {
        fn drop(&mut self) {
            panic!("a step's Drop exploded");
        }
    }
    struct Arm;
    impl Command<Doc> for Arm {
        const ID: &'static str = "doc.arm";
        const SUMMARY: &'static str = "Changes nothing, with a step that panics when dropped.";
        type Params = NoParams;
        type Output = ();
        type Error = TestError;
        fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
            Ok(Outcome::undoable((), DropBomb))
        }
    }
    let mut registry = Registry::new();
    registry.register(Arm).unwrap();
    registry.register(Append).unwrap();
    registry.register(Boom).unwrap();
    let mut session = Session::new(Doc::default(), registry);
    session.execute("doc.arm", json!({})).unwrap();
    session.undo().unwrap();

    // A new change drops the redo history, the bomb with it.
    session
        .execute("doc.append", json!({ "text": "a" }))
        .unwrap();
    assert_eq!((session.undo_depth(), session.redo_depth()), (1, 0));

    session.execute("doc.arm", json!({})).unwrap();
    // A panic drops the whole history.
    let error = session.execute("doc.boom", json!({})).unwrap_err();
    assert!(matches!(error, CommandError::Panicked { .. }), "{error:?}");
    assert_eq!((session.undo_depth(), session.redo_depth()), (0, 0));
    assert_eq!(append(&mut session, "b"), json!(9));
}

// Command ids.

#[test]
fn malformed_ids_are_rejected_with_the_reason() {
    let too_long = "a".repeat(MAX_ID_LEN + 1);
    let cases: [(&str, IdError); 9] = [
        ("", IdError::Empty),
        (
            &too_long,
            IdError::TooLong {
                len: MAX_ID_LEN + 1,
            },
        ),
        (".a", IdError::EmptySegment),
        ("a.", IdError::EmptySegment),
        ("a..b", IdError::EmptySegment),
        ("a.1b", IdError::BadSegmentStart { found: '1' }),
        ("_a", IdError::BadSegmentStart { found: '_' }),
        ("a-b", IdError::BadCharacter { found: '-' }),
        ("aB", IdError::BadCharacter { found: 'B' }),
    ];
    for (text, expected) in cases {
        assert_eq!(CommandId::new(text), Err(expected), "{text:?}");
    }
    assert_eq!(IdError::Empty.to_string(), "a command id cannot be empty");
    assert_eq!(
        IdError::TooLong { len: 129 }.to_string(),
        "a command id is at most 128 bytes, not 129"
    );
    assert_eq!(
        IdError::EmptySegment.to_string(),
        "a command id has an empty segment"
    );
    assert_eq!(
        IdError::BadCharacter { found: '-' }.to_string(),
        "a command id holds only lowercase letters, digits, '_' and '.', not '-'"
    );
}

#[test]
fn ids_at_the_length_limit_are_accepted() {
    let longest = "a".repeat(MAX_ID_LEN);
    assert_eq!(CommandId::new(&longest).unwrap().as_str(), longest);
    for text in ["a", "compile", "edit.undo", "a1_b.c_2", "vm.run"] {
        let id = CommandId::new(text).unwrap();
        assert_eq!((id.as_str(), id.to_string()), (text, text.to_owned()));
    }
}

proptest! {
    #[test]
    fn every_id_in_the_grammar_is_accepted(
        text in "[a-z][a-z0-9_]{0,15}(\\.[a-z][a-z0-9_]{0,15}){0,5}"
    ) {
        let id = CommandId::new(&text).unwrap();
        prop_assert_eq!(id.as_str(), text.as_str());
        prop_assert_eq!(serde_json::to_value(&id).unwrap(), json!(text));
    }

    #[test]
    fn an_id_with_a_character_outside_the_grammar_is_rejected(
        prefix in "[a-z]{1,8}",
        bad in any::<char>().prop_filter("outside the grammar", |c| {
            !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '.')
        }),
        suffix in "[a-z0-9_]{0,8}",
    ) {
        let text = format!("{prefix}{bad}{suffix}");
        prop_assert!(CommandId::new(&text).is_err());
    }
}

// Readiness review (P2-R5, TEST-9): adversarial cases.

/// Parameters whose deserialiser panics, as a buggy hand-written `Deserialize` might.
#[derive(JsonSchema)]
struct PanickingParams {}

impl<'de> Deserialize<'de> for PanickingParams {
    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        panic!("the parameters' deserialiser panicked")
    }
}

/// Output whose serialiser panics.
struct PanickingOutput;

impl serde::Serialize for PanickingOutput {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        panic!("the output's serialiser panicked")
    }
}

struct BadParams;

impl Command<Doc> for BadParams {
    const ID: &'static str = "review.bad_params";
    const SUMMARY: &'static str = "Takes parameters that panic when read.";
    type Params = PanickingParams;
    type Output = ();
    type Error = TestError;

    fn run(&self, _: &mut Doc, _: PanickingParams) -> Result<Outcome<(), Doc>, TestError> {
        Ok(Outcome::unchanged(()))
    }
}

struct BadSerialise;

impl Command<Doc> for BadSerialise {
    const ID: &'static str = "review.bad_serialise";
    const SUMMARY: &'static str = "Appends w and returns output that panics when serialised.";
    type Params = NoParams;
    type Output = PanickingOutput;
    type Error = TestError;

    fn run(
        &self,
        context: &mut Doc,
        _: NoParams,
    ) -> Result<Outcome<PanickingOutput, Doc>, TestError> {
        context.text.push('w');
        Ok(Outcome::undoable(PanickingOutput, Truncate::new("w")))
    }
}

/// The test session with the review's commands registered as well.
fn review_session() -> Session<Doc> {
    let mut registry = Registry::new();
    registry.register(Append).unwrap();
    registry.register(Len).unwrap();
    registry.register(BadParams).unwrap();
    registry.register(BadSerialise).unwrap();
    Session::new(Doc::default(), registry)
}

// PRIN-7: a panic while the arguments are deserialised is inside the guard too.
#[test]
fn a_panicking_params_deserialiser_is_caught() {
    let mut s = review_session();
    append(&mut s, "a");
    let error = s.execute("review.bad_params", json!({})).unwrap_err();
    match error {
        CommandError::Panicked { command, message } => {
            assert_eq!(command.as_str(), "review.bad_params");
            assert_eq!(message, "the parameters' deserialiser panicked");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(s.undo_depth(), 0);
    append(&mut s, "b");
    assert_eq!(text(&s), "ab");
}

// PRIN-7: a panic while the output is serialised is caught; the change is not recorded, since
// the guard cannot tell how far the command got, and the history is cleared.
#[test]
fn a_panicking_output_serialiser_is_caught_and_clears_the_history() {
    let mut s = review_session();
    append(&mut s, "a");
    s.undo().unwrap();
    assert_eq!(s.redo_depth(), 1);
    let error = s.execute("review.bad_serialise", json!({})).unwrap_err();
    assert!(
        matches!(&error, CommandError::Panicked { message, .. }
            if message == "the output's serialiser panicked"),
        "{error:?}"
    );
    assert_eq!((s.undo_depth(), s.redo_depth()), (0, 0));
    assert_eq!(text(&s), "w");
    assert_eq!(s.execute("doc.len", json!({})).unwrap(), json!(1));
}

// The guard table: arguments that are not an object are refused for the built-ins as well, and
// leave the history alone.
#[test]
fn a_builtin_refuses_arguments_that_are_not_an_object() {
    let mut s = review_session();
    append(&mut s, "a");
    for id in BUILTIN_IDS {
        for params in [json!(null), json!([]), json!("x"), json!(0), json!(true)] {
            let error = s.execute(id, params.clone()).unwrap_err();
            assert!(
                matches!(&error, CommandError::ParamsNotObject { command } if command.as_str() == id),
                "{id} {params}: {error:?}"
            );
        }
        let error = s.execute(id, json!({"extra": 1})).unwrap_err();
        assert!(
            matches!(error, CommandError::InvalidParams { .. }),
            "{id}: {error:?}"
        );
    }
    assert_eq!((s.undo_depth(), s.redo_depth(), text(&s)), (1, 0, "a"));
}

// PRIN-3: `edit.undo` and `edit.redo` run through `execute` report the command they walked
// back and forth, and an empty history is an error, not a no-op.
#[test]
fn undo_and_redo_by_id_name_the_command_and_refuse_an_empty_history() {
    let mut s = review_session();
    assert!(matches!(
        s.execute("edit.undo", json!({})),
        Err(CommandError::NothingToUndo)
    ));
    assert!(matches!(
        s.execute("edit.redo", json!({})),
        Err(CommandError::NothingToRedo)
    ));
    append(&mut s, "abc");
    assert_eq!(
        s.execute("edit.undo", json!({})).unwrap(),
        json!({"command": "doc.append"})
    );
    assert_eq!(text(&s), "");
    // A read between undo and redo keeps the redo history.
    s.execute("doc.len", json!({})).unwrap();
    assert_eq!(
        s.execute("edit.redo", json!({})).unwrap(),
        json!({"command": "doc.append"})
    );
    assert_eq!(text(&s), "abc");
    assert!(matches!(
        s.execute("edit.redo", json!({})),
        Err(CommandError::NothingToRedo)
    ));
}

// MAP-28: `edit.repeat` runs the command of the last map edit again with its parameters, as a
// change of its own; a read or another command's change does not replace it, undo and redo keep
// it, and with no map edit made it is an error.
#[test]
fn repeat_runs_the_last_map_edit_again() {
    /// `doc.append` as a map edit.
    struct MapAppend;
    impl Command<Doc> for MapAppend {
        const ID: &'static str = "map.append";
        const SUMMARY: &'static str = "Appends text as a map edit.";
        type Params = AppendParams;
        type Output = usize;
        type Error = TestError;

        fn run(
            &self,
            context: &mut Doc,
            params: AppendParams,
        ) -> Result<Outcome<usize, Doc>, TestError> {
            Append.run(context, params)
        }
    }
    let mut registry = Registry::new();
    registry.register(Append).unwrap();
    registry.register(MapAppend).unwrap();
    registry.register(Len).unwrap();
    let mut s = Session::new(Doc::default(), registry);
    append(&mut s, "x");
    assert!(matches!(
        s.execute("edit.repeat", json!({})),
        Err(CommandError::NothingToRepeat)
    ));
    s.execute("map.append", json!({ "text": "ab" })).unwrap();
    s.execute("doc.len", json!({})).unwrap();
    append(&mut s, "y");
    let repeated = s.execute("edit.repeat", json!({})).unwrap();
    assert_eq!(repeated["command"], json!("map.append"));
    assert_eq!(text(&s), "xabyab");
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(text(&s), "xaby");
    s.execute("edit.repeat", json!({})).unwrap();
    assert_eq!(text(&s), "xabyab");
}

// Lookup by id is exact: case, a trailing dot, whitespace or a prefix name no command.
#[test]
fn lookup_is_exact() {
    let mut s = review_session();
    for id in [
        "Doc.append",
        "doc.append.",
        " doc.append",
        "doc.appen",
        "doc",
    ] {
        assert!(s.registry().get(id).is_none(), "{id}");
    }
    let error = s.execute("Doc.append", json!({"text": "x"})).unwrap_err();
    assert!(
        matches!(&error, CommandError::Unknown { id } if id == "Doc.append"),
        "{error:?}"
    );
    assert_eq!(text(&s), "");
}

// The id grammar's limits: one byte over MAX_ID_LEN, a multi-byte character that fits by
// characters but not by bytes, and segments starting with a digit or `_`.
#[test]
fn ids_just_past_the_limits_are_rejected() {
    let over = "a".repeat(MAX_ID_LEN + 1);
    assert_eq!(
        CommandId::new(&over),
        Err(IdError::TooLong {
            len: MAX_ID_LEN + 1
        })
    );
    let wide = format!("{}é", "a".repeat(MAX_ID_LEN - 1));
    assert_eq!(
        CommandId::new(&wide),
        Err(IdError::TooLong {
            len: MAX_ID_LEN + 1
        })
    );
    assert_eq!(
        CommandId::new("a.1b"),
        Err(IdError::BadSegmentStart { found: '1' })
    );
    assert_eq!(
        CommandId::new("_a"),
        Err(IdError::BadSegmentStart { found: '_' })
    );
    assert_eq!(CommandId::new("a."), Err(IdError::EmptySegment));
    assert_eq!(CommandId::new("."), Err(IdError::EmptySegment));
}

// The reference: a command whose id is `commands` shares the anchor of `# Commands`, so its row
// links to `commands-1`.
#[test]
fn a_command_named_commands_links_past_the_title() {
    struct Named;
    impl Command<Doc> for Named {
        const ID: &'static str = "commands";
        const SUMMARY: &'static str = "Shares the title's anchor.";
        type Params = NoParams;
        type Output = ();
        type Error = TestError;
        fn run(&self, _: &mut Doc, _: NoParams) -> Result<Outcome<(), Doc>, TestError> {
            Ok(Outcome::unchanged(()))
        }
    }
    let mut registry = Registry::<Doc>::new();
    registry.register(Named).unwrap();
    let markdown = registry.markdown();
    assert!(
        markdown.contains("| [`commands`](#commands-1) |"),
        "{markdown}"
    );
    assert!(
        markdown.contains("| [`commands.list`](#commandslist) |"),
        "{markdown}"
    );
}

/// One step of a session in the history property.
#[derive(Clone, Debug)]
enum Op {
    Append(String),
    Read,
    Undo,
    Redo,
}

const fn assert_send<T: Send>() {}
const fn assert_sync<T: Sync>() {}

// PRIN-3: a registry is shared between threads and a session over a `Send` context moves to
// the thread an agent, MCP or ACP server runs on (README, "Threads"). Checked when the test
// compiles: without the bounds it is a type error.
#[test]
fn a_registry_is_send_and_sync_and_a_session_over_a_send_context_is_send() {
    assert_send::<Registry<Doc>>();
    assert_sync::<Registry<Doc>>();
    assert_send::<Session<Doc>>();
}

// PRIN-3 (P2-R5 re-review): a session moved to another thread runs, undoes and redoes there,
// and one registry is read from several threads at once.
#[test]
fn a_session_runs_on_another_thread_and_a_registry_is_shared() {
    let mut session = session(&SessionSpec { text: "a" });
    let session = std::thread::spawn(move || {
        session
            .execute("doc.append", json!({ "text": "bc" }))
            .unwrap();
        session.undo().unwrap();
        session.redo().unwrap();
        session
    })
    .join()
    .unwrap();
    assert_eq!(session.context().text, "abc");
    let registry = session.registry();
    let ids: Vec<Vec<String>> = std::thread::scope(|scope| {
        // Every reader is started before the first is joined.
        let mut readers = Vec::new();
        readers.extend((0..4).map(|_| {
            scope.spawn(|| {
                registry
                    .commands()
                    .map(|c| c.id().as_str().to_owned())
                    .collect::<Vec<_>>()
            })
        }));
        readers.into_iter().map(|r| r.join().unwrap()).collect()
    });
    assert!(ids.iter().all(|list| list == &ids[0]));
    assert!(ids[0].iter().any(|id| id == "doc.append"));
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        "[a-z]{0,3}".prop_map(Op::Append),
        Just(Op::Read),
        Just(Op::Undo),
        Just(Op::Redo),
    ]
}

proptest! {
    // TEST-4, PRIN-3: the session's history behaves as two stacks of changes. After any run of
    // changes, reads, undos and redos, the text is the model's, both depths are the model's,
    // and an undo or redo with an empty stack is an error that changes nothing.
    #[test]
    fn the_history_matches_a_two_stack_model(ops in proptest::collection::vec(op(), 0..40)) {
        let mut s = session(&SessionSpec::default());
        let mut done: Vec<String> = Vec::new();
        let mut undone: Vec<String> = Vec::new();
        for op in ops {
            match op {
                Op::Append(text) => {
                    append(&mut s, &text);
                    done.push(text);
                    undone.clear();
                }
                Op::Read => {
                    s.execute("doc.len", json!({})).unwrap();
                }
                Op::Undo => match done.pop() {
                    Some(text) => {
                        let command = s.undo().unwrap();
                        prop_assert_eq!(command.as_str(), "doc.append");
                        undone.push(text);
                    }
                    None => prop_assert!(matches!(s.undo(), Err(CommandError::NothingToUndo))),
                },
                Op::Redo => match undone.pop() {
                    Some(text) => {
                        let command = s.redo().unwrap();
                        prop_assert_eq!(command.as_str(), "doc.append");
                        done.push(text);
                    }
                    None => prop_assert!(matches!(s.redo(), Err(CommandError::NothingToRedo))),
                },
            }
            prop_assert_eq!(text(&s), done.concat());
            prop_assert_eq!((s.undo_depth(), s.redo_depth()), (done.len(), undone.len()));
        }
    }
}

// No spec statement: UI-21, #971: a command is named on the command line by its id, by its
// name after the last dot, or by what either starts with; several are a choice to narrow
#[test]
fn the_command_line_names_a_command_by_its_id_its_name_or_a_start() {
    let session = session(&SessionSpec::default());
    let registry = session.registry();
    let ids = |typed: &str| -> Vec<String> {
        registry
            .named(typed)
            .into_iter()
            .map(|info| info.id().as_str().to_owned())
            .collect()
    };
    assert_eq!(ids("doc.len"), ["doc.len"]);
    assert_eq!(ids(" len "), ["doc.len"]);
    assert_eq!(ids("undo"), ["edit.undo"]);
    assert_eq!(ids("app"), ["doc.append"]);
    assert!(ids("doc.").len() > 1, "a start many share names them all");
    assert!(ids("nosuch").is_empty());
    assert!(ids("").is_empty());
    // L-44: a `/` before the name is no part of it
    assert_eq!(ids("/undo"), ["edit.undo"]);
    assert_eq!(ids(" / doc.len"), ["doc.len"]);
    assert!(ids("/").is_empty());
}

// No spec statement: L-44: the commands offered for what is typed are those it names first,
// then those whose summary or id it matches as the palette does, each once; nothing typed, or
// `/` alone, offers every command; and a line entered with a `/` runs as without it, while a
// parameter's value keeps its own
#[test]
fn the_command_line_lists_what_it_offers() {
    use crate::line::{CommandLine, Entered};
    let session = session(&SessionSpec::default());
    let registry = session.registry();
    let ids = |typed: &str| -> Vec<&str> {
        registry
            .listed(typed)
            .into_iter()
            .map(|info| info.id().as_str())
            .collect()
    };
    let all: Vec<&str> = registry.commands().map(|info| info.id().as_str()).collect();
    assert_eq!(ids(""), all);
    assert_eq!(ids("/"), all);
    assert_eq!(ids("/undo").first(), Some(&"edit.undo"));
    // A name's start first, then what only the palette's search finds.
    let offered = ids("app");
    assert_eq!(offered.first(), Some(&"doc.append"));
    let mut once = offered.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), offered.len(), "each command once: {offered:?}");
    assert!(ids("zzzz").is_empty());

    let mut line = CommandLine::new();
    assert!(matches!(
        line.enter(registry, "/edit.undo"),
        Entered::Run { id, .. } if id == "edit.undo"
    ));
    assert_eq!(line.enter(registry, "/"), Entered::Nothing);
    // One slash is taken off, not two: `//undo` names nothing, and offers what `/undo` is
    // found in by the search alone.
    assert!(registry.named("//undo").is_empty());
    assert_eq!(
        line.enter(registry, "//edit.undo"),
        Entered::Unknown("/edit.undo".to_owned())
    );
    assert_eq!(line.history(), ["edit.undo"], "kept as the name alone");
}

// No spec statement: UI-21, #971: the command line asks for each parameter in turn from the
// command's schema, asks again for a value that is none, and makes the command and its
// parameter object; a command with no parameter runs at once, and what was typed is kept
#[test]
fn the_command_line_asks_for_each_parameter_in_turn() {
    use crate::line::{CommandLine, Entered};
    use crate::params::ParamError;
    let session = session(&SessionSpec::default());
    let registry = session.registry();
    let mut line = CommandLine::new();
    assert_eq!(line.enter(registry, ""), Entered::Nothing);
    assert_eq!(
        line.enter(registry, "nosuch"),
        Entered::Unknown("nosuch".to_owned())
    );
    assert!(matches!(line.enter(registry, "doc."), Entered::Ambiguous(ids) if ids.len() > 1));
    assert_eq!(
        line.enter(registry, "len"),
        Entered::Run {
            id: "doc.len".to_owned(),
            params: json!({}),
        }
    );
    let Entered::Ask(prompt) = line.enter(registry, "append") else {
        panic!("append asks for its text");
    };
    assert_eq!(
        (
            prompt.command.as_str(),
            prompt.field.name.as_str(),
            prompt.place
        ),
        ("doc.append", "text", (1, 1))
    );
    assert_eq!(line.prompt(), Some(prompt));
    assert_eq!(
        line.enter(registry, ""),
        Entered::Refused(ParamError::Missing("text".to_owned()))
    );
    assert_eq!(
        line.enter(registry, "hi there"),
        Entered::Run {
            id: "doc.append".to_owned(),
            params: json!({ "text": "hi there" }),
        }
    );
    assert_eq!(line.prompt(), None);
    assert!(matches!(line.enter(registry, "doc.flaky"), Entered::Ask(_)));
    assert_eq!(
        line.enter(registry, "twice"),
        Entered::Refused(ParamError::NotInteger("fails".to_owned()))
    );
    assert_eq!(
        line.enter(registry, "2"),
        Entered::Run {
            id: "doc.flaky".to_owned(),
            params: json!({ "fails": 2 }),
        }
    );
    // A command given up asks for nothing more, and the next line names a command again.
    assert!(matches!(line.enter(registry, "append"), Entered::Ask(_)));
    line.cancel();
    assert_eq!(line.prompt(), None);
    // Only the lines that named a command are kept, not a value or a name that was none.
    assert_eq!(line.history(), ["len", "append", "doc.flaky", "append"]);
    assert_eq!(line.completions(registry, &mut (), "app"), ["doc.append"]);
}
