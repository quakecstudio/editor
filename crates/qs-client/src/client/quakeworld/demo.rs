// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_demo.c, CL_StopPlayback, CL_WriteDemoCmd, CL_WriteDemoMessage, CL_GetDemoMessage, CL_GetMessage, CL_Stop_f, CL_WriteRecordDemoMessage, CL_WriteSetDemoMessage, CL_Record_f, CL_ReRecord_f, CL_PlayDemo_f, CL_TimeDemo_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, COM_DefaultExtension, MSG_WriteCoord, MSG_WriteAngle
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/bothdefs.h, MAX_OVERALLMSGLEN

//! QuakeWorld's demos (QW-26): the packets a client reads and the commands it sends, kept in
//! a `.qwd` file as they come, and read back in the server's place. The client writes a
//! recording through the host's files, and reads a demo the host gives it.

use std::sync::Arc;

use qc_vm::convert::{double_to_float, float_to_int};
use qs_sim::Files;
use qs_sim::protocol::quakeworld::{
    MAX_CL_STATS, MAX_CLIENTS, MAX_MSGLEN, PROTOCOL_VERSION, PrecacheList, SVC_CDTRACK,
    SVC_DISCONNECT, SVC_LIGHTSTYLE, SVC_SERVERDATA, SVC_SPAWNBASELINE, SVC_SPAWNSTATIC,
    SVC_STUFFTEXT, SVC_UPDATEENTERTIME, SVC_UPDATEFRAGS, SVC_UPDATEPING, SVC_UPDATEPL,
    SVC_UPDATESTATLONG, SVC_UPDATEUSERINFO,
};

use super::{MoveCmd, NetAdr, Netchan, QuakeWorld, Reply, SPECTATOR_BIT, Side, Stage};
use crate::client::fteqw::Told;
use crate::client::{
    CLIENT_MAX_MODELS, Client, DemoPace, Event, GameState, GameStateError, MissionPacks, ParseError,
};
use crate::entity::{Baseline, Entity};
use crate::models::{ModelInfo, Models, Random};

/// `#define dem_cmd 0`: a command the client sent.
const DEM_CMD: u8 = 0;
/// `#define dem_read 1`: a packet the client read.
const DEM_READ: u8 = 1;
/// `#define dem_set 2`: the channel's sequences.
const DEM_SET: u8 = 2;
/// `sizeof(usercmd_t)`: `msec`, three bytes of padding, the angles, the three moves, the
/// buttons and the impulse.
const USERCMD_BYTES: usize = 24;
/// Where `usercmd_t`'s angles start, after `msec` and its padding.
const USERCMD_ANGLES: usize = 4;
/// Where its moves start, after the three angles.
const USERCMD_MOVES: usize = 16;
/// Where its buttons and impulse are.
const USERCMD_BUTTONS: usize = 22;
const USERCMD_IMPULSE: usize = 23;
/// The bytes of a float or a long in the file.
const WORD: usize = 4;
/// The bytes of a short in the file.
const SHORT: usize = 2;
/// The three axes of a vector of angles or moves.
const AXES: usize = 3;
/// `msg->cursize + 8`: the two sequences `CL_WriteRecordDemoMessage` puts before a message.
const SEQUENCES: i32 = 8;
/// `if (buf.cursize > MAX_MSGLEN/2)`: when `CL_Record_f` writes what it has.
const FLUSH_AT: usize = MAX_MSGLEN.div_euclid(2);
/// FTE's `MAX_OVERALLMSGLEN`, the longest packet that a demo of its server may hold.
const FTE_MAX_PACKET: usize = 65536;
/// "`MSG_WriteLong (&net_message, -1); // -1 sequence means out of band`".
const OUT_OF_BAND: i32 = -1;
/// What `CL_Stop_f`'s `svc_disconnect` says.
const END_OF_DEMO: &[u8] = b"EndOfDemo";
/// `COM_DefaultExtension (name, ".qwd");`.
const DEMO_EXTENSION: &str = ".qwd";
/// `MAX_LIGHTSTYLES`.
const MAX_LIGHTSTYLES: usize = 64;
/// The protocols a demo may be of: "`allow 2.2 and 2.29 demos to play`".
const DEMO_PROTOCOLS: core::ops::RangeInclusive<i32> = 26..=28;
/// "`if (realtime + 1.0 < demotime)`": how far behind its demo the client may fall.
const MOST_BEHIND: f64 = 1.0;
/// `MSG_WriteCoord`'s `(int)(f*8)`.
const COORD_SCALE: f32 = 8.0;
/// `MSG_WriteAngle`'s `(int)(f*256/360) & 255`.
const ANGLE_STEPS: f32 = 256.0;
const DEGREES: f32 = 360.0;

/// A `.qwd` file being played: its bytes and where the next record starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuakeWorldDemo {
    bytes: Arc<[u8]>,
    at: usize,
}

