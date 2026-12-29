// SPDX-License-Identifier: GPL-3.0-or-later

//! The map view's toolbar.

use eframe::egui;
use eframe::egui::Ui;
use qs_layout::{MapGrid, MapPanes, MapShading};

use super::MapEditor;
use super::actions::{MapAction, ViewSetting};
use super::shown::ShowFilter;
use crate::icons::{Icon, Toggled};
use crate::map::scene::LinkView;
use crate::map::shading::ShadedView;
use crate::strings::{Text, panes_text};

impl MapEditor {
    /// The links shown and the filter by skill and game; the filter chosen.
    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        (layout, shading): (MapPanes, MapShading),
        width: f32,
    ) -> Vec<MapAction> {
        let mut actions = Vec::new();
        // Wrapping, so the tools and their settings never widen the view past the centre.
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(width);
            self.tools.toolbar(ui);
            ui.separator();
            if let Some(shading) = ShadedView::toolbar(ui, shading) {
                actions.push(MapAction::View(ViewSetting::Shading(shading)));
            }
            ui.separator();
            // The pickers keep egui's combo width and cut a long choice short, so a row wraps
            // before one rather than letting it run past the centre (P7-12, large text).
            let combo = ui.spacing().combo_width;
            let panes = egui::ComboBox::from_id_salt(
                ui.scope_id().with(core::any::TypeId::of::<MapPanes>()),
            )
            .width(combo)
            .truncate()
            .selected_text(panes_text(layout).get())
            .show_ui(ui, |ui| {
                for choice in MapPanes::ALL {
                    if ui
                        .selectable_label(layout == choice, panes_text(choice).get())
                        .clicked()
                    {
                        actions.push(MapAction::View(ViewSetting::Panes(choice)));
                    }
                }
            });
            // A choice cut short is read whole on hover.
            panes
                .response
                .accessible_name(Text::MapPanesPicker.get())
                .on_hover_text(panes_text(layout).get());
            ui.separator();
            let text = ui.visuals().text_color();
            Icon::Grid.sign(ui, text, Text::MapGrid);
            let grid = self.tools.grid;
            let picked = egui::ComboBox::from_id_salt(
                ui.scope_id().with(core::any::TypeId::of::<MapGrid>()),
            )
            .width(combo)
            .selected_text(grid.to_string())
            .show_ui(ui, |ui| {
                for choice in MapGrid::all() {
                    if ui
                        .selectable_label(grid == choice, choice.to_string())
                        .clicked()
                    {
                        actions.push(MapAction::View(ViewSetting::Grid(choice)));
                    }
                }
            });
            picked
                .response
                .accessible_name(Text::MapGridPicker.get())
                .on_hover_text(Text::MapGridPicker.get());
            ui.separator();
            let (state, other) = match self.shown.links {
                LinkView::All => (Toggled::On, LinkView::Selection),
                LinkView::Selection => (Toggled::Off, LinkView::All),
            };
            if Icon::Link
                .toggle(ui, state, Text::MapLinksAll, Text::MapLinksHint)
                .clicked()
            {
                self.shown.links = other;
            }
            ui.separator();
            let show_label = egui::WidgetText::from(Icon::Show.char().to_string())
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Body,
                )
                .size()
                .x;
            let row_started = ui.available_size_before_wrap().x < ui.max_rect().width();
            let show_row = show_label + ui.spacing().item_spacing.x + combo;
            if row_started && ui.available_size_before_wrap().x < show_row {
                // The label is no use apart from its picker.
                ui.end_row();
            }
            let text = ui.visuals().text_color();
            Icon::Show.sign(ui, text, Text::MapShow);
            let show = egui::ComboBox::from_id_salt(
                ui.scope_id().with(core::any::TypeId::of::<ShowFilter>()),
            )
            .width(combo)
            .truncate()
            .selected_text(self.shown.filter.text().get())
            .show_ui(ui, |ui| {
                for show in ShowFilter::ALL {
                    if ui
                        .selectable_label(self.shown.filter == show, show.text().get())
                        .clicked()
                    {
                        actions.push(MapAction::Filter(show));
                    }
                }
                ui.separator();
                // The selected lights' reach is always drawn; this draws every light's.
                let mut every = self.shown.lights == LinkView::All;
                if ui.checkbox(&mut every, Text::MapLightsAll.get()).changed() {
                    self.shown.lights = if every {
                        LinkView::All
                    } else {
                        LinkView::Selection
                    };
                }
            });
            show.response
                .accessible_name(Text::MapShowPicker.get())
                .on_hover_text(self.shown.filter.text().get());
        });
        actions
    }
}
