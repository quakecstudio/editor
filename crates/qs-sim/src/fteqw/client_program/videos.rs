// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_clcmd.c, PF_cs_media_create, PF_cs_media_destroy, PF_cs_media_command, PF_cs_media_keyevent, PF_cs_media_mousemove, PF_cs_media_resize, PF_cs_media_get_texture_extent, PF_cs_media_getproperty, PF_cs_media_getstate, PF_cs_media_setstate, PF_cs_media_restart

//! The videos that a program shows on a shader (CSM-27).

use std::rc::Rc;

use qc_builtins::fte::Function;
use qc_vm::RunError;
use qc_vm::convert::int_to_float;
use qs_units::Vec3;

use crate::builtins::PARM3;
use crate::fteqw::keys::KeyNumber;
use crate::fteqw::map::MapCall;

/// `cinstates_t`: how a video is getting on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VideoState {
    /// There is no such video.
    #[default]
    Missing,
    Playing,
    /// Playing, and starts again at its end.
    Looping,
    Paused,
    Ended,
    /// Starts again when it is next drawn.
    Flushed,
}

impl VideoState {
    /// Each at its number.
    const ALL: [Self; 6] = [
        Self::Missing,
        Self::Playing,
        Self::Looping,
        Self::Paused,
        Self::Ended,
        Self::Flushed,
    ];

    fn of(number: i32) -> Option<Self> {
        let place = usize::try_from(number).ok()?;
        Self::ALL.get(place).copied()
    }

    fn number(self) -> f32 {
        let place = Self::ALL.iter().position(|state| *state == self);
        int_to_float(
            place
                .and_then(|place| i32::try_from(place).ok())
                .unwrap_or(0),
        )
    }
}

/// A video that a shader shows, `cin_t`. What a kind of video does not have keeps the answer that
/// is here.
pub trait Video {
    fn state(&self) -> VideoState;

    fn set_state(&self, state: VideoState);

    /// Starts it again.
    fn restart(&self);

    /// Its size, and its shape: how many times as wide as high it is shown.
    fn size(&self) -> ([i32; 2], f32) {
        ([0, 0], 0.0)
    }

    fn command(&self, _command: &[u8]) {}

    /// A key goes down or up over it: the key, its character and what happens to it.
    fn key(&self, _key: KeyNumber, _character: i32, _event: i32) {}

    /// The mouse is at this part of it.
    fn point(&self, _place: [f32; 2]) {}

    fn resize(&self, _size: [i32; 2]) {}

    fn property(&self, _name: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one of the videos on shaders.
    pub(super) fn videos(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CsMediaCreate => self.cin_open(),
            Function::CsMediaDestroy => self.cin_close(),
            Function::CsMediaCommand => self.gecko_navigate(),
            Function::CsMediaKeyevent => self.gecko_keyevent(),
            Function::CsMediaMousemove => self.gecko_mousemove(),
            Function::CsMediaResize => self.gecko_resize(),
            Function::CsMediaGetTextureExtent => self.gecko_get_texture_extent(),
            Function::CsMediaGetproperty => self.gecko_getproperty(),
            Function::CsMediaGetstate => self.cin_getstate(),
            Function::CsMediaSetstate => self.cin_setstate(),
            Function::CsMediaRestart => self.cin_restart(),
            _ => return None,
        })
    }

    /// `R_ShaderFindCinematic`: the video of the shader that parameter 0 names.
    fn video(&mut self) -> Result<Option<Rc<dyn Video>>, RunError> {
        let shader = self.text(0)?;
        Ok(self.world().side().devices.get().video(Some(&shader)))
    }

    fn cin_open(&mut self) -> Result<(), RunError> {
        const NOTHING: &[u8] = b"http:";
        let shader = self.text(0)?;
        let file = if self.call().argc() > 1 {
            self.text(1)?
        } else {
            NOTHING.to_vec()
        };
        let mut world = self.world();
        let is_open = world.side().devices.get().open_video(&shader, &file);
        self.give(if is_open { 1.0 } else { 0.0 })
    }

    fn cin_close(&mut self) -> Result<(), RunError> {
        let shader = self.text(0)?;
        self.world().side().devices.get().close_video(&shader);
        Ok(())
    }

    fn gecko_navigate(&mut self) -> Result<(), RunError> {
        let command = self.text(1)?;
        if let Some(video) = self.video()? {
            video.command(&command);
        }
        Ok(())
    }

    fn gecko_keyevent(&mut self) -> Result<(), RunError> {
        const LAST_CHARACTER: i32 = 127;
        let (key, event) = (self.int_of(1)?, self.int_of(2)?);
        let character = if self.call().argc() > PARM3 {
            self.int_of(PARM3)?
        } else if key > LAST_CHARACTER {
            0
        } else {
            key
        };
        let video = self.video()?;
        if let Some(video) = &video {
            video.key(KeyNumber::from_program(key), character, event);
        }
        self.give(if video.is_some() { 1.0 } else { 0.0 })
    }

    fn gecko_mousemove(&mut self) -> Result<(), RunError> {
        let place = [self.number_of(1)?, self.number_of(2)?];
        if let Some(video) = self.video()? {
            video.point(place);
        }
        Ok(())
    }

    fn gecko_resize(&mut self) -> Result<(), RunError> {
        let size = [self.int_of(1)?, self.int_of(2)?];
        if let Some(video) = self.video()? {
            video.resize(size);
        }
        Ok(())
    }

    fn gecko_get_texture_extent(&mut self) -> Result<(), RunError> {
        let video = self.video()?;
        let (size, shape) = video.map_or(([0, 0], 0.0), |video| video.size());
        let [width, height] = size.map(int_to_float);
        self.give_point(Vec3::new(width, height, shape))
    }

    fn gecko_getproperty(&mut self) -> Result<(), RunError> {
        let name = self.text(1)?;
        match self.video()?.and_then(|video| video.property(&name)) {
            Some(value) => self.give_text(value),
            None => self.give_int(0),
        }
    }

    /// `PF_cs_media_getstate`: without a parameter, of the video that fills the screen.
    fn cin_getstate(&mut self) -> Result<(), RunError> {
        let video = if self.call().argc() > 0 {
            self.video()?
        } else {
            self.world().side().devices.get().video(None)
        };
        self.give(video.map_or_default(|video| video.state()).number())
    }

    fn cin_setstate(&mut self) -> Result<(), RunError> {
        let state = VideoState::of(self.int_of(1)?);
        if let (Some(video), Some(state)) = (self.video()?, state) {
            video.set_state(state);
        }
        Ok(())
    }

    fn cin_restart(&mut self) -> Result<(), RunError> {
        if let Some(video) = self.video()? {
            video.restart();
        }
        Ok(())
    }
}
