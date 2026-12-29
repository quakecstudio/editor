// SPDX-License-Identifier: GPL-3.0-or-later

//! The cameras of the map view: the mouse and keys that move them, the motions commands ask for,
//! and the settings in the Properties panel.

use std::collections::{BTreeSet, HashMap};

use eframe::egui::{self, Rect, Response, Ui};
use qs_layout::{
    Along, CameraSpeed, Direction, KeepViewParams, Layout, MapCamera, MapCameraParams, MapFov,
    MapLook, MapLooks, MapViews, ORBIT_STEP, PAN_STEP, ViewKey, Way, ZOOM_STEP,
};
use qs_map_edit::{EntityIndex, MapDocument};
use qs_render::{Camera, Degrees};
use qs_units::{Axis, Bounds, DVec3, Vec3};

use crate::icons::{self, Icon};
use crate::keymap;
use crate::map::panes::{Pane, Plan, PlanCamera, Projection};
use crate::strings::Text;

use super::MapEditor;
use super::actions::{MapAction, ViewSetting};

/// Degrees turned per point the pointer drags with the right button (TrenchBroom: look).
const TURN: f32 = 0.25;

/// Map units moved per point the wheel scrolls (TrenchBroom: move forward and back).
const TRAVEL: f32 = 2.0;

/// Map units the middle button pans per point dragged (TrenchBroom: pan).
const PAN: f32 = 1.0;

/// Map units a second the fly keys move the camera (TrenchBroom: W, S, A, D, Q, X).
const FLY_SPEED: f32 = 512.0;

/// The map units the camera stands back from a framed box beyond that, so a small entity is not
/// right against the eye.
const FRAME_MARGIN: f32 = 64.0;

/// How far around a place an issue is about the view frames, in map units: a player's box and
/// some room about it.
const PLACE_REACH: f32 = 64.0;

/// How far ahead an orbit's centre is when nothing is under the pointer: TrenchBroom's
/// `Camera::DefaultPointDistance`, 256 units.
const ORBIT_DISTANCE: f32 = 256.0;

/// The camera position fields' names, x, y and z.
const CAMERA_AXES: [Text; 3] = [Text::MapCameraX, Text::MapCameraY, Text::MapCameraZ];

/// The letters shown in the camera position fields, so each says which axis it is.
const AXIS_LETTERS: [Text; 3] = [Text::CompassX, Text::CompassY, Text::CompassZ];

/// What the view frames on its next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Framing {
    /// An entity chosen in the outline.
    Entity(EntityIndex),
    /// Every selected entity and brush (P7-08).
    Selection,
    /// A place an issue is about, as a player's box there (L-77).
    Place(DVec3),
}

/// How far Shift and the wheel have zoomed the 3D view in: a factor its field of view is
/// divided by, 1 at first and again after Reset zoom (P7-08).
#[derive(Clone, Copy, Debug, PartialEq)]
struct ViewZoom(f32);

impl ViewZoom {
    /// The farthest in, eight times.
    const MOST: f32 = 8.0;
    /// The farthest out, the field of view as set.
    const LEAST: f32 = 1.0;
    /// How much a point of scroll zooms, as a power of e per point.
    const RATE: f32 = 0.005;

    /// Zoomed by `scroll` points: in for a positive one, held within 1 to 8 times.
    fn scrolled(self, scroll: f32) -> Self {
        Self((self.0 * (scroll * Self::RATE).exp()).clamp(Self::LEAST, Self::MOST))
    }

    /// The field of view across, `fov` narrowed by the zoom.
    fn fov(self, fov: MapFov) -> Degrees {
        Degrees::new(fov.degrees() / self.0)
    }
}

impl Default for ViewZoom {
    fn default() -> Self {
        Self(Self::LEAST)
    }
}

/// Which of the camera's speeds a slider sets.
#[derive(Clone, Copy, Debug)]
enum SpeedOf {
    /// A right-drag's turn.
    Look,
    /// A middle-drag's pan.
    Pan,
    /// The keys' flight.
    Fly,
}

impl SpeedOf {
    /// `view.map_camera`'s parameters setting this speed to `speed`.
    fn params(self, speed: CameraSpeed) -> MapCameraParams {
        let mut params = MapCameraParams::default();
        match self {
            Self::Look => params.look_speed = Some(speed),
            Self::Pan => params.pan_speed = Some(speed),
            Self::Fly => params.fly_speed = Some(speed),
        }
        params
    }
}

