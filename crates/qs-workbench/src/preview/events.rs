// SPDX-License-Identifier: GPL-3.0-or-later

//! What the host tells: its events read, and what each changes in the preview.

use qs_engine::InspectWhat;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::commands::Control;
use super::debug::{Location, StopReason};
use super::error::PreviewError;
use super::{PlayState, Preview, Step};
use crate::ids::Edict;

/// The most console lines the preview keeps; older ones are dropped.
const CONSOLE_LINES: usize = 1000;

impl Preview {
    /// Reads the host's events: its state changes and console lines; the host closing the
    /// bridge stops the preview.
    pub fn poll(&mut self) {
        // A pick is reported by the poll that read it, and by no later one.
        self.picked = None;
        let Some(client) = self.client() else {
            return;
        };
        match client.poll_events() {
            Ok(events) => {
                for event in events {
                    self.take_event(&event.method, &event.params);
                }
            }
            Err(_) => {
                // A game in the app's own window is the embedded host's to end.
                if self.is_embedded()
                    && let Some(embedded) = &mut self.embedded
                {
                    embedded.stop();
                }
                self.live = None;
                self.full_build = None;
                self.queued = None;
                self.state = PlayState::Stopped;
                self.status = Some("The game closed".to_owned());
                self.entities.clear();
            }
        }
        self.finish_full_build();
    }

    /// A warning for the console, from a command.
    pub(crate) fn note(&mut self, text: &str) {
        self.push_line(text, "warning");
    }

    /// One event (BRIDGE-3): `state/changed` sets the play state and `console/line` adds a
    /// line.
    pub(super) fn take_event(&mut self, method: &str, params: &Value) {
        match method {
            "state/changed" => self.state_changed(params),
            "map/loaded" => {
                if let Some(live) = self.live.as_mut() {
                    live.map = params.get("map").and_then(Value::as_str).map(str::to_owned);
                    live.classnames = params
                        .get("classnames")
                        .and_then(Value::as_array)
                        .map_or_default(|names| {
                            names
                                .iter()
                                .map(|name| name.as_str().unwrap_or_default().to_owned())
                                .collect()
                        });
                    live.step = Step::Unchecked;
                }
                if self.entities.take_event(method, params)
                    && let Err(error) = self.refresh()
                {
                    tracing::debug!(%error, "the entities were not read again");
                }
            }
            "console/line" => {
                let text = params.get("text").and_then(Value::as_str).unwrap_or("");
                let level = params
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("print");
                self.push_line(text, level);
            }
            // BRIDGE-3.1: the run error's message, where it stopped and its stack.
            "qc/error" => {
                let message = params.get("message").and_then(Value::as_str).unwrap_or("");
                self.debugger.failed(message);
                // One with no stack, a failure no QuakeC run made, leaves the stack shown.
                if params.get("stack").is_some_and(Value::is_array) {
                    self.debugger.set_stack(params);
                }
                self.push_line(message, "error");
            }
            // BRIDGE-3.5: a click in the paused game's window picked an edict; it is selected,
            // and its spawn function is the shell's to open.
            "edict/picked" => {
                let edict = params
                    .get("edict")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .map(Edict::new);
                if let Some(edict) = edict {
                    self.picked = self
                        .entities
                        .classname(edict)
                        .filter(|classname| !classname.is_empty())
                        .map(str::to_owned);
                    if let Err(error) = self.select(edict) {
                        tracing::debug!(%error, "the picked edict was not read");
                    }
                }
            }
            _ => {
                if self.entities.take_event(method, params)
                    && let Err(error) = self.refresh()
                {
                    tracing::debug!(%error, "the entities were not read again");
                }
            }
        }
    }

    /// A line for the console, the oldest dropped past [`CONSOLE_LINES`].
    pub(super) fn push_line(&mut self, text: &str, level: &str) {
        if self.console.len() == CONSOLE_LINES {
            self.console.pop_front();
        }
        self.console.push_back(ConsoleLine {
            text: text.to_owned(),
            level: level.to_owned(),
        });
    }

    /// `state/changed` (BRIDGE-3.3): the play state; stopped in a frame, where and why, and
    /// the stack and the watches read; running again, none of them.
    fn state_changed(&mut self, params: &Value) {
        let paused = params.get("state").and_then(Value::as_str) == Some("paused");
        self.state = if paused {
            PlayState::Paused
        } else {
            PlayState::Playing
        };
        if !paused {
            // BRIDGE-4.4: running again, the host has applied the edits it held; a resume that
            // stopped again in the frame it replayed holds them still.
            self.pending.clear();
            self.debugger.resumed();
            return;
        }
        let reason = params
            .get("reason")
            .and_then(Value::as_str)
            .and_then(StopReason::of);
        let location = params.get("location").and_then(Location::from_value);
        let (Some(reason), Some(location)) = (reason, location) else {
            return;
        };
        self.debugger.stop(reason, location);
        let read = self
            .live_client()
            .and_then(|client| Ok(client.inspect(InspectWhat::Stack)?));
        match read {
            Ok(answer) => self.debugger.set_stack(&answer),
            Err(error) => tracing::debug!(%error, "the stack was not read"),
        }
        if let Err(error) = self.read_watches() {
            tracing::debug!(%error, "the watches were not read");
        }
    }
}

/// The id of the command that reads the running game's events.
pub const POLL: &str = "preview.poll";

pub(super) struct PollControl;

impl Control for PollControl {
    const ID: &'static str = POLL;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str =
        "Reads the running game's events: its state changes and console lines.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.poll();
        Ok(())
    }
}

/// One line the host's console printed (`console/line`, BRIDGE-3.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleLine {
    /// What it says.
    pub text: String,
    /// `print`, `dprint` or `error`, as the host sends it.
    pub level: String,
}

impl ConsoleLine {
    /// Whether the host printed it as an error.
    #[must_use]
    pub fn is_error(&self) -> bool {
        self.level == "error"
    }

    /// Whether the console's filter shows it: its text holds `filter`, without regard to case,
    /// or the filter is blank.
    #[must_use]
    pub fn matches(&self, filter: &str) -> bool {
        let filter = filter.trim();
        filter.is_empty() || self.text.to_lowercase().contains(&filter.to_lowercase())
    }
}