/// Whether the client is paused, `cl.paused`, which holds a timed demo's records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clock {
    Running,
    Paused,
}

/// A record of a demo, `CL_GetDemoMessage`'s read after its time.
#[derive(Clone, Debug, PartialEq)]
enum Record {
    /// `dem_cmd`: the command sent and the view's angles after it.
    Cmd {
        cmd: MoveCmd,
        viewangles: [f32; AXES],
    },
    /// `dem_read`: a packet read.
    Read(Vec<u8>),
    /// `dem_set`: the channel's outgoing and incoming sequences.
    Set { outgoing: u32, incoming: u32 },
    /// Any other type: "`Corrupted demo.`".
    Corrupted,
    /// A record cut short by the file's end.
    Short,
    /// A packet longer than `MAX_MSGLEN`, or than `MAX_OVERALLMSGLEN` from FTE's server: "`Demo
    /// message > MAX_MSGLEN`".
    TooLong,
}

/// The stand-in for the game's models while a demo is read for its map: every model is there.
struct Unloaded;

impl Models for Unloaded {
    fn describe(&mut self, _name: &str) -> Option<ModelInfo> {
        Some(ModelInfo::brush())
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

/// No random numbers while a demo is read for its map.
struct NoRandom;

impl Random for NoRandom {
    fn rand(&mut self) -> i32 {
        0
    }
}

impl QuakeWorldDemo {
    /// The demo of the file `bytes`, from its start.
    #[must_use]
    pub fn open(bytes: Vec<u8>) -> Self {
        Self {
            bytes: bytes.into(),
            at: 0,
        }
    }

    /// The map the demo is of (QW-26.6): its first model list's world, `maps/<map>.bsp`, read
    /// by a client that plays it with every model there; none when the file names none. The
    /// client reads the lists of FTE's server too (FTEBI-30.10).
    #[must_use]
    pub fn map(&self) -> Option<String> {
        let mut client = Client::quake_world(MissionPacks::Standard, 0, 0).on_fteqw_server();
        client
            .play_quakeworld_demo(self.clone(), DemoPace::EveryFrame)
            .ok()?;
        while client.quakeworld_demo_playing() {
            client.frame(0.0, &[], &mut Unloaded, &mut NoRandom).ok()?;
            if let Some((map, _)) = client.take_quakeworld_demo_level() {
                return Some(map);
            }
        }
        None
    }

    /// The bytes from the next record on.
    fn rest(&self) -> &[u8] {
        self.bytes.get(self.at..).unwrap_or_default()
    }

    /// The next record's time, `fread(&demotime, ...)`, without reading past it; none at the
    /// file's end.
    fn time(&self) -> Option<f32> {
        let rest = self.rest();
        let word: [u8; WORD] = rest.get(..WORD)?.try_into().ok()?;
        Some(f32::from_le_bytes(word))
    }

    /// The record after the next time, read, and the demo moved past both. A packet may have up to
    /// `longest` bytes.
    fn read(&mut self, longest: usize) -> Record {
        let rest = self.rest();
        let mut taken = WORD;
        let mut take = |count: usize| {
            let bytes = rest.get(taken..taken.saturating_add(count));
            taken = taken.saturating_add(count);
            bytes
        };
        let word = |bytes: Option<&[u8]>| -> Option<[u8; WORD]> { bytes?.try_into().ok() };
        let record = match take(1).and_then(|kind| kind.first().copied()) {
            Some(DEM_CMD) => match (take(USERCMD_BYTES), take(WORD * AXES)) {
                (Some(cmd), Some(angles)) => Record::Cmd {
                    cmd: usercmd_of(cmd),
                    viewangles: floats_of(angles),
                },
                _ => Record::Short,
            },
            Some(DEM_READ) => match word(take(WORD)).map(i32::from_le_bytes) {
                Some(size) => match usize::try_from(size) {
                    Ok(size) if size > longest => Record::TooLong,
                    Ok(size) => take(size).map_or(Record::Short, |p| Record::Read(p.to_vec())),
                    // A negative size is past the test of the length and fails `fread`.
                    Err(_) => Record::Short,
                },
                None => Record::Short,
            },
            Some(DEM_SET) => match (word(take(WORD)), word(take(WORD))) {
                (Some(outgoing), Some(incoming)) => Record::Set {
                    outgoing: u32::from_le_bytes(outgoing),
                    incoming: u32::from_le_bytes(incoming),
                },
                _ => Record::Short,
            },
            Some(_) => Record::Corrupted,
            None => Record::Short,
        };
        self.at = self.at.saturating_add(taken).min(self.bytes.len());
        record
    }
}

/// `usercmd_t` as it lies in the file.
fn usercmd_of(bytes: &[u8]) -> MoveCmd {
    let byte = |at: usize| bytes.get(at).copied().unwrap_or(0);
    let short = |at: usize| i16::from_le_bytes([byte(at), byte(at.saturating_add(1))]);
    let angles = bytes
        .get(USERCMD_ANGLES..USERCMD_MOVES)
        .map_or([0.0; AXES], floats_of);
    MoveCmd {
        msec: byte(0),
        angles,
        moves: [0_usize, 1, 2]
            .map(|i| short(USERCMD_MOVES.saturating_add(i.saturating_mul(SHORT)))),
        buttons: byte(USERCMD_BUTTONS),
        impulse: byte(USERCMD_IMPULSE),
    }
}

/// Three little-endian floats.
fn floats_of(bytes: &[u8]) -> [f32; AXES] {
    let mut out = [0.0; AXES];
    let (words, _) = bytes.as_chunks::<WORD>();
    for (value, word) in out.iter_mut().zip(words) {
        *value = f32::from_le_bytes(*word);
    }
    out
}

/// `COM_DefaultExtension (path, ".qwd")`: `.qwd` after `path` unless its last part has a
/// `.`, looking back from its end to a `/` or its first character, which is not looked at.
fn with_default_extension(path: &str) -> String {
    let last = path.rfind('/').unwrap_or(0);
    let tail = path.get(last..).unwrap_or_default();
    let has = tail
        .char_indices()
        .any(|(at, c)| c == '.' && (last > 0 || at > 0));
    if has {
        path.to_owned()
    } else {
        format!("{path}{DEMO_EXTENSION}")
    }
}

/// A message being written: `sizebuf_t` and the `MSG_Write` functions.
#[derive(Default)]
struct Written(Vec<u8>);

impl Written {
    fn byte(&mut self, c: i32) -> &mut Self {
        self.0.push(c.to_le_bytes().first().copied().unwrap_or(0));
        self
    }
    fn short(&mut self, c: i32) -> &mut Self {
        self.0.extend(c.to_le_bytes().get(..2).unwrap_or_default());
        self
    }
    fn long(&mut self, c: i32) -> &mut Self {
        self.0.extend(c.to_le_bytes());
        self
    }
    fn float(&mut self, f: f32) -> &mut Self {
        self.0.extend(f.to_le_bytes());
        self
    }
    fn string(&mut self, s: &[u8]) -> &mut Self {
        self.0.extend(s);
        self.0.push(0);
        self
    }
    fn coord(&mut self, f: f32) -> &mut Self {
        self.short(float_to_int(f * COORD_SCALE))
    }
    fn angle(&mut self, f: f32) -> &mut Self {
        self.byte(float_to_int(f * ANGLE_STEPS / DEGREES) & i32::from(u8::MAX))
    }
}

/// A count or index as a message's number.
fn number(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// `cls.timedemo`'s clock: whether `td_starttime` was taken, which the host takes by its own
/// clock and frame count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TimeDemoStart {
    /// `!cls.td_starttime`.
    #[default]
    Waiting,
    /// Taken this frame, for the host to take its own.
    Now,
    /// Taken.
    Taken,
}

/// A demo being played, `cls.demoplayback`.
#[derive(Clone, Debug, PartialEq)]
struct Playback {
    demo: QuakeWorldDemo,
    /// The most bytes of a packet.
    longest: usize,
    pace: DemoPace,
    /// `cls.td_lastframe`: none before the first.
    td_lastframe: Option<f32>,
    td_start: TimeDemoStart,
    /// Where the record being read starts.
    record_at: usize,
    /// Where the record holding the last serverdata starts, for a level of another map.
    serverdata_at: usize,
}

/// Whether the client records a demo, `cls.demorecording`, and the file it writes,
/// `cls.demofile`.
#[derive(Clone, Debug, Default, PartialEq)]
enum Recording {
    #[default]
    Off,
    On {
        /// The host's files the demo is written through.
        files: Files,
        path: String,
    },
}

/// `cls`'s demo state: one demo recorded and one played, each or neither.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Demos {
    recording: Recording,
    playback: Option<Playback>,
    /// The map of a model list read and not yet taken, and the demo from its serverdata
    /// (QW-26.6), kept when the demo then ends.
    level: Option<(String, QuakeWorldDemo)>,
}

impl Demos {
    /// `cls.demoplayback`.
    pub(super) const fn playing(&self) -> bool {
        self.playback.is_some()
    }