/// The cameras of the map view: the 3D view's, and one for each 2D view.
#[derive(Debug, Default)]
pub(super) struct Cameras {
    /// The 3D view's, from when the open map is first drawn.
    pub(super) perspective: Option<Camera>,
    /// How far Shift and the wheel have zoomed the 3D view in (P7-08).
    zoom: ViewZoom,
    /// The point an Alt+right-drag orbits the 3D view's camera about, while it lasts (P7-08).
    orbit: Option<Vec3>,
    /// Where each 2D view looks, from when it first opens.
    plans: HashMap<Plan, PlanCamera>,
    /// The speeds and directions, the layout's (P7-08).
    settings: MapCamera,
    /// The motions commands asked for, the layout's (UI-23).
    asked: MapLooks,
    /// How many of the motions asked for the view has carried out.
    carried_out: u64,
    /// The saved views, the layout's (UI-23).
    saved: MapViews,
    /// What to frame in the 3D view on its next frame: an entity chosen in the outline, or the
    /// selection (Cmd+U).
    pub(super) frame: Option<Framing>,
}

impl Cameras {
    /// Takes the layout's camera settings, the motions commands asked for and the saved views.
    pub(super) const fn follow(&mut self, layout: &Layout) {
        self.settings = layout.map_camera;
        self.asked = layout.map_looks;
        self.saved = layout.map_views;
    }

    /// The 3D view's camera as a map is drawn, `start` when the map was just opened. A motion
    /// asked for before the map opened is not this view's.
    pub(super) fn open_at(&mut self, start: impl FnOnce() -> Camera) -> &mut Camera {
        if self.perspective.is_none() {
            self.carried_out = self.asked.count();
        }
        self.perspective.get_or_insert_with(start)
    }

    /// Moves the 3D view's camera while a fly key is held (TrenchBroom's `CameraFly*`); the
    /// camera.
    pub(super) fn fly(&mut self, ui: &Ui) -> Option<&Camera> {
        let camera = self.perspective.as_mut()?;
        let (dt, keys) = ui.input(|i| {
            let held = |key| if keymap::down(i, key) { 1.0 } else { 0.0 };
            let forward = held(ViewKey::FlyForward) - held(ViewKey::FlyBackward);
            let right = held(ViewKey::FlyRight) - held(ViewKey::FlyLeft);
            let up = held(ViewKey::FlyUp) - held(ViewKey::FlyDown);
            (i.stable_dt, [forward, right, up])
        });
        if keys.iter().any(|k: &f32| *k != 0.0) {
            let step = FLY_SPEED * self.settings.fly_speed.factor() * dt;
            camera.travel(keys[0] * step, keys[1] * step, keys[2] * step);
            ui.ctx().request_repaint();
        }
        Some(camera)
    }

    /// Turns and pans the 3D view's camera as the pointer drags. An Alt+right-drag orbits the
    /// point `ahead` gives for the ray under the pointer where the drag began.
    fn drag(
        &mut self,
        ui: &Ui,
        response: &Response,
        area: Rect,
        ahead: impl FnOnce(Vec3, Vec3) -> Vec3,
    ) {
        let Some(camera) = self.perspective.as_mut() else {
            return;
        };
        // TrenchBroom's orbit: Alt with the right button turns about the point under the
        // pointer where the drag began, else 256 units ahead along its ray
        // (`Camera::DefaultPointDistance`).
        if response.drag_started_by(egui::PointerButton::Secondary) {
            let at = ui.input(|i| i.pointer.press_origin());
            self.orbit = at.filter(|_| ui.input(|i| i.modifiers.alt)).map(|at| {
                let (from, way) = Projection::perspective(*camera, area).ray(at);
                ahead(from, way)
            });
        }
        if response.dragged_by(egui::PointerButton::Secondary) {
            let drag = response.drag_delta();
            let look = TURN * self.settings.look_speed.factor();
            let tilt = look * self.settings.look_vertical.sign();
            let (yaw, pitch) = (Degrees::new(-drag.x * look), Degrees::new(-drag.y * tilt));
            match self.orbit {
                Some(centre) => camera.orbit(centre, yaw, pitch),
                None => camera.turn(yaw, pitch),
            }
        }
        if response.drag_stopped() {
            self.orbit = None;
        }
        if response.dragged_by(egui::PointerButton::Middle) {
            let drag = response.drag_delta();
            let pan = PAN * self.settings.pan_speed.factor();
            camera.travel(0.0, -drag.x * pan, drag.y * pan);
        }
    }

