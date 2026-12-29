// SPDX-License-Identifier: GPL-3.0-or-later

//! The map editor (P5-06, MAP-4, MAP-20, P5-13, MAP-27): the open map in 3D as lines, its
//! entities as boxes and model wireframes, picked with the mouse and edited with TrenchBroom's
//! keys, with the links between them and a filter by skill and game; the entity browser below
//! it, dragged from to place; and the key editor in the Properties panel, with fields chosen
//! from the QuakeC, an eyedropper to link without typing, and editing of several entities at
//! once. Every edit is a [`MapAction`] the shell runs as a `map.*` command, so each has undo.
//! `docs/map-editor.md` maps TrenchBroom's bindings to these.

mod actions;
mod browsers;
mod camera;
mod classes;
mod drawing;
mod drawn;
mod key_editor;
mod linking;
mod menu;
mod pane;
mod properties;
mod shortcuts;
mod shown;
mod toolbar;

use std::collections::BTreeSet;

use eframe::egui::{self, Pos2, Ui};
use eframe::egui_wgpu::RenderState;
use qs_bsp::BspFormat;
use qs_layout::{Layout, MapPanes, MapShading};
use qs_map_edit::uv::FaceRef;
use qs_map_edit::{
    BrushIndex, EntityIndex, LayerId, LayerInfo, MapDocument, MapFound, MapRevision, OutlineRow,
};
use qs_workbench::map::budget::MapBudget;
use qs_workbench::map::playable::Playability;

use crate::map::budget::BudgetView;
use crate::map::groups::{GroupAction, Grouping};
use crate::map::leaks::LeakView;
use crate::map::outline::{OutlineAction, OutlineView};
use crate::map::panes::panes;
use crate::map::playable::PlayView;
use crate::map::profiles::ProfileView;
use crate::map::review::ReviewView;
use crate::map::tools::BrushTools;
use crate::pick::{Answer, Pick};
use crate::theme::Theme;

pub use actions::{Arrange, ClipboardAction, MapAction, MenuAction, ViewSetting};
use browsers::Browsers;
use camera::{Cameras, Framing};
use classes::Classes;
pub(crate) use drawing::{box_lines, rgb};
use drawn::Drawn;
use key_editor::KeyEditor;
use linking::Linking;
use pane::Frame;
pub use properties::DiskNotice;
pub use shown::ShowFilter;
use shown::Shown;

/// The height of the entity browser below the view, in points (the mockup's texture
/// browser), at most half the space.
const BROWSER_HEIGHT: f32 = 188.0;
/// The least height of the map view, in points, however short the centre.
pub(crate) const MIN_VIEW_HEIGHT: f32 = 160.0;
/// The least height of the browser below the view: its tabs and a row of its contents.
const MIN_BROWSER_HEIGHT: f32 = 120.0;
/// The map editor: the tab with the map view, and its part of the Properties panel.
#[derive(Debug, Default)]
pub struct MapEditor {
    /// What the view draws of the open map.
    drawn: Drawn,
    /// Where the views look from.
    cameras: Cameras,
    /// Which entities the view draws.
    shown: Shown,
    /// The brush tools and the brushes selected (P6-08).
    tools: BrushTools,
    /// The entities selected with Shift besides the document's own, which key edits also set.
    also: BTreeSet<EntityIndex>,
    /// The links being made in the view.
    linking: Linking,
    /// The key editor of the entity selected.
    key_editor: KeyEditor,
    /// The project's entity classes.
    classes: Classes,
    /// The tabs below the view.
    browsers: Browsers,
    /// What the map's checks last found.
    checks: Checks,
    /// The map's layers (P5-14).
    layers: Layers,
    /// The map outline in the left panel (P5-16).
    outline: OutlineView,
    /// The compile profiles, the last run and the portals (P6-20).
    profiles: ProfileView,
    /// The map edits waiting for review (P6-21).
    review: ReviewView,
    /// Why the last map command asked for was refused, until one runs.
    refused: Option<String>,
    /// The notice about the map's file on disk.
    disk: DiskNotice,
    /// Whether a pane of the view had the keyboard in the last frame (UI-23).
    keyboard: Keyboard,
    /// Whether the view was asked to take the keyboard: the first pane drawn takes it.
    keyboard_asked: Keyboard,
    /// What a click gives the command line.
    answering: Answering,
    /// Where the view's context menu last opened (P7-08).
    menu_at: Option<Pos2>,
    /// Where each entity's centre was drawn in the last frame, where a link dragged from it
    /// starts.
    centres: Vec<(EntityIndex, Pos2)>,
}

