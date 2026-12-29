// SPDX-License-Identifier: GPL-3.0-or-later

//! Drawing one pane of the map view: [`MapEditor::draw`] lists what is drawn, from the back to
//! the front.

use eframe::egui::{self, Color32, Painter, Pos2, Stroke, Ui};
use qs_map_edit::EntityIndex;
use qs_units::{Bounds, Vec3};

use crate::map::panes::{Pane, Projection};
use crate::map::scene::{EntityShape, Line};
use crate::strings::Text;
use crate::theme::{Theme, Token};

use super::MapEditor;
use super::pane::PaneFrame;

/// How far in from the 3D pane's corner the Lit view's note is written, in points.
const NOTE_MARGIN: f32 = 8.0;

/// The radius of the dot at the end of a link that is fired, in points.
const LINK_END: f32 = 3.0;

/// The width of a link the trace in the Logic tab has fired, in points (L-76).
const LIT_LINK_WIDTH: f32 = 2.5;

/// How strongly a light's preview is drawn, so it does not hide the brushes behind it.
const LIGHT_ALPHA: f32 = 0.6;

/// The brightest a light's every channel may be and still be drawn in the muted colour, so a
/// black light's reach is seen.
const VISIBLE_COLOUR: f32 = 0.05;

/// How far a 2D view's name is from its corner, in points.
const PANE_LABEL_INSET: f32 = 6.0;

/// The size of a 2D view's name, in points.
const PANE_LABEL_SIZE: f32 = 12.0;

/// The soft map bounds drawn as a guide in the 2D views (P7-08): TrenchBroom's for Quake, its
/// `games/Quake/GameConfig.cfg`'s `"softMapBounds":"-4096 -4096 -4096 4096 4096 4096"`, where
/// players, items and other entities can be.
const SOFT_BOUNDS: Bounds = Bounds::new(Vec3::splat(-4096.0), Vec3::splat(4096.0));

/// The width of the outline around the pane with the keyboard, in points.
const FOCUS_WIDTH: f32 = 2.0;

/// The compass's axes: the map's x, y and z, in red, green and blue as TrenchBroom draws them,
/// from the theme's error, ok and focus colours, each with its letter.
const COMPASS: [(Vec3, Token, Text); 3] = [
    (Vec3::new(1.0, 0.0, 0.0), Token::StatusError, Text::CompassX),
    (Vec3::new(0.0, 1.0, 0.0), Token::StatusOk, Text::CompassY),
    (Vec3::new(0.0, 0.0, 1.0), Token::Focus, Text::CompassZ),
];

/// How far the compass's centre is from the pane's lower left corner, in points.
const COMPASS_INSET: f32 = 36.0;

/// How long an axis lying across the pane is drawn, in points.
const COMPASS_LENGTH: f32 = 22.0;

/// How far past an axis's end its letter is, as a share of its length.
const COMPASS_LABEL_OUT: f32 = 1.35;

/// The shortest an axis is drawn, in points, and still has its letter: one pointing at the
/// viewer has none, so its letter does not cover the others.
const COMPASS_LABEL_LEAST: f32 = 4.0;

/// A pane being drawn on.
struct Canvas<'a> {
    painter: Painter,
    theme: &'a Theme,
    projection: &'a Projection,
    /// Whether the renderer draws the map's faces in it, so the edges of those are left out.
    faces: Faces,
}

/// What stands for the map's surfaces in a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Faces {
    /// Their textured or lit faces (P7-13).
    Drawn,
    /// Their edges.
    AsEdges,
}

impl Canvas<'_> {
    /// Draws a line of the map.
    fn line(&self, line: Line, stroke: Stroke) {
        self.projection.line(&self.painter, line, stroke);
    }

    /// Draws a link between two entities, with a dot at the one it fires.
    fn link(&self, line: Line, stroke: Stroke) {
        self.line(line, stroke);
        if let Some(end) = self.projection.point(line[1]) {
            self.painter.circle_filled(end, LINK_END, stroke.color);
        }
    }

    /// A compass in the pane's lower left corner, as TrenchBroom's: the map's x, y and z axes
    /// as the pane sees them, each with its letter.
    fn compass(&self, area: egui::Rect) {
        let (cx, cy) = (area.left() + COMPASS_INSET, area.bottom() - COMPASS_INSET);
        let centre = egui::pos2(cx, cy);
        for (axis, token, letter) in COMPASS {
            let way = self.projection.compass(axis);
            let (dx, dy) = (way.x * COMPASS_LENGTH, way.y * COMPASS_LENGTH);
            let colour = self.theme.color(token);
            let end = egui::pos2(cx + dx, cy + dy);
            self.painter
                .line_segment([centre, end], Stroke::new(2.0, colour));
            if dx.hypot(dy) > COMPASS_LABEL_LEAST {
                self.painter.text(
                    egui::pos2(cx + dx * COMPASS_LABEL_OUT, cy + dy * COMPASS_LABEL_OUT),
                    egui::Align2::CENTER_CENTER,
                    letter.get(),
                    egui::FontId::proportional(PANE_LABEL_SIZE),
                    colour,
                );
            }
        }
    }

    /// What only a 2D view has: the soft map bounds as a guide, as TrenchBroom draws them, the
    /// view's name and a border.
    fn plan_guides(&self, area: egui::Rect, name: Text) {
        let bounds = Stroke::new(1.0, self.theme.color(Token::StatusWarn));
        for line in box_lines(SOFT_BOUNDS) {
            self.line(line, bounds);
        }
        self.painter.text(
            egui::pos2(
                area.left() + PANE_LABEL_INSET,
                area.top() + PANE_LABEL_INSET,
            ),
            egui::Align2::LEFT_TOP,
            name.get(),
            egui::FontId::proportional(PANE_LABEL_SIZE),
            self.theme.color(Token::TextMuted),
        );
        self.painter.rect_stroke(
            area,
            0.0,
            Stroke::new(1.0, self.theme.color(Token::Border)),
            egui::StrokeKind::Inside,
        );
    }
}