    /// Zooms the 3D view for now with Shift and the wheel, as TrenchBroom's, or moves its
    /// camera with the wheel alone.
    fn wheel(&mut self, ui: &Ui, response: &Response, scroll: f32) {
        if ui.input(|i| i.modifiers.shift) {
            // egui turns a vertical scroll with Shift held into a horizontal one.
            let across = if response.hovered() {
                ui.input(|i| i.smooth_scroll_delta.x)
            } else {
                0.0
            };
            self.zoom = self.zoom.scrolled(scroll + across);
        } else if let Some(camera) = self.perspective.as_mut() {
            camera.travel(scroll * TRAVEL * self.settings.wheel.sign(), 0.0, 0.0);
        }
    }

    /// Pans and zooms a 2D view, which the other 2D views follow, linked as TrenchBroom links
    /// them; how it then looks. A view opens at `start`.
    fn move_plan(
        &mut self,
        plan: Plan,
        response: &Response,
        scroll: f32,
        start: Vec3,
    ) -> PlanCamera {
        let view = self
            .plans
            .entry(plan)
            .or_insert_with(|| PlanCamera::new(plan, start));
        let before = *view;
        if response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
        {
            view.pan(response.drag_delta());
        }
        view.zoom(scroll);
        let leader = *view;
        if leader != before {
            for (other, camera) in &mut self.plans {
                if *other != plan {
                    camera.follow(*other, leader, plan);
                }
            }
        }
        leader
    }

    /// Where the 3D view's camera stands, which a value typed moves it to, as TrenchBroom's
    /// Move Camera to... but always shown (P7-08).
    pub(super) fn place_ui(&mut self, ui: &mut Ui) {
        let Some(camera) = &mut self.perspective else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(Text::MapCamera.get());
            for ((axis, name), letter) in Axis::ALL.into_iter().zip(CAMERA_AXES).zip(AXIS_LETTERS) {
                let field = egui::DragValue::new(&mut camera.origin[axis])
                    .speed(1.0)
                    .max_decimals(1)
                    .prefix(letter.prefix());
                let field = ui.add(field);
                let field = field.accessible_name(name.get());
                field.on_hover_text(Text::MapCameraHelp.get());
            }
            // TrenchBroom's Reset camera zoom is Ctrl+Alt+Z, which is undo here (Cmd+Z with
            // an extra Alt), so the zoom is put back from here.
            if self.zoom != ViewZoom::default()
                && Icon::ResetZoom.tool(ui, Text::MapResetZoom).clicked()
            {
                self.zoom = ViewZoom::default();
            }
        });
    }

    /// The camera settings under the camera's place, folded at first: the field of view, the
    /// speeds and the directions, each change a `view.map_camera` (P7-08).
    pub(super) fn settings_ui(&self, ui: &mut Ui) -> Option<MapAction> {
        let now = self.settings;
        let mut asked = None;
        let header = egui::CollapsingHeader::new(Text::MapCameraSettings.get())
            .id_salt(core::any::TypeId::of::<MapCamera>())
            .show(ui, |ui| {
                let mut fov = now.fov.degrees();
                let slider = egui::Slider::new(&mut fov, MapFov::MIN..=MapFov::MAX)
                    .text(Text::MapCameraFov.get());
                if ui.add(slider).changed()
                    && let Ok(fov) = MapFov::try_from(fov)
                {
                    asked = Some(MapCameraParams {
                        fov: Some(fov),
                        ..MapCameraParams::default()
                    });
                }
                for (speed, text, set) in [
                    (now.look_speed, Text::MapCameraLookSpeed, SpeedOf::Look),
                    (now.pan_speed, Text::MapCameraPanSpeed, SpeedOf::Pan),
                    (now.fly_speed, Text::MapCameraFlySpeed, SpeedOf::Fly),
                ] {
                    let mut factor = speed.factor();
                    let slider =
                        egui::Slider::new(&mut factor, CameraSpeed::MIN..=CameraSpeed::MAX)
                            .logarithmic(true)
                            .text(text.get());
                    if ui.add(slider).changed()
                        && let Ok(speed) = CameraSpeed::try_from(factor)
                    {
                        asked = Some(set.params(speed));
                    }
                }
                for (direction, text, wheel) in [
                    (now.look_vertical, Text::MapCameraInvertLook, false),
                    (now.wheel, Text::MapCameraInvertWheel, true),
                ] {
                    let mut inverted = direction == Direction::Inverted;
                    if ui.checkbox(&mut inverted, text.get()).changed() {
                        let direction = if inverted {
                            Direction::Inverted
                        } else {
                            Direction::Normal
                        };
                        asked = Some(if wheel {
                            MapCameraParams {
                                wheel: Some(direction),
                                ..MapCameraParams::default()
                            }
                        } else {
                            MapCameraParams {
                                look_vertical: Some(direction),
                                ..MapCameraParams::default()
                            }
                        });
                    }
                }
            });
        // A header that opens and closes is a row of the panel, not an action.
        icons::mark(
            ui,
            &header.header_response,
            Text::MapCameraSettings.get(),
            icons::ROW,
        );
        asked.map(|params| MapAction::View(ViewSetting::Camera(params)))
    }
}

