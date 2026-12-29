// SPDX-License-Identifier: GPL-3.0-or-later

//! What the `preview.*` commands share, and their registration. Each command is beside the code it
//! runs.

use qs_commands::{Command, NoParams, Outcome, Precondition, RegisterError, Registry};
use qs_map_edit::register_map_game;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::controls::{
    PauseControl, ReloadCommand, RestartControl, ResumeControl, StepControl, StopControl,
};
use super::debug::{Location, StopReason, Watch};
use super::debugging::{BreakpointCommand, StepByAct, UnwatchAct, WatchAct, WatchNamesCommand};
use super::dock::DockFrame;
use super::error::PreviewError;
use super::events::PollControl;
use super::game_folders::{ChooseGameCommand, GameCommand};
use super::scenario::ScenarioRunCommand;
use super::selection::{PickCommand, SelectCommand, SetFieldCommand};
use super::start::PlayCommand;
use super::{HasPreview, PlayState, Preview, engine, game_options, installed};
use crate::export::ExportProject;
use crate::ids::Edict;
use crate::map::compile::{MapCompile, MapLeaks, MapPortalsCommand};
use crate::map::play_from_here::MapPlayFromHere;
use crate::map::playable::register_map_playable;
use crate::map::profile::{MapChooseProfile, MapProfiles, MapRunProfile};
use crate::precaches::CheckFilesCommand;
use crate::testing::register_tests;

/// What a `preview.*` command leaves: the play state and the last thing the loop did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PreviewStatus {
    /// `stopped`, `playing` or `paused`.
    pub state: String,
    /// The last thing the loop did, such as `Reloaded 0.4 s after save`.
    pub status: Option<String>,
    /// The classname of the edict a click in the paused game's window picked, read by this
    /// poll, whose spawn function the shell opens (BRIDGE-3.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<String>,
    /// What the reload held back would reset, each as `kind name: reason` (P3-10).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_reset: Vec<String>,
    /// Where and why the game is stopped in a frame: at a breakpoint, after a step or at a
    /// run error (BRIDGE-3.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Stopped>,
    /// Each watch, with its value when the game last stopped in a frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watches: Vec<Watch>,
    /// The fields set while paused, which the host sets when the game resumes (BRIDGE-4.4);
    /// until then the game reads the old values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldEdit>,
}

/// Where and why the game is stopped in a frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stopped {
    /// Why it stopped.
    pub reason: StopReason,
    /// The statement it stopped at.
    pub location: Location,
    /// The run error's message, when it stopped at one (`qc/error`, BRIDGE-3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The call stack, the innermost frame first (BRIDGE-4.9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stack: Vec<Location>,
}

/// A field set while paused, waiting for the game to resume (BRIDGE-4.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HeldEdit {
    /// The edict.
    pub edict: Edict,
    /// Its field.
    pub field: String,
    /// The value, as it was typed.
    pub value: String,
}

impl PreviewStatus {
    pub(super) fn of(preview: &Preview) -> Self {
        let state = match preview.state() {
            PlayState::Stopped => "stopped",
            PlayState::Playing => "playing",
            PlayState::Paused => "paused",
            PlayState::NotAnswering => "not answering",
        };
        Self {
            state: state.to_owned(),
            status: preview.status.clone(),
            picked: preview.picked.clone(),
            would_reset: preview.would_reset.clone(),
            stopped: preview
                .debugger
                .stopped()
                .map(|(reason, location)| Stopped {
                    reason: *reason,
                    location: location.clone(),
                    message: match reason {
                        StopReason::Error => preview.debugger.error().map(str::to_owned),
                        StopReason::Breakpoint | StopReason::Step => None,
                    },
                    stack: preview.debugger.stack().to_vec(),
                }),
            watches: preview.debugger.watches().to_vec(),
            held: preview
                .pending
                .iter()
                .map(|(edict, field, value)| HeldEdit {
                    edict: Edict::new(*edict),
                    field: field.clone(),
                    value: value.clone(),
                })
                .collect(),
        }
    }
}

/// A `preview.*` command whose parameters say what it does to the preview.
pub(super) trait Act: Send + Sync {
    const ID: &'static str;
    const SUMMARY: &'static str;
    /// What it needs, as [`Command::PRECONDITIONS`].
    const PRECONDITIONS: &'static [Precondition] = &[];
    type Params: serde::de::DeserializeOwned + JsonSchema;
    fn act(preview: &mut Preview, params: Self::Params) -> Result<(), PreviewError>;
}

