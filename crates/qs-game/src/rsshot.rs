// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/gl_screen.c, SCR_RSShot_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sys_win.c, Sys_FileTime, Sys_mkdir

//! QuakeWorld's remote screenshot on the host (`docs/spec/quakeworld.md`, QW-18): a client's
//! `snap` waits for the next frame drawn, which is read back, made into the server's PCX and
//! uploaded; and the files the server writes the uploads to, on the disk.

use std::fs::{self, OpenOptions};
use std::io::Write as _;

use qs_client::{Client, Event};
use qs_render::{Play, ReadPixels, Stamps};
use qs_sim::{FileRefused, ServerFiles};

use crate::screenshot::Frame;

/// `ctime`'s form, without its line feed: "`Fri Dec  4 13:08:00 2026`" (QW-18.7).
const CTIME: &str = "%a %b %e %H:%M:%S %Y";
/// `cls.servername` of a client of the server in the same process: Quake's
/// "`CL_EstablishConnection ("local");`" (QW-18.7).
const SERVER_NAME: &[u8] = b"local";

/// Whether a client's `snap` waits for the next frame drawn (QW-18.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RemoteShot {
    /// None asked.
    #[default]
    Idle,
    /// `snap` ran; `SCR_RSShot_f` runs once the next frame is drawn.
    Asked,
}

impl RemoteShot {
    /// `snap` ran, from the console or the server's `cmd snap`.
    pub(crate) fn ask(&mut self) {
        *self = Self::Asked;
    }

    /// Asks for each [`Event::RemoteScreenshot`] among `events`.
    pub(crate) fn ask_for(&mut self, events: &[Event]) {
        if events.contains(&Event::RemoteScreenshot) {
            self.ask();
        }
    }

    /// Whether the next frame drawn is wanted, which [`RemoteShot::take`] then needs.
    pub(crate) fn is_asked(self) -> bool {
        self == Self::Asked
    }

    /// `SCR_RSShot_f` (QW-18.4) once a frame is drawn: nothing while `client` uploads or before
    /// `ca_onserver`; else the frame `draw` reads back stamped with the date, the server and
    /// `name`, made a PCX with `play`'s palette and characters and uploaded. What it prints.
    pub(crate) fn take(
        &mut self,
        client: &mut Client,
        play: &Play,
        name: &[u8],
        draw: impl FnOnce() -> Option<Frame>,
    ) -> Vec<Event> {
        if core::mem::take(self) == Self::Idle || !client.remote_screenshot_wanted() {
            return Vec::new();
        }
        let mut events = vec![Event::Print(b"Remote screen shot requested.\n".to_vec())];
        // `glReadPixels`, which a window with no device to draw again on cannot do.
        let Some(frame) = draw() else {
            tracing::warn!("no frame for the remote screenshot");
            return events;
        };
        let date = jiff::ZonedDateTime::now().strftime(CTIME).to_string();
        let pcx = play.remote_screenshot(
            ReadPixels {
                width: frame.width,
                height: frame.height,
                rgba: &frame.rgba,
            },
            Stamps {
                date: date.as_bytes(),
                server: SERVER_NAME,
                name,
            },
        );
        events.extend(client.start_upload(pcx));
        // "`Con_Printf ("Wrote %s\n", pcxname);`" with `pcxname` never set (QW-18.4).
        events.push(Event::Print(b"Wrote \n".to_vec()));
        events
    }
}

/// The disk under the working directory, where id's server writes its snaps (QW-18.2) and its
/// console and frag logs (QW-20).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DiskFiles;

impl ServerFiles for DiskFiles {
    fn exists(&self, path: &str) -> bool {
        // `Sys_FileTime`: "`f = fopen(path, "rb"); if (f) { fclose(f); return 1; }`".
        fs::File::open(path).is_ok()
    }

    fn make_dir(&self, path: &str) {
        // `Sys_mkdir`'s `_mkdir`, whose failure, a directory already there, is not checked.
        drop(fs::create_dir(path));
    }

    fn create(&self, path: &str) -> Result<(), FileRefused> {
        fs::File::create(path).map(drop).map_err(|_| FileRefused)
    }

    fn append(&self, path: &str, bytes: &[u8]) {
        let written = OpenOptions::new()
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(bytes));
        if let Err(error) = written {
            tracing::warn!(%error, path, "server file");
        }
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), FileRefused> {
        fs::rename(from, to).map_err(|_| FileRefused)
    }
}

#[cfg(test)]
mod tests;