impl MapEditor {
    /// The 3D view's camera: where Play from here puts the player (P6-12).
    pub(crate) const fn camera(&self) -> Option<&Camera> {
        self.cameras.perspective.as_ref()
    }

    /// Puts the 3D view's camera at `camera`: where a script or a test looks from.
    pub(crate) const fn set_camera(&mut self, camera: Camera) {
        self.cameras.perspective = Some(camera);
    }

    /// Forgets the camera, so the next map opened starts at its player start, and the last
    /// map's issues and search.
    pub fn reset_camera(&mut self) {
        self.cameras.perspective = None;
        self.cameras.plans.clear();
        self.browsers.clear();
    }

    /// Carries out a motion a command asked of the 3D view's camera (UI-23), in a view
    /// `aspect` times as wide as it is high; the view to keep, when the motion saves one.
    pub(super) fn look(
        &mut self,
        look: MapLook,
        document: &MapDocument,
        aspect: f32,
    ) -> Option<KeepViewParams> {
        let camera = self.cameras.perspective.as_mut()?;
        match look {
            MapLook::Standard(view) => {
                (camera.yaw, camera.pitch) = view.heading();
                let all = (0..document.file().entities.len()).map(EntityIndex::new);
                if let Some(bounds) = self.drawn.scene.bounds_of(all, None) {
                    camera.frame(bounds, aspect, FRAME_MARGIN);
                }
            }
            MapLook::Orbit(way) => {
                let (yaw, pitch) = match way {
                    Way::Left => (ORBIT_STEP, 0.0),
                    Way::Right => (-ORBIT_STEP, 0.0),
                    // A positive pitch looks down.
                    Way::Up => (0.0, -ORBIT_STEP),
                    Way::Down => (0.0, ORBIT_STEP),
                };
                // About the selection's middle, else TrenchBroom's point ahead.
                let chosen = document
                    .selected()
                    .into_iter()
                    .chain(self.also.iter().copied());
                let centre = self
                    .drawn
                    .scene
                    .bounds_of(chosen, self.tools.bounds(&self.drawn.scene))
                    .map_or_else(
                        || {
                            let [forward, _, _] = camera.axes();
                            camera.origin + forward * ORBIT_DISTANCE
                        },
                        Bounds::centre,
                    );
                camera.orbit(centre, Degrees::new(yaw), Degrees::new(pitch));
            }
            MapLook::Pan(way) => {
                let (right, up) = match way {
                    Way::Left => (-PAN_STEP, 0.0),
                    Way::Right => (PAN_STEP, 0.0),
                    Way::Up => (0.0, PAN_STEP),
                    Way::Down => (0.0, -PAN_STEP),
                };
                camera.travel(0.0, right, up);
            }
            MapLook::Zoom(Along::Nearer) => camera.travel(ZOOM_STEP, 0.0, 0.0),
            MapLook::Zoom(Along::Farther) => camera.travel(-ZOOM_STEP, 0.0, 0.0),
            MapLook::Save(slot) => {
                return Some(KeepViewParams {
                    slot,
                    origin: camera.origin,
                    yaw: camera.yaw,
                    pitch: camera.pitch,
                });
            }
            MapLook::Restore(slot) => {
                if let Some(pose) = self.cameras.saved.get(slot) {
                    camera.origin = pose.origin;
                    camera.yaw = Degrees::new(0.0);
                    camera.pitch = Degrees::new(0.0);
                    // The camera's own turn holds a pose from the file to its limits.
                    camera.turn(pose.yaw, pose.pitch);
                }
            }
        }
        None
    }

