// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ccmds.c, SV_Snap, SV_Snap_f, SV_SnapAll_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_NextUpload, SV_NoSnap_f

//! QuakeWorld's remote screenshots on the server's side (`docs/spec/quakeworld.md`, QW-18):
//! the operator's `snap` and `snapall`, which ask a client to upload a picture of its screen,
//! the upload written to a file under the game directory, and a client's refusal.

use core::cell::RefCell;
use core::fmt;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use qc_progs::Progs;

use super::{STOPUL_BYTES, World, WorldError};
use crate::builtins::SimCall;
use crate::clients::connection::Msg;
use crate::clients::{ClientId, Role};
use crate::host_commands::{Words, atoi};
use crate::messages::PRINT_HIGH;
use crate::protocol::quakeworld::SVC_STUFFTEXT;
use crate::world::quakeworld::move_message::ClientReader;

/// "`for (i=0 ; i<=99 ; i++)`": the files `snap` tries for one userid.
const SNAP_FILES: u32 = 100;
/// "`ClientReliableWrite_Begin (cl, svc_stufftext, 24);`"
const SNAP_BYTES: usize = 24;
/// "`if (percent != 100)`": the percent of the last chunk.
const LAST_PERCENT: u8 = 100;

/// The host's files a remote screenshot is written to (QW-18.2, QW-18.3), by paths relative
/// to the working directory as id's server opens them.
pub trait SnapFiles {
    /// `Sys_FileTime (path) != -1`: whether a file is there.
    fn exists(&self, path: &str) -> bool;
    /// `Sys_mkdir (path)`: the directory made, nothing when it is there or cannot be.
    fn make_dir(&self, path: &str);
    /// `fopen (path, "wb")`: the file created empty, or emptied; false when it cannot be.
    fn create(&self, path: &str) -> bool;
    /// `fwrite`: `bytes` added to the end of the file `create` opened.
    fn append(&self, path: &str, bytes: &[u8]);
}

/// The files a world writes its remote screenshots to: the host's, or by default kept in
/// memory for the run.
#[derive(Clone)]
pub struct Snaps(Rc<dyn SnapFiles>);

impl Snaps {
    /// Remote screenshots written to `files`.
    #[must_use]
    pub fn new(files: Rc<dyn SnapFiles>) -> Self {
        Self(files)
    }
}

impl Default for Snaps {
    fn default() -> Self {
        Self(Rc::new(MemorySnaps::default()))
    }
}

impl fmt::Debug for Snaps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Snaps")
    }
}

/// Remote screenshots kept in memory, a file by its path, for a host with no disk to write
/// them to.
#[derive(Debug, Default)]
pub struct MemorySnaps {
    dirs: RefCell<BTreeSet<String>>,
    files: RefCell<BTreeMap<String, Vec<u8>>>,
}

impl MemorySnaps {
    /// The file at `path`, `None` when there is none.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.files.borrow().get(path).cloned()
    }

    /// Whether `make_dir` made `path`.
    #[must_use]
    pub fn has_dir(&self, path: &str) -> bool {
        self.dirs.borrow().contains(path)
    }
}

impl SnapFiles for MemorySnaps {
    fn exists(&self, path: &str) -> bool {
        self.files.borrow().contains_key(path) || self.dirs.borrow().contains(path)
    }

    fn make_dir(&self, path: &str) {
        self.dirs.borrow_mut().insert(path.to_owned());
    }

    fn create(&self, path: &str) -> bool {
        self.files.borrow_mut().insert(path.to_owned(), Vec::new());
        true
    }

    fn append(&self, path: &str, bytes: &[u8]) {
        if let Some(file) = self.files.borrow_mut().get_mut(path) {
            file.extend_from_slice(bytes);
        }
    }
}

impl World {
    /// `SV_Snap_f` (QW-18.2): `SV_Snap` of the userid, or the usage.
    pub(super) fn snap_operator(
        &mut self,
        progs: &Progs<'_>,
        words: &Words,
    ) -> Result<(), WorldError> {
        let [_, userid] = words.argv.as_slice() else {
            self.print("Usage:  snap <userid>\n");
            return Ok(());
        };
        self.snap(progs, atoi(userid))
    }

    /// `SV_SnapAll_f` (QW-18.2): `SV_Snap` of each connected or spawned player.
    pub(super) fn snapall_operator(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        let userids: Vec<i32> = self
            .builtins
            .messages
            .clients
            .iter()
            .filter_map(|(_, slot)| slot.quake_world())
            .filter(|state| state.connection.is_active() && state.role == Role::Player)
            .map(|state| state.userid)
            .collect();
        for userid in userids {
            self.snap(progs, userid)?;
        }
        Ok(())
    }

