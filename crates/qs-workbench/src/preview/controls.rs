// SPDX-License-Identifier: GPL-3.0-or-later

//! The controls that act on the running game: pause, resume, step, play its player, keep and
//! restore a copy, restart, reload and stop.

use qc_project::Loader;
use qs_commands::{Command, Outcome, Precondition};
use qs_engine::{Client, Foes, Look, Place, PlayerInput, StepKind, Until};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant};

use super::commands::{Control, PreviewStatus};
use super::error::PreviewError;
use super::{HasPreview, Host, PlayState, Preview, SHUTDOWN_POLL, SHUTDOWN_WAIT};
use crate::Workbench;

impl Preview {
    /// The running host's client, or [`PreviewError::NotRunning`].
    pub(super) fn live_client(&mut self) -> Result<&mut Client, PreviewError> {
        self.client().ok_or(PreviewError::NotRunning)
    }

    /// Pauses the game between frames (BRIDGE-4.9).
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn pause(&mut self) -> Result<(), PreviewError> {
        self.live_client()?.pause()?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        self.state = PlayState::Paused;
        Ok(())
    }

    /// Resumes a paused game (BRIDGE-4.9).
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn resume(&mut self) -> Result<(), PreviewError> {
        self.live_client()?.resume()?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        self.state = PlayState::Playing;
        self.debugger.resumed();
        match self.entities.selected().map(|s| s.edict) {
            Some(edict) => self.select(edict),
            None => Ok(()),
        }
    }

    /// Runs one server frame of a paused game, or one statement when stopped at a breakpoint
    /// (BRIDGE-4.2), and stays paused.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn step(&mut self) -> Result<(), PreviewError> {
        if self.state == PlayState::Playing {
            self.pause()?;
        }
        self.live_client()?.step(StepKind::Frame)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        self.state = PlayState::Paused;
        Ok(())
    }

    /// Plays the game as its player (AGPLAY-1.9): sends `input`, then `advance` of `frames`
    /// ending on the first of `until` that holds (AGPLAY-3.9), and answers `advance`'s answer,
    /// the state digest in it (AGPLAY-2.7). `advance` pauses a running game, which stays paused
    /// until [`Self::resume`]; the play state follows the host's `state/changed` events, read
    /// by [`Self::poll`], as a stop at a breakpoint under the frames is one of them.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn act(
        &mut self,
        input: &PlayerInput,
        frames: u32,
        until: &[Until],
    ) -> Result<Value, PreviewError> {
        let client = self.live_client()?;
        client.input(input)?;
        let answer = client.advance(frames, until)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(answer)
    }

    /// The running game's state digest (AGPLAY-2.7), the entities within `radius` of the
    /// player, the host's own radius when `None`, and the places in sight listed as `look` says.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn game_state(&mut self, radius: Option<f64>, look: Look) -> Result<Value, PreviewError> {
        Ok(self.live_client()?.state(radius, look)?)
    }

    /// Walks the player to `to` (AGPLAY-4.19) for at most `frames`, the host's own most when
    /// `None`: `goto`'s answer, the state digest in it. The game stays paused.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn goto(
        &mut self,
        to: Place,
        frames: Option<u32>,
        foes: Foes,
    ) -> Result<Value, PreviewError> {
        let answer = self.live_client()?.goto(to, frames, foes)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(answer)
    }

    /// Has a bot's mind play the player, which looks for the level's exit, for at most `frames`, the
    /// host's own most when `None` (AGPLAY-6.1): `find_exit`'s answer, the state digest in it. The game
    /// stays paused.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn find_exit(&mut self, frames: Option<u32>) -> Result<Value, PreviewError> {
        let answer = self.live_client()?.find_exit(frames)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(answer)
    }

    /// Keeps a copy of the running game as `name` (AGPLAY-3.9): its name, map and time.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn checkpoint(&mut self, name: &str) -> Result<Value, PreviewError> {
        Ok(self.live_client()?.checkpoint(name)?)
    }

    /// Puts back the copy kept as `name` (AGPLAY-3.9), the game paused: the state digest.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn restore(&mut self, name: &str) -> Result<Value, PreviewError> {
        let answer = self.live_client()?.restore(name)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(answer)
    }

    /// Starts the map again, as id's console command `restart` does.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn restart(&mut self) -> Result<(), PreviewError> {
        self.live_client()?.console("restart")?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(())
    }

    /// Builds the open project and reloads its program in the running game (BRIDGE-4.7), its
    /// map going on; does nothing with no host. Returns what the host migrated.
    ///
    /// # Errors
    ///
    /// [`PreviewError`] when the project does not build or the host refuses the reload.
    pub fn reload<L: Loader>(
        &mut self,
        workbench: &mut Workbench<L>,
        on_loss: OnLoss,
    ) -> Result<Option<Value>, PreviewError> {
        if self.live.is_none() {
            return Ok(None);
        }
        let saved = workbench.take_saved_at();
        let progs = workbench.built_program()?.progs;
        let path = progs.to_string_lossy().into_owned();
        if on_loss == OnLoss::Ask {
            // P3-10: the host's own migration, run over a copy of the world, says what the
            // reload would lose; a loss holds the reload for the modder to choose.
            let predicted = self.live_client()?.predict_reload(&path)?;
            let lost = would_reset(&predicted);
            if !lost.is_empty() {
                self.status = Some(format!("Reloading would reset {}", lost.len()));
                self.would_reset = lost;
                return Ok(None);
            }
        }
        self.would_reset.clear();
        let migrated = self.live_client()?.reload(Some(&path))?;
        // L-147: the time is from the save that asked for the reload, when one did.
        self.status = Some(saved.map_or_else(
            || "Reloaded".to_owned(),
            |saved| format!("Reloaded {:.1} s after save", saved.elapsed().as_secs_f32()),
        ));
        Ok(Some(migrated))
    }

    /// Stops the host: `shutdown`, then a kill when it has not stopped in time.
    pub fn stop(&mut self) {
        self.full_build = None;
        self.queued = None;
        // A reload held back was for the game that stops.
        self.would_reset.clear();
        let Some(mut live) = self.live.take() else {
            return;
        };
        // A host that does not answer is not asked to shut down, and one that did not take
        // `shutdown` is not waited for.
        let asked = live.client.is_answering()
            && match live.client.shutdown() {
                Ok(_) => true,
                Err(error) => {
                    tracing::debug!(%error, "the preview host did not answer shutdown");
                    false
                }
            };
        match &mut live.host {
            Host::Process(child) => {
                let wait = if asked { SHUTDOWN_WAIT } else { Duration::ZERO };
                let started = Instant::now();
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) if started.elapsed() < wait => {
                            std::thread::sleep(SHUTDOWN_POLL);
                        }
                        Ok(None) | Err(_) => {
                            if let Err(error) = child.kill() {
                                tracing::warn!(%error, "the preview host could not be stopped");
                            }
                            if let Err(error) = child.wait() {
                                tracing::warn!(%error, "the preview host was not waited for");
                            }
                            break;
                        }
                    }
                }
            }
            Host::Embedded => {
                if let Some(embedded) = &mut self.embedded {
                    embedded.stop();
                }
            }
        }
        self.state = PlayState::Stopped;
        self.status = None;
        self.entities.clear();
        self.pending.clear();
        self.debugger.unset_all();
    }
}

