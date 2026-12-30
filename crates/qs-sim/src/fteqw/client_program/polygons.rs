// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_PolyFlush, PF_R_PolygonBegin, PF_R_PolygonVertex, PF_R_PolygonEnd, PF_R_PolygonEndRibbon, PF_R_AddTrisoup_Simple

//! The polygons that a client's program draws itself, in the map or on the screen (CSM-19).

use qc_builtins::fte::Function;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;
use qs_units::Vec3;

use super::scene::{Drawing, DrawnLast};
use super::side::{ClientSide, Flavour};
use crate::builtins::{PARM3, PARM4};
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;

/// How what is drawn is mixed with what is there, `DRAWFLAG_ADD` and `DRAWFLAG_MODULATE`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mixing {
    /// As the shader says.
    #[default]
    Shaders,
    Added,
    /// By how see-through it is.
    Blended,
}

/// `DRAWFLAG_TWOSIDED`: from which sides a polygon is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sides {
    #[default]
    Front,
    Both,
}

/// How polygons are drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PolygonStyle {
    /// What they are painted with: a shader or a picture. An empty one paints them with their
    /// colours alone.
    pub shader: Vec<u8>,
    pub mixing: Mixing,
    pub sides: Sides,
}

/// What each group of `indices` is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shape {
    /// Each three are a triangle.
    #[default]
    Triangles,
    /// Each two are a line.
    Lines,
}

/// A corner of a polygon.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub place: Vec3,
    /// Where in the picture it is.
    pub texture: [f32; 2],
    /// Red, green, blue and how solid it is.
    pub color: [f32; 4],
}

impl Vertex {
    /// The size of a `qcvertex_t` in the program's memory.
    const SIZE: u32 = 36;

    fn read(bytes: &[u8]) -> Self {
        let mut words = bytes.as_chunks().0.iter();
        let mut next = || words.next().map_or(0.0, |word| f32::from_le_bytes(*word));
        Self {
            place: Vec3::new(next(), next(), next()),
            texture: [next(), next()],
            color: [next(), next(), next(), next()],
        }
    }
}

/// Polygons that are drawn in one way.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Polygons {
    pub style: PolygonStyle,
    pub shape: Shape,
    pub vertices: Vec<Vertex>,
    /// Which of the vertices each triangle or line has.
    pub indices: Vec<u32>,
}

/// Whether polygons are in the map or on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Space {
    #[default]
    Map,
    Screen,
}

/// What the program is drawing: `csqc_poly_shader` and the rest.
#[derive(Clone, Debug, Default)]
pub(super) struct Pen {
    /// How the next polygon is drawn, `None` until the program begins one.
    style: Option<(PolygonStyle, Space)>,
    /// The corners of the polygon that has not ended.
    corners: Vec<Vertex>,
    /// The polygons that are waiting for more of the same.
    batch: Option<(Polygons, Space)>,
}

impl Pen {
    /// How many vertices a batch has before the next one starts.
    const FULL: usize = 32768;

    /// Adds a shape to the batch; what is given back is the batch before it, when the shape is
    /// not one for that.
    fn add(
        &mut self,
        (style, space): (PolygonStyle, Space),
        shape: Shape,
        vertices: Vec<Vertex>,
        indices: impl IntoIterator<Item = usize>,
    ) -> Option<(Polygons, Space)> {
        let fits = self.batch.as_ref().is_some_and(|(batch, of)| {
            *of == space
                && batch.style == style
                && batch.shape == shape
                && batch.vertices.len().saturating_add(vertices.len()) < Self::FULL
        });
        let before = if fits { None } else { self.batch.take() };
        let (batch, _) = self.batch.get_or_insert_with(|| {
            let batch = Polygons {
                style,
                shape,
                ..Polygons::default()
            };
            (batch, space)
        });
        let first = batch.vertices.len();
        let numbered = indices
            .into_iter()
            .map(|index| u32::try_from(index.saturating_add(first)));
        batch
            .indices
            .extend(numbered.map(|index| index.unwrap_or(0)));
        batch.vertices.extend(vertices);
        before
    }
}

/// The parts of `DRAWFLAG_` numbers.
struct DrawFlags(u32);

impl DrawFlags {
    const MIXING: u32 = 3;
    const ADD: u32 = 1;
    const MODULATE: u32 = 2;
    const SCREEN: u32 = 4;
    const TWO_SIDED: u32 = 0x400;
    const LINES: u32 = 0x800;

    const fn has(&self, flag: u32) -> bool {
        self.0 & flag != 0
    }

