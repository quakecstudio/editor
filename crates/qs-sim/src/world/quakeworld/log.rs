// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/pr_cmds.c, PF_logfrag
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_CheckLog, SV_InitLocal
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ccmds.c, SV_Logfile_f, SV_Fraglogfile_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_send.c, Con_Printf
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, SZ_Print, SZ_GetSpace
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_logfrag

//! QuakeWorld's server logs (`docs/spec/quakeworld.md`, QW-20): the frags the progs logs with
//! `logfrag`, kept in two buffers the server swaps and written to a frag log file, and the
//! console's prints written to `qconsole.log`.

use qc_progs::Game;
use qc_vm::RunError;

use super::{Files, World};
use crate::builtins::{PARM0, PARM1};
use crate::clients::ClientId;
use crate::protocol::quakeworld::{A2A_NACK, MAX_CLIENTS};
use crate::server::{Server, ServerCall};

/// `MAX_DATAGRAM`, the size of each of `svs.log_buf`'s two buffers.
const MAX_DATAGRAM: usize = 1450;
/// `LOG_HIGHWATER`: a buffer filled past it is swapped, which a buffer of `MAX_DATAGRAM`
/// bytes never is (QW-20.3).
const LOG_HIGHWATER: usize = 4096;
/// `LOG_FLUSH`, `10*60`: the seconds after which a buffer with something in it is swapped.
const LOG_FLUSH: f64 = 600.0;
/// "`for (i=0 ; i<1000 ; i++)`": the frag log files `fraglogfile` tries.
const FRAG_FILES: u32 = 1000;

/// `svs.log`, `svs.log_buf`, `svs.logsequence` and `svs.logtime`, with `sv_logfile` and
/// `sv_fraglogfile`: the server's logs, which no level clears (QW-20).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ServerLog {
    /// `svs.log_buf[0]` and `svs.log_buf[1]` end to end, as they lie in `svs`.
    bufs: Vec<u8>,
    /// `svs.log[0].cursize` and `svs.log[1].cursize`.
    cursize: [usize; 2],
    /// `svs.logsequence`, "the message currently being filled", in `logsequence & 1`.
    logsequence: i32,
    /// `svs.logtime`, the `realtime` of the last swap.
    logtime: f64,
    /// `sv_logfile`, by its path, `None` when closed.
    logfile: Option<String>,
    /// `sv_fraglogfile`, by its path, `None` when closed.
    fraglogfile: Option<String>,
}

impl Default for ServerLog {
    /// `SV_InitLocal`'s: `svs.logsequence = 1; svs.logtime = realtime;`, at 0, and the
    /// buffers zeroed with `svs`.
    fn default() -> Self {
        Self {
            bufs: vec![0; MAX_DATAGRAM.saturating_mul(2)],
            cursize: [0; 2],
            logsequence: 1,
            logtime: 0.0,
            logfile: None,
            fraglogfile: None,
        }
    }
}

/// Whether `SZ_GetSpace` had to clear the buffer, which it reports with `Sys_Printf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Space {
    Fitted,
    Overflowed,
}

impl ServerLog {
    /// `SV_Shutdown`'s `fclose (sv_logfile)` and `fclose (sv_fraglogfile)` (QW-23.7): both
    /// files closed, whose `sv_logfile = NULL;` after the second leaves the frag log's pointer
    /// set until the process ends.
    pub(super) fn close(&mut self) {
        self.logfile = None;
        self.fraglogfile = None;
    }

    /// `logsequence & 1`, the buffer being filled.
    fn current(&self) -> usize {
        usize::from(self.logsequence & 1 == 1)
    }

    /// `SZ_GetSpace (&svs.log[b], length)` with `allowoverflow` (QW-20.2): the offset in the
    /// buffer the space starts at, after clearing the buffer when it would not fit.
    fn get_space(&mut self, b: usize, length: usize) -> (usize, Space) {
        let Some(cursize) = self.cursize.get_mut(b) else {
            return (0, Space::Fitted);
        };
        let mut space = Space::Fitted;
        if cursize.saturating_add(length) > MAX_DATAGRAM {
            *cursize = 0;
            space = Space::Overflowed;
        }
        let at = *cursize;
        *cursize = cursize.saturating_add(length);
        (at, space)
    }

