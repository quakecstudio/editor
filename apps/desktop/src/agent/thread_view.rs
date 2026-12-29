// SPDX-License-Identifier: GPL-3.0-or-later

//! Drawing one thread: its messages, its tool calls, the call it asks about, how it ended and the
//! changes it proposes.

use eframe::egui;
use eframe::egui::{RichText, Ui};
use qs_agent::{Asking, Message, Outcome, Permit, Run};
use qs_workbench::{HunkId, StagedHunk};

use super::ThreadIndex;
use super::panel::AgentAction;
use super::thread::Thread;
use crate::markdown::Part;
use crate::strings::{Text, queued_count, tokens_used};
use crate::theme::{Theme, Token};

/// Before a thread still running.
pub(super) const RUNNING: char = '\u{2026}';

/// Before a tool call.
pub(super) const CALL: char = '\u{2192}';

/// A call that failed.
pub(super) const FAILED: char = '\u{2717}';

/// A call that ran.
pub(super) const RAN: char = '\u{2713}';

/// The lines of a change's text a report shows.
const CHANGE_LINES: usize = 8;

/// The characters of a message's first line its edit row shows.
const MESSAGE_CHARS: usize = 48;

/// The queued-message box's width.
const QUEUE_BOX_WIDTH: f32 = 200.0;

/// The tallest a thread's transcript grows before it scrolls.
pub(super) const THREAD_MAX_HEIGHT: f32 = 320.0;

impl Thread {
    /// The box a message is queued from for a running thread's next turn (P4-31).
    pub(super) fn queue_box(&mut self, ui: &mut Ui, theme: &Theme, text: &mut String) {
        ui.horizontal(|ui| {
            let typed = ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(Text::AgentQueueHint.get())
                    .desired_width(QUEUE_BOX_WIDTH),
            );
            typed.accessible_name(Text::AgentQueueHint.get());
            if ui.button(Text::AgentQueue.get()).clicked() && !text.trim().is_empty() {
                self.queued.push(std::mem::take(text));
            }
        });
        if !self.queued.is_empty() {
            theme.muted_wrapped(ui, &queued_count(self.queued.len()));
        }
    }

    /// One thread: its messages, the reply being written, its token use and compactions, how it
    /// ended, and, once it has, each of the modder's messages to edit and run again from.
    pub(super) fn thread_view(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        index: ThreadIndex,
        editing: &mut Option<(ThreadIndex, usize, String)>,
    ) -> Option<AgentAction> {
        let mut action = None;
        let transcript = self
            .run
            .as_ref()
            .map(Run::transcript)
            .or_else(|| {
                self.report
                    .as_ref()
                    .map(|report| report.transcript.as_slice())
            })
            .unwrap_or_default();
        theme.muted_wrapped(ui, &tokens_used(qs_agent::estimated_tokens(transcript)));
        egui::ScrollArea::vertical()
            .max_height(THREAD_MAX_HEIGHT)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                theme.transcript_view(ui, transcript);
                if !self.streaming.is_empty() {
                    theme.show(ui, Part::Streaming, &self.streaming);
                } else if self.running() && self.run.as_ref().and_then(Run::asking).is_none() {
                    theme.muted_wrapped(ui, Text::AgentWorking.get());
                }
            });
        theme.summaries_view(ui, &self.summaries);
        if let Some(asking) = self.run.as_ref().and_then(Run::asking) {
            action = theme.permission_request(ui, index, asking);
        }
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(theme.color(Token::StatusError)));
        }
        if let Some(report) = &self.report {
            match &report.outcome {
                Outcome::Done { summary } => {
                    ui.label(RichText::new(Text::AgentDone.get()).strong());
                    theme.show(ui, Part::Summary, summary);
                }
                Outcome::NotDone { reasons } => {
                    ui.label(
                        RichText::new(Text::AgentNotDone.get())
                            .color(theme.color(Token::StatusWarn)),
                    );
                    for reason in reasons {
                        theme.muted_wrapped(ui, reason);
                    }
                }
            }
            if let Some(number) = report.checkpoint
                && ui.button(Text::AgentRestore.get()).clicked()
            {
                action = Some(AgentAction::Restore(number));
            }
            action = edit_messages(ui, index, &report.transcript, editing).or(action);
        }
        action
    }
}

impl Theme {
    /// A line of muted, wrapped text.
    pub(super) fn muted_wrapped(&self, ui: &mut Ui, text: &str) {
        ui.add(egui::Label::new(RichText::new(text).color(self.color(Token::TextMuted))).wrap());
    }

