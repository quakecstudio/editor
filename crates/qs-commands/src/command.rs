// SPDX-License-Identifier: GPL-3.0-or-later

//! What a command is: the trait a command implements, what it returns and how it is undone.

use std::error::Error;

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::params::ValueSource;

/// A command's own failure, or an undo step's, boxed so one registry holds commands with
/// different error types.
pub type BoxError = Box<dyn Error + Send + Sync + 'static>;

/// Whether a command only reads or may also change something: the project's files, the open
/// map, the running game, the window. A caller that must not change anything, such as an MCP
/// server started read-only, runs only the commands that read, and an MCP client is told
/// which they are (MCP 2026-07-28, `ToolAnnotations.readOnlyHint`: "If true, the tool does
/// not modify its environment.").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// It changes nothing: it answers from what is there.
    Read,
    /// It may change something. What a command is taken for when it does not say.
    #[default]
    Write,
}

/// A state a command can run only in (UI-25), as the IntelliJ Platform's `AnAction.update()`
/// disables an action while no project is open: the context says whether it is met now
/// ([`Preconditions`]), and a command with an unmet precondition is shown disabled with the
/// reason, and refused with it, never run to fail.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Precondition {
    /// A project open.
    Project,
    /// A map open in the map editor.
    Map,
    /// The game running.
    Game,
    /// The game running and paused.
    PausedGame,
    /// The game running on the open project's program, whose source the debugger and a
    /// reload read: not a game played from its install (L-247).
    ProjectGame,
}

impl Precondition {
    /// What it asks for, as it reads after "needs".
    #[must_use]
    pub const fn what(self) -> &'static str {
        match self {
            Self::Project => "an open project",
            Self::Map => "an open map",
            Self::Game => "the game running",
            Self::PausedGame => "the game paused",
            Self::ProjectGame => "the open project's game running",
        }
    }

    /// How to meet it: the button a person presses, and the command a caller with no button,
    /// the CLI, the agent or an MCP client, runs.
    #[must_use]
    pub const fn how(self) -> &'static str {
        match self {
            Self::Project => "open a folder or create a new project (project.open, project.new)",
            Self::Map => "open or create a map (map.open, map.new)",
            Self::Game => "press Play (preview.play)",
            Self::PausedGame => "pause the game (preview.pause)",
            Self::ProjectGame => "open the game's project and press Play (preview.play)",
        }
    }

    /// The sentence every surface shows for it: "Needs {what}: {how}."
    #[must_use]
    pub fn sentence(self) -> String {
        format!("Needs {}: {}.", self.what(), self.how())
    }

    /// A command's description for a caller that sees it as a tool, the agent's model or an
    /// MCP client: `summary`, then the sentence of each of `preconditions`, so the caller
    /// knows before calling what the command needs.
    #[must_use]
    pub fn describe(summary: &str, preconditions: &[Self]) -> String {
        preconditions
            .iter()
            .fold(summary.to_owned(), |description, precondition| {
                format!("{description} {}", precondition.sentence())
            })
    }
}

/// A context that says which [`Precondition`]s are met now. Every context answers for itself,
/// so one that holds a project cannot forget to say so; one with no project, map or game, such
/// as the settings', meets none.
pub trait Preconditions {
    /// Whether `precondition` is met now.
    fn is_met(&self, precondition: Precondition) -> bool;
}

/// A session with no state of its own, whose commands, such as the agent's reference, need none.
impl Preconditions for () {
    fn is_met(&self, _: Precondition) -> bool {
        false
    }
}