    /// `SZ_Print (&svs.log[svs.logsequence&1], text)` (QW-20.2): `text` and its 0 added to the
    /// buffer being filled, over its trailing 0 unless it is empty.
    fn sz_print(&mut self, text: &[u8]) -> Space {
        let b = self.current();
        let len = text.len().saturating_add(1);
        let cursize = self.cursize.get(b).copied().unwrap_or(0);
        let last = cursize.checked_sub(1).and_then(|i| {
            self.bufs
                .get(b.saturating_mul(MAX_DATAGRAM).saturating_add(i))
        });
        // The text's place in `bufs`, plus 1, so that "write over trailing 0" one byte before
        // a cleared buffer stays a position.
        let (start, space) = match last {
            Some(0) => {
                let (at, space) = self.get_space(b, len.saturating_sub(1));
                (at, space)
            }
            None | Some(_) => {
                let (at, space) = self.get_space(b, len);
                (at.saturating_add(1), space)
            }
        };
        let start = b.saturating_mul(MAX_DATAGRAM).saturating_add(start);
        for (i, &byte) in text.iter().chain(&[0]).enumerate() {
            // Before buffer 0 lies `svs.log[1].cursize`, whose high byte the overflow writes;
            // nothing reads it before a swap to buffer 1 sets it to 0.
            let Some(at) = start.saturating_add(i).checked_sub(1) else {
                continue;
            };
            if let Some(slot) = self.bufs.get_mut(at) {
                *slot = byte;
            }
        }
        space
    }

    /// `SV_CheckLog` (QW-20.3): when the buffer being filled is past `LOG_HIGHWATER`, or
    /// `LOG_FLUSH` seconds have passed since the last swap with something in it, the other
    /// one emptied to fill; the new sequence, which the server prints.
    fn check(&mut self, realtime: f64) -> Option<i32> {
        let cursize = self.cursize.get(self.current()).copied().unwrap_or(0);
        if cursize <= LOG_HIGHWATER && !(realtime - self.logtime > LOG_FLUSH && cursize != 0) {
            return None;
        }
        Some(self.swap(realtime))
    }

    /// FTE swaps the buffers when a line of `length` bytes does not fit in the one being filled
    /// (FTEBI-35.7).
    fn make_room(&mut self, length: usize, realtime: f64) -> Option<i32> {
        // Without the 0 at its end, which FTE does not write.
        let held = self.cursize.get(self.current())?.checked_sub(1)?;
        let is_full = held.saturating_add(length).saturating_add(1) >= MAX_DATAGRAM;
        is_full.then(|| self.swap(realtime))
    }

    /// Empties the other buffer to be filled, and gives the new sequence.
    fn swap(&mut self, realtime: f64) -> i32 {
        self.logtime = realtime;
        self.logsequence = self.logsequence.wrapping_add(1);
        let b = self.current();
        if let Some(cursize) = self.cursize.get_mut(b) {
            *cursize = 0;
        }
        self.logsequence
    }

    /// The lines in the buffer being filled.
    #[cfg(test)]
    pub(crate) fn lines(&self) -> Vec<u8> {
        let current = self.current();
        let start = current.saturating_mul(MAX_DATAGRAM);
        let held = self
            .cursize
            .get(current)
            .map_or(0, |size| size.saturating_sub(1));
        self.bufs.iter().skip(start).take(held).copied().collect()
    }

    /// `SVC_Log`'s answer to `log [seq]` (QW-21.7): `A2A_NACK` alone when the client has the
    /// last full buffer, `seq == svs.logsequence-1`, or no frag log file is open; else
    /// `"stdlog %i\n"` of that sequence and the buffer's text, read as a C string, with its 0,
    /// and the sequence sent.
    pub(crate) fn svc_log(&self, seq: i32) -> (Vec<u8>, Option<i32>) {
        let last = self.logsequence.wrapping_sub(1);
        if seq == last || self.fraglogfile.is_none() {
            return (vec![A2A_NACK], None);
        }
        let mut data = format!("stdlog {last}\n").into_bytes();
        let start = usize::from(last & 1 == 1).saturating_mul(MAX_DATAGRAM);
        // `strcat`: up to the first 0, which buffer 0 may lack after an overflow of buffer 1
        // wrote its last byte (QW-20.2), so its text runs on into buffer 1's.
        let text = self.bufs.get(start..).unwrap_or_default();
        data.extend(text.iter().take_while(|&&byte| byte != 0));
        data.push(0);
        (data, Some(last))
    }

    /// `if (sv_logfile) fprintf (sv_logfile, "%s", msg);` (QW-20.5): a console print added to
    /// `qconsole.log` while it is open.
    pub(crate) fn echo(&self, files: &Files, text: &[u8]) {
        if let Some(path) = &self.logfile {
            files.0.append(path, text);
        }
    }
}

/// `fprintf (sv_fraglogfile, s)` (QW-20.1): `s` is the format, so `%%` is written as `%`;
/// any other conversion reads an argument id's call does not pass, and is written as it is.
fn fprintf_format(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some((&byte, tail)) = rest.split_first() {
        out.push(byte);
        rest = match (byte, tail.split_first()) {
            (b'%', Some((b'%', after))) => after,
            _ => tail,
        };
    }
    out
}