    /// `cls.demorecording`.
    pub(super) const fn recording(&self) -> bool {
        matches!(self.recording, Recording::On { .. })
    }

    /// `cls.timedemo`.
    pub(super) fn timedemo(&self) -> bool {
        self.playback
            .as_ref()
            .is_some_and(|p| p.pace == DemoPace::EveryFrame)
    }

    /// A record, `fwrite` to the demo's file: its time, `(float)realtime`, its type and
    /// `body`; nothing while not recording.
    fn put(&self, realtime: f64, kind: u8, body: &[u8]) {
        let Recording::On { files, path } = &self.recording else {
            return;
        };
        let mut record = double_to_float(realtime).to_le_bytes().to_vec();
        record.push(kind);
        record.extend_from_slice(body);
        files.host().append(path, &record);
    }

    /// `CL_WriteDemoMessage (msg)` (QW-26.2): a packet read, while recording.
    pub(super) fn write_message(&self, realtime: f64, msg: &[u8]) {
        let mut body = number(msg.len()).to_le_bytes().to_vec();
        body.extend_from_slice(msg);
        self.put(realtime, DEM_READ, &body);
    }

    /// `CL_WriteRecordDemoMessage (msg, seq)` (QW-26.3): a message of the recording's start,
    /// after `seq` twice as its sequences.
    fn write_record_message(&self, realtime: f64, msg: &[u8], seq: i32) {
        let len = number(msg.len()).saturating_add(SEQUENCES);
        let mut body = len.to_le_bytes().to_vec();
        body.extend(seq.to_le_bytes());
        body.extend(seq.to_le_bytes());
        body.extend_from_slice(msg);
        self.put(realtime, DEM_READ, &body);
    }

