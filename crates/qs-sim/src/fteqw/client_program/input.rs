// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_clcmd.c, PF_cl_findkeysforcommand, PF_cl_findkeysforcommandex, PF_cl_getkeybind, PF_cl_setkeybind, PF_cl_stringtokeynum, PF_cl_keynumtostring, PF_cl_setmousepos, PF_cl_setcursormode, PF_cl_getcursormode, PF_cl_GetBindMap, PF_cl_SetBindMap, PF_cl_setmousetarget, PF_cl_getmousetarget, PF_cl_gp_querywithcb, PF_cl_gp_getbuttontype, PF_cl_gp_rumble, PF_cl_gp_rumbletriggers, PF_cl_gp_setledcolor, PF_cl_gp_settriggerfx
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, PF_cl_getmousepos
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/keys.c, Key_MouseShouldBeFree

//! The keys, the mouse and the game controllers of a client, as its program has them (CSM-24).

use qc_builtins::fte::Function;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::Vec3;

use super::frame::Cover;
use super::side::{ControllerEffect, Cursor, MouseUse};
use crate::builtins::PARM3;
use crate::fteqw::keys::{BindSlot, KeyNumber, Slots};
use crate::fteqw::map::MapCall;

/// The bytes that the names of a command's keys are written in, without the ending 0.
const NAMES_ROOM: usize = 511;