/// The id of the command that pauses the game.
pub const PAUSE: &str = "preview.pause";

/// The id of the command that resumes the game.
pub const RESUME: &str = "preview.resume";

/// The id of the command that runs one frame of the paused game.
pub const STEP: &str = "preview.step";

/// The id of the command that starts the map again.
pub const RESTART: &str = "preview.restart";

/// The id of the command that stops the game.
pub const STOP: &str = "preview.stop";

/// The id of the command that builds the project and reloads it in the running game.
pub const RELOAD: &str = "preview.reload";

pub(super) struct PauseControl;

impl Control for PauseControl {
    const ID: &'static str = PAUSE;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str = "Pauses the running game between frames.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.pause()
    }
}

pub(super) struct ResumeControl;

impl Control for ResumeControl {
    const ID: &'static str = RESUME;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str = "Resumes the paused game.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.resume()
    }
}

pub(super) struct StepControl;

impl Control for StepControl {
    const ID: &'static str = STEP;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str =
        "Runs one server frame of the game, pausing it first, and leaves it paused.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.step()
    }
}

pub(super) struct RestartControl;

impl Control for RestartControl {
    const ID: &'static str = RESTART;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str = "Starts the running game's map again.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.restart()
    }
}

pub(super) struct StopControl;

impl Control for StopControl {
    const ID: &'static str = STOP;
    const SUMMARY: &'static str = "Stops the game.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.stop();
        Ok(())
    }
}

/// What `preview.reload` does when the running game would lose a value by it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnLoss {
    /// Reload all the same: what is lost resets.
    #[default]
    Reload,
    /// Ask first: the reload waits, and the status lists what it would reset.
    Ask,
}

/// The values a `reload` result says are lost, as `kind name: reason` (WORLD-10.5).
pub(super) fn would_reset(result: &Value) -> Vec<String> {
    let text = |change: &Value, key: &str| {
        change
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    result
        .get("lost")
        .and_then(Value::as_array)
        .map_or_default(|lost| {
            lost.iter()
                .map(|c| {
                    format!(
                        "{} {}: {}",
                        text(c, "kind"),
                        text(c, "name"),
                        text(c, "reason")
                    )
                })
                .collect()
        })
}

/// `preview.reload`: builds the project and reloads it in the running game.
/// The parameters of `preview.reload`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReloadParams {
    /// What to do when the reload would lose a value: `reload` (the default) or `ask`.
    #[serde(default)]
    pub on_loss: OnLoss,
}

pub(super) struct ReloadCommand;

impl<C: HasPreview + 'static> Command<C> for ReloadCommand {
    const ID: &'static str = RELOAD;
    const SUMMARY: &'static str = "Builds the open project and reloads its program in the \
        running game, the map going on.";
    // L-247: a game played from its install has no program of the project's to reload.
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::ProjectGame];
    type Params = ReloadParams;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: ReloadParams,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        preview.reload(workbench, params.on_loss)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}