    /// `CL_WriteSetDemoMessage` (QW-26.3): the channel's sequences.
    fn write_set(&self, realtime: f64, outgoing: u32, incoming: u32) {
        let mut body = outgoing.to_le_bytes().to_vec();
        body.extend(incoming.to_le_bytes());
        self.put(realtime, DEM_SET, &body);
    }

    /// `CL_WriteDemoCmd (pcmd)` (QW-26.2): the command sent, as `usercmd_t` lies, and the
    /// view's angles.
    pub(super) fn write_cmd(&self, realtime: f64, cmd: &MoveCmd, viewangles: [f32; AXES]) {
        let mut bytes = [0_u8; USERCMD_BYTES];
        let mut put = |at: usize, value: &[u8]| {
            for (to, from) in bytes.iter_mut().skip(at).zip(value) {
                *to = *from;
            }
        };
        put(0, &[cmd.msec]);
        for (i, angle) in cmd.angles.iter().enumerate() {
            put(
                USERCMD_ANGLES.saturating_add(i.saturating_mul(WORD)),
                &angle.to_le_bytes(),
            );
        }
        for (i, m) in cmd.moves.iter().enumerate() {
            put(
                USERCMD_MOVES.saturating_add(i.saturating_mul(SHORT)),
                &m.to_le_bytes(),
            );
        }
        put(USERCMD_BUTTONS, &[cmd.buttons]);
        put(USERCMD_IMPULSE, &[cmd.impulse]);
        let mut body = bytes.to_vec();
        for angle in viewangles {
            body.extend(angle.to_le_bytes());
        }
        self.put(realtime, DEM_CMD, &body);
    }

    /// `CL_Stop_f`'s end (QW-26.4): the `svc_disconnect` of "`EndOfDemo`" out of band, and the
    /// recording over, its file closed.
    fn stop(&mut self, realtime: f64) {
        let mut msg = Written::default();
        msg.long(OUT_OF_BAND)
            .byte(i32::from(SVC_DISCONNECT))
            .string(END_OF_DEMO);
        self.write_message(realtime, &msg.0);
        self.recording = Recording::Off;
    }

