// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_heightmap.c, Brush_Serialise, Patch_Serialise, SV_Prespawn_Brushes, PF_brush_create, PF_brush_delete, CL_Parse_BrushEdit, Brush_DeserialiseHeader, Brush_Deserialise, Patch_DeserialiseHeader, Patch_Deserialise
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SVQW_PreSpawn_f

//! What the clients are told of the brushes that a program adds (FTEBI-45.10, FTEBI-45.11).

use qc_vm::RunError;

use qs_units::{Bounds, Vec3};

use super::patches::{COLOR, Grid, IN_TEXTURE, POINT_NUMBERS, Patch, Pieces};
use super::{AddedBrushes, Brush, BrushId, Contents, Face, FacePlane, Form, Selection};
use crate::clients::ClientId;
use crate::fteqw::ModelIndex;
use crate::fteqw::sending::{Audience, Delivery, Reach};
use crate::fteqw::server_message::MessageError;
use crate::messages::Message;
use crate::reading::Reader;
use crate::server::ServerCall;

/// `svcfte_brushedit`.
pub(in crate::fteqw) const SVC_BRUSH_EDIT: i32 = 87;
/// `hmcmd_*`: what a message says of a brush.
const BRUSH_DELETE: i32 = 0;
const BRUSH_INSERT: i32 = 1;
const PRESPAWNING: i32 = 2;
const PRESPAWNED: i32 = 3;
const PATCH_INSERT: i32 = 4;
/// More faces than this are refused.
const MOST_FACES: i32 = 8192;
/// The numbers of a face: its plane, and the two ways that its texture lies.
pub(super) const FACE_PARTS: usize = 12;

/// What has happened to the brushes of a map.
pub(super) enum Change<'a> {
    Added(&'a Brush),
    Deleted(BrushId),
    /// The client is about to be told them all.
    Starting,
}

/// How far a client that has come in has been told of the brushes: `prespawn_idx` and
/// `prespawn_idx2`.
#[derive(Clone, Copy, Debug)]
pub(in crate::fteqw) struct Told {
    model: ModelIndex,
    last: Option<BrushId>,
}

impl Default for Told {
    fn default() -> Self {
        Self {
            model: ModelIndex::new(0),
            last: None,
        }
    }
}

impl Face {
    /// Its plane and the ways that its texture lies, in FTE's order.
    pub(super) fn numbers(&self) -> [f32; FACE_PARTS] {
        let [[a, b, c, d], [e, f, g, h], [i, j, k, l]] = [
            (self.plane.normal, self.plane.dist),
            self.axes[0],
            self.axes[1],
        ]
        .map(|(way, along)| {
            let [x, y, z] = way.get();
            [x, y, z, along]
        });
        [a, b, c, d, e, f, g, h, i, j, k, l]
    }

    /// The face whose [`numbers`](Self::numbers) come next, without its corners.
    fn read(message: &mut Reader<'_>) -> Self {
        let texture = message.string();
        let mut way = || {
            let mut part = || message.float();
            (Vec3::new(part(), part(), part()), part())
        };
        let (normal, dist) = way();
        Self {
            texture,
            plane: FacePlane { normal, dist },
            axes: [way(), way()],
            corners: Vec::new(),
        }
    }
}

impl Patch {
    /// The rest of `Patch_Serialise`.
    fn write(&self, message: &mut Message) {
        let is_plain = |n: usize| {
            let mut points = self.points.points.iter();
            points.all(|point| {
                let part = point.get(COLOR.saturating_add(n));
                part.is_some_and(|part| part.total_cmp(&1.0).is_eq())
            })
        };
        let colored: Vec<usize> = (0..IN_TEXTURE.saturating_sub(COLOR))
            .filter(|n| !is_plain(*n))
            .collect();
        message.write_short(i32::from(self.points.width));
        message.write_short(i32::from(self.points.height));
        message.write_byte(colored.iter().fold(0, |flags, n| flags | 1 << n));
        message.write_string(&self.texture);
        let Pieces(pieces) = self.pieces;
        for count in pieces {
            message.write_short(i32::from(count));
        }
        for point in &self.points.points {
            let (place, rest) = point.split_at(COLOR);
            let (color, in_texture) = rest.split_at(IN_TEXTURE.saturating_sub(COLOR));
            let parts = colored.iter().filter_map(|n| color.get(*n));
            for number in place.iter().chain(in_texture).chain(parts) {
                message.write_float(*number);
            }
        }
    }