    fn style(&self, shader: Vec<u8>) -> PolygonStyle {
        PolygonStyle {
            shader,
            mixing: match self.0 & Self::MIXING {
                Self::ADD => Mixing::Added,
                Self::MODULATE => Mixing::Blended,
                _ => Mixing::Shaders,
            },
            sides: if self.has(Self::TWO_SIDED) {
                Sides::Both
            } else {
                Sides::Front
            },
        }
    }

    const fn space(&self) -> Space {
        if self.has(Self::SCREEN) {
            Space::Screen
        } else {
            Space::Map
        }
    }
}

/// The parameters of `addtrisoup_simple` from the flags on: raw whole numbers.
struct Soup {
    vertices: u32,
    indices: u32,
    count: u32,
}

impl Soup {
    /// `MAX_INDICIES`, for a renderer with whole indices.
    const MOST: u32 = 0x00ff_ffff;
    const INDEX_SIZE: u32 = 4;
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that draws polygons; `None` when it is another's.
    pub(super) fn client_polygons(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::RPolygonBegin => self.polygon_begin(),
            Function::RPolygonVertex => self.polygon_vertex(),
            Function::RPolygonEnd => {
                self.world().end_polygon();
                Ok(())
            }
            Function::RPolygonEndRibbon => self.polygon_ribbon(),
            Function::RAddTrisoupSimple => self.trisoup(),
            _ => return None,
        })
    }

    /// `PF_R_PolygonBegin` (CSM-19.1).
    fn polygon_begin(&mut self) -> Result<(), RunError> {
        let shader = self.text(0)?;
        let flags = DrawFlags(self.optional(1)?.map_or(0, float_to_int).cast_unsigned());
        let asked = self.optional(2)?;
        let mut world = self.world();
        let side = world.side();
        let (flavour, drawn_last) = (side.flavour, side.drawn_last);
        let mut style = flags.style(shader);
        let space = match (asked, flavour) {
            (Some(asked), _) if asked != 0.0 => Space::Screen,
            (Some(_), _) => Space::Map,
            (None, Flavour::Fte) => flags.space(),
            (None, Flavour::DarkPlaces) => {
                world.deprecate("guessing 2d mode based upon random builtin calls");
                match drawn_last {
                    DrawnLast::Scene => Space::Map,
                    DrawnLast::Flat => Space::Screen,
                }
            }
        };
        match flavour {
            Flavour::Fte => {}
            Flavour::DarkPlaces => style.sides = Sides::Both,
        }
        world.pick_style((style, space));
        Ok(())
    }

    fn polygon_vertex(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let [across, down, _] = self.point(1)?.get();
        let [red, green, blue] = self.point(2)?.get();
        let solidity = self.number_of(PARM3)?;
        self.world().side().pen.corners.push(Vertex {
            place,
            texture: [across, down],
            color: [red, green, blue, solidity],
        });
        Ok(())
    }

    /// `PF_R_PolygonEndRibbon` (CSM-19.3): a band along the line of the corners, which is turned
    /// to the eye.
    fn polygon_ribbon(&mut self) -> Result<(), RunError> {
        let half = self.number_of(0)?;
        let [across, down, _] = self.point(1)?.get();
        let mut world = self.world();
        let side = world.side();
        let Some(style) = side.pen.style.clone() else {
            return Ok(());
        };
        let corners = core::mem::take(&mut side.pen.corners);
        let count = corners.len();
        let Some(last) = count.checked_sub(1).filter(|last| *last > 0) else {
            return Ok(());
        };
        let eye = side.view.origin;
        let place = |at: usize| corners.get(at).map_or(Vec3::ZERO, |corner| corner.place);
        let sideways = |at: usize| {
            // The way goes from the corner before to the one after, where there are both.
            let (from, to) = (at.saturating_sub(1), at.saturating_add(1).min(last));
            let (way, _) = (place(to) - place(from)).normalize();
            let (seen, _) = (place(at) - eye).normalize();
            way.cross(seen) * half
        };
        let one = corners.iter().enumerate().map(|(at, corner)| {
            let [x, y] = corner.texture;
            Vertex {
                place: corner.place + sideways(at),
                texture: [x + across, y + down],
                ..*corner
            }
        });
        let other = corners.iter().enumerate().map(|(at, corner)| Vertex {
            place: corner.place - sideways(at),
            ..*corner
        });
        let vertices = one.chain(other).collect();
        let indices = (0..last).flat_map(|at| {
            let next = at.saturating_add(1);
            let across = |at: usize| at.saturating_add(count);
            [at, next, across(next), across(next), across(at), at]
        });
        let done = side.pen.add(style, Shape::Triangles, vertices, indices);
        side.put_down(done);
        Ok(())
    }

    /// `PF_R_AddTrisoup_Simple` (CSM-19.4).
    fn trisoup(&mut self) -> Result<(), RunError> {
        let shader = self.text(0)?;
        let flags = DrawFlags(self.whole(1)?.cast_unsigned());
        let soup = Soup {
            vertices: self.whole(2)?.cast_unsigned(),
            indices: self.whole(PARM3)?.cast_unsigned(),
            count: self.whole(PARM4)?.cast_unsigned(),
        };
        let mut world = self.world();
        let style = (flags.style(shader), flags.space());
        world.pick_style(style.clone());
        let machine = world.vm.machine_view();
        let vertex = |number: u32| {
            let offset = number.checked_mul(Vertex::SIZE)?;
            let address = soup.vertices.checked_add(offset)?;
            let size = usize::try_from(Vertex::SIZE).ok()?;
            Some(Vertex::read(&machine.read_memory(address, size)?))
        };
        let Some(first) = vertex(0).filter(|_| soup.vertices != 0) else {
            return self.refuse("PF_R_AddTrisoup: invalid vertexes pointer\n");
        };
        let indices = soup
            .count
            .checked_mul(Soup::INDEX_SIZE)
            .and_then(|size| usize::try_from(size).ok())
            .filter(|_| soup.indices != 0)
            .and_then(|size| machine.read_memory(soup.indices, size));
        let Some(indices) = indices else {
            return self.refuse("PF_R_AddTrisoup: invalid indexes pointer\n");
        };
        if soup.count > Soup::MOST {
            return self.refuse("PF_R_AddTrisoup: single batch exceeds MAX_INDICIES\n");
        }
        // A number of a vertex that is not in the program's memory stands for the first one.
        let vertices: Vec<_> = indices
            .as_chunks()
            .0
            .iter()
            .map(|word| vertex(Slot::from_i32(i32::from_le_bytes(*word)).bits()).unwrap_or(first))
            .collect();
        let shape = if flags.has(DrawFlags::LINES) {
            Shape::Lines
        } else {
            Shape::Triangles
        };
        let side = world.side();
        side.pen.corners.clear();
        let numbers = 0..vertices.len();
        let done = side.pen.add(style, shape, vertices, numbers);
        side.put_down(done);
        Ok(())
    }
}