/// What the checks of the map last found, each dropped when the map changes.
#[derive(Debug, Default)]
struct Checks {
    /// The leak check (P6-11).
    leaks: LeakView,
    /// The playability check (L-77).
    playable: PlayView,
    /// The engine's limits (L-79).
    budget: BudgetView,
}

impl Checks {
    /// Drops what was found of the map before its edits `at`. The leak check is the
    /// document's, which drops its own.
    fn follow(&mut self, at: MapRevision) {
        self.playable.follow(at);
        self.budget.follow(at);
    }
}

/// The map's layers.
#[derive(Debug, Default)]
struct Layers {
    all: Vec<LayerInfo>,
    /// The one new brushes and entities go into, or the default layer (P7-08).
    current: Option<EntityIndex>,
}

/// What the command line asks for that a click in the view can give (UI-23).
#[derive(Debug, Default)]
struct Answering {
    asked: Option<Pick>,
    /// What a click gave, until the line reads it.
    answer: Option<Answer>,
}

/// Whether a pane of the map view has the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Keyboard {
    /// A pane has it.
    Here,
    /// Another part of the window has it, or none.
    #[default]
    Elsewhere,
}

impl MapEditor {
    /// Why the last map command was refused, for tests.
    #[cfg(test)]
    pub(crate) fn refused_text(&self) -> Option<String> {
        self.refused.clone()
    }

    /// The leak check shown, for tests.
    #[cfg(test)]
    pub(crate) const fn leaks(&self) -> &LeakView {
        &self.checks.leaks
    }

    /// How many entities are selected besides the document's own selection, for tests.
    #[cfg(test)]
    pub(crate) fn also_count(&self) -> usize {
        self.also.len()
    }

    /// How many brushes are selected, for tests.
    #[cfg(test)]
    pub(crate) fn chosen_count(&self) -> usize {
        self.tools.chosen().len()
    }

    /// Takes why the last map command asked for was refused, or none when it ran.
    pub fn set_refused(&mut self, refused: Option<String>) {
        self.refused = refused;
    }

    /// The filter to read the outline with, when it was read for another revision or filter.
    #[must_use]
    pub fn outline_stale(&self, revision: MapRevision) -> Option<String> {
        self.outline.stale(revision)
    }

    /// Takes the outline's rows, read at `revision` with `filter`.
    pub fn set_outline(&mut self, rows: Vec<OutlineRow>, revision: MapRevision, filter: String) {
        self.outline.set_rows(rows, revision, filter);
    }