    /// `SV_Snap (uid)` (QW-18.2): the first slot in use whose userid is `uid` asked to upload
    /// a picture of its screen to the first of `<gamedirfile>/snap/<uid>-00.pcx` to `-99`
    /// not there.
    fn snap(&mut self, progs: &Progs<'_>, uid: i32) -> Result<(), WorldError> {
        let found = self
            .builtins
            .messages
            .clients
            .iter()
            .find_map(|(id, slot)| {
                slot.quake_world()
                    .filter(|state| state.connection.is_in_use() && state.userid == uid)
                    .map(|_| id)
            });
        let Some(id) = found else {
            self.print("userid not found\n");
            return Ok(());
        };
        let gamedirfile = self.builtins.quakeworld.gamedir.file().to_owned();
        let dir = format!("{gamedirfile}/snap");
        self.snaps.0.make_dir(&gamedirfile);
        self.snaps.0.make_dir(&dir);
        let path = (0..SNAP_FILES)
            .map(|i| format!("{dir}/{uid}-{i:02}.pcx"))
            .find(|path| !self.snaps.0.exists(path));
        let Some(path) = path else {
            self.print("Snap: Couldn't create a file, clean some out.\n");
            return Ok(());
        };
        if let Some(state) = self.quake_world_client_mut(id) {
            state.uploadfn = Some(path);
        }
        let msg = Msg::of(SVC_STUFFTEXT).string(b"cmd snap");
        SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .reliable_block(id, SNAP_BYTES, msg.bytes())
            .map_err(WorldError::Frame)?;
        self.print(format!("Requesting snap from user {uid}...\n"));
        Ok(())
    }

    /// `SV_NextUpload` (QW-11.6, QW-18.3): with no upload asked for, `"Upload denied\n"`,
    /// `stopul` stuffed and the chunk passed over; else the chunk written to the file the
    /// operator's `snap` named, created on the first, and `nextul` stuffed until the last.
    pub(super) fn next_upload(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        reader: &mut ClientReader<'_>,
    ) -> Result<(), WorldError> {
        let Some(uploadfn) = self
            .quake_world_client_mut(id)
            .and_then(|s| s.uploadfn.clone())
        else {
            self.signon_reply(progs, |call| {
                call.client_print(id, PRINT_HIGH, b"Upload denied\n")?;
                let msg = Msg::of(SVC_STUFFTEXT).string(b"stopul");
                call.reliable_block(id, STOPUL_BYTES, msg.bytes())
            })?;
            // "suck out rest of packet": `size = MSG_ReadShort (); MSG_ReadByte (); msg_readcount
            // += size;`
            let size = reader.short();
            let _percent = reader.byte();
            reader.skip(usize::try_from(size).unwrap_or(0));
            return Ok(());
        };
        let size = usize::try_from(reader.short()).unwrap_or(0);
        let percent = reader.next_byte();
        let open = self
            .quake_world_client_mut(id)
            .and_then(|s| s.upload.clone());
        let file = match open {
            Some(file) => file,
            None => {
                if !self.snaps.0.create(&uploadfn) {
                    // `Sys_Printf("Can't create %s\n", host_client->uploadfn);`
                    self.builtins
                        .console_out
                        .extend_from_slice(format!("Can't create {uploadfn}\n").as_bytes());
                    let msg = Msg::of(SVC_STUFFTEXT).string(b"stopul");
                    self.signon_reply(progs, |call| {
                        call.reliable_block(id, STOPUL_BYTES, msg.bytes())
                    })?;
                    if let Some(state) = self.quake_world_client_mut(id) {
                        state.uploadfn = None;
                    }
                    return Ok(());
                }
                let userid = self.quake_world_client_mut(id).map_or(0, |s| s.userid);
                self.builtins.console_out.extend_from_slice(
                    format!("Receiving {uploadfn} from {userid}...\n").as_bytes(),
                );
                if let Some(state) = self.quake_world_client_mut(id) {
                    state.upload = Some(uploadfn.clone());
                }
                uploadfn.clone()
            }
        };
        self.snaps.0.append(&file, reader.ahead(size));
        reader.skip(size);
        let received = format!("UPLOAD: {size} received\n");
        self.signon_reply(progs, |call| call.con_dprintf(received.as_bytes()))?;
        if percent != LAST_PERCENT {
            let msg = Msg::of(SVC_STUFFTEXT).string(b"nextul\n");
            return self.signon_reply(progs, |call| {
                call.reliable_block(id, STOPUL_BYTES, msg.bytes())
            });
        }
        if let Some(state) = self.quake_world_client_mut(id) {
            state.upload = None;
        }
        // `Sys_Printf("%s upload completed.\n", host_client->uploadfn);`
        self.builtins
            .console_out
            .extend_from_slice(format!("{uploadfn} upload completed.\n").as_bytes());
        Ok(())
    }

    /// `SV_NoSnap_f` (QW-18.8): an upload asked for forgotten and everyone told the client
    /// refused it; else nothing.
    pub(super) fn no_snap_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<(), WorldError> {
        let asked = self
            .quake_world_client_mut(id)
            .and_then(|state| state.uploadfn.take())
            .is_some();
        if !asked {
            return Ok(());
        }
        let mut text = self.client_name(id).unwrap_or_default();
        text.extend_from_slice(b" refused remote screenshot\n");
        SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .broadcast_print_quakeworld(PRINT_HIGH, &text)
            .map_err(WorldError::Frame)
    }
}

#[cfg(test)]
mod tests;
