// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_clcmd.c, PF_cl_setwindowcaption, PF_cl_playingdemo, PF_cl_runningserver, PF_cl_getresolution, PF_remapshader, PF_cl_clipboard_set, PF_cl_getlocaluserinfoblob, PF_cl_getlocaluserinfostring, PF_cl_setlocaluserinfo, PF_cl_getgamedirinfo, PF_cl_SendPacket
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/m_options.c, M_Vid_GetMode
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_main.c, CL_SetInfoBlob
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/m_download.c, PF_cl_getpackagemanagerinfo

//! What a client's program knows of the computer and of the client itself (CSM-25).

use qc_builtins::fte::Function;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::Vec3;

use super::devices::GameDirPlace;
use super::frame::{Hosting, MAX_SEATS, Playback};
use super::scene::Drawing;
use super::side::Clipboard;
use crate::HALF;
use crate::builtins::PARM3;
use crate::fteqw::map::MapCall;

/// The sizes of a screen that does not say which it can have, the smaller first.
const SCREEN_SIZES: [[i32; 2]; 31] = [
    [640, 480],
    [800, 600],
    [856, 480],
    [960, 720],
    [1024, 576],
    [1024, 640],
    [1024, 768],
    [1152, 720],
    [1152, 864],
    [1280, 720],
    [1280, 800],
    [1280, 960],
    [1280, 1024],
    [1366, 768],
    [1440, 900],
    [1440, 1080],
    [1600, 900],
    [1600, 1200],
    [1680, 1050],
    [1800, 1440],
    [1920, 1080],
    [1920, 1200],
    [1920, 1440],
    [2048, 1152],
    [2048, 1536],
    [2304, 1440],
    [2560, 1440],
    [2560, 1600],
    [2560, 2048],
    [3840, 2160],
    [4096, 2304],
];

/// The settings of the console that the first player's keys are kept in, `CVAR_USERINFO`.
const USER_SETTINGS: [&str; 17] = [
    "password",
    "spectator",
    "name",
    "team",
    "skin",
    "model",
    "topcolor",
    "bottomcolor",
    "rate",
    "drate",
    "noaim",
    "msg",
    "b_switch",
    "w_switch",
    "cl_playerclass",
    "hand",
    "lang",
];

/// `NETERR_NOROUTE`: what is sent does not arrive.
const NO_ROUTE: f32 = 1.0;

