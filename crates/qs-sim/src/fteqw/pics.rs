// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, ParamNegateFix, PF_ShowPic, PF_HidePic, PF_MovePic, PF_ChangePic

//! The pictures that a program puts on its clients' screens (FTEBI-29).

use qc_builtins::fte::Function;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;

use super::map::MapCall;
use super::sending::Delivery;
use crate::builtins::{PARM3, PARM4, PARM5};
use crate::messages::Message;

/// `svcfte_*`.
pub(super) const SVC_SHOW_PICTURE: i32 = 69;
pub(super) const SVC_HIDE_PICTURE: i32 = 70;
pub(super) const SVC_MOVE_PICTURE: i32 = 71;
pub(super) const SVC_CHANGE_PICTURE: i32 = 72;

/// `SL_ORG_*`: the parts of the screen that a place counts from the middle of.
const CENTER: i32 = 4;
const CENTER_NORTH: i32 = 5;
const CENTER_SOUTH: i32 = 6;
const CENTER_WEST: i32 = 7;
const CENTER_EAST: i32 = 8;
/// What is added to a number that may be below 0.
const FROM_MIDDLE: f32 = 8000.0;

/// A place on the screen.
#[derive(Clone, Copy, Debug)]
struct Spot {
    zone: i32,
    x: f32,
    y: f32,
}

impl Spot {
    /// `ParamNegateFix`.
    fn new(zone: i32, x: f32, y: f32) -> Self {
        let from = |is_middle: bool| if is_middle { FROM_MIDDLE } else { 0.0 };
        Self {
            zone,
            x: x + from(matches!(zone, CENTER | CENTER_NORTH | CENTER_SOUTH)),
            y: y + from(matches!(zone, CENTER | CENTER_WEST | CENTER_EAST)),
        }
    }

    fn write_place(self, message: &mut Message) {
        message.write_short(float_to_int(self.x));
        message.write_short(float_to_int(self.y));
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about a picture.
    pub(super) fn picture(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::ShowPic => self.show_picture(),
            Function::HidePic => self.hide_picture(),
            Function::MovePic => self.move_picture(),
            Function::ChangePic => self.change_picture(),
            _ => return None,
        })
    }

    fn show_picture(&mut self) -> Result<(), RunError> {
        let (slot, name) = (self.text(0)?, self.text(1)?);
        let zone = self.int_of(PARM4)?;
        let spot = Spot::new(zone, self.number_of(2)?, self.number_of(PARM3)?);
        self.send_picture(PARM5, "PF_ShowPic: not a client", |message| {
            message.write_byte(SVC_SHOW_PICTURE);
            message.write_byte(spot.zone);
            message.write_string(&slot);
            message.write_string(&name);
            spot.write_place(message);
        })
    }

    fn hide_picture(&mut self) -> Result<(), RunError> {
        let slot = self.text(0)?;
        self.send_picture(1, "PF_HidePic: not a client", |message| {
            message.write_byte(SVC_HIDE_PICTURE);
            message.write_string(&slot);
        })
    }

    fn move_picture(&mut self) -> Result<(), RunError> {
        let slot = self.text(0)?;
        let zone = self.int_of(PARM3)?;
        let spot = Spot::new(zone, self.number_of(1)?, self.number_of(2)?);
        self.send_picture(PARM4, "PF_MovePic: not a client", |message| {
            message.write_byte(SVC_MOVE_PICTURE);
            message.write_string(&slot);
            message.write_byte(spot.zone);
            spot.write_place(message);
        })
    }

    fn change_picture(&mut self) -> Result<(), RunError> {
        let (slot, name) = (self.text(0)?, self.text(1)?);
        self.send_picture(2, "PF_ChangePic: not a client", |message| {
            message.write_byte(SVC_CHANGE_PICTURE);
            message.write_string(&slot);
            message.write_string(&name);
        })
    }

    /// A message to the client that is parameter `n`, or to all of them when that is not the last
    /// one there is (FTEBI-29.2).
    fn send_picture(
        &mut self,
        n: u16,
        complaint: &'static str,
        write: impl Fn(&mut Message),
    ) -> Result<(), RunError> {
        let is_for_one = self.call().argc() == n.saturating_add(1);
        let one = if is_for_one {
            let entity = self.entity(n)?;
            let Some(id) = self.world().client_of(entity) else {
                return Err(self.run_failure(complaint));
            };
            Some(id)
        } else {
            None
        };
        let mut world = self.world();
        let message = world.message_of(write);
        let ids = world.server.clients.max().ids();
        for id in ids.filter(|id| one.is_none_or(|one| one == *id)) {
            if world.is_playing(id) {
                world.send(id, Delivery::Reliable, &message)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{CENTER, CENTER_NORTH, CENTER_WEST, Spot};

    // spec FTEBI-29.1: a place that counts from the middle of the screen is 8000 more
    #[test]
    fn a_place_from_the_middle_is_8000_more() {
        for (zone, x, y) in [
            (0, -3.0, -4.0),
            (CENTER, 7997.0, 7996.0),
            (CENTER_NORTH, 7997.0, -4.0),
            (CENTER_WEST, -3.0, 7996.0),
        ] {
            let spot = Spot::new(zone, -3.0, -4.0);
            assert_eq!([spot.x, spot.y].map(f32::to_bits), [x, y].map(f32::to_bits));
        }
    }
}
