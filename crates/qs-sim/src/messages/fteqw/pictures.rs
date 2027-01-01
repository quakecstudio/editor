// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, ParamNegateFix, PF_ShowPic, PF_HidePic, PF_MovePic, PF_ChangePic

//! The pictures that a program puts on its clients' screens (FTEBI-29).

use qc_builtins::fte::Function;
use qc_vm::convert::float_to_int;
use qc_vm::{ErrorKind, RunError};

use super::Delivery;
use crate::builtins::{PARM0, PARM1, PARM2, PARM3, PARM4, PARM5};
use crate::clients::{ClientId, SlotKind};
use crate::messages::Message;
use crate::protocol::fteqw::{SVC_HIDEPIC, SVC_MOVEPIC, SVC_SHOWPIC, SVC_UPDATEPIC};
use crate::server::ServerCall;

/// `SL_ORG_*`: the parts of the screen that a place counts from the middle of.
const CENTER: i32 = 4;
const CENTER_NORTH: i32 = 5;
const CENTER_SOUTH: i32 = 6;
const CENTER_WEST: i32 = 7;
const CENTER_EAST: i32 = 8;
/// What is added to a number that may be below 0.
const FROM_MIDDLE: f32 = 8000.0;

/// A place on the screen, as its message has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spot {
    zone: i32,
    x: i32,
    y: i32,
}

impl Spot {
    /// `ParamNegateFix`.
    fn new(zone: i32, x: f32, y: f32) -> Self {
        let (x, y) = match zone {
            CENTER => (x + FROM_MIDDLE, y + FROM_MIDDLE),
            CENTER_NORTH | CENTER_SOUTH => (x + FROM_MIDDLE, y),
            CENTER_WEST | CENTER_EAST => (x, y + FROM_MIDDLE),
            _ => (x, y),
        };
        Self {
            zone,
            x: float_to_int(x),
            y: float_to_int(y),
        }
    }

    fn write_place(self, message: &mut Message) {
        message.write_short(self.x);
        message.write_short(self.y);
    }
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one about a picture.
    pub(super) fn picture_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::ShowPic => self.showpic(),
            Function::HidePic => self.hidepic(),
            Function::MovePic => self.movepic(),
            Function::ChangePic => self.changepic(),
            _ => return None,
        })
    }

    fn showpic(&mut self) -> Result<(), RunError> {
        let (slot, name) = (self.parm_text(PARM0), self.parm_text(PARM1));
        let (x, y) = (self.vm.parm_float(PARM2), self.vm.parm_float(PARM3));
        let spot = Spot::new(self.parm_int(PARM4), x, y);
        self.send_picture(PARM5, "PF_ShowPic: not a client", |message| {
            message.write_byte(SVC_SHOWPIC);
            message.write_byte(spot.zone);
            message.write_string(&slot);
            message.write_string(&name);
            spot.write_place(message);
        })
    }

    fn hidepic(&mut self) -> Result<(), RunError> {
        let slot = self.parm_text(PARM0);
        self.send_picture(PARM1, "PF_HidePic: not a client", |message| {
            message.write_byte(SVC_HIDEPIC);
            message.write_string(&slot);
        })
    }

    fn movepic(&mut self) -> Result<(), RunError> {
        let slot = self.parm_text(PARM0);
        let (x, y) = (self.vm.parm_float(PARM1), self.vm.parm_float(PARM2));
        let spot = Spot::new(self.parm_int(PARM3), x, y);
        self.send_picture(PARM4, "PF_MovePic: not a client", |message| {
            message.write_byte(SVC_MOVEPIC);
            message.write_string(&slot);
            message.write_byte(spot.zone);
            spot.write_place(message);
        })
    }

    fn changepic(&mut self) -> Result<(), RunError> {
        let (slot, name) = (self.parm_text(PARM0), self.parm_text(PARM1));
        self.send_picture(PARM2, "PF_ChangePic: not a client", |message| {
            message.write_byte(SVC_UPDATEPIC);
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
        let ids: Vec<ClientId> = if self.argc() == usize::from(n).saturating_add(1) {
            let entity = self.vm.parm_edict(n)?;
            let Some(id) = self.client_of(entity) else {
                return Err(self.vm.run_error(ErrorKind::Builtin {
                    message: complaint.to_owned(),
                }));
            };
            vec![id]
        } else {
            self.server.clients.max().ids().collect()
        };
        let message = self.message_of(write);
        for id in ids {
            let slot = self.server.clients.get(id);
            if slot.is_some_and(|slot| slot.is_active() && slot.kind == SlotKind::Local) {
                self.send(id, Delivery::Reliable, &message)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{CENTER, CENTER_EAST, CENTER_NORTH, CENTER_SOUTH, CENTER_WEST, Spot};

    // spec FTEBI-29.1: a place that counts from the middle of the screen is 8000 more
    #[test]
    fn a_place_from_the_middle_is_8000_more() {
        for (zone, x, y) in [
            (0, -3, -4),
            (CENTER, 7997, 7996),
            (CENTER_NORTH, 7997, -4),
            (CENTER_SOUTH, 7997, -4),
            (CENTER_WEST, -3, 7996),
            (CENTER_EAST, -3, 7996),
        ] {
            assert_eq!(Spot::new(zone, -3.0, -4.0), Spot { zone, x, y });
        }
    }
}