impl ServerCall<'_, '_, '_> {
    /// `PF_logfrag` (QW-20.1): for two client edicts, `\killer\killed\` and a new line added
    /// to the frag log's buffer and its file, if open; nothing for any other edict.
    ///
    /// # Errors
    ///
    /// `G_EDICT`'s, for a parameter that is not an edict.
    pub(crate) fn logfrag(&mut self) -> Result<(), RunError> {
        let e1 = self.vm.parm_edict(PARM0)?;
        let e2 = self.vm.parm_edict(PARM1)?;
        let clients = 1..=MAX_CLIENTS;
        if !clients.contains(&e1) || !clients.contains(&e2) {
            return Ok(());
        }
        let name = |e| {
            ClientId::of_edict(e)
                .and_then(|id| self.server.clients.get(id))
                .map_or_default(|slot| slot.name.clone())
        };
        let mut s = b"\\".to_vec();
        s.extend(name(e1));
        s.push(b'\\');
        s.extend(name(e2));
        s.extend_from_slice(b"\\\n");
        self.keep_frag(&s, &fprintf_format(&s));
        Ok(())
    }

    /// Adds a line to the frag log's buffer, and `filed` to its file when there is one open.
    pub(crate) fn keep_frag(&mut self, line: &[u8], filed: &[u8]) {
        if self.is_ftes() {
            let realtime = self.server.log_time();
            let log = &mut self.server.quakeworld.log;
            if let Some(sequence) = log.make_room(line.len(), realtime) {
                self.server.echo(&begins(sequence));
            }
        }
        let qw = &mut self.server.quakeworld;
        if qw.log.sz_print(line) == Space::Overflowed {
            // "`Sys_Printf ("SZ_GetSpace: overflow\n"); // because Con_Printf may be
            // redirected`"
            self.server
                .console_out
                .extend_from_slice(b"SZ_GetSpace: overflow\n");
        }
        let qw = &self.server.quakeworld;
        if let Some(path) = &qw.log.fraglogfile {
            qw.files.0.append(path, filed);
        }
    }
}

/// What the console prints as another buffer of frags is begun.
fn begins(sequence: i32) -> Vec<u8> {
    format!("beginning fraglog sequence {sequence}\n").into_bytes()
}

impl Server {
    /// The `realtime` that the log goes by.
    fn log_time(&self) -> f64 {
        let engine = self.builtins.engine();
        match engine.profile.game() {
            Game::QuakeWorld => self.quakeworld.realtime,
            Game::Quake | Game::Hexen2 => engine.fte.realtime,
        }
    }
}

impl World {
    /// `SV_CheckLog ();` in `SV_Frame` (QW-20.3), with its print.
    pub(crate) fn check_log(&mut self) {
        let realtime = self.server.log_time();
        if let Some(sequence) = self.server.quakeworld.log.check(realtime) {
            self.print(begins(sequence));
        }
    }

    /// `SV_Logfile_f` (QW-20.5): `qconsole.log` closed, or created under `com_gamedir` and
    /// every console print written to it.
    pub(super) fn logfile_operator(&mut self) {
        if self.server.quakeworld.log.logfile.is_some() {
            // Printed before `fclose`, so the log's last line.
            self.print("File logging off.\n");
            self.server.quakeworld.log.logfile = None;
            return;
        }
        let name = format!("{}/qconsole.log", self.server.quakeworld.gamedir.path());
        self.print(format!("Logging text to {name}.\n"));
        if self.server.quakeworld.files.0.create(&name).is_ok() {
            self.server.quakeworld.log.logfile = Some(name);
        } else {
            self.print("failed.\n");
        }
    }

    /// `SV_Fraglogfile_f` (QW-20.4): the frag log file closed, or the first of `frag_0.log`
    /// to `frag_999.log` under `com_gamedir` that is not there created and every frag
    /// written to it.
    pub(crate) fn fraglogfile_operator(&mut self) {
        if self.server.quakeworld.log.fraglogfile.take().is_some() {
            self.print("Frag file logging off.\n");
            return;
        }
        let gamedir = self.server.quakeworld.gamedir.path();
        let files = &self.server.quakeworld.files.0;
        let name = (0..FRAG_FILES)
            .map(|i| format!("{gamedir}/frag_{i}.log"))
            .find(|name| !files.exists(name))
            .filter(|name| files.create(name).is_ok());
        let Some(name) = name else {
            self.print("Can't open any logfiles.\n");
            return;
        };
        self.print(format!("Logging frags to {name}.\n"));
        self.server.quakeworld.log.fraglogfile = Some(name);
    }
}

#[cfg(test)]
mod tests;
