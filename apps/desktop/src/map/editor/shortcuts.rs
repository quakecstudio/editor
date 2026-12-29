// SPDX-License-Identifier: GPL-3.0-or-later

//! The map view's keys, as TrenchBroom has them.

use std::collections::BTreeSet;

use eframe::egui::Ui;
use qs_layout::{MapGrid, ViewKey};
use qs_map_edit::{BrushIndex, EntityIndex, MAP_SELECT};
use qs_render::Camera;
use qs_units::{Axis, DVec3, Vec3};

use crate::keymap;
use crate::map::panes::Pane;
use crate::map::select::{Picked, Region};
use crate::map::tools::BrushAction;

use super::MapEditor;
use super::actions::{Arrange, MapAction};

/// TrenchBroom turns a selection by a right angle (`half_pi`).
const QUARTER_TURN: f64 = 90.0;

/// A selection key's command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectKey {
    /// Select All.
    All,
    /// Invert Selection.
    Invert,
    /// Deselect All.
    Clear,
    /// Select what the selected brushes pick.
    By(Region),
}

/// TrenchBroom's keys that flip and turn the selection: Cmd+F (its Ctrl+F) flips it across the
/// view, along the map axis nearest the camera's right, Cmd+Alt+F flips it up and down, and
/// Alt with Left or Right turns it a right angle about the vertical.
pub(super) fn arrange_keys(
    ui: &Ui,
    camera: &Option<Camera>,
    entities: &BTreeSet<EntityIndex>,
    brushes: &[(EntityIndex, BrushIndex)],
) -> Vec<MapAction> {
    if entities.is_empty() && brushes.is_empty() {
        return Vec::new();
    }
    let across = camera.map_or(Axis::X, |camera| {
        let [_, right, _] = camera.axes();
        if right.x().abs() >= right.y().abs() {
            Axis::X
        } else {
            Axis::Y
        }
    });
    let mut asked = Vec::new();
    ui.input_mut(|i| {
        if keymap::pressed(i, ViewKey::FlipVertical) {
            asked.push(Arrange::Flip(Vec::new(), Vec::new(), Axis::Z));
        }
        if keymap::pressed(i, ViewKey::FlipHorizontal) {
            asked.push(Arrange::Flip(Vec::new(), Vec::new(), across));
        }
        if keymap::pressed(i, ViewKey::YawClockwise) {
            asked.push(Arrange::Turn(Vec::new(), Vec::new(), -QUARTER_TURN));
        }
        if keymap::pressed(i, ViewKey::YawCounterClockwise) {
            asked.push(Arrange::Turn(Vec::new(), Vec::new(), QUARTER_TURN));
        }
    });
    let whole: Vec<EntityIndex> = entities.iter().copied().collect();
    asked
        .into_iter()
        .map(|arrange| {
            MapAction::Arrange(match arrange {
                Arrange::Flip(_, _, axis) => Arrange::Flip(whole.clone(), brushes.to_vec(), axis),
                Arrange::Turn(_, _, degrees) => {
                    Arrange::Turn(whole.clone(), brushes.to_vec(), degrees)
                }
            })
        })
        .collect()
}

/// TrenchBroom's grid keys (its "Increase Grid Size", "Decrease Grid Size" and "Set Grid Size"
/// actions): + doubles `grid` and - halves it; 1 to 9 set 1 to 256 units.
pub(super) fn grid_key(ui: &Ui, grid: MapGrid) -> Option<MapGrid> {
    const DIGITS: [ViewKey; 9] = [
        ViewKey::Grid1,
        ViewKey::Grid2,
        ViewKey::Grid4,
        ViewKey::Grid8,
        ViewKey::Grid16,
        ViewKey::Grid32,
        ViewKey::Grid64,
        ViewKey::Grid128,
        ViewKey::Grid256,
    ];
    ui.input_mut(|i| {
        if keymap::pressed(i, ViewKey::GridCoarser) {
            return Some(grid.coarser());
        }
        if keymap::pressed(i, ViewKey::GridFiner) {
            return Some(grid.finer());
        }
        let digit = DIGITS.iter().position(|&key| keymap::pressed(i, key))?;
        let power = u8::try_from(digit).ok()?;
        MapGrid::try_from(f64::from(power).exp2()).ok()
    })
}