/// What `setmousetarget` calls the mouse's moves and its place.
const MOVES: i32 = 1;
const PLACE: i32 = 2;

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one of a client's keys, its mouse or its controllers.
    pub(super) fn client_input(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::ClFindkeysforcommand => self.findkeysforcommand(),
            Function::ClFindkeysforcommandex => self.findkeysforcommandex(),
            Function::ClGetkeybind => self.getkeybind(),
            Function::ClSetkeybind => self.setkeybind(),
            Function::ClStringtokeynum => self.stringtokeynum(),
            Function::ClKeynumtostring => self.keynumtostring(),
            Function::ClGetBindMap => {
                let maps = self.world().side().frame.keys.maps();
                let [first, second] = maps.map(int_to_float);
                self.give_point(Vec3::new(first, second, 0.0))
            }
            Function::ClSetBindMap => self.setbindmaps(),
            Function::ClSetmousepos => self.setmousepos(),
            Function::ClGetmousepos => self.getmousepos(),
            Function::ClSetcursormode => self.setcursormode(),
            Function::ClGetcursormode => self.getcursormode(),
            Function::ClSetmousetarget => self.setmousetarget(),
            Function::ClGetmousetarget => {
                let target = match self.world().side().asked.mouse {
                    MouseUse::Moves => MOVES,
                    MouseUse::Place => PLACE,
                };
                self.give(int_to_float(target))
            }
            Function::ClGpQuerywithcb => self.controller_query(),
            Function::ClGpGetbuttontype => self.gp_getlayout(),
            Function::ClGpRumble => self.controller_effect(ControllerEffect::Rumble),
            Function::ClGpRumbletriggers => {
                self.controller_effect(ControllerEffect::RumbleTriggers)
            }
            Function::ClGpSetledcolor => self.gp_setledcolor(),
            Function::ClGpSettriggerfx => self.gp_settriggerfx(),
            _ => return None,
        })
    }

    /// `PF_cl_findkeysforcommand`: the numbers of the keys, each in quotes (CSM-24.1).
    fn findkeysforcommand(&mut self) -> Result<(), RunError> {
        /// `keynums`: how many keys are told, and how many are always written.
        const MOST: usize = 16;
        const ALWAYS: usize = 2;
        let command = self.text(0)?;
        let map = float_to_int(self.optional(1)?.unwrap_or(0.0));
        let mut world = self.world();
        let keys = world.side().frame.keys.keys_for(map, &command, MOST);
        let missing = ALWAYS.saturating_sub(keys.len());
        let mut text = Vec::new();
        let numbers = keys.iter().map(|(key, _)| key.for_program());
        for number in numbers.chain(core::iter::repeat_n(-1, missing)) {
            text.extend_from_slice(format!(" '{number}'").as_bytes());
        }
        self.give_text(text)
    }

    /// `PF_cl_findkeysforcommandex`: the names of the keys, with what is held.
    fn findkeysforcommandex(&mut self) -> Result<(), RunError> {
        const MOST: usize = 256;
        let command = self.text(0)?;
        let map = float_to_int(self.optional(1)?.unwrap_or(0.0));
        let mut world = self.world();
        let keys = world.side().frame.keys.keys_for(map, &command, MOST);
        let names: Vec<String> = keys.iter().map(|(key, slot)| key.name(*slot)).collect();
        let mut text = names.join(" ").into_bytes();
        text.truncate(NAMES_ROOM);
        self.give_text(text)
    }

    /// `PF_cl_getkeybind` (CSM-24.2).
    fn getkeybind(&mut self) -> Result<(), RunError> {
        let key = KeyNumber::from_program(self.int_of(0)?);
        let map = float_to_int(self.optional(1)?.unwrap_or(0.0));
        let modifiers = float_to_int(self.optional(2)?.unwrap_or(0.0));
        let mut world = self.world();
        let keys = &world.side().frame.keys;
        let command = match map {
            ..0 => keys.chosen_command(key),
            0 => BindSlot::of(modifiers).and_then(|slot| keys.command(key, slot)),
            _ => BindSlot::of_map(map).and_then(|slot| keys.command(key, slot)),
        };
        match command.map(<[u8]>::to_vec) {
            Some(command) => self.give_text(command),
            None => self.give_int(0),
        }
    }

    /// `PF_cl_setkeybind`.
    fn setkeybind(&mut self) -> Result<(), RunError> {
        let key = KeyNumber::from_program(self.int_of(0)?);
        let command = self.text(1)?;
        let map = float_to_int(self.optional(2)?.unwrap_or(0.0));
        let modifiers = float_to_int(self.optional(PARM3)?.unwrap_or(-1.0));
        let slots = match BindSlot::of_map(map) {
            Some(slot) => Some(Slots::One(slot)),
            None => Slots::of(modifiers),
        };
        if let Some(slots) = slots {
            let mut world = self.world();
            world.side().frame.keys.set(key, slots, Some(&command));
        }
        Ok(())
    }

    /// `PF_cl_stringtokeynum`: -1 for a name that says that another key is held (CSM-24.3).
    fn stringtokeynum(&mut self) -> Result<(), RunError> {
        let number = match KeyNumber::named(&self.text(0)?) {
            Some((key, Slots::All)) => key.for_program(),
            Some((_, Slots::One(_))) | None => -1,
        };
        self.give(int_to_float(number))
    }

    fn keynumtostring(&mut self) -> Result<(), RunError> {
        let key = KeyNumber::from_program(self.int_of(0)?);
        self.give_text(key.name(BindSlot::default()).into_bytes())
    }

    fn setbindmaps(&mut self) -> Result<(), RunError> {
        let maps = self.point(0)?;
        let maps = [maps.x(), maps.y()].map(float_to_int);
        self.world().side().frame.keys.choose_maps(maps);
        self.give(1.0)
    }

    /// `PF_cl_setmousepos`: only a program that has the mouse's place may change it (CSM-24.4).
    fn setmousepos(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let mut world = self.world();
        let asked = &mut world.side().asked;
        match asked.mouse {
            MouseUse::Moves => {}
            MouseUse::Place => asked.mouse_to = Some([place.x(), place.y()]),
        }
        Ok(())
    }

    /// `PF_cl_getmousepos`: where the mouse is, or how far it moved since this was last asked.
    fn getmousepos(&mut self) -> Result<(), RunError> {
        let mut world = self.world();
        let side = world.side();
        let mouse = &mut side.frame.mouse;
        let moved = core::mem::take(&mut mouse.moved);
        let [across, down] = match side.asked.mouse {
            MouseUse::Moves => moved,
            MouseUse::Place => mouse.place,
        };
        self.give_point(Vec3::new(across, down, 0.0))
    }

    /// `PF_cl_setcursormode` (CSM-24.5).
    fn setcursormode(&mut self) -> Result<(), RunError> {
        let mouse = if self.number_of(0)? == 0.0 {
            MouseUse::Moves
        } else {
            MouseUse::Place
        };
        let argc = self.call().argc();
        let cursor = if argc > 1 {
            let picture = self.text(1)?;
            let hotspot = if argc > 2 { self.point(2)? } else { Vec3::ZERO };
            let scale = hotspot.z();
            Some(Cursor {
                picture,
                hotspot: [hotspot.x(), hotspot.y()],
                scale: if scale <= 0.0 { 1.0 } else { scale },
            })
        } else {
            None
        };
        let mut world = self.world();
        let asked = &mut world.side().asked;
        asked.mouse = mouse;
        if let Some(cursor) = cursor {
            // No name is the client's own cursor.
            asked.cursor = (!cursor.picture.is_empty()).then_some(cursor);
        }
        Ok(())
    }

    /// `PF_cl_getcursormode`: whether the program asked for a cursor, or whether there is one.
    fn getcursormode(&mut self) -> Result<(), RunError> {
        let of_all = self.number_of(0)? != 0.0;
        let mut world = self.world();
        let side = world.side();
        let is_place = match (side.asked.mouse, side.frame.cover) {
            (MouseUse::Place, _) => true,
            // A menu and the console always have the mouse's place.
            (MouseUse::Moves, Cover::Menu | Cover::Console) => of_all,
            (MouseUse::Moves, Cover::Open) => {
                of_all && float_to_int(world.setting_named("cl_prydoncursor", 0.0)) != 0
            }
        };
        self.give(if is_place { 1.0 } else { 0.0 })
    }

    fn setmousetarget(&mut self) -> Result<(), RunError> {
        let mouse = match self.int_of(0)? {
            MOVES => MouseUse::Moves,
            PLACE => MouseUse::Place,
            _ => return self.refuse("PF_setmousetarget: not a valid destination\n"),
        };
        self.world().side().asked.mouse = mouse;
        Ok(())
    }

    /// `PF_cl_gp_querywithcb`: tells the program's `Controller_Type` what kind of controller it is
    /// (CSM-24.6).
    fn controller_query(&mut self) -> Result<(), RunError> {
        let device = self.int_of(0)?;
        let mut world = self.world();
        let kind = world.side().devices.get().controller(device);
        let parms = [int_to_float(device), kind.number()].map(Slot::from_f32);
        world.tell_program("Controller_Type", parms)
    }

    fn gp_getlayout(&mut self) -> Result<(), RunError> {
        let device = self.int_of(0)?;
        let kind = self.world().side().devices.get().controller(device);
        self.give(kind.number())
    }

    fn ask_controller(&mut self, effect: ControllerEffect) {
        self.world().side().asked.controllers.push(effect);
    }

    /// `PF_cl_gp_rumble` and `PF_cl_gp_rumbletriggers`.
    fn controller_effect(
        &mut self,
        effect: impl FnOnce(i32, [u16; 2], u32) -> ControllerEffect,
    ) -> Result<(), RunError> {
        let half = |number: i32| {
            let [low, high, ..] = number.to_le_bytes();
            u16::from_le_bytes([low, high])
        };
        let device = self.int_of(0)?;
        let strengths = [self.int_of(1)?, self.int_of(2)?].map(half);
        let milliseconds = self.int_of(PARM3)?.cast_unsigned();
        self.ask_controller(effect(device, strengths, milliseconds));
        Ok(())
    }

    fn gp_setledcolor(&mut self) -> Result<(), RunError> {
        let (device, color) = (self.int_of(0)?, self.point(1)?);
        self.ask_controller(ControllerEffect::Light(device, color));
        Ok(())
    }

    fn gp_settriggerfx(&mut self) -> Result<(), RunError> {
        let device = self.int_of(0)?;
        let (pointer, size) = (self.whole(1)?, self.whole(2)?);
        let Some(bytes) = self.call().read_pointer(pointer, size) else {
            return self.refuse("PF_cl_gp_settriggerfx: invalid pointer/size\n");
        };
        self.ask_controller(ControllerEffect::Triggers(device, bytes));
        Ok(())
    }
}
