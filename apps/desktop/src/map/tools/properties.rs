// SPDX-License-Identifier: GPL-3.0-or-later

//! The selected brushes in the Properties panel: their size, texture alignment and edits.

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui;
use eframe::egui::Ui;
use qs_map_edit::{BrushIndex, EntityIndex};
use qs_units::Axis;

use super::BrushTools;
use super::action::{BrushAction, TextureChange};
use super::tool::MapTool;
use crate::icons::Icon;
use crate::map::editor::Arrange;
use crate::map::scene::Scene;
use crate::strings::{Text, apply_texture, selection_size};

/// The width of the field the prefab's name is typed in, in points.
const PREFAB_NAME_WIDTH: f32 = 140.0;

/// The step a texture field moves by per point dragged.
const ALIGN_STEP: f64 = 1.0;

/// The step a texture scale field moves by per point dragged.
const SCALE_STEP: f64 = 0.05;

/// A part of a texture's alignment, as the Properties panel edits it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum AlignPart {
    Shift,
    Rotate,
    Scale,
}

/// The texture alignment fields of the Properties panel, and the parts edited since the last
/// Align, which alone it sets.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct AlignFields {
    pub(super) shift: [f64; 2],
    pub(super) rotate: f64,
    pub(super) scale: [f64; 2],
    pub(super) edited: BTreeSet<AlignPart>,
}

impl Default for AlignFields {
    fn default() -> Self {
        Self {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
            edited: BTreeSet::new(),
        }
    }
}

impl AlignFields {
    /// The fields, each edit remembered until the next Align.
    fn ui(&mut self, ui: &mut Ui) {
        egui::Grid::new(ui.scope_id().with(core::any::TypeId::of::<Self>())).show(ui, |ui| {
            ui.label(Text::MapTextureShift.get());
            for (shift, name) in self
                .shift
                .iter_mut()
                .zip([Text::MapTextureShiftX, Text::MapTextureShiftY])
            {
                let field = ui.add(egui::DragValue::new(shift).speed(ALIGN_STEP));
                if field.accessible_name(name.get()).changed() {
                    self.edited.insert(AlignPart::Shift);
                }
            }
            ui.end_row();
            ui.label(Text::MapTextureRotate.get());
            let rotate = ui.add(egui::DragValue::new(&mut self.rotate).speed(ALIGN_STEP));
            if rotate
                .accessible_name(Text::MapTextureRotation.get())
                .changed()
            {
                self.edited.insert(AlignPart::Rotate);
            }
            ui.end_row();
            ui.label(Text::MapTextureScale.get());
            for (scale, name) in self
                .scale
                .iter_mut()
                .zip([Text::MapTextureScaleX, Text::MapTextureScaleY])
            {
                let field = ui.add(egui::DragValue::new(scale).speed(SCALE_STEP));
                if field.accessible_name(name.get()).changed() {
                    self.edited.insert(AlignPart::Scale);
                }
            }
            ui.end_row();
        });
    }

    /// The change setting the parts edited.
    pub(super) fn change(&self) -> TextureChange {
        let edited = |part| self.edited.contains(&part);
        TextureChange {
            texture: None,
            shift: edited(AlignPart::Shift).then_some(self.shift),
            rotate: edited(AlignPart::Rotate).then_some(self.rotate),
            scale: edited(AlignPart::Scale).then_some(self.scale),
        }
    }
}

/// The degrees the Turn button turns the selection by at first: TrenchBroom's grid angle
/// (`Grid::angle`, 15 degrees).
pub(super) const TURN_BY: f64 = 15.0;

impl BrushTools {
    /// The selection flipped along an axis or turned by any angle, as TrenchBroom's Flip and
    /// Rotate tool (P7-08).
    fn arrange_row(
        &mut self,
        ui: &mut Ui,
        entities: &[EntityIndex],
        scene: &Scene,
    ) -> Vec<BrushAction> {
        let mut asked = Vec::new();
        // TrenchBroom's Select Siblings (its Ctrl+B is Compile here): every brush of the
        // entities holding the brushes selected.
        if Icon::Siblings.tool(ui, Text::MapSelectSiblings).clicked() {
            let siblings = scene.siblings(&self.chosen);
            self.choose(siblings, scene);
        }
        ui.horizontal_wrapped(|ui| {
            let turn = ui.add(
                egui::DragValue::new(&mut self.fields.turn_by)
                    .speed(1.0)
                    .suffix(Text::DegreesSuffix.get()),
            );
            turn.accessible_name(Text::MapTurnBy.get());
            if Icon::Turn.tool(ui, Text::MapTurn).clicked() {
                self.reshaped.clone_from(&self.chosen);
                asked.push(BrushAction::Arrange(Arrange::Turn(
                    entities.to_vec(),
                    self.chosen.clone(),
                    self.fields.turn_by,
                )));
            }
            for (axis, icon, text) in [
                (Axis::X, Icon::FlipX, Text::MapFlipX),
                (Axis::Y, Icon::FlipY, Text::MapFlipY),
                (Axis::Z, Icon::FlipZ, Text::MapFlipZ),
            ] {
                if icon.tool(ui, text).clicked() {
                    self.reshaped.clone_from(&self.chosen);
                    asked.push(BrushAction::Arrange(Arrange::Flip(
                        entities.to_vec(),
                        self.chosen.clone(),
                        axis,
                    )));
                }
            }
        });
        asked
    }

