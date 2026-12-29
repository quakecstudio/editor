// SPDX-License-Identifier: GPL-3.0-or-later

//! The Shape tool: the shapes it makes, and their settings on the toolbar.

use eframe::egui;
use eframe::egui::Ui;
use qs_map::shapes::{
    CircleMode, Facing, SHAPE_MAX_RINGS, SHAPE_MAX_ROCK_POINTS, SHAPE_MAX_SIDES,
    SHAPE_MAX_SPHEROID_FACES, SHAPE_MIN_RINGS, SHAPE_MIN_ROCK_POINTS, SHAPE_MIN_SIDES,
    SHAPE_STEP_DEPTH, SHAPE_STEP_HEIGHT, Spandrels,
};
use qs_map_edit::ShapeSpec;

use crate::strings::Text;

/// The sides a round shape may have (MAP-10.3).
const SIDES: core::ops::RangeInclusive<u32> = SHAPE_MIN_SIDES..=SHAPE_MAX_SIDES;

/// The sides of a scalable curve the Shape tool offers (MAP-10.9).
const CURVE_SIDES: [u32; 4] = [12, 24, 48, 96];

/// The sides a shape starts with.
const DEFAULT_SIDES: u32 = 16;

/// A scalable curve's sides before others are chosen.
const DEFAULT_CURVE_SIDES: u32 = 24;

/// The wall a hollow shape starts with, in map units.
const DEFAULT_WALL: f64 = 16.0;

/// How far one drag step moves the wall, in map units.
const WALL_STEP: f64 = 1.0;

/// An arch's curve: half a turn from +x.
const ARCH_ARC: f64 = 180.0;

/// The times each triangle of an icospheroid is cut.
const ICOSPHERE_SUBDIVISIONS: u32 = 2;

/// The shapes the Shape tool makes, in its menu's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ShapeKind {
    /// A cylinder, solid or hollow.
    #[default]
    Cylinder,
    /// A cone.
    Cone,
    /// An arch.
    Arch,
    /// A UV spheroid.
    UvSpheroid,
    /// An icospheroid.
    Icospheroid,
    /// A rock.
    Rock,
    /// A scalable curve.
    Curve,
    /// Straight stairs.
    Stairs,
    /// Spiral stairs.
    SpiralStairs,
}

impl ShapeKind {
    /// Every shape, in the menu's order.
    pub(super) const ALL: [Self; 9] = [
        Self::Cylinder,
        Self::Cone,
        Self::Arch,
        Self::UvSpheroid,
        Self::Icospheroid,
        Self::Rock,
        Self::Curve,
        Self::Stairs,
        Self::SpiralStairs,
    ];

    pub(super) const fn text(self) -> Text {
        match self {
            Self::Cylinder => Text::ShapeCylinder,
            Self::Cone => Text::ShapeCone,
            Self::Arch => Text::ShapeArch,
            Self::UvSpheroid => Text::ShapeUvSpheroid,
            Self::Icospheroid => Text::ShapeIcospheroid,
            Self::Rock => Text::ShapeRock,
            Self::Curve => Text::ShapeCurve,
            Self::Stairs => Text::ShapeStairs,
            Self::SpiralStairs => Text::ShapeSpiralStairs,
        }
    }

    /// Whether the shape is round, so its corners lie on or around the box's ellipse.
    const fn takes_circle(self) -> bool {
        match self {
            Self::Cylinder | Self::Cone => true,
            Self::Arch
            | Self::UvSpheroid
            | Self::Icospheroid
            | Self::Rock
            | Self::Curve
            | Self::Stairs
            | Self::SpiralStairs => false,
        }
    }
}

/// Whether a cylinder is solid or a wall around a hole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fill {
    /// Solid.
    #[default]
    Solid,
    /// A wall around a hole.
    Hollow,
}

/// What the Shape tool makes: the shape and the settings its toolbar shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShapeOptions {
    kind: ShapeKind,
    sides: u32,
    curve_sides: u32,
    circle: CircleMode,
    fill: Fill,
    wall: f64,
    climb: Facing,
}

impl Default for ShapeOptions {
    fn default() -> Self {
        Self {
            kind: ShapeKind::default(),
            sides: DEFAULT_SIDES,
            curve_sides: DEFAULT_CURVE_SIDES,
            circle: CircleMode::default(),
            fill: Fill::default(),
            wall: DEFAULT_WALL,
            climb: Facing::default(),
        }
    }
}

