// SPDX-License-Identifier: GPL-3.0-or-later

//! The agent panel (P4-09, UI-5, PRIN-4), modelled on Zed's: threads that run at once, each a
//! [`Run`] the window drives a reply at a time while its model waits on a thread of its own,
//! so the frame never waits on a model; the model's text as it is written, each tool call and
//! its result, the run's outcome, and the checkpoint it recorded first, which restores the
//! project as it was. The edits every thread proposes are staged hunks, accepted or rejected
//! one by one below the threads (AGT-3).

mod external;
mod feature;
mod panel;
mod past_threads;
mod setup;
mod thread;
mod thread_view;

#[cfg(test)]
mod tests;

pub(crate) use feature::AgentFeature;
pub use panel::AgentAction;
use past_threads::HistoryView;
use setup::Setup;
#[cfg(test)]
use thread::Event;
use thread::{Thread, spawn_model};

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use qs_agent::{Asking, Message, Model, Permissions, Permit, Run, RunConfig, RunReport};
use qs_commands::{Preconditions, Session};
use qs_models::{Keychain, ProviderConfig, ProviderModel};
use qs_settings::ExternalAgent;

use crate::strings::Text;

/// The media type of the screenshots given as context.
const PNG: &str = "image/png";

/// Makes the model a thread runs on, from the configuration; the window's makes a provider's
/// with its key from the keychain, a test's a scripted one.
pub type MakeModel = Box<dyn Fn(&ProviderConfig) -> Result<Box<dyn Model + Send>, String>>;

/// The file the agent's provider configuration is kept in, under the app's data directory.
#[must_use]
pub fn config_path(data: &Path) -> PathBuf {
    data.join("agent.json")
}

/// The model the window runs on: the provider `config` names, its key read from the keychain.
pub fn provider_model(config: &ProviderConfig) -> Result<Box<dyn Model + Send>, String> {
    let model = ProviderModel::connect(config.clone(), &Keychain).map_err(|e| e.to_string())?;
    Ok(Box::new(model))
}

/// Whether the editor follows the agent: opens each file its calls name (P4-31).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Follow {
    /// It does not.
    #[default]
    Off,
    /// It does.
    On,
}

/// Which agent a new thread runs on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Runs {
    /// The built-in agent, on the model provider set up.
    #[default]
    Builtin,
    /// The external agent at this place in `agent.external` (P4-14).
    External(usize),
}

/// How the agent a new thread runs on came to be chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picked {
    /// By the panel's rule.
    ByDefault,
    /// By the modder, in the panel's list.
    ByModder,
}

/// The agent panel's state.
pub struct AgentPanel {
    threads: Vec<Thread>,
    selected: Option<usize>,
    /// The threads external agents run (P4-14), after the built-in agent's in the list.
    external: Vec<external::ExternalThread>,
    /// The external thread shown, when one is rather than a built-in thread.
    external_selected: Option<usize>,
    /// The external agents of `agent.external`.
    agents: Vec<ExternalAgent>,
    /// Which agent a new thread runs on.
    runs: Runs,
    /// Whether the modder chose it.
    picked: Picked,
    task: String,
    config: Option<ProviderConfig>,
    setup: Setup,
    make: MakeModel,
    /// Where the provider configuration is kept between runs, without its key.
    config_file: Option<PathBuf>,
    /// Why the last thread asked for did not start.
    error: Option<String>,
    /// The profile and rules a new thread's calls are decided by (P4-30).
    permissions: Permissions,
    /// Whether the editor follows the agent (P4-31).
    follow: Follow,
    /// The files the threads' calls named since the window last took them, to follow.
    followed: Vec<PathBuf>,
    /// How many threads ended since the window last took the count, for the notification.
    finished: usize,
    /// Images given as context to the next thread started: media type and base64 data.
    images: Vec<(String, String)>,
    /// The thread history, while it is shown.
    history: Option<HistoryView>,
    /// A message being edited to run again from: the thread, the message's index and its text.
    editing: Option<(ThreadIndex, usize, String)>,
    /// The message being typed to queue in the selected thread while it runs.
    queue_text: String,
}