/// One action a person, the CLI, the agent or MCP can run (PRIN-3).
///
/// A command works on a context `C`, the state the session owns: an editor workspace, the
/// app's window layout, a test fixture. A command that only works with part of a context is
/// generic over it, `impl<C: HasDocument> Command<C> for Insert`, so one command serves every
/// context that has that part.
///
/// The parameters are a Rust type, so the registry derives their JSON Schema from it and every
/// caller's arguments are checked against it by deserialising them before [`Command::run`]
/// sees them. They must be a JSON object, as MCP requires of a tool's `inputSchema`; a command
/// with no parameters uses [`NoParams`].
///
/// A command is `Send + Sync` so a session can move to, or be shared with, the thread the
/// agent, MCP or ACP server runs on. It keeps no mutable state of its own: everything a run
/// changes is in the context, where the undo history and the guard can see it. A panic resets
/// the history, not a command's private state.
pub trait Command<C>: Send + Sync + 'static {
    /// The stable id, a [`crate::CommandId`]: callers and saved keybindings name the command
    /// by it, so it never changes once shipped.
    const ID: &'static str;

    /// One sentence saying what the command does, shown in the palette, `commands.list`, the
    /// generated reference and as the agent tool's description.
    const SUMMARY: &'static str;

    /// Whether the command only reads. A command that does not say may write, so that one
    /// nobody classified is never run where nothing may change.
    const ACCESS: Access = Access::Write;

    /// The states it can run only in (UI-25), checked by the session before the command sees
    /// its parameters. A command that runs anywhere has none.
    const PRECONDITIONS: &'static [Precondition] = &[];

    /// The parameters, by name, whose paths the command only reads, though it writes
    /// elsewhere: `texture.import` reads its `png_path` and writes the project's WAD. A name
    /// is matched at any depth of the parameters. The registry marks each in the schema under
    /// [`crate::params::PATH_USE_KEY`], and an MCP server holds such a path to its read roots.
    /// A path parameter not named may be written, as [`Command::ACCESS`] says.
    const READS: &'static [&'static str] = &[];

    /// Where the values of each parameter that takes a name of something in the workspace
    /// come from (L-119), by the parameter's name: the line and the palette offer them, and
    /// the registry writes each into the parameter's schema under
    /// [`crate::params::SOURCE_KEY`]. A command whose parameters take no such names has none.
    const SOURCES: &'static [(&'static str, ValueSource)] = &[];

    /// The parameters. Doc comments on the type and its fields become the schema's
    /// descriptions.
    type Params: DeserializeOwned + JsonSchema;

    /// What the command returns to its caller, serialised as JSON.
    type Output: Serialize;

    /// The command's own failure.
    type Error: Error + Send + Sync + 'static;

    /// Runs the command on `context`.
    ///
    /// # Errors
    ///
    /// The command's own error. A command that fails leaves `context` as it found it, so the
    /// session's undo history still matches the context.
    fn run(
        &self,
        context: &mut C,
        params: Self::Params,
    ) -> Result<Outcome<Self::Output, C>, Self::Error>;
}

/// The parameters of a command that takes none: the empty JSON object `{}`, and nothing else.
/// Its schema is the one MCP recommends for a tool with no parameters,
/// `{ "type": "object", "additionalProperties": false }` (MCP 2026-07-28, Tools, Tool).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    title = "No parameters",
    description = "The command takes no parameters: pass the empty object {}."
)]
pub struct NoParams {}

/// What a command that ran returns: its output, and how to undo what it changed.
pub struct Outcome<O, C> {
    output: O,
    effect: Effect<C>,
}

impl<O, C> Outcome<O, C> {
    /// A command that read `context` and changed nothing: undo has nothing to do for it.
    pub const fn unchanged(output: O) -> Self {
        Self {
            output,
            effect: Effect::Unchanged,
        }
    }

    /// A command whose change is not one of the edits undo walks back through, such as showing
    /// a panel: like [`Outcome::unchanged`], it leaves the undo and redo history as they are.
    pub const fn outside_history(output: O) -> Self {
        Self {
            output,
            effect: Effect::Unchanged,
        }
    }

    /// A command that changed `context`; `step` undoes and redoes the change.
    pub fn undoable(output: O, step: impl UndoStep<C>) -> Self {
        Self {
            output,
            effect: Effect::Undoable(Box::new(step)),
        }
    }

    pub(crate) fn into_parts(self) -> (O, Effect<C>) {
        (self.output, self.effect)
    }
}

/// Whether a command changed its context, and if so the step that undoes it.
pub(crate) enum Effect<C> {
    Unchanged,
    Undoable(Box<dyn UndoStep<C>>),
}

/// How to take back one command's change and make it again (PRIN-3).
///
/// The session calls [`UndoStep::undo`] and [`UndoStep::redo`] alternately, starting with
/// `undo`, each on the context as the other left it.
///
/// A step is `Send` so the session holding it can move between threads.
pub trait UndoStep<C>: Send + 'static {
    /// Takes the change back.
    ///
    /// # Errors
    ///
    /// Why it could not. A step that fails leaves the context as it found it, and stays next
    /// in line to be undone.
    fn undo(&mut self, context: &mut C) -> Result<(), BoxError>;

    /// Makes the change again after [`UndoStep::undo`].
    ///
    /// # Errors
    ///
    /// Why it could not. A step that fails leaves the context as it found it, and stays next
    /// in line to be redone.
    fn redo(&mut self, context: &mut C) -> Result<(), BoxError>;

    /// Whether what it changed has been closed, so that it can never be taken back or made again.
    /// The session then drops it (ADR-0035).
    fn is_over(&self, _context: &mut C) -> bool {
        false
    }
}