/// `getgamedirinfo_e`: what a program asks of a game.
const FOLDER: i32 = 0;
const DESCRIPTION: i32 = 1;
const SETTINGS: i32 = 2;
const LOAD_COMMAND: i32 = 3;
const ICON: i32 = 4;
const FOLDERS: i32 = 5;

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is about the computer that the client runs on.
    pub(super) fn computer(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::ClSetwindowcaption => self.setwindowcaption(),
            Function::ClPlayingdemo => {
                let playback = match self.world().side().frame.playback {
                    Playback::Live => 0.0,
                    Playback::Demo => 1.0,
                    Playback::MultiView => 2.0,
                };
                self.give(playback)
            }
            Function::ClRunningserver => {
                let hosting = match self.world().side().frame.hosting {
                    Hosting::Elsewhere => 0.0,
                    Hosting::Alone => HALF,
                    Hosting::Shared => 1.0,
                };
                self.give(hosting)
            }
            Function::ClGetresolution => self.getresolution(),
            Function::Remapshader => self.remapshader(),
            Function::ClClipboardSet => self.clipboard_set(),
            Function::ClGetlocaluserinfoblob => self.getlocaluserinfoblob(),
            Function::ClGetlocaluserinfostring => self.getlocaluserinfo(),
            Function::ClSetlocaluserinfo => self.setlocaluserinfo(),
            Function::ClGetgamedirinfo => self.getgamedirinfo(),
            // No package is ever installed, and nothing is ever sent.
            Function::ClGetpackagemanagerinfo => self.give_int(0),
            Function::ClSendPacket => self.give(NO_ROUTE),
            _ => return None,
        })
    }

    fn setwindowcaption(&mut self) -> Result<(), RunError> {
        let caption = self.text(0)?;
        self.world().side().asked.caption = caption;
        Ok(())
    }

    /// `PF_cl_getresolution` (CSM-25.2).
    fn getresolution(&mut self) -> Result<(), RunError> {
        let mode = self.number_of(0)?;
        let mut world = self.world();
        let devices = world.side().devices.get();
        let size = if mode.to_bits() == (-1.0_f32).to_bits() {
            devices.desktop_size()
        } else {
            let sizes = devices.screen_sizes();
            let sizes = if sizes.is_empty() {
                &SCREEN_SIZES
            } else {
                sizes.as_slice()
            };
            let mode = usize::try_from(float_to_int(mode));
            mode.ok().and_then(|mode| sizes.get(mode).copied())
        };
        let size = size.map_or(Vec3::ZERO, |[width, height]| {
            let pixel = if width != 0 && height != 0 { 1.0 } else { 0.0 };
            Vec3::new(int_to_float(width), int_to_float(height), pixel)
        });
        self.give_point(size)
    }

    fn remapshader(&mut self) -> Result<(), RunError> {
        let remap = Drawing::Remap(self.text(0)?, self.text(1)?, self.number_of(2)?);
        self.world().side().asked.drawings.push(remap);
        Ok(())
    }

    fn clipboard_set(&mut self) -> Result<(), RunError> {
        let kind = match self.int_of(0)? {
            0 => Clipboard::Copied,
            _ => Clipboard::Selected,
        };
        let text = self.text(1)?;
        self.world().side().asked.copied.push((kind, text));
        Ok(())
    }

    /// The seat that parameter 0 gives.
    fn info_seat(&mut self) -> Result<usize, RunError> {
        let seat = self.int_of(0)?;
        match usize::try_from(seat) {
            Ok(seat) if seat < MAX_SEATS => Ok(seat),
            _ => Err(self.run_failure("PF_cs_getlocaluserinfoblob: invalid seat\n")),
        }
    }

    fn user_info(&mut self) -> Result<Vec<u8>, RunError> {
        let seat = self.info_seat()?;
        let key = self.text(1)?;
        let mut world = self.world();
        let info = world.side().frame.user_info.get(seat);
        Ok(info.map_or(&[][..], |info| info.get(&key)).to_vec())
    }

    fn getlocaluserinfoblob(&mut self) -> Result<(), RunError> {
        let value = self.user_info()?;
        let (pointer, size) = (self.whole(2)?, self.whole(PARM3)?);
        self.give_blob(
            &value,
            pointer,
            size,
            "PF_cs_getplayerkeyblob: invalid pointer\n",
        )
    }

    fn getlocaluserinfo(&mut self) -> Result<(), RunError> {
        let value = self.user_info()?;
        self.give_text(until_zero(&value).to_vec())
    }

    /// `PF_cl_setlocaluserinfo`: with a fourth parameter the value is in the program's memory
    /// (CSM-25.4).
    fn setlocaluserinfo(&mut self) -> Result<(), RunError> {
        let seat = self.info_seat()?;
        let key = self.text(1)?;
        let value = if self.call().argc() > PARM3 {
            let (pointer, size) = (self.whole(2)?, self.whole(PARM3)?);
            match self.call().read_pointer(pointer, size) {
                Some(value) => value,
                None => return self.refuse("PF_cs_getplayerkeyblob: invalid pointer\n"),
            }
        } else {
            self.text(2)?
        };
        let setting = USER_SETTINGS
            .into_iter()
            .find(|name| seat == 0 && name.as_bytes().eq_ignore_ascii_case(&key));
        let mut world = self.world();
        if let Some(info) = world.side().frame.user_info.get_mut(seat) {
            info.set(&key, &value);
        }
        if let Some(setting) = setting {
            let value = String::from_utf8_lossy(until_zero(&value));
            let engine = world.server.builtins.engine_mut();
            engine.cvars.set(setting, &value);
        }
        Ok(())
    }

    /// `PF_cl_getgamedirinfo` (CSM-25.5).
    fn getgamedirinfo(&mut self) -> Result<(), RunError> {
        let (number, asked) = (self.number_of(0)?, self.int_of(1)?);
        let place = match usize::try_from(float_to_int(number)) {
            Ok(place) => Some(GameDirPlace::Listed(place)),
            Err(_) if number.to_bits() == (-1.0_f32).to_bits() => Some(GameDirPlace::Current),
            Err(_) => None,
        };
        let game = place.and_then(|place| self.world().side().devices.get().game_dir(place));
        let value = game.and_then(|game| match asked {
            FOLDER => Some(game.folder),
            DESCRIPTION => game.description,
            SETTINGS => game.settings,
            LOAD_COMMAND => {
                let number = float_to_int(number).wrapping_add(1);
                Some(format!("fs_changegame {number}\n").into_bytes())
            }
            ICON => game.icon,
            FOLDERS => Some(game.folders),
            _ => None,
        });
        match value {
            Some(value) => self.give_text(value),
            None => self.give_int(0),
        }
    }
}

/// The part of `value` that is a text of C's.
fn until_zero(value: &[u8]) -> &[u8] {
    value.split(|byte| *byte == 0).next().unwrap_or_default()
}
