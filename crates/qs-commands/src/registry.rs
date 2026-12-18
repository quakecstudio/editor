// SPDX-License-Identifier: GPL-3.0-or-later

//! The registry: every command by id, with its parameter schema.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;
use serde_json::Value;

use crate::builtin::Builtin;
use crate::command::{Access, Command, Effect, Precondition};
use crate::error::{CommandError, RegisterError};
use crate::id::CommandId;
use crate::params::{PATH_USE_KEY, READ_PATH, SOURCE_KEY};

/// What the registry tells callers about one command: the `commands.list` entry, the palette
/// row and the MCP tool definition.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CommandInfo {
    id: CommandId,
    summary: &'static str,
    params: Value,
    access: Access,
    /// The states it can run only in (UI-25).
    preconditions: &'static [Precondition],
}

impl CommandInfo {
    pub(crate) const fn new(
        id: CommandId,
        summary: &'static str,
        params: Value,
        access: Access,
        preconditions: &'static [Precondition],
    ) -> Self {
        Self {
            id,
            summary,
            params,
            access,
            preconditions,
        }
    }

    /// The states it can run only in (UI-25); none when it runs anywhere.
    #[must_use]
    pub const fn preconditions(&self) -> &'static [Precondition] {
        self.preconditions
    }

    /// Whether it only reads.
    #[must_use]
    pub const fn access(&self) -> Access {
        self.access
    }

    /// The command's stable id.
    #[must_use]
    pub const fn id(&self) -> &CommandId {
        &self.id
    }

    /// One sentence saying what it does.
    #[must_use]
    pub const fn summary(&self) -> &'static str {
        self.summary
    }

    /// The JSON Schema (2020-12) of its parameters, always of `"type": "object"`.
    #[must_use]
    pub const fn params(&self) -> &Value {
        &self.params
    }
}

/// A command with its type erased, so commands with different parameter, output and error
/// types share one registry. Implemented for every [`Command`].
///
/// It is `Send + Sync`, as [`Command`] is, so a [`Registry`] is `Send + Sync` and a session
/// over a `Send` context is `Send`.
pub(crate) trait ErasedCommand<C>: Send + Sync {
    /// Deserialises `params`, runs the command and serialises its output.
    fn invoke(
        &self,
        id: &CommandId,
        context: &mut C,
        params: Value,
    ) -> Result<Invoked<C>, CommandError>;
}

/// What a command that ran returned: its output as JSON, if it serialised, and its effect.
/// The effect is kept apart from the output's `Result`, so a change stays undoable when only
/// the output fails to serialise.
pub(crate) struct Invoked<C> {
    pub(crate) output: Result<Value, serde_json::Error>,
    pub(crate) effect: Effect<C>,
}

impl<C, T: Command<C>> ErasedCommand<C> for T {
    fn invoke(
        &self,
        id: &CommandId,
        context: &mut C,
        params: Value,
    ) -> Result<Invoked<C>, CommandError> {
        let params =
            serde_json::from_value(params).map_err(|error| CommandError::InvalidParams {
                command: id.clone(),
                error,
            })?;
        let outcome = self
            .run(context, params)
            .map_err(|error| CommandError::Failed {
                command: id.clone(),
                error: Box::new(error),
            })?;
        let (output, effect) = outcome.into_parts();
        Ok(Invoked {
            output: serde_json::to_value(output),
            effect,
        })
    }
}

/// Who carries out a command.
pub(crate) enum Handler<C> {
    /// One of the session's own commands, which work on the session rather than the context.
    Builtin(Builtin),
    /// A registered command.
    Command(Box<dyn ErasedCommand<C>>),
}

pub(crate) struct Entry<C> {
    pub(crate) info: CommandInfo,
    pub(crate) handler: Handler<C>,
}

/// Every command a session can run, keyed by id (PRIN-3).
///
/// A new registry holds the built-in commands (`BUILTIN_IDS`); [`Registry::register`]
/// adds the rest. Listing is in id order, so the generated reference and `commands.list` are
/// stable.
pub struct Registry<C> {
    entries: BTreeMap<CommandId, Entry<C>>,
}

