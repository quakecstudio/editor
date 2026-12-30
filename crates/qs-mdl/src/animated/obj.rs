// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadObjModel, parseobjvert, Obj_FinishFace

//! Wavefront's `.obj` files (FTEMDL-12): a mesh that does not move.

use std::collections::HashMap;

use qs_bytes::atof::strtod;
use qs_bytes::integer::strtoll;
use qs_bytes::is_c_space;
use qs_units::{Bounds, Vec3};

use super::messages::{Message, ModelError, Severity};
use super::reading::Loader;
use super::{AliasModel, BoneVertex, Build, Skin, Surface, Vertex, Vertices, shortened};
use crate::mdl::make::single;

/// How many numbers a corner is made of: a place, a place on the picture, and a normal.
const PARTS: usize = 3;
/// The place of a list that a corner does not have.
const NONE: i64 = -1;
/// What a corner has for a normal until the first `s`, so that corners at one place are one.
const SMOOTH: i64 = -2;
/// Pictures in a second of a skin.
const SKIN_SPEED: f32 = 10.0;

/// A corner of a face, by its places in the lists of the file.
type Corner = [i64; PARTS];

/// A file as it is read.
#[derive(Default)]
struct Reader {
    /// The `v`, `vt` and `vn` lines so far.
    places: Vec<Vec3>,
    texture_places: Vec<Vec3>,
    normals: Vec<Vec3>,
    /// The names of the last `g` and `usemtl`.
    group: Vec<u8>,
    material: Vec<u8>,
    /// What a corner without a normal has.
    smoothing: Option<i64>,
    corners: Vec<Corner>,
    known: HashMap<Corner, usize>,
    /// The surface that faces are added to.
    open: Option<Surface>,
    surfaces: Vec<Surface>,
}

/// A line that no `.obj` file has.
struct BadLine;