/// An [`Act`] as a command.
struct ActCommand<A>(core::marker::PhantomData<A>);

impl<A: Act + 'static, C: HasPreview + 'static> Command<C> for ActCommand<A> {
    const ID: &'static str = A::ID;
    const PRECONDITIONS: &'static [Precondition] = A::PRECONDITIONS;
    const SUMMARY: &'static str = A::SUMMARY;
    type Params = A::Params;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: A::Params,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        A::act(preview, params)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}

/// One of the controls that act on the running game alone.
pub(super) trait Control: Send + Sync {
    const ID: &'static str;
    const SUMMARY: &'static str;
    /// Whether it only reads, as [`Command::ACCESS`].
    const ACCESS: qs_commands::Access = qs_commands::Access::Write;
    /// What it needs, as [`Command::PRECONDITIONS`].
    const PRECONDITIONS: &'static [Precondition] = &[];
    fn apply(preview: &mut Preview) -> Result<(), PreviewError>;
}

/// A [`Control`] as a command.
struct ControlCommand<A>(core::marker::PhantomData<A>);

impl<A: Control + 'static, C: HasPreview + 'static> Command<C> for ControlCommand<A> {
    const ID: &'static str = A::ID;
    const ACCESS: qs_commands::Access = A::ACCESS;
    const PRECONDITIONS: &'static [Precondition] = A::PRECONDITIONS;
    const SUMMARY: &'static str = A::SUMMARY;
    type Params = NoParams;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        NoParams {}: NoParams,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        A::apply(preview)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}

/// The id of the command that runs a console command in the game.
pub const CONSOLE: &str = "preview.console";

/// The id of the command that docks the game's window beside the IDE's.
pub const DOCK: &str = "preview.dock";

/// The parameters of `preview.console`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConsoleParams {
    /// The console command, such as `impulse 9`.
    pub command: String,
}

struct ConsoleAct;

impl Act for ConsoleAct {
    const ID: &'static str = CONSOLE;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str = "Runs a command in the running game's console.";
    type Params = ConsoleParams;
    fn act(preview: &mut Preview, p: ConsoleParams) -> Result<(), PreviewError> {
        preview.console_command(&p.command)
    }
}

struct DockAct;

impl Act for DockAct {
    const ID: &'static str = DOCK;
    const SUMMARY: &'static str = "Docks the game's window beside the IDE's window, given \
        where the IDE's window is and whether it has the focus.";
    type Params = DockFrame;
    fn act(preview: &mut Preview, frame: DockFrame) -> Result<(), PreviewError> {
        preview.dock(frame)
    }
}

/// Registers the `preview.*` commands and `scenario.run`.
///
/// # Errors
///
/// [`RegisterError`] when one of their ids is taken.
pub fn register_preview<C: HasPreview + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(PlayCommand)?;
    installed::register_installed(registry)?;
    registry.register(ControlCommand::<PauseControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<ResumeControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<StepControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<RestartControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<StopControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<PollControl>(core::marker::PhantomData))?;
    registry.register(ReloadCommand)?;
    registry.register(ScenarioRunCommand)?;
    register_tests(registry)?;
    registry.register(GameCommand)?;
    registry.register(ChooseGameCommand)?;
    registry.register(ExportProject)?;
    registry.register(CheckFilesCommand)?;
    registry.register(game_options::SetGameCommand)?;
    registry.register(SelectCommand)?;
    registry.register(PickCommand)?;
    register_map_game(registry)?;
    registry.register(MapLeaks)?;
    registry.register(MapCompile)?;
    registry.register(MapPlayFromHere)?;
    registry.register(MapPortalsCommand)?;
    registry.register(MapChooseProfile)?;
    registry.register(MapProfiles)?;
    registry.register(MapRunProfile)?;
    register_map_playable(registry)?;
    registry.register(SetFieldCommand)?;
    registry.register(BreakpointCommand)?;
    registry.register(WatchNamesCommand)?;
    registry.register(ActCommand::<ConsoleAct>(core::marker::PhantomData))?;
    registry.register(ActCommand::<WatchAct>(core::marker::PhantomData))?;
    registry.register(ActCommand::<DockAct>(core::marker::PhantomData))?;
    registry.register(ActCommand::<UnwatchAct>(core::marker::PhantomData))?;
    registry.register(ActCommand::<StepByAct>(core::marker::PhantomData))?;
    engine::register_engine(registry)
}