    /// The call `index` waits on: the tool, what it names and why it asks, with Allow once,
    /// Always allow and Deny.
    fn permission_request(
        &self,
        ui: &mut Ui,
        index: ThreadIndex,
        asking: &Asking,
    ) -> Option<AgentAction> {
        let mut action = None;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(
                RichText::new(format!("{} {}", Text::AgentAsks.get(), asking.call.name))
                    .strong()
                    .color(self.color(Token::StatusWarn)),
            );
            for subject in asking.subjects.iter().filter(|s| !s.is_empty()) {
                ui.label(RichText::new(subject).monospace());
            }
            self.muted_wrapped(ui, &asking.why);
            ui.horizontal(|ui| {
                for (text, permit) in [
                    (Text::AgentAllowOnce, Permit::Once),
                    (Text::AgentAlwaysAllow, Permit::Always),
                    (Text::AgentDeny, Permit::Deny),
                ] {
                    if ui.button(text.get()).clicked() {
                        action = Some(AgentAction::Permit(index, permit));
                    }
                }
            });
        });
        action
    }

    /// Each message after the brief: what the model said and called, each call's mark, the
    /// modder's messages, and each image given.
    pub(super) fn transcript_view(&self, ui: &mut Ui, transcript: &[Message]) {
        let mono = self.color(Token::TextMuted);
        for (place, message) in transcript.iter().enumerate().skip(1) {
            match message {
                Message::User { text } => self.muted_wrapped(ui, text),
                Message::Assistant { text, calls } => {
                    if !text.is_empty() {
                        self.show(ui, Part::Message(place), text);
                    }
                    for call in calls {
                        ui.label(
                            RichText::new(format!("{CALL} {}", call.name))
                                .monospace()
                                .color(mono),
                        );
                    }
                }
                Message::Tool { is_error, .. } => {
                    let (mark, token) = if *is_error {
                        (FAILED, Token::StatusError)
                    } else {
                        (RAN, Token::TextMuted)
                    };
                    ui.label(RichText::new(mark.to_string()).color(self.color(token)));
                }
                Message::Image { .. } => self.muted_wrapped(ui, Text::AgentImage.get()),
            }
        }
    }

    /// A thread's compaction summaries, under their heading, when it has any.
    pub(super) fn summaries_view(&self, ui: &mut Ui, summaries: &[String]) {
        if summaries.is_empty() {
            return;
        }
        egui::CollapsingHeader::new(Text::AgentSummaries.get())
            .id_salt(Text::AgentSummaries.get())
            .show(ui, |ui| {
                for summary in summaries {
                    self.muted_wrapped(ui, summary);
                }
            });
    }

    /// The staged hunks, each with Accept and Reject, and both for all of them.
    pub(super) fn changes(&self, ui: &mut Ui, staged: &[StagedHunk]) -> Option<AgentAction> {
        let mut action = None;
        ui.separator();
        ui.label(RichText::new(Text::AgentChanges.get()).strong());
        ui.horizontal(|ui| {
            let all: Vec<HunkId> = staged.iter().map(|hunk| hunk.id).collect();
            if ui.small_button(Text::AgentAcceptAll.get()).clicked() {
                action = Some(AgentAction::Accept(all.clone()));
            }
            if ui.small_button(Text::AgentRejectAll.get()).clicked() {
                action = Some(AgentAction::Reject(all));
            }
        });
        for hunk in staged {
            let name = hunk.path.file_name().map_or_else(
                || hunk.path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            ui.horizontal(|ui| {
                // L-165: the hunk's place opens its file there, as Zed's review list does.
                let place = RichText::new(format!("{name}:{}", hunk.line))
                    .color(self.color(Token::TextMuted));
                if ui.link(place).clicked() {
                    action = Some(AgentAction::Open {
                        path: hunk.path.clone(),
                        line: hunk.line,
                    });
                }
                if ui.small_button(Text::AgentAccept.get()).clicked() {
                    action = Some(AgentAction::Accept(vec![hunk.id]));
                }
                if ui.small_button(Text::AgentReject.get()).clicked() {
                    action = Some(AgentAction::Reject(vec![hunk.id]));
                }
            });
            for (lines, token) in [
                (&hunk.removed, Token::StatusError),
                (&hunk.added, Token::StatusOk),
            ] {
                for line in lines.lines().take(CHANGE_LINES) {
                    ui.label(
                        RichText::new(line)
                            .monospace()
                            .small()
                            .color(self.color(token)),
                    );
                }
            }
        }
        action
    }
}

/// Each of the modder's messages of an ended thread with Edit, and the one being edited with
/// its text and Run again from here (P4-31).
fn edit_messages(
    ui: &mut Ui,
    index: ThreadIndex,
    transcript: &[Message],
    editing: &mut Option<(ThreadIndex, usize, String)>,
) -> Option<AgentAction> {
    let mut action = None;
    for (at, message) in transcript.iter().enumerate() {
        let Message::User { text } = message else {
            continue;
        };
        match editing {
            Some((thread, message_at, edited)) if *thread == index && *message_at == at => {
                ui.add(egui::TextEdit::multiline(edited).desired_width(f32::INFINITY));
                if ui.button(Text::AgentRunAgain.get()).clicked() {
                    action = Some(AgentAction::RunAgain(index, at, edited.clone()));
                }
            }
            _ => {
                let first: String = text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(MESSAGE_CHARS)
                    .collect();
                ui.horizontal(|ui| {
                    ui.label(first);
                    if ui.small_button(Text::AgentEdit.get()).clicked() {
                        *editing = Some((index, at, text.clone()));
                    }
                });
            }
        }
    }
    action
}
