// SPDX-License-Identifier: GPL-3.0-or-later

//! The thread history: the threads kept in the project, searched and reopened (P4-31).

use eframe::egui;
use eframe::egui::{RichText, Ui};
use qs_agent::history;
use qs_workbench::StagedHunk;

use super::AgentPanel;
use super::panel::AgentAction;
use crate::strings::{Text, tokens_used};
use crate::theme::Theme;

/// The thread history as the panel shows it: the search and the threads kept (P4-31).
#[derive(Debug, Default)]
pub(super) struct HistoryView {
    pub(super) query: String,
    pub(super) threads: Vec<history::ThreadRecord>,
    /// The thread reopened, by its index in `threads`.
    pub(super) open: Option<usize>,
}

impl AgentPanel {
    /// Shows the thread history, `threads` the threads kept, the newest first (P4-31).
    pub fn show_history(&mut self, threads: Vec<history::ThreadRecord>) {
        self.history = Some(HistoryView {
            query: String::new(),
            threads,
            open: None,
        });
    }

    /// The thread history: a search over the threads kept, and one reopened with its messages,
    /// its checkpoint and the hunks it staged that still wait for a decision (P4-31).
    pub(super) fn history_ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        staged: &[StagedHunk],
    ) -> Option<AgentAction> {
        let mut action = None;
        let view = self.history.as_mut()?;
        if ui.small_button(Text::AgentHistoryBack.get()).clicked() {
            if view.open.is_some() {
                view.open = None;
            } else {
                self.history = None;
            }
            return None;
        }
        if let Some(record) = view.open.and_then(|index| view.threads.get(index)) {
            ui.label(RichText::new(&record.title).strong());
            theme.muted_wrapped(ui, &tokens_used(record.tokens));
            theme.transcript_view(ui, &record.transcript);
            theme.summaries_view(ui, &record.summaries);
            theme.muted_wrapped(ui, &record.outcome);
            if let Some(number) = record.checkpoint {
                ui.horizontal(|ui| {
                    theme.muted_wrapped(ui, &format!("{} {number}", Text::AgentCheckpoint.get()));
                    if ui.button(Text::AgentRestore.get()).clicked() {
                        action = Some(AgentAction::Restore(number));
                    }
                });
            }
            let waiting: Vec<StagedHunk> = staged
                .iter()
                .filter(|hunk| record.staged.contains(&u64::from(hunk.id.get())))
                .cloned()
                .collect();
            if !waiting.is_empty() {
                action = theme.changes(ui, &waiting).or(action);
            }
            return action;
        }
        let search = ui.add(
            egui::TextEdit::singleline(&mut view.query)
                .hint_text(Text::AgentHistorySearch.get())
                .desired_width(f32::INFINITY),
        );
        search.accessible_name(Text::AgentHistorySearch.get());
        if view.threads.is_empty() {
            theme.muted_wrapped(ui, Text::AgentNoHistory.get());
        }
        let mut chosen = None;
        for (index, record) in view.threads.iter().enumerate() {
            if !record.matches(&view.query) {
                continue;
            }
            if ui.selectable_label(false, &record.title).clicked() {
                chosen = Some(index);
            }
        }
        if chosen.is_some() {
            view.open = chosen;
        }
        action
    }
}