impl MapEditor {
    /// Draws the pane `at`, from the back to the front; where each entity's centre was drawn.
    pub(super) fn draw(
        &self,
        ui: &Ui,
        theme: &Theme,
        at: &PaneFrame<'_>,
    ) -> Vec<(EntityIndex, Pos2)> {
        let faces = if at.pane == Pane::Perspective && self.drawn.shaded.draws_faces() {
            Faces::Drawn
        } else {
            Faces::AsEdges
        };
        let canvas = Canvas {
            painter: ui.painter_at(at.area),
            theme,
            projection: &at.projection,
            faces,
        };
        self.draw_world(ui, &canvas, at);
        self.draw_links(&canvas, at);
        self.draw_lights(&canvas, at);
        let centres = self.draw_entities(&canvas, at);
        if let (Some(from), Some(pointer)) = (self.linking.from, at.pointer)
            && let Some((_, start)) = centres.iter().find(|(entity, _)| *entity == from)
        {
            let stroke = Stroke::new(2.0, theme.color(Token::Focus));
            canvas.painter.line_segment([*start, pointer], stroke);
        }
        self.draw_overlays(&canvas, at);
        // The pane with the keyboard is outlined, as TrenchBroom marks the focused viewport.
        if at.response.has_focus() {
            canvas.painter.rect_stroke(
                at.area.shrink(FOCUS_WIDTH),
                0.0,
                Stroke::new(FOCUS_WIDTH, theme.color(Token::Focus)),
                egui::StrokeKind::Inside,
            );
        }
        canvas.compass(at.area);
        if let Pane::Plan(_) = at.pane {
            canvas.plan_guides(at.area, at.pane.text());
        }
        centres
    }

    /// The background, and the brushes of the map: as faces under everything the view draws
    /// after (P7-13), with the edges of those the faces leave out, or as edges.
    fn draw_world(&self, ui: &Ui, canvas: &Canvas<'_>, at: &PaneFrame<'_>) {
        let theme = canvas.theme;
        canvas
            .painter
            .rect_filled(at.area, 0.0, theme.color(Token::SurfaceViewport));
        let world = Stroke::new(1.0, theme.color(Token::TextFaint));
        let lines = match canvas.faces {
            Faces::Drawn => {
                if let Some(camera) = self.camera() {
                    self.drawn.shaded.paint(ui, at.area, camera);
                }
                &self.drawn.unfaced
            }
            Faces::AsEdges => &self.drawn.scene.lines,
        };
        for (owner, line) in lines {
            if !at.frame.hidden.contains(owner) {
                canvas.line(*line, world);
            }
        }
        if canvas.faces == Faces::Drawn {
            let outlined = &self.drawn.outlined;
            for line in self.drawn.scene.outlined_lines(outlined, at.frame.hidden) {
                canvas.line(*line, world);
            }
        }
        if at.pane == Pane::Perspective
            && let Some(note) = self.drawn.shaded.note()
        {
            canvas.painter.text(
                at.area.shrink(NOTE_MARGIN).left_top(),
                egui::Align2::LEFT_TOP,
                note.get(),
                egui::FontId::proportional(PANE_LABEL_SIZE),
                theme.color(Token::Text),
            );
        }
    }

    /// The links between entities, and those the trace in the Logic tab has fired up to its
    /// scrubber's step (L-76).
    fn draw_links(&self, canvas: &Canvas<'_>, at: &PaneFrame<'_>) {
        let scene = &self.drawn.scene;
        let link = Stroke::new(1.0, canvas.theme.color(Token::Focus));
        for line in scene.links(self.shown.links, &at.selection, at.frame.hidden) {
            canvas.link(line, link);
        }
        let lit = Stroke::new(LIT_LINK_WIDTH, canvas.theme.color(Token::StatusWarn));
        for line in scene.chain(&self.browsers.logic.lit()) {
            canvas.link(line, lit);
        }
    }

