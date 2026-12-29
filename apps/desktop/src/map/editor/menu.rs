// SPDX-License-Identifier: GPL-3.0-or-later

//! The map view's context menu.

use eframe::egui;
use qs_map_edit::{EntityIndex, EntityKeys};

use crate::map::groups::GroupAction;
use crate::strings::{Text, select_all_of};

use super::MapEditor;
use super::actions::{MapAction, MenuAction};
use super::pane::PaneFrame;

impl MapEditor {
    /// The view's context menu, as TrenchBroom's (P7-08): group and ungroup, a brush entity of
    /// the world's brushes selected and back, a point entity where it opened, every entity of
    /// the selection's class, hide and isolate, and the layer to move the selection to.
    pub(super) fn context_menu(&self, pane: &PaneFrame<'_>) -> Vec<MapAction> {
        let (selected, selection) = (pane.frame.selected, &pane.selection);
        let at = self.menu_place(pane);
        let chosen: Vec<EntityIndex> = selection.iter().copied().collect();
        let world = self.world_brushes();
        let grouping = self.grouping(&chosen, &world);
        let class_of = |brush: bool| -> Vec<&String> {
            self.classes
                .names
                .iter()
                .filter(|name| {
                    self.classes
                        .looks
                        .get(*name)
                        .is_some_and(|look| look.brush == brush)
                })
                .collect()
        };
        let shape_of =
            |entity: EntityIndex| self.drawn.scene.entities.iter().find(|s| s.index == entity);
        let brush_entity = selected.filter(|&entity| shape_of(entity).is_some_and(|s| s.brush));
        let classname = selected.and_then(|entity| shape_of(entity)?.classname.clone());
        let in_group = self.key_editor.keys().is_some_and(EntityKeys::in_group);
        let mut asked = Vec::new();
        let _menu = pane.response.clone().context_menu(|ui| {
            // L-76: fire the one entity selected and see what its targets do.
            if let Some(entity) = selected.filter(|_| selection.len() == 1)
                && ui
                    .button(Text::MapFire.get())
                    .on_hover_text(Text::MapFireHint.get())
                    .clicked()
            {
                asked.push(MapAction::Fire(entity));
            }
            if ui
                .add_enabled(grouping.any(), egui::Button::new(Text::MapGroup.get()))
                .clicked()
            {
                asked.push(MapAction::Group(grouping.grouped()));
            }
            if let Some(group) = grouping.group
                && ui.button(Text::MapUngroup.get()).clicked()
            {
                asked.push(MapAction::Group(GroupAction::Ungroup(group)));
            }
            if !world.is_empty() {
                ui.menu_button(Text::MapCreateBrushEntity.get(), |ui| {
                    for name in class_of(true) {
                        if ui.button(name).clicked() {
                            asked.push(MapAction::Menu(MenuAction::MakeBrushEntity(
                                name.clone(),
                                world.clone(),
                            )));
                        }
                    }
                });
            }
            if let Some(entity) = brush_entity
                && ui.button(Text::MapMakeStructural.get()).clicked()
            {
                asked.push(MapAction::Menu(MenuAction::MakeStructural(entity)));
            }
            if in_group && ui.button(Text::MapExtractLinked.get()).clicked() {
                asked.push(MapAction::Menu(MenuAction::ExtractLinked(chosen.clone())));
            }
            if let Some(at) = at {
                ui.menu_button(Text::MapCreatePointEntity.get(), |ui| {
                    for name in class_of(false) {
                        if ui.button(name).clicked() {
                            asked.push(MapAction::Place(name.clone(), at));
                        }
                    }
                });
            }
            if let Some(classname) = &classname
                && ui.button(select_all_of(classname)).clicked()
            {
                let all = self
                    .drawn
                    .scene
                    .entities
                    .iter()
                    .filter(|shape| shape.classname.as_ref() == Some(classname))
                    .map(|shape| shape.index)
                    .collect();
                asked.push(MapAction::Menu(MenuAction::SelectAll(all)));
            }
            if !chosen.is_empty() {
                if ui.button(Text::MapHide.get()).clicked() {
                    asked.push(MapAction::Group(GroupAction::Hide(chosen.clone())));
                }
                if ui.button(Text::MapIsolate.get()).clicked() {
                    asked.push(MapAction::Group(GroupAction::Isolate(chosen.clone())));
                }
                if !self.layers.all.is_empty() {
                    ui.menu_button(Text::MapMoveToLayer.get(), |ui| {
                        for layer in &self.layers.all {
                            if ui.button(&layer.name).clicked() {
                                for &entity in &chosen {
                                    asked.push(MapAction::MoveTo(entity, layer.entity));
                                }
                            }
                        }
                    });
                }
            }
            if !asked.is_empty() {
                ui.close();
            }
        });
        asked
    }
}