    /// `cls.demofile = fopen (name, "wb");`: the recording started in the file `path`, made
    /// empty; false, and no recording, when it cannot be made.
    fn open(&mut self, files: &Files, path: &str) -> bool {
        if files.host().create(path).is_err() {
            return false;
        }
        self.recording = Recording::On {
            files: files.clone(),
            path: path.to_owned(),
        };
        true
    }
}

impl QuakeWorld {
    /// `CL_Record_f`'s state (QW-26.3): the serverdata, the CD track 0 and the serverinfo; the
    /// sound and model lists; the static entities and the baselines and `cmd spawn`; each
    /// player's frags, ping, loss, entry time and userinfo; the light styles and the stats;
    /// `skins`; each message with its own sequence from 1, then the channel's sequences.
    fn write_start(&mut self, client: &RecordedState<'_>) {
        let realtime = self.connection.realtime;
        let mut seq = 1_i32;
        let mut buf = Written::default();
        let mut flush = |demos: &mut Demos, buf: &mut Written| {
            demos.write_record_message(realtime, &buf.0, seq);
            seq = seq.saturating_add(1);
            buf.0.clear();
        };
        // serverdata
        let playernum = number(self.playernum.index());
        let playernum = match self.role {
            super::Role::Player => playernum,
            super::Role::Spectator => playernum | SPECTATOR_BIT,
        };
        buf.byte(i32::from(SVC_SERVERDATA))
            .long(PROTOCOL_VERSION)
            .long(self.servercount)
            .string(self.gamedir.file.as_bytes())
            .byte(playernum)
            .string(client.levelname);
        let m = self.prediction.movevars;
        for value in [
            m.gravity,
            m.stopspeed,
            m.maxspeed,
            m.spectatormaxspeed,
            m.accelerate,
            m.airaccelerate,
            m.wateraccelerate,
            m.friction,
            m.waterfriction,
            m.entgravity,
        ] {
            buf.float(value);
        }
        // "none in demos"
        buf.byte(i32::from(SVC_CDTRACK)).byte(0);
        let mut serverinfo = b"fullserverinfo \"".to_vec();
        serverinfo.extend_from_slice(self.serverinfo.as_bytes());
        serverinfo.extend_from_slice(b"\"\n");
        buf.byte(i32::from(SVC_STUFFTEXT)).string(&serverinfo);
        flush(&mut self.demos, &mut buf);
        // soundlist, modellist
        for (list, names) in [
            (PrecacheList::Sounds, &self.sound_names),
            (PrecacheList::Models, &self.model_names),
        ] {
            buf.0.extend(list.start(0));
            for (n, name) in names.iter().take_while(|n| !n.is_empty()).enumerate() {
                buf.string(name.as_bytes());
                if buf.0.len() > FLUSH_AT {
                    buf.byte(0).byte(i32::from(PrecacheList::next(n)));
                    flush(&mut self.demos, &mut buf);
                    buf.0.extend(list.start(n.saturating_add(1)));
                }
            }
            if !buf.0.is_empty() {
                buf.byte(0).byte(0);
                flush(&mut self.demos, &mut buf);
            }
        }
        // spawnstatic
        for ent in client.statics {
            buf.byte(i32::from(SVC_SPAWNSTATIC))
                .byte(number(RecordedState::static_model(
                    ent.model,
                    client.models,
                )))
                .byte(ent.frame)
                .byte(0)
                .byte(ent.skin);
            for axis in 0..AXES {
                let at = |v: [f32; AXES]| v.get(axis).copied().unwrap_or(0.0);
                buf.coord(at(ent.origin.get())).angle(at(ent.angles));
            }
            if buf.0.len() > FLUSH_AT {
                flush(&mut self.demos, &mut buf);
            }
        }
        // "static sounds are skipped in demos, life is hard"
        // baselines
        let blank = Baseline::default();
        for (i, es) in self.baselines.iter().enumerate() {
            if *es == blank {
                continue;
            }
            buf.byte(i32::from(SVC_SPAWNBASELINE))
                .short(number(i))
                .byte(number(es.modelindex))
                .byte(es.frame)
                .byte(es.colormap)
                .byte(es.skin);
            for axis in 0..AXES {
                let at = |v: [f32; AXES]| v.get(axis).copied().unwrap_or(0.0);
                buf.coord(at(es.origin.get())).angle(at(es.angles));
            }
            if buf.0.len() > FLUSH_AT {
                flush(&mut self.demos, &mut buf);
            }
        }
        let spawn = format!("cmd spawn {} 0\n", self.servercount);
        buf.byte(i32::from(SVC_STUFFTEXT)).string(spawn.as_bytes());
        if !buf.0.is_empty() {
            flush(&mut self.demos, &mut buf);
        }
        // "send current status of all other players"
        for (i, player) in self.players.iter().enumerate().take(MAX_CLIENTS) {
            let slot = number(i);
            let frags = client.frags.get(i).copied().unwrap_or(0);
            buf.byte(i32::from(SVC_UPDATEFRAGS)).byte(slot).short(frags);
            buf.byte(i32::from(SVC_UPDATEPING))
                .byte(slot)
                .short(player.ping);
            buf.byte(i32::from(SVC_UPDATEPL)).byte(slot).byte(player.pl);
            buf.byte(i32::from(SVC_UPDATEENTERTIME))
                .byte(slot)
                .float(player.entertime);
            buf.byte(i32::from(SVC_UPDATEUSERINFO))
                .byte(slot)
                .long(player.userid)
                .string(player.userinfo.as_bytes());
            if buf.0.len() > FLUSH_AT {
                flush(&mut self.demos, &mut buf);
            }
        }
        // "send all current light styles"
        for i in 0..MAX_LIGHTSTYLES {
            let map = client.lightstyles.get(i).map_or(&[][..], Vec::as_slice);
            buf.byte(i32::from(SVC_LIGHTSTYLE))
                .byte(number(i))
                .string(map);
        }
        for told in &client.told {
            buf.0.extend_from_slice(told);
            if buf.0.len() > FLUSH_AT {
                flush(&mut self.demos, &mut buf);
            }
        }
        for (i, stat) in client.stats.iter().enumerate().take(MAX_CL_STATS) {
            buf.byte(i32::from(SVC_UPDATESTATLONG))
                .byte(number(i))
                .long(*stat);
            if buf.0.len() > FLUSH_AT {
                flush(&mut self.demos, &mut buf);
            }
        }
        // "get the client to check and download skins"
        buf.byte(i32::from(SVC_STUFFTEXT)).string(b"skins\n");
        flush(&mut self.demos, &mut buf);
        let (outgoing, incoming) = (
            self.connection.netchan.outgoing(),
            self.connection.netchan.incoming(),
        );
        self.demos.write_set(realtime, outgoing, incoming);
    }