impl<C: 'static> Registry<C> {
    /// A registry holding only the built-in commands.
    #[must_use]
    pub fn new() -> Self {
        let mut entries = BTreeMap::new();
        for builtin in Builtin::ALL {
            let info = builtin.info();
            entries.insert(
                info.id.clone(),
                Entry {
                    info,
                    handler: Handler::Builtin(builtin),
                },
            );
        }
        Self { entries }
    }

    /// Adds `command`.
    ///
    /// # Errors
    ///
    /// [`RegisterError`] when its id is malformed or taken, or its parameters are not a JSON
    /// object. The registry is unchanged.
    pub fn register<T: Command<C>>(&mut self, command: T) -> Result<(), RegisterError> {
        let id =
            CommandId::new(T::ID).map_err(|error| RegisterError::InvalidId { id: T::ID, error })?;
        if self.entries.contains_key(&id) {
            return Err(RegisterError::Duplicate(id));
        }
        let mut params = schema_of::<T::Params>();
        if params.get("type").and_then(Value::as_str) != Some("object") {
            return Err(RegisterError::ParamsNotObject(id));
        }
        for &(param, source) in T::SOURCES {
            let Some(Value::Object(property)) = params
                .get_mut("properties")
                .and_then(|properties| properties.get_mut(param))
            else {
                return Err(RegisterError::UnknownSourceParam { id, param });
            };
            property.insert(
                SOURCE_KEY.to_owned(),
                Value::String(source.keyword().to_owned()),
            );
        }
        for &param in T::READS {
            if !mark_read(&mut params, param) {
                return Err(RegisterError::UnknownReadParam { id, param });
            }
        }
        let info = CommandInfo::new(id.clone(), T::SUMMARY, params, T::ACCESS, T::PRECONDITIONS);
        self.entries.insert(
            id,
            Entry {
                info,
                handler: Handler::Command(Box::new(command)),
            },
        );
        Ok(())
    }

    /// Every command, in id order.
    pub fn commands(&self) -> impl Iterator<Item = &CommandInfo> {
        self.entries.values().map(|entry| &entry.info)
    }

    /// The command with id `id`, if there is one.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&CommandInfo> {
        self.entries.get(id).map(|entry| &entry.info)
    }

    pub(crate) fn entry(&self, id: &str) -> Option<&Entry<C>> {
        self.entries.get(id)
    }

    /// The command reference, `docs/commands.md`: every command's id, summary and parameter
    /// schema, in id order.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut out = String::from(
            "<!-- Generated by `cargo xtask commands` from the qs-commands registry. \
             Do not edit by hand. -->\n\n\
             # Commands\n\n\
             Every command in QuakeC Studio's command registry (PRIN-3): the one list behind the \
             menus, keystrokes, command palette, CLI, agent tools and MCP tools. The app runs \
             every one; `quakec-ide run` and `quakec-ide mcp` run every one but the window's \
             own, the settings' and the layout's, which run in the app or over \
             `quakec-ide mcp --connect`. Each command \
             has a stable id and takes one JSON object as its parameters, described by the \
             JSON Schema (2020-12) below. Commands that change state can be undone with \
             `edit.undo`.\n\n\
             | Command | Summary |\n| --- | --- |\n",
        );
        // The heading `# Commands` already has the anchor `commands`.
        let mut anchors = Anchors::new(["commands"]);
        for info in self.commands() {
            let cell = info.summary.replace('|', "\\|").replace('\n', " ");
            _ = writeln!(
                out,
                "| [`{}`](#{}) | {cell} |",
                info.id,
                anchors.next(info.id.as_str())
            );
        }
        for info in self.commands() {
            // Serialising a `Value` cannot fail.
            let schema = serde_json::to_string_pretty(&info.params).unwrap_or_default();
            _ = write!(out, "\n## `{}`\n\n{}\n\n", info.id, info.summary);
            for precondition in info.preconditions {
                _ = writeln!(out, "{}\n", precondition.sentence());
            }
            _ = writeln!(out, "Parameters:\n\n```json\n{schema}\n```");
        }
        out
    }
}

impl<C: 'static> Default for Registry<C> {
    fn default() -> Self {
        Self::new()
    }
}

/// The JSON Schema of `T` as a JSON value.
pub(crate) fn schema_of<T: schemars::JsonSchema>() -> Value {
    schemars::schema_for!(T).to_value()
}

/// The anchors GitHub gives a document's headings, in order: the heading text lowercased with
/// punctuation other than `-` and `_` dropped (an id is lowercase already, so only its `.`
/// goes), and `-1`, `-2` and so on after a text an earlier heading already had.
struct Anchors {
    seen: BTreeMap<String, usize>,
}

impl Anchors {
    /// Anchors for the headings after those with the texts `earlier`.
    fn new<const N: usize>(earlier: [&str; N]) -> Self {
        let mut anchors = Self {
            seen: BTreeMap::new(),
        };
        for text in earlier {
            anchors.next(text);
        }
        anchors
    }

    /// The anchor of the next heading, `` ## `id` ``.
    fn next(&mut self, id: &str) -> String {
        let base: String = id.chars().filter(|&c| c != '.').collect();
        let count = self.seen.entry(base.clone()).or_insert(0);
        let anchor = match *count {
            0 => base,
            n => format!("{base}-{n}"),
        };
        *count = count.saturating_add(1);
        anchor
    }
}

/// Marks every property named `param` in `schema`, at any depth, as a path the command only
/// reads; whether there was one.
fn mark_read(schema: &mut Value, param: &str) -> bool {
    let mut marked = false;
    match schema {
        Value::Object(object) => {
            if let Some(Value::Object(properties)) = object.get_mut("properties")
                && let Some(Value::Object(property)) = properties.get_mut(param)
            {
                property.insert(PATH_USE_KEY.to_owned(), Value::String(READ_PATH.to_owned()));
                marked = true;
            }
            for inner in object.values_mut() {
                marked |= mark_read(inner, param);
            }
        }
        Value::Array(items) => {
            for item in items {
                marked |= mark_read(item, param);
            }
        }
        _ => {}
    }
    marked
}