impl Reader {
    fn line(&mut self, line: &[u8]) -> Result<(), BadLine> {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let line = after_blanks(line);
        match line {
            [b'v', b't', ..] => self.texture_places.push(three_numbers(line)?),
            [b'v', b'n', ..] => self.normals.push(turned(three_numbers(line)?)),
            [b'v', blank, ..] if is_c_space(*blank) => {
                self.places.push(turned(three_numbers(line)?));
            }
            [b'g', ..] => {
                self.group = argument(line).trim_ascii_end().to_vec();
                self.finish();
            }
            [b's', blank, ..] if is_c_space(*blank) => {
                let (number, _) = strtoll(argument(line));
                self.smoothing = Some(NONE.wrapping_sub(number));
            }
            [b'f', ..] => self.face(argument(line))?,
            _ if line.starts_with(b"usemtl") => {
                let material = argument(line).trim_ascii_end();
                if self.material != material {
                    self.material = material.to_vec();
                    self.finish();
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The corners of an `f` line, as triangles that all have its first corner.
    fn face(&mut self, mut text: &[u8]) -> Result<(), BadLine> {
        if self.open.is_none() {
            let mut skin = Skin::of_shader(&self.material, SKIN_SPEED);
            skin.name = shortened(&self.material);
            let mut surface = Surface::new(&self.group, self.surfaces.len());
            surface.skins.push(skin);
            self.open = Some(surface);
        }
        let mut corners = Vec::new();
        loop {
            text = after_blanks(text);
            if text.is_empty() {
                break;
            }
            let counts = [&self.places, &self.texture_places, &self.normals].map(Vec::len);
            let mut corner = [NONE, NONE, self.smoothing.unwrap_or(SMOOTH)];
            for (part, count) in corner.iter_mut().zip(counts) {
                let (number, length) = strtoll(text);
                if length == 0 {
                    return Err(BadLine);
                }
                let count = i64::try_from(count).unwrap_or(i64::MAX);
                // A number under 0 counts back from the last.
                *part = if number < 0 {
                    count.saturating_add(number)
                } else {
                    number.wrapping_sub(1)
                };
                text = text.get(length..).unwrap_or_default();
                match text {
                    [b'/', rest @ ..] => text = rest,
                    _ => break,
                }
            }
            corners.push(self.number(corner));
        }
        let [first, rest @ ..] = corners.as_slice() else {
            return Ok(());
        };
        if let Some(surface) = &mut self.open {
            for pair in rest.windows(2) {
                if let [second, third] = pair {
                    surface.triangles.push([*first, *second, *third]);
                }
            }
        }
        Ok(())
    }

    /// The number of a corner. The same corner has the same number unless it has no normal.
    fn number(&mut self, corner: Corner) -> usize {
        let next = self.corners.len();
        let [.., normal] = corner;
        if normal != NONE {
            if let Some(known) = self.known.get(&corner) {
                return *known;
            }
            self.known.insert(corner, next);
        }
        self.corners.push(corner);
        next
    }

    /// `Obj_FinishFace`: ends the open surface.
    fn finish(&mut self) {
        let Some(mut surface) = self.open.take() else {
            return;
        };
        let corners = core::mem::take(&mut self.corners);
        self.known.clear();
        let mut lacks_normals = false;
        let vertices = corners.iter().map(|[place, texture, normal]| {
            let [s, t, _] = of(&self.texture_places, *texture).unwrap_or_default().get();
            surface.texture_places.push([s, 1.0 - t]);
            let normal = of(&self.normals, *normal);
            lacks_normals |= normal.is_none();
            BoneVertex {
                vertex: Vertex {
                    place: of(&self.places, *place).unwrap_or_default(),
                    normal: normal.unwrap_or_default(),
                },
                ..BoneVertex::default()
            }
        });
        surface.vertices = Vertices::OnBones(vertices.collect());
        if lacks_normals {
            Surface::smooth(core::slice::from_mut(&mut surface));
        }
        self.surfaces.push(surface);
    }
}

impl Loader<'_> {
    pub(super) fn read_obj(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let mut reader = Reader::default();
        for line in bytes.split(|byte| *byte == b'\n') {
            reader.line(line).map_err(|BadLine| {
                ModelError::Refused(Message::new(
                    Severity::Warning,
                    "File \"{}\" with .obj extension does not appear to be an .obj file",
                ))
            })?;
        }
        reader.finish();
        if reader.surfaces.is_empty() {
            return Err(ModelError::plain("{} has no faces"));
        }
        let places: Vec<Vec3> = reader.surfaces.iter().flat_map(Surface::places).collect();
        Ok(AliasModel {
            surfaces: reader.surfaces,
            bounds: Bounds::around(&places).unwrap_or_default(),
            build: Build::Fixed,
            ..AliasModel::default()
        })
    }
}

/// The `n`th of a list, when it has one.
fn of(list: &[Vec3], n: i64) -> Option<Vec3> {
    list.get(usize::try_from(n).ok()?).copied()
}

fn after_blanks(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|byte| !is_c_space(*byte));
    text.get(start.unwrap_or(text.len())..).unwrap_or_default()
}

/// What follows the letters that a line starts with.
fn argument(line: &[u8]) -> &[u8] {
    let end = line.iter().position(|byte| !byte.is_ascii_alphabetic());
    after_blanks(line.get(end.unwrap_or(line.len())..).unwrap_or_default())
}

/// `parseobjvert`: up to three numbers, 0 for each that is missing.
fn three_numbers(line: &[u8]) -> Result<Vec3, BadLine> {
    let mut text = argument(line);
    let mut numbers = [0.0; PARTS];
    for number in &mut numbers {
        let (value, length) = strtod(text);
        if length == 0 {
            return Err(BadLine);
        }
        *number = single(value);
        text = after_blanks(text.get(length..).unwrap_or_default());
        if text.is_empty() {
            break;
        }
    }
    Ok(Vec3::from(numbers))
}

/// `mod_obj_orientation 1`, its default: the file's `y` is up.
fn turned(place: Vec3) -> Vec3 {
    let [x, y, z] = place.get();
    Vec3::new(x, z, y)
}