    /// `Patch_Deserialise`: what [`write`](Self::write) has written. `None` for one whose points
    /// the message does not have.
    fn read(message: &mut Reader<'_>, coarseness: f32) -> Option<Self> {
        let (width, height) = (message.unsigned_short(), message.unsigned_short());
        let colored = message.byte();
        let texture = message.string();
        let mut count = || i16::try_from(message.short()).unwrap_or(-1);
        let pieces = Pieces([count(), count()]);
        let mut points = Vec::new();
        for _ in 0..u32::from(width).checked_mul(height.into())? {
            if message.bad() {
                return None;
            }
            let mut point = [1.0; POINT_NUMBERS];
            let (place, rest) = point.split_at_mut(COLOR);
            let (color, in_texture) = rest.split_at_mut(IN_TEXTURE.saturating_sub(COLOR));
            for number in place.iter_mut().chain(in_texture) {
                *number = message.float();
            }
            for (n, part) in color.iter_mut().enumerate() {
                if colored & (1 << n) != 0 {
                    *part = message.float();
                }
            }
            points.push(point);
        }
        let points = Grid {
            width,
            height,
            points,
        };
        let mesh = points.curves(pieces, coarseness);
        Some(Self {
            texture,
            points,
            pieces,
            mesh,
        })
    }
}

impl Brush {
    /// `Brush_Serialise` and `Patch_Serialise`, after the command that says which it is.
    fn write(&self, message: &mut Message) {
        let command = match &self.form {
            Form::Faces(_) => BRUSH_INSERT,
            Form::Patch(_) => PATCH_INSERT,
        };
        message.write_byte(command);
        message.write_long(self.id.number());
        message.write_long(self.contents.bits());
        match &self.form {
            Form::Faces(faces) => {
                message.write_long(i32::try_from(faces.len()).unwrap_or(i32::MAX));
                for face in faces {
                    message.write_string(&face.texture);
                    for number in face.numbers() {
                        message.write_float(number);
                    }
                }
            }
            Form::Patch(patch) => patch.write(message),
        }
    }

    fn read(message: &mut Reader<'_>, command: i32, coarseness: f32) -> Option<Self> {
        let id = BrushId::of_program(message.long());
        let contents = Contents::from_bits(message.long());
        let (form, bounds) = if command == PATCH_INSERT {
            let patch = Patch::read(message, coarseness)?;
            let bounds = patch.points.bounds()?;
            (Form::Patch(patch), bounds)
        } else {
            let count = message.long();
            if !(0..=MOST_FACES).contains(&count) {
                return None;
            }
            let faces = (0..count).map(|_| Face::read(message)).collect();
            (Form::Faces(faces), Bounds::at(Vec3::ZERO))
        };
        (!message.bad()).then_some(Self {
            id,
            contents,
            bounds,
            form,
            selection: Selection::default(),
        })
    }
}

/// How the brushes that a client has of a map change.
#[derive(Clone, Debug, PartialEq)]
pub enum BrushChange {
    /// A brush is there now, unless the client has one of its number.
    Added(Box<Brush>),
    Deleted(BrushId),
    /// The client is to forget them all, and is told them again.
    Starting,
    /// It has been told them all.
    Told,
}

impl BrushChange {
    /// `CL_Parse_BrushEdit`, after the number of the map's model. `coarseness` is
    /// `r_subdivisions`.
    pub(in crate::fteqw) fn read(
        message: &mut Reader<'_>,
        coarseness: f32,
    ) -> Result<Self, MessageError> {
        let command = message.byte();
        Ok(match command {
            BRUSH_DELETE => Self::Deleted(BrushId::of_program(message.long())),
            BRUSH_INSERT | PATCH_INSERT => {
                let brush = Brush::read(message, command, coarseness);
                Self::Added(Box::new(brush.ok_or(MessageError::Brush)?))
            }
            PRESPAWNING => Self::Starting,
            PRESPAWNED => Self::Told,
            _ => return Err(MessageError::BrushCommand(command)),
        })
    }
}

