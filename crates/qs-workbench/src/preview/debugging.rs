// SPDX-License-Identifier: GPL-3.0-or-later

//! Breakpoints, watches and steps of the running game: what the user sets, sent to the host.

use std::path::{Path, PathBuf};

use qs_commands::params::ValueSource;
use qs_commands::{Command, NoParams, Outcome, Precondition};
use qs_engine::{ClientError, StepKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::commands::{Act, PreviewStatus};
use super::debug::{Debugger, Location};
use super::error::PreviewError;
use super::{HasPreview, PlayState, Preview};
use crate::DefKind;
use crate::ids::{BreakpointId, WatchIndex};

impl Preview {
    /// The breakpoints, where the game stopped, its stack and the watches.
    #[must_use]
    pub const fn debugger(&self) -> &Debugger {
        &self.debugger
    }

    /// Adds the breakpoint at `line` of `file`, relative to the project's root, or takes it
    /// away when there is one; set in or cleared from the running game too
    /// (`breakpoint/set`, `breakpoint/clear`).
    ///
    /// # Errors
    ///
    /// The bridge's error; the breakpoint is kept for the next game.
    pub(crate) fn toggle_breakpoint(&mut self, file: &Path, line: u32) -> Result<(), PreviewError> {
        match self.debugger.toggle(file, line) {
            Some(removed) => {
                if let (Some(id), Some(client)) = (removed.id, self.client()) {
                    client.clear_breakpoint(id)?;
                }
                Ok(())
            }
            // BRIDGE-4.9: the list follows the host's answer, so one it refuses is not kept.
            // One it did not answer in time stays, without an id: the host may still set it,
            // and the list must show where the game can stop.
            // L-247: a game played from its install has no source to stop in.
            None if self.plays_project() => {
                let set = self.set_breakpoint(file, line);
                if let Err(error) = &set
                    && !matches!(error, PreviewError::Bridge(ClientError::Timeout))
                {
                    self.debugger.toggle(file, line);
                }
                set
            }
            None => Ok(()),
        }
    }

    /// Whether a breakpoint is at `line` of `file`.
    #[must_use]
    pub(crate) fn has_breakpoint(&self, file: &Path, line: u32) -> bool {
        self.debugger
            .breakpoints()
            .iter()
            .any(|b| b.file == file && b.line == line)
    }

    /// Sets the breakpoint at `line` of `file` in the running game, keeping its id.
    fn set_breakpoint(&mut self, file: &Path, line: u32) -> Result<(), PreviewError> {
        let name = file.to_string_lossy().replace('\\', "/");
        let answer = self.live_client()?.set_breakpoint(&name, line)?;
        if let Some(breakpoint) = self.debugger.breakpoint_mut(file, line) {
            breakpoint.id = answer
                .get("id")
                .and_then(Value::as_u64)
                .map(BreakpointId::new);
            breakpoint.function = answer
                .get("location")
                .and_then(Location::from_value)
                .map(|l| l.function);
        }
        Ok(())
    }

    /// Sets every breakpoint in the game that started; one the host refuses is logged.
    pub(super) fn set_breakpoints(&mut self) {
        let lines: Vec<_> = self
            .debugger
            .breakpoints()
            .iter()
            .map(|b| (b.file.clone(), b.line))
            .collect();
        for (file, line) in lines {
            if let Err(error) = self.set_breakpoint(&file, line) {
                tracing::debug!(%error, file = %file.display(), line, "breakpoint not set");
            }
        }
    }

    /// Adds the watch `expression`, read while the game is stopped in a frame.
    ///
    /// # Errors
    ///
    /// The bridge's error when it is read at once.
    pub fn watch(&mut self, expression: &str) -> Result<(), PreviewError> {
        self.debugger.watch(expression);
        self.read_watches()
    }

    /// Takes away watch `index`.
    pub fn unwatch(&mut self, index: WatchIndex) {
        self.debugger.unwatch(index);
    }

    /// Reads each watch's value while stopped in a frame (`evaluate`).
    pub(super) fn read_watches(&mut self) -> Result<(), PreviewError> {
        if self.debugger.stopped().is_none() {
            return Ok(());
        }
        let expressions: Vec<String> = self
            .debugger
            .watches()
            .iter()
            .map(|w| w.expression.clone())
            .collect();
        let mut values = Vec::new();
        for expression in &expressions {
            let value = match self.live_client()?.evaluate(expression) {
                Ok(answer) => answer.get("value").map(|value| self.entities.show(value)),
                Err(error) => Some(error.to_string()),
            };
            values.push(value);
        }
        for (watch, value) in self.debugger.watches_mut().iter_mut().zip(values) {
            watch.value = value;
        }
        Ok(())
    }

    /// Steps the game stopped in a frame by `kind`: a statement, into a call, over one or out
    /// to the caller (BRIDGE-4.3); a game paused between frames steps a frame.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn step_by(&mut self, kind: StepKind) -> Result<(), PreviewError> {
        if self.debugger.stopped().is_none() {
            return self.step();
        }
        self.live_client()?.step(kind)?;
        Ok(())
    }
}

/// The id of the command that adds or takes away a breakpoint.
pub const BREAKPOINT: &str = "preview.breakpoint";

/// The id of the command that adds a watch.
pub const WATCH: &str = "preview.watch";

/// The id of the command that takes a watch away.
pub const UNWATCH: &str = "preview.unwatch";

/// The id of the command that lists what a watch may read where the game stopped.
pub const WATCH_NAMES: &str = "preview.watch_names";

/// The id of the command that steps the stopped game by a statement, into, over or out.
pub const STEP_BY: &str = "preview.step_by";

