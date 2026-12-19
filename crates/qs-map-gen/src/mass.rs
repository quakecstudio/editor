// SPDX-License-Identifier: GPL-3.0-or-later

//! The solid a level is taken out of. Each room's cell starts as one block of rock, and so
//! does the box around a passage on the diagonal (`layout::Plan::rock`); a room or
//! a passage is a convex space subtracted from the blocks it reaches
//! ([`qs_map::Brush::subtract`]), which paints what is left with the space's own faces. So a
//! level leaks nowhere: whatever was not taken out is still rock.
//!
//! Every space has its corners on whole units and its faces level, upright or at half a
//! right angle, so no corner the subtraction makes is off the grid (MAP-3.3).

use qs_map::geometry::Plane;
use qs_map::{Brush, BrushError, Surface};

/// How far up or down a face's normal points before the face is a top or a bottom, which a
/// face at half a right angle is not, and before it is a slope and no wall.
const LEVEL: f64 = 0.8;
const SLOPING: f64 = 0.3;

/// How far inside a box's faces a line has to pass to pass through it, so a line along a face
/// or ending on one does not.
const SKIN: f64 = 1.0;

/// A point in map units.
pub(crate) type Point = [f64; 3];

/// A box: its lowest and its highest corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bounds {
    /// The lowest corner.
    pub(crate) min: Point,
    /// The highest corner.
    pub(crate) max: Point,
}

impl Bounds {
    /// The box around `points`; `None` with none.
    pub(crate) fn around(points: &[Point]) -> Option<Self> {
        let (&first, rest) = points.split_first()?;
        let mut bounds = Self {
            min: first,
            max: first,
        };
        for point in rest {
            for ((low, high), &at) in bounds.min.iter_mut().zip(&mut bounds.max).zip(point) {
                *low = low.min(at);
                *high = high.max(at);
            }
        }
        Some(bounds)
    }

    /// Whether the line from `from` to `to` passes through the box's inside, more than
    /// [`SKIN`] in from each face: a line along a face, or to a point on one, does not.
    pub(crate) fn crosses(&self, from: Point, to: Point) -> bool {
        let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
        for (((start, end), low), high) in from.into_iter().zip(to).zip(self.min).zip(self.max) {
            let (low, high) = (low + SKIN, high - SKIN);
            let step = end - start;
            if step.abs() < f64::EPSILON {
                if start <= low || start >= high {
                    return false;
                }
                continue;
            }
            let [a, b] = [(low - start) / step, (high - start) / step];
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
            if enter >= leave {
                return false;
            }
        }
        true
    }

    /// Whether the two boxes share any volume.
    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        self.min
            .iter()
            .zip(&other.max)
            .chain(other.min.iter().zip(&self.max))
            .all(|(low, high)| low < high)
    }
}

/// What the faces of a brush are painted with, by the way each faces.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Coat<'a> {
    /// The faces that look up.
    pub(crate) top: &'a Surface,
    /// The faces that look down.
    pub(crate) bottom: &'a Surface,
    /// The upright faces.
    pub(crate) sides: &'a Surface,
    /// The faces that slope and look up.
    pub(crate) rising: &'a Surface,
    /// The faces that slope and look down.
    pub(crate) falling: &'a Surface,
}

impl<'a> Coat<'a> {
    /// One surface on every face.
    pub(crate) const fn all(surface: &'a Surface) -> Self {
        Self {
            top: surface,
            bottom: surface,
            sides: surface,
            rising: surface,
            falling: surface,
        }
    }

    /// The coat of a space in the rock, whose faces paint what is left around it: its bottom
    /// is the floor, its top the ceiling. A face that slopes up, over a stair or under a vault,
    /// is ceiling too, and one that slopes down, a ramp, is floor.
    pub(crate) const fn space(floor: &'a Surface, ceiling: &'a Surface, wall: &'a Surface) -> Self {
        Self {
            top: ceiling,
            bottom: floor,
            sides: wall,
            rising: ceiling,
            falling: floor,
        }
    }

    /// The brush around `corners`, painted with the coat.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of corners that span no volume.
    pub(crate) fn hull(&self, corners: &[Point]) -> Result<Brush, BrushError> {
        let mut brush = Brush::convex_hull(corners, self.sides)?;
        self.paint(&mut brush)?;
        Ok(brush)
    }

    /// Paints the upright faces of `brush` with the coat's sides, the rest as they are.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a face that could not be set again.
    pub(crate) fn paint_sides(&self, brush: &mut Brush) -> Result<(), BrushError> {
        for face in &mut brush.faces {
            let Some(plane) = face.plane() else { continue };
            let [_, _, up] = plane.normal;
            if up.abs() <= SLOPING {
                let points = *face.points();
                face.set(points, &self.sides.texture, self.sides.texdef)?;
            }
        }
        Ok(())
    }