impl AgentPanel {
    /// A panel with no threads, making its models with `make`.
    pub fn new(make: MakeModel) -> Self {
        Self {
            threads: Vec::new(),
            selected: None,
            external: Vec::new(),
            external_selected: None,
            agents: Vec::new(),
            runs: Runs::Builtin,
            picked: Picked::ByDefault,
            task: String::new(),
            config: None,
            setup: Setup::of(None),
            make,
            config_file: None,
            error: None,
            permissions: Permissions::default(),
            follow: Follow::Off,
            followed: Vec::new(),
            finished: 0,
            images: Vec::new(),
            history: None,
            editing: None,
            queue_text: String::new(),
        }
    }

    /// Follows the agent, as the panel's toggle does. For tests.
    #[cfg(test)]
    pub(crate) const fn set_follow_for_test(&mut self) {
        self.follow = Follow::On;
    }

    /// Queues `text` for thread `index`'s next turn, as its box does. For tests.
    #[cfg(test)]
    pub(crate) fn queue_for_test(&mut self, index: ThreadIndex, text: &str) {
        if let Some(thread) = self.threads.get_mut(index.get()) {
            thread.queued.push(text.to_owned());
        }
    }

    /// The files the threads' calls named since this was last asked, while the editor follows
    /// the agent (P4-31).
    pub fn take_followed(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.followed)
    }

    /// How many threads ended since this was last asked, for the notification (P4-31).
    pub const fn take_finished(&mut self) -> usize {
        std::mem::replace(&mut self.finished, 0)
    }

    /// Gives a PNG as context: to the selected thread while it runs, else to the next thread
    /// started (P4-31).
    pub fn attach_png(&mut self, bytes: &[u8]) {
        let data = qs_bridge::base64(bytes);
        let running = self
            .selected
            .and_then(|index| self.threads.get_mut(index))
            .and_then(|thread| thread.run.as_mut());
        match running {
            Some(run) => run.push_image(PNG, data),
            None => self.images.push((PNG.to_owned(), data)),
        }
    }

    /// Runs thread `index` again from its message `at`, edited to `text` (P4-31): the messages
    /// before it and the edited one, a new checkpoint and the model asked from there.
    ///
    /// # Errors
    ///
    /// No provider, no model, no such thread, or no checkpoint.
    pub fn run_again<C: Preconditions + 'static>(
        &mut self,
        session: &mut Session<C>,
        (index, at, text): (ThreadIndex, usize, String),
        wake: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        let config = self
            .config
            .clone()
            .ok_or_else(|| Text::NoAgent.get().to_owned())?;
        let thread = self
            .threads
            .get_mut(index.get())
            .ok_or_else(|| Text::AgentNoThread.get().to_owned())?;
        let before = thread
            .report
            .as_ref()
            .map(|report| report.transcript.as_slice())
            .or_else(|| thread.run.as_ref().map(Run::transcript))
            .unwrap_or_default();
        let mut transcript: Vec<Message> = before.iter().take(at).cloned().collect();
        transcript.push(Message::User { text });
        let model = (self.make)(&config)?;
        let mut run_config = RunConfig::new(&thread.project);
        run_config.permissions = self.permissions.clone();
        let run = Run::resume(session, transcript, run_config).map_err(|e| e.to_string())?;
        let (to_model, from_model) = spawn_model(model, wake);
        thread.to_model = Some(to_model);
        thread.from_model = from_model;
        thread.report = None;
        thread.error = None;
        thread.kept = false;
        thread.go_on(session, run);
        self.editing = None;
        Ok(())
    }

    /// Decides the calls of threads started from now on by `permissions`.
    pub fn set_permissions(&mut self, permissions: Permissions) {
        self.permissions = permissions;
    }

    /// The profile and rules new threads are decided by.
    #[must_use]
    pub const fn permissions(&self) -> &Permissions {
        &self.permissions
    }

    /// Takes the modder's answer to the call thread `index` asks about; the permissions to
    /// keep in the project's settings, when the answer was Always allow, which new threads use
    /// too.
    pub fn permit<C: Preconditions + 'static>(
        &mut self,
        session: &mut Session<C>,
        index: ThreadIndex,
        permit: Permit,
    ) -> Option<Permissions> {
        let kept = self.threads.get_mut(index.get())?.permit(session, permit)?;
        self.permissions.rules = kept.rules.clone();
        Some(kept)
    }

    /// The call thread `index` waits for the modder's answer on, if one is.
    #[must_use]
    pub fn asking(&self, index: ThreadIndex) -> Option<&Asking> {
        self.threads.get(index.get())?.run.as_ref()?.asking()
    }

    /// How many threads there are, the external agents' included.
    #[must_use]
    pub fn threads(&self) -> usize {
        self.threads.len().saturating_add(self.external.len())
    }

    /// How many threads still wait on their model or their agent.
    #[must_use]
    pub fn running(&self) -> usize {
        let builtin = self.threads.iter().filter(|thread| thread.running());
        let external = self.external.iter().filter(|thread| thread.running());
        builtin.count().saturating_add(external.count())
    }

    /// External thread `index`, to drive and read. For the tests, which run a shell script as
    /// the agent and so are Unix's.
    #[cfg(all(test, unix))]
    pub(crate) fn external_thread(
        &mut self,
        index: usize,
    ) -> Option<&mut external::ExternalThread> {
        self.external.get_mut(index)
    }

    /// Takes the external agents of `agent.external`.
    pub fn set_external_agents(&mut self, agents: Vec<ExternalAgent>) {
        self.agents = agents;
        self.default_runs();
    }

    /// Which agent a new thread runs on when the modder has not chosen, or chose one that is
    /// gone: the built-in agent when a model provider is set up, else the first external
    /// agent. It is worked out again whenever the provider or the agents change, in whatever
    /// order the app reads them at its start.
    fn default_runs(&mut self) {
        let chosen_is_there = match self.runs {
            Runs::Builtin => self.config.is_some(),
            Runs::External(index) => index < self.agents.len(),
        };
        if self.picked == Picked::ByModder && chosen_is_there {
            return;
        }
        self.picked = Picked::ByDefault;
        self.runs = if self.config.is_some() || self.agents.is_empty() {
            Runs::Builtin
        } else {
            Runs::External(0)
        };
    }

    /// The external agents the panel can run.
    #[must_use]
    pub fn external_agents(&self) -> &[ExternalAgent] {
        &self.agents
    }

    /// The external agent a new thread runs on; `None` for the built-in agent.
    #[must_use]
    pub fn external_agent(&self) -> Option<&ExternalAgent> {
        match self.runs {
            Runs::Builtin => None,
            Runs::External(index) => self.agents.get(index),
        }
    }

    /// Starts a thread of the external agent chosen, in `project` on `task`, with the MCP
    /// servers it should connect to and the checkpoint recorded for it.
    ///
    /// # Errors
    ///
    /// No external agent is chosen, or it could not be started.
    pub fn start_external(
        &mut self,
        project: &Path,
        task: &str,
        with: (Vec<qs_acp::McpServer>, Option<qs_agent::CheckpointNumber>),
        wake: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        let agent = self
            .external_agent()
            .ok_or_else(|| Text::NoAgent.get().to_owned())?;
        let thread = external::ExternalThread::start(agent, project, task, with, wake)?;
        self.external.push(thread);
        self.external_selected = Some(self.external.len().saturating_sub(1));
        self.selected = None;
        Ok(())
    }

    /// The report of thread `index`, once it has ended.
    #[must_use]
    pub fn report(&self, index: ThreadIndex) -> Option<&RunReport> {
        self.threads.get(index.get())?.report.as_ref()
    }

    /// Starts a thread on `task` over `session`, whose project is at `project`, its model on a
    /// thread of its own; `wake` asks for a frame when the model sends something.
    ///
    /// # Errors
    ///
    /// Why it could not start: no provider set up, no model, or no checkpoint.
    pub fn start<C: Preconditions + 'static>(
        &mut self,
        session: &mut Session<C>,
        project: &Path,
        task: &str,
        wake: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        let config = self
            .config
            .clone()
            .ok_or_else(|| Text::NoAgent.get().to_owned())?;
        let model = (self.make)(&config)?;
        let mut run_config = RunConfig::new(project);
        run_config.permissions = self.permissions.clone();
        let mut run = Run::start(session, task, run_config).map_err(|e| e.to_string())?;
        for (media_type, data) in self.images.drain(..) {
            run.push_image(&media_type, data);
        }
        let (to_model, from_model) = spawn_model(model, wake);
        let mut thread = Thread {
            task: task.to_owned(),
            project: project.to_path_buf(),
            queued: Vec::new(),
            kept: false,
            summaries: Vec::new(),
            run: None,
            to_model: Some(to_model),
            from_model,
            streaming: String::new(),
            report: None,
            error: None,
        };
        thread.go_on(session, run);
        self.threads.push(thread);
        self.selected = Some(self.threads.len().saturating_sub(1));
        self.external_selected = None;
        Ok(())
    }

    /// Asks the model once, off the frame, for an inline edit (P4-10): `prompt` under
    /// [`qs_agent::INLINE_SYSTEM`], no tools; the receiver gets the new text or why not, and
    /// `wake` asks for a frame when it does.
    ///
    /// # Errors
    ///
    /// No provider set up, or no model.
    pub fn ask_once(
        &self,
        prompt: String,
        wake: impl Fn() + Send + 'static,
    ) -> Result<mpsc::Receiver<Result<String, String>>, String> {
        let config = self
            .config
            .clone()
            .ok_or_else(|| Text::NoAgent.get().to_owned())?;
        let mut model = (self.make)(&config)?;
        let (answer, answered) = mpsc::channel();
        std::thread::spawn(move || {
            let reply = model
                .reply(
                    qs_agent::INLINE_SYSTEM,
                    &[],
                    &[Message::User { text: prompt }],
                )
                .map(|reply| reply.inline_answer())
                .map_err(|error| error.to_string());
            // The editor that asked may have gone; then nothing waits for the answer.
            let _sent = answer.send(reply);
            wake();
        });
        Ok(answered)
    }

    /// Says why a thread did not start, under the task box.
    pub fn set_error(&mut self, error: Option<String>) {
        self.error = error;
    }

    /// Takes what every thread's model has sent since the last frame, running their calls in
    /// `session`; whether anything arrived. It never waits.
    pub fn pump<C: Preconditions + 'static>(&mut self, session: &mut Session<C>) -> bool {
        let mut any = false;
        let mut followed = Vec::new();
        for thread in &mut self.threads {
            while let Ok(event) = thread.from_model.try_recv() {
                thread.take(session, event, &mut followed);
                any = true;
            }
        }
        for thread in &mut self.external {
            let was_running = thread.running();
            any |= thread.pump(session);
            if was_running && !thread.running() {
                self.finished = self.finished.saturating_add(1);
            }
        }
        self.after_events(session, followed);
        any
    }

    /// After threads took their models' events: the files their calls named, to follow, and
    /// each thread that ended kept in the history and counted for the notification.
    fn after_events<C: Preconditions + 'static>(
        &mut self,
        session: &mut Session<C>,
        followed: Vec<PathBuf>,
    ) {
        if self.follow == Follow::On {
            self.followed.extend(followed);
        }
        for thread in &mut self.threads {
            if thread.report.is_some() && !thread.kept {
                thread.kept = true;
                self.finished = self.finished.saturating_add(1);
                thread.keep_thread(session);
            }
        }
    }

    /// Waits for thread `index`'s model's next reply and takes it, with the text sent before
    /// it; `false` when its model has ended. For tests, which drive the model by hand: the text
    /// and the reply come one after the other from the model's thread, so waiting for the text
    /// alone would leave the reply to a race with the next frame.
    #[cfg(test)]
    pub(crate) fn wait<C: Preconditions + 'static>(
        &mut self,
        session: &mut Session<C>,
        index: ThreadIndex,
    ) -> bool {
        let Some(thread) = self.threads.get_mut(index.get()) else {
            return false;
        };
        let mut followed = Vec::new();
        loop {
            let Ok(event) = thread.from_model.recv() else {
                return false;
            };
            let reply = matches!(event, Event::Reply(_));
            thread.take(session, event, &mut followed);
            if reply {
                break;
            }
        }
        self.after_events(session, followed);
        true
    }
}

/// A thread of the panel, by its place in the list from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ThreadIndex(usize);

impl ThreadIndex {
    /// The thread at `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its place.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}