    /// `CL_GetDemoMessage` (QW-26.5): the next record, when its time has come, read; none when
    /// it has not, or the demo stopped.
    fn demo_message(&mut self, clock: Clock) -> Result<Option<(f32, Record)>, ParseError> {
        let stage = self.connection.stage;
        let Some(playback) = self.demos.playback.as_mut() else {
            return Ok(None);
        };
        // A file at its end stops the demo, where id reads a time it does not have.
        let Some(demotime) = playback.demo.time() else {
            self.stop_playback();
            return Ok(None);
        };
        let demo = f64::from(demotime);
        // "decide if it is time to grab the next message"
        if playback.pace == DemoPace::EveryFrame {
            match playback.td_lastframe {
                None => playback.td_lastframe = Some(demotime),
                Some(last) if demotime > last => {
                    playback.td_lastframe = Some(demotime);
                    // "allready read this frame's message"
                    return Ok(None);
                }
                Some(_) => {}
            }
            if playback.td_start == TimeDemoStart::Waiting && stage == Stage::Active {
                playback.td_start = TimeDemoStart::Now;
            }
            // "warp"
            self.connection.realtime = demo;
        } else if clock == Clock::Running && matches!(stage, Stage::OnServer | Stage::Active) {
            // "allways grab until fully connected"
            if self.connection.realtime + MOST_BEHIND < demo {
                // "too far back"
                self.connection.realtime = demo - MOST_BEHIND;
                return Ok(None);
            } else if self.connection.realtime < demo {
                // "don't need another message yet"
                return Ok(None);
            }
        } else {
            // "we're warping"
            self.connection.realtime = demo;
        }
        playback.record_at = playback.demo.at;
        let record = playback.demo.read(playback.longest);
        match record {
            // "`Sys_Error ("Demo message > MAX_MSGLEN");`"
            Record::TooLong => Err(ParseError::DemoTooLong),
            Record::Corrupted => {
                self.stop_playback();
                Ok(Some((demotime, record)))
            }
            Record::Short => {
                self.stop_playback();
                Ok(None)
            }
            Record::Cmd { .. } | Record::Read(_) | Record::Set { .. } => {
                Ok(Some((demotime, record)))
            }
        }
    }

    /// The serverdata was read from the record being played (QW-26.6).
    pub(super) fn demo_serverdata(&mut self) {
        if let Some(playback) = self.demos.playback.as_mut() {
            playback.serverdata_at = playback.record_at;
        }
    }

    /// `CL_StopPlayback` (QW-26.5): the demo closed and the client disconnected.
    pub(in crate::client) fn stop_playback(&mut self) {
        if self.demos.playback.take().is_some() {
            self.connection.stage = Stage::Disconnected;
        }
    }
}

/// The client's state `CL_Record_f` writes that is not QuakeWorld's own.
struct RecordedState<'a> {
    levelname: &'a [u8],
    /// `cl.model_precache`'s names, from 1.
    models: &'a [String],
    statics: &'a [Entity],
    frags: Vec<i32>,
    lightstyles: &'a [Vec<u8>],
    /// What FTE's server told ([`Client::fteqw_messages`]).
    told: Vec<&'a [u8]>,
    stats: &'a [i32],
}

impl RecordedState<'_> {
    /// `CL_Record_f`'s model index for a static entity, `for (j = 1; j < MAX_MODELS; j++) if
    /// (ent->model == cl.model_precache[j]) break;`: the first of the list from 1 of its
    /// model's name; for none, `model_precache[0]`'s NULL, the first past the list; 0 for
    /// `j == MAX_MODELS`.
    fn static_model(model: usize, names: &[String]) -> usize {
        let found = match names.get(model).filter(|_| model != 0) {
            Some(name) => names
                .iter()
                .skip(1)
                .position(|n| n == name)
                .map_or(model, |at| at.saturating_add(1)),
            None => names.len().max(1),
        };
        if found >= CLIENT_MAX_MODELS { 0 } else { found }
    }
}

impl Client {
    /// `cls.demoplayback` (QW-26.5): whether a demo is read in the server's place.
    #[must_use]
    pub fn quakeworld_demo_playing(&self) -> bool {
        match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .is_some_and(|qw| qw.demos.playing())
    }

    /// `cls.demorecording` (QW-26.2).
    #[must_use]
    pub fn quakeworld_recording(&self) -> bool {
        match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .is_some_and(|qw| qw.demos.recording())
    }

    /// `cls.timedemo` (QW-26.7): a demo played as fast as the frames run.
    #[must_use]
    pub fn quakeworld_timedemo(&self) -> bool {
        match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .is_some_and(|qw| qw.demos.timedemo())
    }

