// SPDX-License-Identifier: GPL-3.0-or-later

//! The session: a context, the registry that works on it, the undo history and the guard.

use std::mem;
use std::panic::{self, AssertUnwindSafe};

use serde_json::Value;

use crate::builtin::{Builtin, HistoryOutput, RepeatOutput};
use crate::command::{Effect, NoParams, Precondition, Preconditions, UndoStep};
use crate::error::CommandError;
use crate::id::CommandId;
use crate::params::{Field, Offers, SourceValues};
use crate::registry::{CommandInfo, Handler, Invoked, Registry};

/// One change in the undo history: the command that made it and the step that undoes it.
struct Change<C> {
    command: CommandId,
    step: Box<dyn UndoStep<C>>,
}

/// Which way through the undo history a step goes.
#[derive(Clone, Copy)]
enum Direction {
    Undo,
    Redo,
}

/// A context with the registry that works on it and its undo history.
///
/// Every change to the context goes through [`Session::execute`], so the context is reachable
/// only for reading ([`Session::context`]) and every change is in the history.
///
/// **The guard (PRIN-7).** Every command, undo and redo runs inside
/// [`std::panic::catch_unwind`]. A panic becomes [`CommandError::Panicked`] and the session
/// carries on. The guard cannot know how much of its change the panicking code made, so it
/// clears the undo history, whose steps may no longer match the context. This relies on the
/// workspace's `panic = "unwind"` in every profile (docs/conventions.md, CONV-6); the crate
/// does not compile with `panic = "abort"`. Panics stay denied by lint: the guard is the last
/// line of defence, not a way to report errors.
pub struct Session<C> {
    context: C,
    registry: Registry<C>,
    undo: Vec<Change<C>>,
    redo: Vec<Change<C>>,
    /// The command of the last map edit made and its parameters, for `edit.repeat`; undo and
    /// redo leave it.
    last: Option<(CommandId, Value)>,
}

