// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_parse.c, CL_NextUpload, CL_StartUpload, CL_IsUploading, CL_StopUpload
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/gl_screen.c, SCR_RSShot_f

//! QuakeWorld's client upload (`docs/spec/quakeworld.md`, QW-18.6): the remote screenshot the
//! server's `snap` asked for, sent to the server 768 bytes at a time, each chunk when the
//! server stuffs `nextul`.

use qs_sim::protocol::quakeworld::CLC_UPLOAD;

use super::Stage;
use crate::client::{Client, Event, GameState};

/// "`if (r > 768) r = 768;`": the most bytes one chunk carries.
const UPLOAD_CHUNK: usize = 768;
/// "`percent = upload_pos*100/size;`"
const PERCENT: usize = 100;

/// `upload_data`, `upload_size` and `upload_pos`: the bytes being uploaded and how many went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Upload {
    data: Vec<u8>,
    pos: usize,
}

impl Client {
    /// `SCR_RSShot_f`'s checks (QW-18.4): whether a remote screenshot is taken now, "`if
    /// (CL_IsUploading()) return;`" and "`if (cls.state < ca_onserver) return;`"; false for
    /// Quake's protocol.
    #[must_use]
    pub fn remote_screenshot_wanted(&self) -> bool {
        match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .is_some_and(|qw| qw.upload.is_none() && qw.connection.stage != Stage::Connected)
    }

    /// `CL_StartUpload` (QW-18.6): nothing before `ca_onserver`; else `data` replaces any
    /// upload in progress and its first chunk goes, `CL_NextUpload`.
    pub fn start_upload(&mut self, data: Vec<u8>) -> Vec<Event> {
        let developer = self.settings.screen.developer != 0.0;
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return Vec::new();
        };
        if qw.connection.stage == Stage::Connected {
            return Vec::new();
        }
        let mut events = Vec::new();
        if developer {
            events.push(Event::Print(
                format!("Upload starting of {}...\n", data.len()).into_bytes(),
            ));
        }
        qw.upload = Some(Upload { data, pos: 0 });
        events.extend(self.next_upload());
        events
    }

    /// `nextul`, `CL_NextUpload` (QW-18.6): the next chunk written on the reliable message,
    /// `clc_upload`, its size, the percent sent after it and its bytes, and the upload
    /// forgotten once all went; nothing with no upload. What it prints, `Con_DPrintf`'s only
    /// with `developer`.
    pub fn next_upload(&mut self) -> Vec<Event> {
        let developer = self.settings.screen.developer != 0.0;
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return Vec::new();
        };
        let Some(upload) = &mut qw.upload else {
            return Vec::new();
        };
        let size = upload.data.len();
        let r = size.saturating_sub(upload.pos).min(UPLOAD_CHUNK);
        let start = upload.pos;
        let chunk = upload
            .data
            .get(start..start.saturating_add(r))
            .unwrap_or_default();
        upload.pos = start.saturating_add(r);
        // "`if (!size) size = 1;`"
        let percent = upload
            .pos
            .saturating_mul(PERCENT)
            .checked_div(size.max(1))
            .unwrap_or(0);
        let mut msg = vec![CLC_UPLOAD];
        msg.extend_from_slice(&u16::try_from(r).unwrap_or(0).to_le_bytes());
        msg.push(u8::try_from(percent).unwrap_or(u8::MAX));
        msg.extend_from_slice(chunk);
        let done = upload.pos == size;
        qw.connection.netchan.write_reliable(&msg);
        let mut events = Vec::new();
        if developer {
            events.push(Event::Print(
                format!("UPLOAD: {start:6}: {r} written\n").into_bytes(),
            ));
        }
        if done {
            events.push(Event::Print(b"Upload completed\n".to_vec()));
            qw.upload = None;
        }
        events
    }

    /// `stopul`, `CL_StopUpload` (QW-18.6): the upload forgotten.
    pub fn stop_upload(&mut self) {
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            qw.upload = None;
        }
    }
}
