// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_screen.c, SP_RecalcXY, SCR_ShowPics_Draw, SCR_ShowPic_Find, SCR_ShowPic_Create, SCR_ShowPic_Hide, SCR_ShowPic_Move, SCR_ShowPic_Update

//! The pictures that a server's program puts on the screen (FTEBI-29, FTENET-7.9).

use qs_sim::protocol::fteqw::{SVC_HIDEPIC, SVC_MOVEPIC, SVC_SHOWPIC, SVC_UPDATEPIC};
use qs_sim::{Message, Overflow};

use super::{Subject, Told};
use crate::client::Client;
use crate::hud::{Anchor, HudItem, Placed};
use crate::message::Reader;

/// What the server adds to a number that counts from the middle of the screen.
const FROM_MIDDLE: i32 = 8000;
/// The room for one picture's message.
const MESSAGE_ROOM: usize = 8192;

/// `SL_ORG_*`: where the place of a picture counts from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Zone(i32);

impl Zone {
    /// `SP_RecalcXY`: the place (`x`, `y`) of this zone on a screen of `width` and `height`.
    /// Zones 8 and 28 count from the right, where FTE takes the height for the width.
    const fn place(self, (x, y): (i32, i32), [width, height]: [i32; 2]) -> (i32, i32) {
        let (right, bottom) = (width.wrapping_sub(x), height.wrapping_sub(y));
        let (middle_x, middle_y) = (width >> 1, height >> 1);
        let around_x = middle_x.wrapping_add(x.wrapping_sub(FROM_MIDDLE));
        let around_y = middle_y.wrapping_add(y.wrapping_sub(FROM_MIDDLE));
        match self.0 {
            1 => (right, y),
            2 => (x, bottom),
            3 => (right, bottom),
            4 => (around_x, around_y),
            5 => (around_x, y),
            6 => (around_x, bottom),
            7 => (x, around_y),
            8 => (right, around_y),
            21 => (x.wrapping_add(width), y),
            22 => (x, y.wrapping_add(height)),
            23 => (x.wrapping_add(width), y.wrapping_add(height)),
            24 => (x.wrapping_add(middle_x), y.wrapping_add(middle_y)),
            25 => (x.wrapping_add(middle_x), y),
            26 => (x.wrapping_add(middle_x), y.wrapping_add(height)),
            27 => (x, y.wrapping_add(middle_y)),
            28 => (x.wrapping_add(width), y.wrapping_add(middle_y)),
            _ => (x, y),
        }
    }
}

/// A picture on the screen, `showpic_t`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Picture {
    /// The name of its slot.
    slot: Vec<u8>,
    /// The name of its file, none yet for one that was only moved.
    file: Vec<u8>,
    zone: Zone,
    x: i32,
    y: i32,
}

impl Picture {
    fn path(&self) -> String {
        String::from_utf8_lossy(&self.file).into_owned()
    }

    fn message(&self) -> Vec<u8> {
        let mut message = Message::new(MESSAGE_ROOM, Overflow::Allowed);
        message.write_byte(self.zone.0);
        message.write_string(&self.slot);
        message.write_string(&self.file);
        message.write_short(self.x);
        message.write_short(self.y);
        message.take()
    }
}

impl Told {
    /// `SCR_ShowPic_Find`: the picture of `slot`, a new one when there is none.
    fn picture(&mut self, slot: Vec<u8>) -> &mut Picture {
        let at = self
            .pictures
            .iter()
            .position(|picture| picture.slot == slot);
        let at = at.unwrap_or_else(|| {
            self.pictures.push(Picture {
                slot,
                ..Picture::default()
            });
            self.pictures.len().saturating_sub(1)
        });
        // The place is there; the other one is never written.
        self.pictures.get_mut(at).unwrap_or(&mut self.no_picture)
    }
}

impl Client {
    /// Reads message `cmd` when it is one about a picture.
    pub(super) fn read_picture(&mut self, cmd: i32, r: &mut Reader<'_>) -> Option<()> {
        let told = self.fteqw.as_mut()?;
        match cmd {
            SVC_SHOWPIC => {
                let zone = Zone(r.byte());
                let picture = told.picture(r.string());
                picture.file = r.string();
                (picture.zone, picture.x, picture.y) = (zone, r.short(), r.short());
            }
            SVC_HIDEPIC => {
                let slot = r.string();
                told.pictures.retain(|picture| picture.slot != slot);
            }
            // FTE's client reads the zone first, and its server writes the slot first.
            SVC_MOVEPIC => {
                let picture = told.picture(r.string());
                (picture.zone, picture.x, picture.y) = (Zone(r.byte()), r.short(), r.short());
            }
            SVC_UPDATEPIC => {
                let picture = told.picture(r.string());
                picture.file = r.string();
            }
            _ => return None,
        }
        // A demo that starts later shows them as they are then, in this order.
        told.forget(|subject| matches!(subject, Subject::Picture(_)));
        let messages: Vec<Vec<u8>> = told.pictures.iter().map(Picture::message).collect();
        for (at, message) in messages.iter().enumerate() {
            told.keep(Subject::Picture(at), SVC_SHOWPIC, message);
        }
        Some(())
    }

    /// The pictures that the server has put on the screen.
    fn sent_pictures(&self) -> impl Iterator<Item = &Picture> {
        let pictures = self.fteqw.iter().flat_map(|told| &told.pictures);
        pictures.filter(|picture| !picture.file.is_empty())
    }

    /// The files of the pictures that the server has put on the screen, which the host reads
    /// (FTEBI-29.3).
    pub fn picture_files(&self) -> impl Iterator<Item = String> {
        self.sent_pictures().map(Picture::path)
    }

    /// `SCR_ShowPics_Draw`: the pictures on a screen of this size.
    pub(in crate::client) fn placed_pictures(&self, screen: [i32; 2]) -> Vec<Placed> {
        self.sent_pictures()
            .map(|picture| {
                let (x, y) = picture.zone.place((picture.x, picture.y), screen);
                Placed {
                    anchor: Anchor::Screen,
                    item: HudItem::Picture {
                        path: picture.path(),
                        x,
                        y,
                    },
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
