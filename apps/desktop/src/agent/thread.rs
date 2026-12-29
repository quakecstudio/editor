// SPDX-License-Identifier: GPL-3.0-or-later

//! One task the built-in agent works on: its run, and the model that answers it on a thread of its
//! own.

use std::path::PathBuf;
use std::sync::mpsc;

use qs_agent::{
    Message, Model, ModelError, Outcome, Permissions, Permit, Reply, Request, Run, RunReport,
    history,
};
use qs_commands::{Preconditions, Session};

/// What a thread's model thread sends back.
pub(super) enum Event {
    /// A piece of the reply's text, as it is written.
    Text(String),
    /// The whole reply.
    Reply(Result<Reply, ModelError>),
}

/// One task the agent works on.
pub(super) struct Thread {
    pub(super) task: String,
    /// The project it works in, where it is kept when it ends (P4-31).
    pub(super) project: PathBuf,
    /// Messages the modder queued while a turn ran, which the model reads on its next turn.
    pub(super) queued: Vec<String>,
    /// Whether it has been kept in the thread history.
    pub(super) kept: bool,
    /// The summaries its compactions left, kept past the run's end.
    pub(super) summaries: Vec<String>,
    pub(super) run: Option<Run>,
    /// Where requests go to the model's thread; dropped when the run ends, which ends it.
    pub(super) to_model: Option<mpsc::Sender<Request>>,
    pub(super) from_model: mpsc::Receiver<Event>,
    /// The reply being written.
    pub(super) streaming: String,
    pub(super) report: Option<RunReport>,
    pub(super) error: Option<String>,
}

impl Thread {
    /// Whether it still waits on its model.
    pub(super) const fn running(&self) -> bool {
        self.run.is_some()
    }

    /// Takes `event`: a piece of text is shown; a reply is answered in `session` and the next
    /// request sent, or the run ended.
    pub(super) fn take<C: Preconditions + 'static>(
        &mut self,
        session: &mut Session<C>,
        event: Event,
        followed: &mut Vec<PathBuf>,
    ) {
        match event {
            Event::Text(piece) => self.streaming.push_str(&piece),
            Event::Reply(reply) => {
                self.streaming.clear();
                let Some(mut run) = self.run.take() else {
                    return;
                };
                if let Err(error) = run.answer(session, reply) {
                    self.error = Some(error.to_string());
                    self.report = Some(run.finish(session));
                    self.to_model = None;
                    return;
                }
                followed.extend(last_paths(run.transcript()));
                self.summaries = run.summaries().to_vec();
                self.go_on(session, run);
            }
        }
    }

    /// After `run` has taken a reply or an answer: it waits while a call asks the modder,
    /// sends its next request, or ends.
    pub(super) fn go_on<C: Preconditions + 'static>(
        &mut self,
        session: &mut Session<C>,
        mut run: Run,
    ) {
        if run.asking().is_some() {
            self.run = Some(run);
            return;
        }
        for text in self.queued.drain(..) {
            run.push_user(&text);
        }
        let sent = run
            .request()
            .and_then(|request| self.to_model.as_ref().map(|to| to.send(request).is_ok()));
        if sent == Some(true) {
            self.run = Some(run);
        } else {
            self.report = Some(run.finish(session));
            self.to_model = None;
        }
    }

    /// Takes the modder's answer to the call that asks, then goes on; the run's permissions,
    /// when the answer was Always allow.
    pub(super) fn permit<C: Preconditions + 'static>(
        &mut self,
        session: &mut Session<C>,
        permit: Permit,
    ) -> Option<Permissions> {
        let mut run = self.run.take()?;
        run.permit(session, permit);
        let kept = (permit == Permit::Always).then(|| run.permissions().clone());
        self.go_on(session, run);
        kept
    }

    /// Keeps this thread, which has ended, in its project's thread history (P4-31): its messages,
    /// its checkpoint and the ids of the hunks staged when it ended.
    pub(super) fn keep_thread<C: Preconditions + 'static>(&self, _session: &mut Session<C>) {
        let Some(report) = &self.report else {
            return;
        };
        let staged = report
            .staged
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|hunk| hunk.get(HUNK_ID)?.as_u64())
            .collect();
        let outcome = match &report.outcome {
            Outcome::Done { summary } => summary.clone(),
            Outcome::NotDone { reasons } => reasons.join("; "),
        };
        let record = history::ThreadRecord {
            number: history::ThreadNumber::UNKEPT,
            title: history::title_of(&self.task),
            tokens: qs_agent::estimated_tokens(&report.transcript),
            transcript: report.transcript.clone(),
            checkpoint: report.checkpoint,
            staged,
            summaries: self.summaries.clone(),
            outcome,
        };
        if let Err(error) = history::keep(&history::threads_dir(&self.project), record) {
            tracing::warn!(%error, "the thread was not kept in the history");
        }
    }
}

/// Starts `model` on a thread of its own: where requests go to it, and where its events come
/// back; `wake` asks for a frame when it sends one.
pub(super) fn spawn_model(
    mut model: Box<dyn Model + Send>,
    wake: impl Fn() + Send + 'static,
) -> (mpsc::Sender<Request>, mpsc::Receiver<Event>) {
    let (to_model, requests) = mpsc::channel::<Request>();
    let (events, from_model) = mpsc::channel::<Event>();
    std::thread::spawn(move || {
        while let Ok(request) = requests.recv() {
            let reply = model.reply_streaming(
                &request.system,
                &request.tools,
                &request.transcript,
                &mut |piece| {
                    // A panel that has gone no longer reads; the run ends with it.
                    let _sent = events.send(Event::Text(piece.to_owned()));
                    wake();
                },
            );
            if events.send(Event::Reply(reply)).is_err() {
                return;
            }
            wake();
        }
    });
    (to_model, from_model)
}

/// The files the last reply's calls name in a `path` argument, which the editor follows.
fn last_paths(transcript: &[Message]) -> Vec<PathBuf> {
    transcript
        .iter()
        .rev()
        .find_map(|m| match m {
            Message::Assistant { calls, .. } => Some(calls),
            _ => None,
        })
        .into_iter()
        .flatten()
        .filter_map(|call| {
            call.arguments
                .get(PATH_ARGUMENT)?
                .as_str()
                .map(PathBuf::from)
        })
        .collect()
}

/// The argument a call names a file in.
const PATH_ARGUMENT: &str = "path";

/// The field of a staged hunk's JSON that holds its id.
const HUNK_ID: &str = "id";