    /// Draws the map outline, `selected` marked; what it asked for. A row chosen is selected
    /// and framed in the view on its next frame.
    pub fn outline_ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        selected: Option<EntityIndex>,
    ) -> Vec<MapAction> {
        let mut actions = Vec::new();
        for action in self.outline.ui(ui, theme, selected) {
            match action {
                OutlineAction::Choose(entity) => {
                    self.cameras.frame = Some(Framing::Entity(entity));
                    self.also.clear();
                    actions.push(MapAction::Select(Some(entity)));
                }
                OutlineAction::MoveTo(entity, into) => {
                    actions.push(MapAction::MoveTo(entity, into))
                }
                OutlineAction::Hide(entities) => {
                    actions.push(MapAction::Group(GroupAction::Hide(entities)));
                }
                OutlineAction::Isolate(entities) => {
                    actions.push(MapAction::Group(GroupAction::Isolate(entities)));
                }
                OutlineAction::Lock(entities) => {
                    actions.push(MapAction::Group(GroupAction::Lock(entities)));
                }
            }
        }
        actions
    }

    /// Takes the map's layers (P5-14).
    pub fn set_layers(&mut self, layers: Vec<LayerInfo>) {
        self.layers.all = layers;
    }

    /// The compile profiles, the last run and the portals (P6-20).
    pub(crate) const fn profiles(&self) -> &ProfileView {
        &self.profiles
    }

    /// The map edits waiting for review (P6-21).
    pub(crate) const fn review(&self) -> &ReviewView {
        &self.review
    }

    /// The map edits waiting for review, to change.
    pub(crate) const fn review_mut(&mut self) -> &mut ReviewView {
        &mut self.review
    }

    /// The compile profiles, to change.
    pub(crate) const fn profiles_mut(&mut self) -> &mut ProfileView {
        &mut self.profiles
    }

    /// The brush tools, for tests.
    #[cfg(test)]
    pub(crate) const fn tools(&self) -> &BrushTools {
        &self.tools
    }

    /// Takes what to say about the map's file on disk.
    pub fn set_disk(&mut self, disk: DiskNotice) {
        self.disk = disk;
    }

    /// Where `entity`'s centre was drawn in the last frame, when it was in view.
    #[must_use]
    pub fn drawn_at(&self, entity: EntityIndex) -> Option<Pos2> {
        self.centres
            .iter()
            .find(|(drawn, _)| *drawn == entity)
            .map(|(_, at)| *at)
    }

    /// Takes what `map.budget` found in the map at `at` (L-79).
    pub(crate) fn set_budget(&mut self, found: MapBudget, at: MapRevision) {
        self.checks.budget.set(found, at);
    }

    /// Whether the engine limits shown are `found`, measured at `at`.
    pub(crate) fn shows_budget(&self, found: &MapBudget, at: MapRevision) -> bool {
        self.checks.budget.shows(found, at)
    }

    /// Stops showing the engine limits (L-79).
    pub(crate) fn clear_budget(&mut self) {
        self.checks.budget.clear();
    }

    /// What the engine limits last found, for tests.
    #[cfg(test)]
    pub(crate) const fn budget(&self) -> &BudgetView {
        &self.checks.budget
    }

    /// Takes what `map.playability` found in the map at `at` (L-77).
    pub(crate) fn set_playability(&mut self, found: Playability, at: MapRevision) {
        self.checks.playable.set(found, at);
    }

    /// The map at `at` could not be played, for the reason `why` (L-77).
    pub(crate) fn set_not_played(&mut self, why: String, at: MapRevision) {
        self.checks.playable.set_not_played(why, at);
    }

    /// Draws the view's toolbar, `document` in the view and the entity browser below it, in
    /// all the space `ui` has left; what they asked for.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        document: &MapDocument,
        (settings, state, played): (&Layout, Option<&RenderState>, BspFormat),
    ) -> Vec<MapAction> {
        let (layout, shading) = (settings.map_panes, settings.map_shading);
        self.tools.grid = settings.map_grid;
        self.cameras.follow(settings);
        // The tab's own width, which the toolbar wraps within and the view keeps to, so a long
        // toolbar never widens the view under the Properties panel.
        let bounds = ui.available_rect_before_wrap();
        let mut actions = self.toolbar(ui, (layout, shading), bounds.width());
        let mut full = ui.available_rect_before_wrap();
        full.max.x = full.max.x.min(bounds.max.x);
        // The view and the browser keep their least heights below however many rows the
        // toolbar took; a parent too short for them scrolls (P7-12, large text).
        full.max.y = full
            .max
            .y
            .max(full.min.y + MIN_VIEW_HEIGHT + MIN_BROWSER_HEIGHT);
        let height = BROWSER_HEIGHT
            .min(full.height() / 2.0)
            .max(MIN_BROWSER_HEIGHT)
            .min(full.height() - MIN_VIEW_HEIGHT);
        let (view, below) = full.split_top_bottom_at_y(full.bottom() - height);
        let mut view_ui = ui.new_child(egui::UiBuilder::new().max_rect(view));
        actions.extend(self.view(
            &mut view_ui,
            theme,
            document,
            (layout, shading, state, played),
        ));
        self.checks.follow(document.edits());
        let mut browser_ui = ui.new_child(egui::UiBuilder::new().max_rect(below));
        actions.extend(self.browsers_ui(&mut browser_ui, theme, document));
        if let Some((path, name, dither)) = self.browsers.textures.import_window(ui.ctx(), theme) {
            actions.push(MapAction::ImportTexture(path, name, dither));
        }
        ui.advance_cursor_after_rect(full);
        actions
    }

    /// Draws `document` in all the space `ui` has left, in the panes of the layout chosen,
    /// and reads the mouse and keys; what they asked for.
    fn view(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        document: &MapDocument,
        (layout, shading, state, played): (MapPanes, MapShading, Option<&RenderState>, BspFormat),
    ) -> Vec<MapAction> {
        self.rebuild(document);
        let hidden = self.shown.hidden(document);
        self.shade(document, (shading, state, played), &hidden);
        self.keyboard = Keyboard::Elsewhere;
        let scene = &self.drawn.scene;
        let camera = self.cameras.open_at(|| scene.start_camera(document));
        let seconds = ui.input(|i| i.stable_dt);
        if self.checks.leaks.fly(camera, seconds, document.report()) {
            ui.ctx().request_repaint();
        }
        let rect = ui.available_rect_before_wrap();
        let aspect = rect.width() / rect.height().max(1.0);
        let selected = document.selected();
        self.frame_asked(selected, aspect);
        if selected.is_none() {
            self.also.clear();
        }
        let mut actions = self.carry_out_looks(ui, document, aspect);
        let frame = Frame {
            hidden: &hidden,
            selected,
            report: document.report(),
        };
        for (pane, area) in panes(layout, rect) {
            actions.extend(self.pane(ui, theme, pane, area, frame));
        }
        actions
    }

    /// Selects these faces for the UV editor, as Alt-clicks would.
    pub(crate) fn select_faces(&mut self, faces: &[FaceRef]) {
        for &face in faces {
            self.tools.select_face(face, &self.drawn.scene);
        }
    }

    /// Tells the view what the command line asks for that a click in it can give (UI-23).
    pub(crate) const fn ask(&mut self, asked: Option<Pick>) {
        self.answering.asked = asked;
    }

    /// What a click in the view gave the command line, once.
    pub(crate) const fn take_picked(&mut self) -> Option<Answer> {
        self.answering.answer.take()
    }

    /// Whether a pane of the view had the keyboard in the last frame, so the view's own keys
    /// are its to take (UI-23).
    pub(crate) fn has_keyboard(&self) -> bool {
        self.keyboard == Keyboard::Here
    }

    /// Asks the view to take the keyboard when it is next drawn, as a click in it does.
    pub(crate) const fn take_keyboard(&mut self) {
        self.keyboard_asked = Keyboard::Here;
    }

    /// Selects what a search found in place of the selection, as TrenchBroom's search does:
    /// its faces, or its brushes and entities; the first entity, which the document selects,
    /// is given back (P7-08).
    pub(crate) fn select_found(&mut self, found: &MapFound) -> Option<EntityIndex> {
        self.tools.choose(found.brushes.clone(), &self.drawn.scene);
        self.select_faces(&found.faces);
        let mut entities = found.entities.iter().copied();
        let first = entities.next();
        self.select_also(entities.collect());
        first
    }

    /// Selects `entities` besides the document's own selection (P7-08).
    pub(crate) fn select_also(&mut self, entities: BTreeSet<EntityIndex>) {
        self.also = entities;
    }

    /// The layer new brushes and entities go into, its own entity and its id; none for the
    /// default layer (P7-08).
    pub(crate) fn current_layer(&self) -> Option<(EntityIndex, LayerId)> {
        let entity = self.layers.current?;
        let layer = self.layers.all.iter().find(|l| l.entity == entity)?;
        Some((entity, layer.id))
    }

    /// How many layers the map has.
    pub(crate) fn layer_count(&self) -> usize {
        self.layers.all.len()
    }

    /// The world's brushes selected, which a new group takes (P7-08).
    fn world_brushes(&self) -> Vec<BrushIndex> {
        self.tools
            .chosen()
            .iter()
            .filter(|(entity, _)| entity.is_world())
            .map(|&(_, brush)| brush)
            .collect()
    }

    /// What the selection can be grouped from, and the group it is when the one entity whose
    /// keys are shown is a group's own entity (MAP-9.1).
    fn grouping<'a>(&self, entities: &'a [EntityIndex], brushes: &'a [BrushIndex]) -> Grouping<'a> {
        let group = self.key_editor.group();
        Grouping {
            entities,
            brushes,
            group,
        }
    }
}