    /// Paints each face of `brush` with the coat, by the way the face looks.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a face that could not be set again.
    pub(crate) fn paint(&self, brush: &mut Brush) -> Result<(), BrushError> {
        for face in &mut brush.faces {
            let Some(plane) = face.plane() else { continue };
            let [_, _, up] = plane.normal;
            let surface = if up > LEVEL {
                self.top
            } else if up < -LEVEL {
                self.bottom
            } else if up > SLOPING {
                self.rising
            } else if up < -SLOPING {
                self.falling
            } else {
                self.sides
            };
            let points = *face.points();
            face.set(points, &surface.texture, surface.texdef)?;
        }
        Ok(())
    }

    /// The box from `min` to `max`, painted with the coat.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a box with no volume.
    pub(crate) fn boxed(&self, bounds: Bounds) -> Result<Brush, BrushError> {
        let Bounds {
            min: [x0, y0, z0],
            max: [x1, y1, z1],
        } = bounds;
        self.hull(&[
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
        ])
    }

    /// The upright prism over `outline` from `low` to `high`, painted with the coat.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of an outline with no area.
    pub(crate) fn prism(
        &self,
        outline: &[[f64; 2]],
        [low, high]: [f64; 2],
    ) -> Result<Brush, BrushError> {
        let corners: Vec<Point> = outline
            .iter()
            .flat_map(|&[x, y]| [[x, y, low], [x, y, high]])
            .collect();
        self.hull(&corners)
    }
}

/// One cell's rock: what is left of its block.
#[derive(Clone, Debug)]
struct Block {
    bounds: Bounds,
    pieces: Vec<Brush>,
}

/// The rock of a level.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mass {
    blocks: Vec<Block>,
}

impl Mass {
    /// Rock filling each of `bounds`, painted with `rock`.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a block with no volume.
    pub(crate) fn of_blocks(bounds: &[Bounds], rock: &Surface) -> Result<Self, BrushError> {
        let mut blocks = Vec::new();
        for &bounds in bounds {
            blocks.push(Block {
                bounds,
                pieces: vec![Coat::all(rock).boxed(bounds)?],
            });
        }
        Ok(Self { blocks })
    }

    /// Takes `space` out of the rock.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a piece too thin to be a brush.
    pub(crate) fn carve(&mut self, space: &Brush) -> Result<(), BrushError> {
        let Some(reach) = Bounds::around(&space.vertices()) else {
            return Err(BrushError::Degenerate);
        };
        for block in &mut self.blocks {
            if !block.bounds.overlaps(&reach) {
                continue;
            }
            let mut left = Vec::new();
            for piece in &block.pieces {
                left.extend(piece.subtract(space)?);
            }
            block.pieces = left;
        }
        Ok(())
    }

    /// Paints the walls of the room standing in the block under `[x, y]` in bands, as id's
    /// rooms are: from the heights `cuts[0]` to `cuts[1]` with `lower`, then to `cuts[2]` with
    /// `strip`, the rest as they are. The rock is cut at each height; a piece too thin to cut
    /// stays whole and unbanded.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a face that could not be painted.
    pub(crate) fn band(
        &mut self,
        [x, y]: [f64; 2],
        cuts: [f64; 3],
        [lower, strip]: [&Surface; 2],
    ) -> Result<(), BrushError> {
        let painted = [None, Some(lower), Some(strip)];
        for block in &mut self.blocks {
            let [x0, y0, _] = block.bounds.min;
            let [x1, y1, _] = block.bounds.max;
            if !(x0 < x && x < x1 && y0 < y && y < y1) {
                continue;
            }
            let mut banded = Vec::new();
            for piece in block.pieces.drain(..) {
                let mut rest = Some(piece);
                for (&cut, paint) in cuts.iter().zip(painted) {
                    let Some(whole) = rest.take() else { break };
                    let plane = Plane {
                        normal: [0.0, 0.0, 1.0],
                        dist: cut,
                    };
                    let Ok((below, above)) = whole.split(plane, lower) else {
                        banded.push(whole);
                        break;
                    };
                    if let Some(mut below) = below {
                        if let Some(surface) = paint {
                            Coat::all(surface).paint_sides(&mut below)?;
                        }
                        banded.push(below);
                    }
                    rest = above;
                }
                banded.extend(rest);
            }
            block.pieces = banded;
        }
        Ok(())
    }

    /// Whether `space` is clear of the rock: of the box around each piece of it, so a box
    /// beside a slanted piece may be taken for in it.
    pub(crate) fn clear(&self, space: &Bounds) -> bool {
        (self.blocks.iter())
            .filter(|block| block.bounds.overlaps(space))
            .flat_map(|block| &block.pieces)
            .all(|piece| Bounds::around(&piece.vertices()).is_none_or(|rock| !rock.overlaps(space)))
    }

    /// The box around each piece of the rock.
    pub(crate) fn piece_bounds(&self) -> Vec<Bounds> {
        (self.blocks.iter())
            .flat_map(|block| &block.pieces)
            .filter_map(|piece| Bounds::around(&piece.vertices()))
            .collect()
    }

    /// The rock's brushes.
    pub(crate) fn into_brushes(self) -> Vec<Brush> {
        self.blocks
            .into_iter()
            .flat_map(|block| block.pieces)
            .collect()
    }
}