impl ServerCall<'_, '_, '_> {
    /// The next polygon is drawn like this.
    fn pick_style(&mut self, style: (PolygonStyle, Space)) {
        let side = self.side();
        let is_same = side.pen.style.as_ref() == Some(&style);
        if !is_same {
            let done = side.pen.batch.take();
            side.put_down(done);
        }
        side.pen.style = Some(style);
        side.pen.corners.clear();
    }

    /// `PF_R_PolygonEnd` (CSM-19.2).
    fn end_polygon(&mut self) {
        let side = self.side();
        let Some(style) = side.pen.style.clone() else {
            return;
        };
        let corners = core::mem::take(&mut side.pen.corners);
        let count = corners.len();
        let done = if count == 2 {
            side.pen.add(style, Shape::Lines, corners, 0..count)
        } else {
            let fan = (2..count).flat_map(|at| [0, at.saturating_sub(1), at]);
            side.pen.add(style, Shape::Triangles, corners, fan)
        };
        side.put_down(done);
    }

    /// `R2D_Flush`: whatever is drawn next is drawn over the polygons so far, and the program has
    /// to begin the next one.
    pub(super) fn end_polygons(&mut self) {
        let side = self.side();
        let done = side.pen.batch.take();
        side.put_down(done);
        side.pen = Pen::default();
    }

    /// The same, when the polygons are the program's own and not pictures (CSM-21.7).
    pub(super) fn end_own_polygons(&mut self) {
        if self.side().pen.style.is_some() {
            self.end_polygons();
        }
    }
}

impl ClientSide {
    /// Draws on the screen, together with what was drawn there in the same way just before.
    pub(super) fn draw_flat(
        &mut self,
        style: PolygonStyle,
        shape: Shape,
        (vertices, indices): (Vec<Vertex>, &[usize]),
    ) {
        let numbers = indices.iter().copied();
        let done = self
            .pen
            .add((style, Space::Screen), shape, vertices, numbers);
        self.put_down(done);
    }

    /// `CSQC_PolyFlush`: polygons of the map are a part of the scene, and those of the screen are
    /// drawn now.
    fn put_down(&mut self, done: Option<(Polygons, Space)>) {
        match done {
            Some((polygons, _)) if polygons.vertices.is_empty() => {}
            Some((polygons, Space::Map)) => self.scene.polygons.push(polygons),
            Some((polygons, Space::Screen)) => {
                self.asked.drawings.push(Drawing::Polygons(polygons));
            }
            None => {}
        }
    }
}
