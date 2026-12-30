// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadKingpinModel, MDX_MatchVert, MDX_LoadSkins

//! Kingpin's models (FTEMDL-7): Quake II's in several parts.

use std::collections::HashMap;

use qs_units::Bounds;

use super::messages::ModelError;
use super::quake2::{ScaledFrame, named_skins};
use super::reading::{Loader, bytes_at, record};
use super::{AliasModel, Animation, CORNERS, Surface, Vertices};

/// `MDX_VERSION`.
const VERSION: i32 = 4;
/// The size of a `dmdxheader_t`, and where its version is.
const HEADER_SIZE: usize = 92;
const VERSION_AT: usize = 4;
/// The fewest vertices.
const FEWEST_VERTICES: i32 = 3;
/// `MDX_MAX_TRIANGLES`: the most triangles of one part.
const MOST_TRIANGLES: usize = 4096;
/// The size of an `int`, which commands are counted in.
const WORD: usize = 4;

/// `dmdxcommandvert_s`: a corner of a fan or strip. The place on the picture is kept by its bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Corner {
    s: u32,
    t: u32,
    vertex: usize,
}

/// One part of the model, as its commands make it.
#[derive(Default)]
struct Part {
    corners: Vec<Corner>,
    known: HashMap<Corner, usize>,
    triangles: Vec<[usize; CORNERS]>,
}

impl Part {
    /// `MDX_MatchVert`: the number of a corner, which is the same for the same corner.
    fn number(&mut self, corner: Corner) -> usize {
        *self.known.entry(corner).or_insert_with(|| {
            self.corners.push(corner);
            self.corners.len().saturating_sub(1)
        })
    }

    /// Adds the triangles of a fan, or of a strip, in which every other one is turned round.
    fn add(&mut self, corners: &[Corner], shape: Shape) {
        let [first, second, rest @ ..] = corners else {
            return;
        };
        let mut first = self.number(*first);
        let mut last = self.number(*second);
        for (n, corner) in rest.iter().enumerate() {
            if self.triangles.len() >= MOST_TRIANGLES {
                return;
            }
            let next = self.number(*corner);
            match shape {
                Shape::Fan => self.triangles.push([first, last, next]),
                Shape::Strip => {
                    let triangle = if n % 2 == 0 {
                        [first, last, next]
                    } else {
                        [last, first, next]
                    };
                    if first != last && first != next && last != next {
                        self.triangles.push(triangle);
                    }
                    first = last;
                }
            }
            last = next;
        }
    }
}

#[derive(Clone, Copy)]
enum Shape {
    Fan,
    Strip,
}

impl Loader<'_> {
    pub(super) fn read_kingpin(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let truncated = || ModelError::error("{} is truncated");
        if bytes.len() < HEADER_SIZE {
            return Err(truncated());
        }
        let mut file = bytes_at(bytes, VERSION_AT);
        let version = file.int()?;
        if version != VERSION {
            return Err(ModelError::error_about(
                "{} has wrong version number ({?} should be 4)",
                version.to_string(),
            ));
        }
        let end = bytes_at(bytes, HEADER_SIZE.saturating_sub(WORD)).int()?;
        if usize::try_from(end) != Ok(bytes.len()) {
            return Err(truncated());
        }
        let (width, height, frame_size) = (file.int()?, file.int()?, file.int()?);
        let (skins, vertices, triangles) = (file.int()?, file.int()?, file.int()?);
        let (commands, frames) = (file.int()?, file.int()?);
        let (_sound_defines, _sound_entries, parts) = (file.int()?, file.int()?, file.int()?);
        if frames < 1
            || skins < 0
            || triangles < 1
            || vertices < FEWEST_VERTICES
            || frame_size < 1
            || height < 1
            || width < 1
            || parts < 1
        {
            return Err(ModelError::error("Model {} has an invalid quantity"));
        }
        let size = |number: i32| usize::try_from(number).map_err(|_| ModelError::Truncated);
        let (skins_at, _triangles_at) = (file.size()?, file.int()?);
        let (frames_at, commands_at) = (file.size()?, file.size()?);

        let commands = commands_at..record(commands_at, size(commands)?, WORD);
        let commands = bytes.get(commands).ok_or(ModelError::Truncated)?;
        let parts = read_parts(commands, size(parts)?)?;
        let skins = named_skins(bytes, skins_at, size(skins)?)?;
        let mut model = AliasModel::default();
        let mut around: Option<Bounds> = None;
        for (index, part) in parts.into_iter().enumerate() {
            let corners: Vec<usize> = part.corners.iter().map(|corner| corner.vertex).collect();
            let mut poses = Vec::new();
            for n in 0..size(frames)? {
                let at = record(frames_at, n, size(frame_size)?);
                let frame = ScaledFrame::read(bytes, at, &corners)?;
                around = Some(around.map_or(frame.bounds, |all| all.joined(frame.bounds)));
                poses.push(frame.vertices);
                if index == 0 {
                    model.animations.push(Animation {
                        name: frame.name,
                        poses: vec![n],
                        ..Animation::default()
                    });
                }
            }
            let places = part.corners.iter();
            model.surfaces.push(Surface {
                triangles: part.triangles,
                vertices: Vertices::Posed(poses),
                texture_places: places
                    .map(|corner| [corner.s, corner.t].map(f32::from_bits))
                    .collect(),
                skins: skins.clone(),
                ..Surface::new(self.name.as_bytes(), index)
            });
        }
        model.bounds = around.unwrap_or_default();
        self.regroup(&mut model);
        self.read_events(&mut model);
        Ok(model)
    }
}

/// The fans and strips of the commands, each in the part that it says. A command is a count, less
/// than 0 for a fan, the part, and the corners. A count of 0 ends them.
fn read_parts(commands: &[u8], count: usize) -> Result<Vec<Part>, ModelError> {
    if count > commands.len() {
        return Err(ModelError::Truncated);
    }
    let mut parts: Vec<Part> = core::iter::repeat_with(Part::default).take(count).collect();
    let mut file = bytes_at(commands, 0);
    while file.pos() < commands.len() {
        let corners = file.int()?;
        if corners == 0 {
            break;
        }
        let shape = if corners < 0 {
            Shape::Fan
        } else {
            Shape::Strip
        };
        let part = file.int()?;
        let corners = (0..corners.unsigned_abs())
            .map(|_| {
                Ok(Corner {
                    s: file.int()?.cast_unsigned(),
                    t: file.int()?.cast_unsigned(),
                    vertex: file.size()?,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let part = usize::try_from(part).ok().and_then(|n| parts.get_mut(n));
        if let (Some(part), true) = (part, corners.len() > 2) {
            part.add(&corners, shape);
        }
    }
    Ok(parts)
}