    /// Frames in the 3D view what the outline, a key or an issue asked for, in a view `aspect`
    /// times as wide as it is high.
    pub(super) fn frame_asked(&mut self, selected: Option<EntityIndex>, aspect: f32) {
        let scene = &self.drawn.scene;
        let bounds = match self.cameras.frame.take() {
            Some(Framing::Entity(entity)) => scene.bounds_of(core::iter::once(entity), None),
            Some(Framing::Selection) => scene.bounds_of(
                selected.into_iter().chain(self.also.iter().copied()),
                self.tools.bounds(scene),
            ),
            Some(Framing::Place(point)) => {
                let [x, y, z] = point.to_f32().get();
                Some(Bounds::new(
                    Vec3::new(x - PLACE_REACH, y - PLACE_REACH, z - PLACE_REACH),
                    Vec3::new(x + PLACE_REACH, y + PLACE_REACH, z + PLACE_REACH),
                ))
            }
            None => None,
        };
        if let (Some(bounds), Some(camera)) = (bounds, self.cameras.perspective.as_mut()) {
            camera.frame(bounds, aspect, FRAME_MARGIN);
        }
    }

    /// Carries out the motions commands asked for since the last frame; the views to keep.
    pub(super) fn carry_out_looks(
        &mut self,
        ui: &Ui,
        document: &MapDocument,
        aspect: f32,
    ) -> Vec<MapAction> {
        if self.cameras.carried_out == self.cameras.asked.count() {
            return Vec::new();
        }
        let mut actions = Vec::new();
        for look in self.cameras.asked.since(self.cameras.carried_out) {
            let kept = self.look(look, document, aspect);
            actions.extend(kept.map(|kept| MapAction::View(ViewSetting::KeepView(kept))));
        }
        self.cameras.carried_out = self.cameras.asked.count();
        ui.ctx().request_repaint();
        actions
    }

    /// Moves the camera of `pane` as the pointer and wheel ask; how the pane then shows the
    /// map, or none before the map has a camera.
    pub(super) fn move_camera(
        &mut self,
        ui: &Ui,
        response: &Response,
        (pane, area): (Pane, Rect),
        hidden: &BTreeSet<EntityIndex>,
    ) -> Option<Projection> {
        let start = self.cameras.perspective?;
        let scroll = if response.hovered() {
            ui.input(|i| i.smooth_scroll_delta.y)
        } else {
            0.0
        };
        if let Pane::Plan(plan) = pane {
            let view = self.cameras.move_plan(plan, response, scroll, start.origin);
            return Some(Projection::plan(plan, view, area));
        }
        let scene = &self.drawn.scene;
        self.cameras.drag(ui, response, area, |from, way| {
            let ahead = scene
                .hit_distance(from, way, hidden)
                .unwrap_or(ORBIT_DISTANCE);
            from + way * ahead
        });
        // Cmd and the wheel drill the brush selection, and never move the camera.
        if ui.input(|i| i.modifiers.command) {
            self.drill(ui, response, area, hidden);
        } else {
            self.cameras.wheel(ui, response, scroll);
        }
        let camera = self.cameras.perspective.as_mut()?;
        camera.fov_x = self.cameras.zoom.fov(self.cameras.settings.fov);
        Some(Projection::perspective(*camera, area))
    }

    /// Drills the brush selection a notch of the wheel a step: the raw scroll, not egui's
    /// smoothed one.
    fn drill(&mut self, ui: &Ui, response: &Response, area: Rect, hidden: &BTreeSet<EntityIndex>) {
        let notch: f32 = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                    _ => None,
                })
                .sum()
        });
        if notch.abs() > 0.0
            && let Some(camera) = self.cameras.perspective
            && let Some(at) = response.hover_pos()
        {
            let ray = Projection::perspective(camera, area).ray(at);
            self.tools.drill(&self.drawn.scene, ray, notch, hidden);
        }
    }
}