impl ShapeOptions {
    /// The shape with these settings, the rest their defaults (MAP-10).
    pub(super) fn spec(&self) -> ShapeSpec {
        let (sides, circle) = (self.sides, self.circle);
        match self.kind {
            ShapeKind::Cylinder => ShapeSpec::Cylinder {
                sides,
                circle,
                hollow: match self.fill {
                    Fill::Solid => None,
                    Fill::Hollow => Some(self.wall),
                },
            },
            ShapeKind::Cone => ShapeSpec::Cone { sides, circle },
            ShapeKind::Arch => ShapeSpec::Arch {
                sides,
                arc: ARCH_ARC,
                start: 0.0,
                thickness: self.wall,
                wall: Spandrels::Open,
            },
            ShapeKind::UvSpheroid => ShapeSpec::UvSpheroid {
                sides,
                rings: sides
                    .div_ceil(2)
                    .min(
                        SHAPE_MAX_SPHEROID_FACES
                            .checked_div(sides)
                            .unwrap_or(SHAPE_MAX_RINGS),
                    )
                    .clamp(SHAPE_MIN_RINGS, SHAPE_MAX_RINGS),
            },
            ShapeKind::Icospheroid => ShapeSpec::Icospheroid {
                subdivisions: ICOSPHERE_SUBDIVISIONS,
            },
            ShapeKind::Rock => ShapeSpec::Rock {
                points: sides.clamp(SHAPE_MIN_ROCK_POINTS, SHAPE_MAX_ROCK_POINTS),
                seed: 0,
            },
            ShapeKind::Curve => ShapeSpec::Curve {
                sides: self.curve_sides,
                hollow: None,
            },
            ShapeKind::Stairs => ShapeSpec::Stairs {
                height: SHAPE_STEP_HEIGHT,
                depth: SHAPE_STEP_DEPTH,
                climb: self.climb,
            },
            ShapeKind::SpiralStairs => ShapeSpec::SpiralStairs {
                sides,
                height: SHAPE_STEP_HEIGHT,
                core: 0.0,
            },
        }
    }

    /// The shape's settings in the toolbar.
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let kind =
            egui::ComboBox::from_id_salt(ui.scope_id().with(core::any::TypeId::of::<ShapeKind>()))
                .selected_text(self.kind.text().get())
                .show_ui(ui, |ui| {
                    for kind in ShapeKind::ALL {
                        ui.selectable_value(&mut self.kind, kind, kind.text().get());
                    }
                });
        kind.response.accessible_name(Text::MapShapeKind.get());
        match self.kind {
            ShapeKind::Curve => {
                ui.label(Text::MapShapeSides.get());
                for sides in CURVE_SIDES {
                    ui.selectable_value(&mut self.curve_sides, sides, sides.to_string());
                }
            }
            ShapeKind::Icospheroid | ShapeKind::Stairs => {}
            ShapeKind::Cylinder
            | ShapeKind::Cone
            | ShapeKind::Arch
            | ShapeKind::UvSpheroid
            | ShapeKind::Rock
            | ShapeKind::SpiralStairs => {
                ui.label(Text::MapShapeSides.get());
                let sides = ui.add(egui::DragValue::new(&mut self.sides).range(SIDES));
                sides.accessible_name(Text::MapShapeSides.get());
            }
        }
        if self.kind.takes_circle() {
            ui.selectable_value(
                &mut self.circle,
                CircleMode::Vertices,
                Text::MapShapeCorners.get(),
            );
            ui.selectable_value(
                &mut self.circle,
                CircleMode::Edges,
                Text::MapShapeEdges.get(),
            );
        }
        if self.kind == ShapeKind::Cylinder {
            ui.selectable_value(&mut self.fill, Fill::Solid, Text::MapShapeSolid.get());
            ui.selectable_value(&mut self.fill, Fill::Hollow, Text::MapShapeHollow.get());
        }
        if (self.kind == ShapeKind::Cylinder && self.fill == Fill::Hollow)
            || self.kind == ShapeKind::Arch
        {
            ui.label(Text::MapShapeWall.get());
            let wall = ui.add(egui::DragValue::new(&mut self.wall).speed(WALL_STEP));
            wall.accessible_name(Text::MapShapeWall.get());
        }
        if self.kind == ShapeKind::Stairs {
            for (climb, text) in [
                (Facing::East, Text::MapClimbEast),
                (Facing::West, Text::MapClimbWest),
                (Facing::North, Text::MapClimbNorth),
                (Facing::South, Text::MapClimbSouth),
            ] {
                ui.selectable_value(&mut self.climb, climb, text.get());
            }
        }
    }
}
