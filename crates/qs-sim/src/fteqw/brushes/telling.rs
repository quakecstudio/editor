// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_heightmap.c, Brush_Serialise, Patch_Serialise, SV_Prespawn_Brushes, PF_brush_create, PF_brush_delete
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SVQW_PreSpawn_f

//! What the clients are told of the brushes that a program adds (FTEBI-45.10, FTEBI-45.11).

use qc_vm::RunError;

use super::patches::{COLOR, IN_TEXTURE, Patch, Pieces};
use super::{AddedBrushes, Brush, BrushId, Face, Form};
use crate::clients::ClientId;
use crate::fteqw::ModelIndex;
use crate::fteqw::sending::{Audience, Delivery, Reach};
use crate::messages::Message;
use crate::server::ServerCall;

/// `svcfte_brushedit`.
const SVC_BRUSH_EDIT: i32 = 87;
/// `hmcmd_*`: what a message says of a brush.
const BRUSH_DELETE: i32 = 0;
const BRUSH_INSERT: i32 = 1;
const PRESPAWNING: i32 = 2;
const PATCH_INSERT: i32 = 4;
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
}

impl AddedBrushes {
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
