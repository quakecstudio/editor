// SPDX-License-Identifier: GPL-3.0-or-later

//! The Properties panel while a map is open: [`MapEditor::properties`] lists its sections, from
//! the top down.

use eframe::egui::{RichText, Ui};
use qs_map_edit::{EntityIndex, Keep, MapReport};

use crate::icons::Icon;
use crate::map::groups::selection_ui;
use crate::strings::Text;
use crate::theme::{Theme, Token};

use super::MapEditor;
use super::actions::MapAction;

/// What the map editor says about the map's file on disk (P5-17).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DiskNotice {
    /// Nothing: the file is the one read or saved.
    #[default]
    None,
    /// Another program changed it while the map had unsaved edits.
    Changed,
    /// The same, with how the file differs, one line each.
    Compared(Vec<String>),
}

impl DiskNotice {
    /// Says that the file changed, with the ways to settle it: none when nothing changed.
    fn ui(&self, ui: &mut Ui, theme: &Theme) -> Vec<MapAction> {
        let mut actions = Vec::new();
        if *self == Self::None {
            return actions;
        }
        ui.label(RichText::new(Text::MapChangedOnDisk.get()).color(theme.color(Token::StatusWarn)));
        ui.horizontal_wrapped(|ui| {
            if Icon::FromDisk.tool(ui, Text::MapReloadFromDisk).clicked() {
                actions.push(MapAction::Resolve(Keep::Disk));
            }
            if Icon::KeepMine.tool(ui, Text::MapKeepMine).clicked() {
                actions.push(MapAction::Resolve(Keep::Mine));
            }
            if Icon::Compare.tool(ui, Text::MapCompare).clicked() {
                actions.push(MapAction::Compare);
            }
        });
        if let Self::Compared(lines) = self {
            for line in lines {
                ui.label(RichText::new(line).color(theme.color(Token::TextMuted)));
            }
        }
        ui.separator();
        actions
    }
}

impl MapEditor {
    /// The Properties panel: why the last command was refused, the checks and the camera, the
    /// notices, the brushes selected, and the keys of the entity selected; what it asked for.
    pub fn properties(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        report: Option<&MapReport>,
    ) -> Vec<MapAction> {
        let mut actions = Vec::new();
        if let Some(refused) = &self.refused {
            ui.label(RichText::new(refused).color(theme.color(Token::StatusError)));
        }
        ui.horizontal_wrapped(|ui| {
            if Icon::Leak.tool(ui, Text::MapCheckLeaks).clicked() {
                actions.push(MapAction::CheckLeaks);
            }
            ui.add_enabled_ui(self.camera().is_some(), |ui| {
                if Icon::Play.tool(ui, Text::MapPlayFromHere).clicked() {
                    actions.push(MapAction::PlayFromHere);
                }
            });
        });
        self.cameras.place_ui(ui);
        actions.extend(self.cameras.settings_ui(ui));
        actions.extend(self.review.properties(ui, theme));
        actions.extend(self.profiles.controls(ui, theme));
        self.checks.leaks.properties(ui, theme, report);
        self.checks.budget.properties(ui, theme);
        self.checks.playable.properties(ui, theme);
        actions.extend(self.disk.ui(ui, theme));
        actions.extend(self.selection_properties(ui, theme));
        let also: Vec<EntityIndex> = self.also.iter().copied().collect();
        actions.extend(self.key_editor.ui(
            ui,
            theme,
            &also,
            (&self.classes, &self.drawn.scene, &mut self.linking),
        ));
        actions
    }

    /// The brushes and faces selected, how the selection can be grouped, and the map's layers.
    fn selection_properties(&mut self, ui: &mut Ui, theme: &Theme) -> Vec<MapAction> {
        let mut actions = Vec::new();
        let textures = &self.browsers.textures;
        let size_of = |name: &str| textures.size(name);
        let mut chosen: Vec<EntityIndex> = self.key_editor.entity().into_iter().collect();
        chosen.extend(self.also.iter().copied());
        actions.extend(
            self.tools
                .properties(
                    ui,
                    &self.drawn.scene,
                    textures.selected(),
                    &size_of,
                    &chosen,
                )
                .into_iter()
                .map(MapAction::Brush),
        );
        let world = self.world_brushes();
        let grouping = self.grouping(&chosen, &world);
        actions.extend(
            selection_ui(ui, &chosen, grouping)
                .into_iter()
                .map(MapAction::Group),
        );
        actions.extend(
            theme
                .layers_ui(ui, &self.layers.all, &mut self.layers.current)
                .into_iter()
                .map(MapAction::Group),
        );
        actions
    }
}