/// TrenchBroom's keys on the selection: the arrows and Page Up and Down move it by the grid,
/// along the map axis nearest the camera's; Alt with Left or Right turns it; Delete deletes it;
/// Ctrl+D (Cmd+D) duplicates it.
pub(super) fn selection_keys(
    ui: &Ui,
    camera: &Camera,
    entity: EntityIndex,
    grid: MapGrid,
) -> Vec<MapAction> {
    let step = grid.units();
    let [forward, right, _] = camera.axes();
    let snap = |v: Vec3| -> DVec3 {
        if v.x().abs() >= v.y().abs() {
            DVec3::new(f64::from(v.x().signum()) * step, 0.0, 0.0)
        } else {
            DVec3::new(0.0, f64::from(v.y().signum()) * step, 0.0)
        }
    };
    let negate = |v: DVec3| v.map(|c| -c);
    let mut actions = Vec::new();
    ui.input_mut(|i| {
        let moves = [
            (ViewKey::MoveForward, snap(forward)),
            (ViewKey::MoveBackward, negate(snap(forward))),
            (ViewKey::MoveRight, snap(right)),
            (ViewKey::MoveLeft, negate(snap(right))),
            (ViewKey::MoveUp, DVec3::new(0.0, 0.0, step)),
            (ViewKey::MoveDown, DVec3::new(0.0, 0.0, -step)),
        ];
        for (key, by) in moves {
            if keymap::pressed(i, key) {
                actions.push(MapAction::Move(entity, by));
            }
        }
        if keymap::pressed(i, ViewKey::Delete) {
            actions.push(MapAction::Delete(entity));
        }
        if keymap::pressed(i, ViewKey::Duplicate) {
            actions.push(MapAction::Duplicate(entity));
        }
    });
    actions
}

impl MapEditor {
    /// TrenchBroom's selection keys (P7-08): Cmd+A selects everything, Cmd+Alt+A inverts the
    /// selection and Cmd+Shift+A clears it; Cmd+T, Cmd+E and Cmd+Shift+E select what the
    /// selected brushes touch, hold, or hold stretched along the view's axis, and delete them,
    /// as TrenchBroom's Select Touching, Inside and Tall do.
    pub(super) fn select_keys(
        &mut self,
        ui: &Ui,
        pane: Pane,
        selection: &BTreeSet<EntityIndex>,
        hidden: &BTreeSet<EntityIndex>,
    ) -> Vec<MapAction> {
        let tall = match pane {
            Pane::Plan(plan) => plan.axis(),
            // Select Tall stretches along the vertical in the 3D view, as the top view sees it.
            Pane::Perspective => Axis::Z,
        };
        let asked = ui.input_mut(|i| {
            if keymap::pressed(i, ViewKey::InvertSelection) {
                Some(SelectKey::Invert)
            } else if keymap::command_pressed(i, MAP_SELECT) {
                Some(SelectKey::Clear)
            } else if keymap::pressed(i, ViewKey::SelectAll) {
                Some(SelectKey::All)
            } else if keymap::pressed(i, ViewKey::SelectTall) {
                Some(SelectKey::By(Region::Tall(tall)))
            } else if keymap::pressed(i, ViewKey::SelectInside) {
                Some(SelectKey::By(Region::Inside))
            } else if keymap::pressed(i, ViewKey::SelectTouching) {
                Some(SelectKey::By(Region::Touching))
            } else {
                None
            }
        });
        let Some(asked) = asked else {
            return Vec::new();
        };
        let now = Picked {
            entities: selection.iter().copied().collect(),
            brushes: self.tools.chosen().to_vec(),
        };
        let mut actions = Vec::new();
        let picked = match asked {
            SelectKey::All => self.drawn.scene.all(hidden),
            SelectKey::Invert => self.drawn.scene.inverted(&now, hidden),
            SelectKey::Clear => Picked::default(),
            SelectKey::By(region) => {
                let mut picked = self.drawn.scene.picked_by(&now.brushes, region, hidden);
                // The selecting brushes go, the last of each entity first so the rest keep
                // their places; the brushes picked after one in its entity move down a place.
                let mut gone = now.brushes;
                gone.sort();
                for &(entity, brush) in gone.iter().rev() {
                    actions.push(MapAction::Brush(BrushAction::Delete(entity, brush)));
                }
                for (entity, brush) in &mut picked.brushes {
                    let before = gone
                        .iter()
                        .filter(|&&(e, b)| e == *entity && b < *brush)
                        .count();
                    *brush = BrushIndex::new(brush.get().saturating_sub(before));
                }
                picked
            }
        };
        let mut entities = picked.entities.into_iter();
        let first = entities.next();
        self.also = entities.collect();
        actions.insert(0, MapAction::Select(first));
        self.tools.choose(picked.brushes, &self.drawn.scene);
        actions
    }
}