impl<C: Preconditions + 'static> Session<C> {
    /// A session over `context` running the commands of `registry`, with an empty history.
    #[must_use]
    pub const fn new(context: C, registry: Registry<C>) -> Self {
        Self {
            context,
            registry,
            undo: Vec::new(),
            redo: Vec::new(),
            last: None,
        }
    }

    /// The context, for reading.
    #[must_use]
    pub const fn context(&self) -> &C {
        &self.context
    }

    /// The commands this session runs.
    #[must_use]
    pub const fn registry(&self) -> &Registry<C> {
        &self.registry
    }

    /// The first precondition of `info`'s command not met now (UI-25), or `None` when it can
    /// run: what the palette, the command line and a key show as the reason it is
    /// disabled, and what [`Session::execute`] refuses it with.
    #[must_use]
    pub fn unmet_precondition(&self, info: &CommandInfo) -> Option<Precondition> {
        info.preconditions()
            .iter()
            .copied()
            .find(|precondition| !self.context.is_met(*precondition))
    }

    /// The values offered for `field` (L-119): its choices, or what the context holds of its
    /// source now. Answering may fill the context's caches, as reading the project's classes
    /// does, but changes nothing a command or undo sees.
    pub fn offers(&mut self, field: &Field) -> Offers
    where
        C: SourceValues,
    {
        field.offers(&mut self.context)
    }

    /// How many changes [`Session::undo`] can take back.
    #[must_use]
    pub const fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// How many undone changes [`Session::redo`] can make again.
    #[must_use]
    pub const fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    /// Runs the command `id` with the JSON object `params`, inside the guard, and returns its
    /// output as JSON.
    ///
    /// A command that changes the context goes on the undo history and empties the redo
    /// history.
    ///
    /// # Errors
    ///
    /// [`CommandError`] for an unknown id, a precondition not met
    /// ([`CommandError::PreconditionUnmet`], before the arguments are read), arguments that do
    /// not match the schema, the command's own failure, output that is not JSON, a panic, and
    /// for the built-ins
    /// `edit.undo` and `edit.redo` the errors of [`Session::undo`] and [`Session::redo`], and
    /// for `edit.repeat` [`CommandError::NothingToRepeat`] or the repeated command's error.
    pub fn execute(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        let Some(entry) = self.registry.entry(id) else {
            return Err(CommandError::Unknown { id: id.to_owned() });
        };
        let command = entry.info.id().clone();
        if let Some(precondition) = self.unmet_precondition(&entry.info) {
            return Err(CommandError::PreconditionUnmet {
                command,
                precondition,
            });
        }
        // A derived `Deserialize` for a struct also accepts a JSON array, binding its items to
        // the fields in order, so the object the schema promises is checked here.
        if !params.is_object() {
            return Err(CommandError::ParamsNotObject { command });
        }
        let builtin = match &entry.handler {
            Handler::Builtin(builtin) => *builtin,
            Handler::Command(handler) => {
                let context = &mut self.context;
                let kept = repeatable(command.as_str()).then(|| params.clone());
                let invoked = guard(|| handler.invoke(&command, context, params));
                return self.record(command, kept, invoked);
            }
        };
        let NoParams {} =
            serde_json::from_value(params).map_err(|error| CommandError::InvalidParams {
                command: command.clone(),
                error,
            })?;
        let output = match builtin {
            Builtin::List => serde_json::to_value(self.registry.commands().collect::<Vec<_>>()),
            Builtin::Undo => serde_json::to_value(HistoryOutput {
                command: &self.undo()?,
            }),
            Builtin::Redo => serde_json::to_value(HistoryOutput {
                command: &self.redo()?,
            }),
            Builtin::Repeat => {
                let (id, params) = self.last.clone().ok_or(CommandError::NothingToRepeat)?;
                let output = self.execute(id.as_str(), params)?;
                serde_json::to_value(RepeatOutput {
                    command: &id,
                    output,
                })
            }
        };
        output.map_err(|error| CommandError::Output { command, error })
    }

    /// Takes back the most recent change that has not been undone, inside the guard, and
    /// returns the command that made it.
    ///
    /// # Errors
    ///
    /// [`CommandError::NothingToUndo`], [`CommandError::UndoFailed`] (the change stays next to
    /// undo) or [`CommandError::Panicked`] (the history is cleared).
    pub fn undo(&mut self) -> Result<CommandId, CommandError> {
        self.step(Direction::Undo)
    }

    /// Makes the most recently undone change again, inside the guard, and returns the command
    /// that made it.
    ///
    /// # Errors
    ///
    /// [`CommandError::NothingToRedo`], [`CommandError::RedoFailed`] (the change stays next to
    /// redo) or [`CommandError::Panicked`] (the history is cleared).
    pub fn redo(&mut self) -> Result<CommandId, CommandError> {
        self.step(Direction::Redo)
    }

    /// Moves one change from one end of the history to the other, running its step.
    fn step(&mut self, direction: Direction) -> Result<CommandId, CommandError> {
        let (from, to) = match direction {
            Direction::Undo => (&mut self.undo, &mut self.redo),
            Direction::Redo => (&mut self.redo, &mut self.undo),
        };
        let Some(mut change) = from.pop() else {
            return Err(match direction {
                Direction::Undo => CommandError::NothingToUndo,
                Direction::Redo => CommandError::NothingToRedo,
            });
        };
        let context = &mut self.context;
        let step = &mut change.step;
        let ran = guard(|| match direction {
            Direction::Undo => step.undo(context),
            Direction::Redo => step.redo(context),
        });
        let command = change.command.clone();
        match ran {
            Ok(Ok(())) => {
                to.push(change);
                Ok(command)
            }
            Ok(Err(error)) => {
                from.push(change);
                Err(match direction {
                    Direction::Undo => CommandError::UndoFailed { command, error },
                    Direction::Redo => CommandError::RedoFailed { command, error },
                })
            }
            Err(message) => {
                discard(change);
                discard(mem::take(from));
                discard(mem::take(to));
                Err(panicked(command, message))
            }
        }
    }

    /// Drops the changes to what the last command closed.
    fn drop_over(&mut self) {
        for history in [&mut self.undo, &mut self.redo] {
            let context = &mut self.context;
            let over = history.extract_if(.., |change| {
                guard(|| change.step.is_over(context)).unwrap_or(true)
            });
            discard(over.collect::<Vec<_>>());
        }
    }

    /// Turns what a guarded command did into its result, recording its change.
    fn record(
        &mut self,
        command: CommandId,
        params: Option<Value>,
        invoked: Result<Result<Invoked<C>, CommandError>, String>,
    ) -> Result<Value, CommandError> {
        match invoked {
            Ok(Ok(Invoked { output, effect })) => {
                match effect {
                    Effect::Unchanged => {}
                    Effect::Undoable(step) => {
                        if let Some(params) = params {
                            self.last = Some((command.clone(), params));
                        }
                        discard(mem::take(&mut self.redo));
                        self.undo.push(Change {
                            command: command.clone(),
                            step,
                        });
                    }
                }
                self.drop_over();
                output.map_err(|error| CommandError::Output { command, error })
            }
            Ok(Err(error)) => Err(error),
            Err(message) => {
                discard(mem::take(&mut self.undo));
                discard(mem::take(&mut self.redo));
                Err(panicked(command, message))
            }
        }
    }
}

/// The commands whose changes `edit.repeat` makes again: the map's, as TrenchBroom's Repeat
/// repeats map edits. A text edit made again at the same place would land in text that has
/// moved.
const REPEATABLE_PREFIX: &str = "map.";

/// Whether `edit.repeat` makes a change of the command `id` again.
fn repeatable(id: &str) -> bool {
    id.starts_with(REPEATABLE_PREFIX)
}

/// The error for a caught panic in `command`. The log line names the command but not the
/// message, which can hold user content (QA-7).
fn panicked(command: CommandId, message: String) -> CommandError {
    tracing::error!(%command, "command panicked; the guard caught it and cleared undo history");
    CommandError::Panicked { command, message }
}

/// Runs `f`, catching a panic and returning its message.
///
/// `AssertUnwindSafe` is sound here because nothing observes a broken invariant afterwards
/// without being told: the caller clears the undo history, the one thing that assumes the
/// context is as the last step left it, and [`CommandError::Panicked`] says the context may
/// hold part of a change.
fn guard<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        let message = payload
            .downcast_ref::<&str>()
            .map(|message| (*message).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "a panic with no message".to_owned());
        discard(payload);
        message
    })
}

/// Drops `value`, catching a panic from its `Drop`: undo steps and panic payloads run code of
/// their own when dropped, and a panic there must not escape the guard either.
fn discard<T>(value: T) {
    if panic::catch_unwind(AssertUnwindSafe(move || drop(value))).is_err() {
        tracing::error!("dropping an undo step or a panic payload panicked; the guard caught it");
    }
}