impl AddedBrushes {
    /// Makes the change that a server has told of.
    pub fn change(&mut self, change: BrushChange) {
        match change {
            BrushChange::Added(brush) => {
                if self.get(brush.id).is_some() {
                    return;
                }
                let Brush {
                    id,
                    contents,
                    bounds,
                    form,
                    ..
                } = *brush;
                let is_added = match form {
                    // The server tells only of brushes that are closed.
                    Form::Faces(faces) => self.insert(contents, faces, &mut Vec::new()).is_ok(),
                    Form::Patch(_) => {
                        self.add(contents, bounds, form);
                        true
                    }
                };
                if let Some(added) = self.list.last_mut().filter(|_| is_added) {
                    added.id = id;
                }
            }
            BrushChange::Deleted(id) => {
                self.remove(id);
            }
            BrushChange::Starting => self.list.clear(),
            BrushChange::Told => {}
        }
    }

    /// `brushesedited`: whether there has ever been a brush.
    const fn is_edited(&self) -> bool {
        self.last_id != 0
    }

    /// The brush of the lowest number after `last`.
    fn after(&self, last: Option<BrushId>) -> Option<&Brush> {
        let later = self.list.iter().filter(|brush| Some(brush.id) > last);
        later.min_by_key(|brush| brush.id)
    }
}

impl ServerCall<'_, '_, '_> {
    fn brush_message(&self, model: ModelIndex, change: &Change<'_>) -> Vec<u8> {
        self.message_of(|message| {
            message.write_byte(SVC_BRUSH_EDIT);
            message.write_short(i32::try_from(model.index()).unwrap_or(0));
            match change {
                Change::Added(brush) => brush.write(message),
                Change::Deleted(id) => {
                    message.write_byte(BRUSH_DELETE);
                    message.write_long(id.number());
                }
                Change::Starting => message.write_byte(PRESPAWNING),
            }
        })
    }

    /// Tells every client of a change to the brushes of a map.
    pub(super) fn tell_of_brush(
        &mut self,
        model: ModelIndex,
        change: &Change<'_>,
    ) -> Result<(), RunError> {
        let message = self.brush_message(model, change);
        let everyone = Audience {
            reach: Reach::All,
            delivery: Delivery::Reliable,
            dimensions: -1,
        };
        self.send_to(everyone, &message)
    }

    /// Client `id` has come in, and is told of the brushes there are from its next message on.
    pub(crate) fn owe_brushes(&mut self, id: ClientId) {
        self.server.fteqw.untold.insert(id, Told::default());
    }

    /// `PRESPAWN_BRUSHES`: tells the clients that have come in of more of the brushes, while
    /// there is room.
    pub(in crate::fteqw) fn tell_brushes(&mut self) -> Result<(), RunError> {
        for (id, mut told) in core::mem::take(&mut self.server.fteqw.untold) {
            if !self.is_playing(id) {
                continue;
            }
            loop {
                if !self.has_reliable_room(id) {
                    self.server.fteqw.untold.insert(id, told);
                    break;
                }
                let Some(message) = self.next_brush(&mut told) else {
                    break;
                };
                self.send(id, Delivery::Reliable, &message)?;
            }
        }
        Ok(())
    }

    /// `SV_Prespawn_Brushes`: the next brush that a client is told of; `None` when it knows them
    /// all.
    fn next_brush(&self, told: &mut Told) -> Option<Vec<u8>> {
        let mut message = Vec::new();
        for (&model, added) in self.server.fteqw.brushes.range(told.model..) {
            if model != told.model {
                *told = Told { model, last: None };
            }
            if !added.is_edited() {
                continue;
            }
            if told.last.is_none() {
                message.extend(self.brush_message(model, &Change::Starting));
            }
            if let Some(brush) = added.after(told.last) {
                message.extend(self.brush_message(model, &Change::Added(brush)));
                told.last = Some(brush.id);
                return Some(message);
            }
        }
        // A map whose brushes are all gone still has the client forget any it had.
        told.model = ModelIndex::new(usize::MAX);
        (!message.is_empty()).then_some(message)
    }
}