    /// Whether `timedemo`'s clock started this frame, `cls.td_starttime = Sys_DoubleTime ();
    /// cls.td_startframe = host_framecount;`, for the host to take its time and frame count
    /// (QW-26.7); once.
    pub fn take_quakeworld_timedemo_start(&mut self) -> bool {
        let Some(playback) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .and_then(|qw| qw.demos.playback.as_mut()) else {
            return false;
        };
        if playback.td_start == TimeDemoStart::Now {
            playback.td_start = TimeDemoStart::Taken;
            return true;
        }
        false
    }

    /// The file `record` and `rerecord` write for `name`, `%s/%s` of `com_gamedir` and the
    /// name with `.qwd` after it when it has no extension (QW-26.3).
    fn demo_path(&self, name: &[u8]) -> String {
        let gamedir = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .map_or_default(|qw| qw.gamedir.path.clone());
        let name = String::from_utf8_lossy(name);
        with_default_extension(&format!("{gamedir}/{name}"))
    }

    /// The demo `playdemo` reads for `name` (QW-26.5): the name with `.qwd` after it when it
    /// has no extension.
    #[must_use]
    pub fn quakeworld_demo_name(name: &str) -> String {
        with_default_extension(name)
    }

    /// `CL_Record_f` (QW-26.3) of the command's `words`: a recording of the active client
    /// started in its game directory, with the state that brings a client to this one
    /// written. What it printed.
    ///
    /// # Errors
    ///
    /// [`GameStateError::NotQuakeWorld`] for a client of another game.
    pub fn record_quakeworld(&mut self, words: &[Vec<u8>]) -> Result<Vec<Event>, GameStateError> {
        let print = |text: &str| vec![Event::Print(text.as_bytes().to_vec())];
        let qw = match &self.state {
            GameState::QuakeWorld(state) => &**state,
            GameState::Quake | GameState::Hexen2(_) => return Err(GameStateError::NotQuakeWorld),
        };
        let [_, name] = words else {
            return Ok(print("record <demoname>\n"));
        };
        if qw.connection.stage != Stage::Active {
            return Ok(print("You must be connected to record.\n"));
        }
        let mut events = self.stop_quakeworld_recording_if_any();
        let path = self.demo_path(name);
        let frags = self.level.scores.iter().map(|score| score.frags).collect();
        let qw = self.qw_mut().ok_or(GameStateError::NotQuakeWorld)?;
        if !qw.demos.open(&qw.gamedir.files, &path) {
            events.extend(print("ERROR: couldn't open.\n"));
            return Ok(events);
        }
        events.extend(print(&format!("recording to {path}.\n")));
        let state = RecordedState {
            levelname: &self.level.name,
            models: &self.level.model_names,
            statics: &self.statics,
            frags,
            lightstyles: &self.level.lightstyles,
            told: self.fteqw.iter().flat_map(Told::messages).collect(),
            stats: &self.player.stats,
        };
        match &mut self.state {
            GameState::QuakeWorld(qw) => qw.write_start(&state),
            GameState::Quake | GameState::Hexen2(_) => return Err(GameStateError::NotQuakeWorld),
        }
        Ok(events)
    }

    /// `CL_ReRecord_f` (QW-26.4) of the command's `words`: a recording started, then
    /// `CL_Disconnect`, which ends it again when the client was connected, and
    /// `CL_BeginServerConnect`. What it printed.
    ///
    /// # Errors
    ///
    /// [`GameStateError::NotQuakeWorld`] for a client of another game.
    pub fn rerecord_quakeworld(&mut self, words: &[Vec<u8>]) -> Result<Vec<Event>, GameStateError> {
        let print = |text: &str| vec![Event::Print(text.as_bytes().to_vec())];
        match &self.state {
            GameState::QuakeWorld(_) => {}
            GameState::Quake | GameState::Hexen2(_) => return Err(GameStateError::NotQuakeWorld),
        }
        let [_, name] = words else {
            return Ok(print("rerecord <demoname>\n"));
        };
        let mut events = self.stop_quakeworld_recording_if_any();
        let path = self.demo_path(name);
        let qw = self.qw_mut().ok_or(GameStateError::NotQuakeWorld)?;
        if !qw.demos.open(&qw.gamedir.files, &path) {
            events.extend(print("ERROR: couldn't open.\n"));
            return Ok(events);
        }
        events.extend(print(&format!("recording to {path}.\n")));
        self.disconnect_quake_world(&mut events);
        self.qw_mut()
            .ok_or(GameStateError::NotQuakeWorld)?
            .begin_server_connect(&mut events);
        Ok(events)
    }

    /// "`if (cls.demorecording) CL_Stop_f();`".
    fn stop_quakeworld_recording_if_any(&mut self) -> Vec<Event> {
        if self.quakeworld_recording() {
            self.stop_quakeworld_recording()
        } else {
            Vec::new()
        }
    }