    /// Each light's reach in its colour, and a spotlight's cone (LIGHT-7.4).
    fn draw_lights(&self, canvas: &Canvas<'_>, at: &PaneFrame<'_>) {
        let lights = self.shown.lights;
        for light in self
            .drawn
            .scene
            .lights(lights, &at.selection, at.frame.hidden)
        {
            // `_color` is the modder's sRGB colour; a black light is drawn muted to be seen.
            let [r, g, b] = light
                .colour
                .map(|c| egui::ecolor::linear_from_gamma(c.clamp(0.0, 1.0)));
            let colour = if light.colour.iter().all(|&c| c < VISIBLE_COLOUR) {
                canvas.theme.color(Token::TextMuted)
            } else {
                Color32::from(egui::Rgba::from_rgb(r, g, b))
            };
            let stroke = Stroke::new(1.0, colour.gamma_multiply(LIGHT_ALPHA));
            for line in &light.lines {
                canvas.line(*line, stroke);
            }
        }
    }

    /// The entities not hidden, each as its box and its model's wireframe, the selected ones in
    /// the accent colour; where the centre of each was drawn.
    fn draw_entities(&self, canvas: &Canvas<'_>, at: &PaneFrame<'_>) -> Vec<(EntityIndex, Pos2)> {
        let theme = canvas.theme;
        let mut centres = Vec::new();
        for shape in &self.drawn.scene.entities {
            if at.frame.hidden.contains(&shape.index) {
                continue;
            }
            if let Some(centre) = canvas.projection.point(shape.centre()) {
                centres.push((shape.index, centre));
            }
            let chosen = at.selection.contains(&shape.index);
            let color = if chosen {
                theme.color(Token::Accent)
            } else {
                shape
                    .color
                    .map_or_else(|| theme.color(Token::TextMuted), rgb)
            };
            let stroke = Stroke::new(if chosen { 2.0 } else { 1.0 }, color);
            if !shape.brush {
                for line in box_lines(shape.bounds) {
                    canvas.line(line, stroke);
                }
            }
            self.draw_model(canvas, shape, stroke);
        }
        centres
    }

    /// The wireframe of the entity's model, when the faces do not draw it with its skin.
    fn draw_model(&self, canvas: &Canvas<'_>, shape: &EntityShape, stroke: Stroke) {
        let Some(model) = &shape.model else {
            return;
        };
        if canvas.faces == Faces::Drawn && self.classes.model_files.contains_key(model) {
            return;
        }
        let Some(lines) = self.classes.models.get(model) else {
            return;
        };
        let (sin, cos) = shape.yaw.to_radians().sin_cos();
        let place = |p: Vec3| {
            Vec3::new(
                shape.origin.x() + p.x() * cos - p.y() * sin,
                shape.origin.y() + p.x() * sin + p.y() * cos,
                shape.origin.z() + p.z(),
            )
        };
        for line in lines {
            canvas.line([place(line[0]), place(line[1])], stroke);
        }
    }

    /// What the checks, the compile and the tools draw over the map.
    fn draw_overlays(&self, canvas: &Canvas<'_>, at: &PaneFrame<'_>) {
        let (painter, projection, theme) = (&canvas.painter, canvas.projection, canvas.theme);
        let scene = &self.drawn.scene;
        self.checks
            .leaks
            .draw(painter, projection, theme, scene, at.frame.report);
        self.checks.playable.draw(painter, projection, theme);
        self.profiles.draw(painter, projection, theme);
        let ray = at.pointer.map(|pointer| projection.ray(pointer));
        self.tools.draw(painter, projection, theme, scene, ray);
    }
}

/// The twelve edges of a box.
pub(crate) fn box_lines(bounds: Bounds) -> [Line; 12] {
    let (min, max) = (bounds.mins(), bounds.maxs());
    let corner = |x: bool, y: bool, z: bool| {
        Vec3::new(
            if x { max.x() } else { min.x() },
            if y { max.y() } else { min.y() },
            if z { max.z() } else { min.z() },
        )
    };
    let edge = |a: (bool, bool, bool), b: (bool, bool, bool)| {
        [corner(a.0, a.1, a.2), corner(b.0, b.1, b.2)]
    };
    let (f, t) = (false, true);
    [
        edge((f, f, f), (t, f, f)),
        edge((f, t, f), (t, t, f)),
        edge((f, f, t), (t, f, t)),
        edge((f, t, t), (t, t, t)),
        edge((f, f, f), (f, t, f)),
        edge((t, f, f), (t, t, f)),
        edge((f, f, t), (f, t, t)),
        edge((t, f, t), (t, t, t)),
        edge((f, f, f), (f, f, t)),
        edge((t, f, f), (t, f, t)),
        edge((f, t, f), (f, t, t)),
        edge((t, t, f), (t, t, t)),
    ]
}

/// A class's colour as the painter takes it.
pub(crate) fn rgb(color: [f32; 3]) -> Color32 {
    let channel = |c: f32| {
        let scaled = (c.clamp(0.0, 1.0) * f32::from(u8::MAX)).round();
        u8::try_from(scaled_to_int(scaled)).unwrap_or(u8::MAX)
    };
    Color32::from_rgb(channel(color[0]), channel(color[1]), channel(color[2]))
}

/// A float already rounded into 0 to 255 as an integer.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is rounded and clamped to 0 to 255 first"
)]
const fn scaled_to_int(value: f32) -> i32 {
    value as i32
}