/// The parameters of `preview.breakpoint`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BreakpointParams {
    /// The file, relative to the project's root.
    pub file: PathBuf,
    /// The line, from 1.
    pub line: u32,
}

/// The parameters of `preview.watch`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchParams {
    /// The expression, such as `self.owner.health`.
    pub expression: String,
}

/// The parameters of `preview.unwatch`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnwatchParams {
    /// The watch's place in the list, from 0.
    pub index: WatchIndex,
}

/// How `preview.step_by` steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StepBy {
    /// One statement.
    Statement,
    /// Into the next call.
    In,
    /// To the next statement of this function.
    Over,
    /// Out to the caller.
    Out,
}

impl StepBy {
    pub(super) const fn kind(self) -> StepKind {
        match self {
            Self::Statement => StepKind::Statement,
            Self::In => StepKind::In,
            Self::Over => StepKind::Over,
            Self::Out => StepKind::Out,
        }
    }
}

/// The parameters of `preview.step_by`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepByParams {
    /// A statement, into, over or out.
    pub kind: StepBy,
}

/// `preview.breakpoint`: a breakpoint added or taken away. One the running game refuses is not
/// added; with no game running, one on a line where the project's program has no statement is
/// refused, and one the project does not build to tell is added.
pub(super) struct BreakpointCommand;

impl<C: HasPreview + 'static> Command<C> for BreakpointCommand {
    const ID: &'static str = BREAKPOINT;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("file", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Adds a breakpoint at a line of a file, or takes it away \
        when there is one; set in the running game too and in each game that starts. A line \
        with no statement is refused.";
    type Params = BreakpointParams;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        p: BreakpointParams,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        let adding = !preview.has_breakpoint(&p.file, p.line);
        if adding
            && preview.state() == PlayState::Stopped
            && workbench.statement_on_line(&p.file, p.line) == Some(false)
        {
            return Err(PreviewError::NoStatement {
                file: p.file,
                line: p.line,
            });
        }
        preview.toggle_breakpoint(&p.file, p.line)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}

pub(super) struct WatchAct;

impl Act for WatchAct {
    const ID: &'static str = WATCH;
    const SUMMARY: &'static str = "Adds a watch, an expression read each time the game stops \
        in a frame.";
    type Params = WatchParams;
    fn act(preview: &mut Preview, p: WatchParams) -> Result<(), PreviewError> {
        preview.watch(&p.expression)
    }
}

pub(super) struct UnwatchAct;

impl Act for UnwatchAct {
    const ID: &'static str = UNWATCH;
    const SUMMARY: &'static str = "Takes a watch away.";
    type Params = UnwatchParams;
    fn act(preview: &mut Preview, p: UnwatchParams) -> Result<(), PreviewError> {
        preview.unwatch(p.index);
        Ok(())
    }
}

pub(super) struct StepByAct;

impl Act for StepByAct {
    const ID: &'static str = STEP_BY;
    // L-247: a statement is stepped in the project's source, which an installed game lacks.
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game, Precondition::ProjectGame];
    const SUMMARY: &'static str = "Steps the game stopped in a frame by a statement, into a \
        call, over one or out to the caller.";
    type Params = StepByParams;
    fn act(preview: &mut Preview, p: StepByParams) -> Result<(), PreviewError> {
        preview.step_by(p.kind.kind())
    }
}

/// A name a watch may read where the game stopped, with its type (UI-24).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WatchName {
    /// The watch's expression: a local, a parameter or a global by its name, or a field of
    /// `self` (WORLD-9.5).
    pub expression: String,
    /// Its type, as FTEQCC writes it.
    pub detail: String,
}

/// `preview.watch_names`: the names visible at the start of the line the game stopped on, as
/// the editor completes them there, each as a watch reads it; none while it is not stopped in
/// a frame of the project's code.
pub(super) struct WatchNamesCommand;

impl<C: HasPreview + 'static> Command<C> for WatchNamesCommand {
    const ID: &'static str = WATCH_NAMES;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists what a watch may read where the game stopped: the \
        locals, parameters and globals visible on that line, and the fields of self, each with \
        its type.";
    type Params = NoParams;
    type Output = Vec<WatchName>;
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<Vec<WatchName>, C>, !> {
        let (workbench, preview) = context.workbench_and_preview();
        let at = preview
            .debugger()
            .stopped()
            .and_then(|(_, location)| location.file.clone().zip(location.line));
        let Some((file, line)) = at.filter(|_| workbench.root().is_some()) else {
            return Ok(Outcome::unchanged(Vec::new()));
        };
        let path = workbench.root().map_or_default(|root| root.join(file));
        let text = workbench.text(&path).or_else(|| std::fs::read(&path).ok());
        let Some(offset) = text.and_then(|text| line_start(&text, line)) else {
            return Ok(Outcome::unchanged(Vec::new()));
        };
        let names = workbench
            .completions(&path, offset)
            .into_iter()
            .filter_map(|completion| {
                let expression = match completion.kind {
                    DefKind::Global | DefKind::Param | DefKind::Local => completion.label,
                    DefKind::Field => format!("{SELF}.{}", completion.label),
                    DefKind::Function => return None,
                };
                Some(WatchName {
                    expression,
                    detail: completion.detail,
                })
            })
            .collect();
        Ok(Outcome::unchanged(names))
    }
}

/// The global a watch reads the entity whose function runs from.
const SELF: &str = "self";

/// The byte offset at which line `line`, from 1, of `text` starts; `None` past its end.
pub(super) fn line_start(text: &[u8], line: u32) -> Option<usize> {
    let before = usize::try_from(line.checked_sub(1)?).ok()?;
    if before == 0 {
        return Some(0);
    }
    text.iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'\n')
        .nth(before.checked_sub(1)?)
        .map(|(at, _)| at.saturating_add(1))
}