    /// `CL_Stop_f` (QW-26.4): "`Not recording a demo.`", or the recording ended with
    /// "`Completed demo`".
    pub fn stop_quakeworld_recording(&mut self) -> Vec<Event> {
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return Vec::new();
        };
        if !qw.demos.recording() {
            return vec![Event::Print(b"Not recording a demo.\n".to_vec())];
        }
        let realtime = qw.connection.realtime;
        qw.demos.stop(realtime);
        vec![Event::Print(b"Completed demo\n".to_vec())]
    }

    /// `CL_PlayDemo_f` from the opened file on (QW-26.5): the demo read in the server's place
    /// from its next record, at `pace`, the client at `ca_demostart` with a new channel and
    /// `realtime` 0; `timedemo`'s clock not yet started (QW-26.7).
    ///
    /// # Errors
    ///
    /// [`GameStateError::NotQuakeWorld`] for a client of another game.
    pub fn play_quakeworld_demo(
        &mut self,
        demo: QuakeWorldDemo,
        pace: DemoPace,
    ) -> Result<(), GameStateError> {
        let longest = match self.fteqw {
            Some(_) => FTE_MAX_PACKET,
            None => MAX_MSGLEN,
        };
        let qw = self.qw_mut().ok_or(GameStateError::NotQuakeWorld)?;
        let serverdata_at = demo.at;
        qw.demos.playback = Some(Playback {
            demo,
            longest,
            pace,
            td_lastframe: None,
            td_start: TimeDemoStart::Waiting,
            record_at: serverdata_at,
            serverdata_at,
        });
        qw.connection.stage = Stage::DemoStart;
        let realtime = qw.connection.realtime;
        qw.connection.netchan =
            Netchan::setup(Side::Client { qport: 0 }, NetAdr::default(), realtime);
        qw.connection.realtime = 0.0;
        qw.connection.oldrealtime = 0.0;
        Ok(())
    }

    /// The map of a level the playing demo's model list named, and the demo from the record
    /// that holds its serverdata, for the host to load and play again (QW-26.6); once.
    pub fn take_quakeworld_demo_level(&mut self) -> Option<(String, QuakeWorldDemo)> {
        match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }?
        .demos
        .level
        .take()
    }

    /// `CL_ReadPackets` over a playing demo (QW-26.5): each record whose time has come, a
    /// command kept with its frame and the view's angles taken, a packet read as one from the
    /// server, the channel's sequences set; until one has not come or the demo stopped.
    pub(super) fn read_demo(
        &mut self,
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        loop {
            let clock = if self.level.paused {
                Clock::Paused
            } else {
                Clock::Running
            };
            let Some((demotime, record)) = self.qw_reading()?.demo_message(clock)? else {
                return Ok(());
            };
            match record {
                Record::Cmd { cmd, viewangles } => {
                    let qw = self.qw_reading()?;
                    let sequence = qw.connection.netchan.outgoing();
                    if let Some(frame) = qw.frame_mut(sequence) {
                        frame.cmd = cmd;
                        frame.senttime = f64::from(demotime);
                        // "we haven't gotten a reply yet"
                        frame.reply = Reply::Waiting;
                    }
                    let incoming = qw.connection.netchan.incoming();
                    qw.connection
                        .netchan
                        .set_sequences(sequence.wrapping_add(1), incoming);
                    self.player.viewangles = viewangles;
                }
                Record::Read(packet) => self.read_packet(&packet, models, rand, events)?,
                Record::Set { outgoing, incoming } => {
                    self.qw_reading()?
                        .connection
                        .netchan
                        .set_sequences(outgoing, incoming);
                }
                Record::Corrupted => {
                    events.push(Event::Print(b"Corrupted demo.\n".to_vec()));
                    return Ok(());
                }
                Record::Short | Record::TooLong => return Ok(()),
            }
            if !self.quakeworld_demo_playing() {
                return Ok(());
            }
        }
    }

    /// The level a playing demo's model list names (QW-26.6), once it is whole.
    pub(super) fn demo_level(&mut self) {
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return;
        };
        let (Some(playback), Some(world)) = (qw.demos.playback.as_ref(), qw.model_names.first())
        else {
            return;
        };
        let map = world
            .strip_prefix("maps/")
            .and_then(|w| w.strip_suffix(".bsp"))
            .unwrap_or(world)
            .to_owned();
        let mut demo = playback.demo.clone();
        demo.at = playback.serverdata_at;
        qw.demos.level = Some((map, demo));
    }

    /// Whether a demo's serverdata may be of `protover`: 28, or 26 and 27 while playing one
    /// (QW-26.5).
    pub(super) fn protocol_allowed(&self, protover: i32) -> bool {
        protover == PROTOCOL_VERSION
            || (self.quakeworld_demo_playing() && DEMO_PROTOCOLS.contains(&protover))
    }
}

#[cfg(test)]
mod tests;
