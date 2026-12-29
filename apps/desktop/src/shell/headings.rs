// SPDX-License-Identifier: GPL-3.0-or-later

//! The headings and notes every panel is made of.

use eframe::egui;
use eframe::egui::{Response, RichText, Sense, Ui, accesskit};

use crate::help::Topic;
use crate::strings::Text;
use crate::theme::{Theme, Token, semibold};

impl Theme {
    /// A panel section's heading: a heading to a screen reader, and where the keyboard lands when
    /// a focus command names the panel, so Tab moves on into the section.
    pub(crate) fn heading(&self, ui: &mut Ui, text: Text) -> Response {
        let response = ui.add(
            egui::Label::new(
                RichText::new(text.get())
                    .family(semibold())
                    .size(self.type_scale.panel_heading.size),
            )
            .sense(Sense::focusable_noninteractive()),
        );
        // egui gives a label its text as a value; a heading is read by its label.
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(accesskit::Role::Heading);
            node.set_label(text.get());
        });
        response
    }

    /// A line of muted text, wrapped to the panel's width.
    pub(crate) fn note(&self, ui: &mut Ui, text: Text) {
        ui.add(
            egui::Label::new(RichText::new(text.get()).color(self.color(Token::TextMuted))).wrap(),
        );
    }
}

impl Topic {
    /// A panel section: its heading, named for this topic, with its help and, until it has content,
    /// one line of explanation; the heading's response.
    pub(crate) fn section(self, ui: &mut Ui, theme: &Theme, empty: Text) -> Response {
        let heading = self.heading_with_help(ui, theme, self.title());
        theme.note(ui, empty);
        heading
    }

    /// A panel's heading with its help button beside it (P7-11): the heading's response.
    pub(crate) fn heading_with_help(self, ui: &mut Ui, theme: &Theme, text: Text) -> Response {
        ui.horizontal(|ui| {
            let response = theme.heading(ui, text);
            self.button(ui, theme);
            response
        })
        .inner
    }
}