    /// The selected brushes' size, texture alignment and buttons in the Properties panel, the
    /// texture chosen in the browser `texture`; what they asked for.
    pub(crate) fn properties(
        &mut self,
        ui: &mut Ui,
        scene: &Scene,
        texture: Option<&str>,
        size_of: &dyn Fn(&str) -> Option<[u32; 2]>,
        entities: &[EntityIndex],
    ) -> Vec<BrushAction> {
        if !self.uv.is_empty() {
            let mut actions = self.uv.properties(ui, scene, size_of);
            actions.extend(self.face_properties(ui));
            return actions;
        }
        let Some(&(entity, first)) = self.chosen.first() else {
            return Vec::new();
        };
        ui.label(egui::RichText::new(Text::MapBrushes.get()).strong());
        if let Some(bounds) = self.bounds(scene) {
            ui.label(selection_size(bounds.size()));
        }
        let mut actions = self.arrange_row(ui, entities, scene);
        actions.extend(self.texture_properties(ui, texture));
        if !actions.is_empty() {
            return actions;
        }
        actions.extend(self.combine_row(ui, entity, first));
        if actions.is_empty() {
            let brushes: Vec<BrushIndex> = self
                .chosen
                .iter()
                .filter(|&&(e, _)| e == entity)
                .map(|&(_, b)| b)
                .collect();
            actions.extend(self.tool_properties(ui, entity, first, &brushes));
        }
        if actions.is_empty() && self.tool == MapTool::Vertex {
            actions.extend(self.corner_properties(ui));
        }
        if !actions.is_empty() {
            self.chosen.clear();
        }
        actions.extend(self.prefab_row(ui, entities));
        ui.separator();
        actions
    }

    /// The texture alignment fields, Align, which sets the parts edited on every selected
    /// brush, and the button that puts `texture` on them.
    fn texture_properties(&mut self, ui: &mut Ui, texture: Option<&str>) -> Vec<BrushAction> {
        let mut by_entity: BTreeMap<EntityIndex, Vec<BrushIndex>> = BTreeMap::new();
        for &(entity, brush) in &self.chosen {
            by_entity.entry(entity).or_default().push(brush);
        }
        let change = |change: TextureChange| {
            by_entity
                .iter()
                .map(|(&e, brushes)| BrushAction::Texture(e, brushes.clone(), change.clone()))
                .collect::<Vec<_>>()
        };
        let align = &mut self.fields.align;
        align.ui(ui);
        let mut actions = Vec::new();
        ui.horizontal_wrapped(|ui| {
            let edited = !align.edited.is_empty();
            let align_now = ui
                .add_enabled_ui(edited, |ui| Icon::Align.tool(ui, Text::MapAlignTexture))
                .inner;
            if align_now.clicked() {
                actions.extend(change(align.change()));
                align.edited.clear();
            }
            if let Some(name) = texture
                && Icon::Paint.tool_named(ui, &apply_texture(name)).clicked()
            {
                actions.extend(change(TextureChange {
                    texture: Some(name.to_owned()),
                    ..TextureChange::default()
                }));
            }
        });
        actions
    }

    /// Subtract, Merge and Delete for the selected brushes, `first` of `entity` first.
    fn combine_row(&self, ui: &mut Ui, entity: EntityIndex, first: BrushIndex) -> Vec<BrushAction> {
        let one_entity = self.chosen.iter().all(|&(e, _)| e == entity);
        let mut actions = Vec::new();
        ui.horizontal_wrapped(|ui| {
            let subtract = ui
                .add_enabled_ui(self.chosen.len() == 1, |ui| {
                    Icon::Subtract.tool(ui, Text::MapSubtract)
                })
                .inner;
            if subtract.clicked() {
                actions.push(BrushAction::Subtract(entity, first));
            }
            let merge = self.chosen.len() >= 2 && one_entity;
            let merged = ui
                .add_enabled_ui(merge, |ui| Icon::Merge.tool(ui, Text::MapMerge))
                .inner;
            if merged.clicked() {
                let brushes = self.chosen.iter().map(|&(_, b)| b).collect();
                actions.push(BrushAction::Merge(entity, brushes));
            }
            if Icon::Delete.tool(ui, Text::MapDeleteBrush).clicked() {
                let mut doomed = self.chosen.clone();
                // Last first, so each index still names its brush when its turn comes.
                doomed.sort_by(|a, b| b.cmp(a));
                actions.extend(doomed.into_iter().map(|(e, b)| BrushAction::Delete(e, b)));
            }
        });
        actions
    }

    /// The name to save the selection as a prefab under, and Save (P6-23).
    fn prefab_row(&mut self, ui: &mut Ui, entities: &[EntityIndex]) -> Option<BrushAction> {
        let name = &mut self.fields.prefab_name;
        let mut saved = None;
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(Text::MapPrefabName.get());
            ui.add(egui::TextEdit::singleline(name).desired_width(PREFAB_NAME_WIDTH))
                .labelled_by(label.id);
            let named = !name.trim().is_empty();
            let save = ui
                .add_enabled_ui(named, |ui| Icon::Save.tool(ui, Text::MapSavePrefab))
                .inner;
            if save.clicked() {
                saved = Some(BrushAction::SavePrefab(
                    name.trim().to_owned(),
                    self.chosen.clone(),
                    entities.to_vec(),
                ));
            }
        });
        saved
    }
}
