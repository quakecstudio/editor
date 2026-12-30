// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_main.c, Host_Frame, CL_ReadPackets
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_input.c, MakeChar, CL_FinishMove, CL_SendCmd
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_parse.c, CL_CalcNet
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cmd.c, Cmd_ForwardToServer

//! The QuakeWorld client's frame and what it sends (`docs/spec/quakeworld.md`, QW-14.9 and
//! QW-14.10): `Host_Frame`'s clock, the packets its end of the connection reads, and each
//! frame's packet, the string commands written since the last and the command.

use qc_vm::convert::{double_to_float, double_to_int, float_to_int};
use qs_sim::UserCmd;
use qs_sim::protocol::quakeworld::CLC_STRINGCMD;
use qs_sim::quakeworld_client::{Collision, MoveCmd, MoveMessage, Shown};

use super::cam::Moves;
use super::predict::PlayerPrediction;
use super::{
    Client, Event, Models, NET_TIMINGS, ParseError, QuakeWorld, Random, Reply, Stage,
    UPDATE_BACKUP_LIMIT, too_old,
};
use crate::client::quakeworld::entities::Entities;
use crate::client::{GameState, Score};

/// The view `CL_SendCmd` makes its command from (QW-19.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ViewCmd {
    /// `cl.viewangles` as `CL_BaseMove` copied them, before `Cam_Track`.
    pub(super) base: [f32; 3],
    /// `cl.viewangles` as `CL_FinishMove` copies them, after it.
    pub(super) viewangles: [f32; 3],
    pub(super) moves: Moves,
}

/// `max(30.0, min(..., 72.0))`: the slowest and fastest the client's frames run (QW-14.9).
const FPS_RANGE: (f64, f64) = (30.0, 72.0);
/// `rate.value/80.0`: the frames a second a rate allows.
const RATE_PER_FRAME: f64 = 80.0;
/// `if (host_frametime > 0.2)`: the longest frame.
const LONGEST_FRAME: f64 = 0.2;
/// `ms = host_frametime * 1000;`.
const MS_PER_SECOND: f64 = 1000.0;
/// `if (ms > 250) ms = 100; // time was unreasonable`.
const UNREASONABLE_MS: (i32, i32) = (250, 100);
/// `if (++cl.movemessages <= 2) return;`: "allways dump the first two message, because it
/// may contain leftover inputs from the last level".
const DUMPED_MOVES: u32 = 2;
/// `MakeChar`: a move kept to 4-unit steps of at most 127 times 4.
const MOVE_STEP_MASK: i32 = !3;
const MOVE_LIMIT: i32 = 127 * 4;
/// `cmd->angles[i]*65536.0/360` and `(360.0/65536.0)`.
const ANGLE16_STEPS: f64 = 65536.0;
const DEGREES: f64 = 360.0;
const ANGLE16_MASK: i32 = 65535;
/// `packet_latency`'s marks: dropped, choked and an invalid delta.
pub(super) const DROPPED: i32 = 9999;
pub(super) const CHOKED: i32 = 10000;
pub(super) const INVALID_DELTA: i32 = 9998;
/// `(frame->receivedtime - frame->senttime)*20`.
const LATENCY_SCALE: f64 = 20.0;
/// `lost * 100 / NET_TIMINGS`.
const PERCENT: usize = 100;

/// `cvar_t cl_pushlatency = {"pushlatency","-999"};`.
const DEFAULT_PUSHLATENCY: f32 = -999.0;
/// `cvar_t cl_timeout = {"cl_timeout", "60"};` (QW-21.12).
const DEFAULT_TIMEOUT: f32 = 60.0;
/// The userinfo's `rate`, 2500, as the local client connects with (QW-14.9).
const DEFAULT_RATE: f32 = 2500.0;

/// The QuakeWorld client's settings, each its cvar's value (QW-14.9 to QW-14.15).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuakeWorldSettings {
    /// `cl_nopred`, 0.
    pub nopred: f32,
    /// `pushlatency`, -999.
    pub pushlatency: f32,
    /// `cl_predict_players`, 1.
    pub predict_players: f32,
    /// `cl_predict_players2`, 1.
    pub predict_players2: f32,
    /// `cl_solid_players`, 1.
    pub solid_players: f32,
    /// `cl_nodelta`, 0.
    pub nodelta: f32,
    /// `cl_maxfps`, 0.
    pub maxfps: f32,
    /// `rate`, the client's userinfo rate, 2500.
    pub rate: f32,
    /// `cl_sbar`, 0 (QW-16.1).
    pub sbar: f32,
    /// `cl_hudswap`, 0 (QW-16.3).
    pub hudswap: f32,
    /// `r_netgraph`, 0 (QW-17.1).
    pub netgraph: f32,
    /// `cl_hightrack`, 0 (QW-19.1).
    pub hightrack: f32,
    /// `cl_chasecam`, 0 (QW-19.1).
    pub chasecam: f32,
    /// `cl_timeout`, 60 (QW-21.12).
    pub timeout: f32,
    /// `showpackets` and `showdrop`, 0 (QW-12.9).
    pub shown: Shown,
    /// `noskins`, 0 (QW-25.3).
    pub noskins: f32,
    /// `gl_nocolors`, 0 (QW-25.7).
    pub nocolors: f32,
    /// `gl_playermip`, 0 (QW-25.6).
    pub playermip: f32,
}

impl Default for QuakeWorldSettings {
    /// id's defaults: `cl_pred.c`, `cl_ents.c`'s externs in `cl_main.c`, `cl_input.c`.
    fn default() -> Self {
        Self {
            nopred: 0.0,
            pushlatency: DEFAULT_PUSHLATENCY,
            predict_players: 1.0,
            predict_players2: 1.0,
            solid_players: 1.0,
            nodelta: 0.0,
            maxfps: 0.0,
            rate: DEFAULT_RATE,
            sbar: 0.0,
            hudswap: 0.0,
            netgraph: 0.0,
            hightrack: 0.0,
            chasecam: 0.0,
            timeout: DEFAULT_TIMEOUT,
            shown: Shown::default(),
            noskins: 0.0,
            nocolors: 0.0,
            playermip: 0.0,
        }
    }
}

impl QuakeWorldSettings {
    /// The settings as `setting` reads each cvar, id's default for one it has none of, with
    /// the client's `rate`.
    #[must_use]
    pub fn read(setting: &dyn Fn(&str) -> Option<f32>, rate: f32) -> Self {
        let d = Self::default();
        let read = |name: &str, default: f32| setting(name).unwrap_or(default);
        Self {
            nopred: read("cl_nopred", d.nopred),
            pushlatency: read("pushlatency", d.pushlatency),
            predict_players: read("cl_predict_players", d.predict_players),
            predict_players2: read("cl_predict_players2", d.predict_players2),
            solid_players: read("cl_solid_players", d.solid_players),
            nodelta: read("cl_nodelta", d.nodelta),
            maxfps: read("cl_maxfps", d.maxfps),
            rate,
            sbar: read("cl_sbar", d.sbar),
            hudswap: read("cl_hudswap", d.hudswap),
            netgraph: read("r_netgraph", d.netgraph),
            hightrack: read("cl_hightrack", d.hightrack),
            chasecam: read("cl_chasecam", d.chasecam),
            timeout: read("cl_timeout", d.timeout),
            shown: Shown::read(setting),
            noskins: read("noskins", d.noskins),
            nocolors: read("gl_nocolors", d.nocolors),
            playermip: read("gl_playermip", d.playermip),
        }
    }

    /// `Host_Frame`'s frames a second: `cl_maxfps`, or with none the rate's, `rate.value/80`,
    /// within 30 and 72.
    fn fps(self) -> f64 {
        let wanted = if self.maxfps == 0.0 {
            f64::from(self.rate) / RATE_PER_FRAME
        } else {
            f64::from(self.maxfps)
        };
        // `float fps = max(30.0, min(..., 72.0));`
        f64::from(double_to_float(wanted.min(FPS_RANGE.1).max(FPS_RANGE.0)))
    }
}

impl Client {
    /// `Host_Frame`'s clock (QW-14.9): `realtime` moves on by `time`, and a frame runs once a
    /// frame of the settings' rate has passed since the last, `if (!cls.timedemo && realtime -
    /// oldrealtime < 1.0/fps) return;`; its length, at most 0.2 seconds, or `None` when none
    /// runs. Nothing for a client of Quake's protocol.
    pub fn quakeworld_frame_due(&mut self, time: f64, settings: QuakeWorldSettings) -> Option<f32> {
        let qw = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }?;
        qw.settings = settings;
        qw.connection.realtime += time;
        if qw.connection.oldrealtime > qw.connection.realtime {
            qw.connection.oldrealtime = 0.0;
        }
        // "framerate is too high"; QW-26.7: "`if (!cls.timedemo && ...)`".
        if !qw.demos.timedemo()
            && qw.connection.realtime - qw.connection.oldrealtime < 1.0 / settings.fps()
        {
            return None;
        }
        let frametime = (qw.connection.realtime - qw.connection.oldrealtime).min(LONGEST_FRAME);
        qw.connection.oldrealtime = qw.connection.realtime;
        Some(double_to_float(frametime))
    }

    /// `Cmd_ForwardToServer` (QW-14.10): `text` written on the reliable message as
    /// `clc_stringcmd`, sent with the next packet.
    pub fn forward_to_server(&mut self, text: &[u8]) {
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            qw.forward(text);
        }
    }

    /// The move the input made for the next command, `CL_BaseMove`'s (QW-14.10); an impulse
    /// not yet sent stands when `cmd` carries none, as `in_impulse` does.
    pub fn set_move(&mut self, cmd: UserCmd) {
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            let impulse = if cmd.impulse == 0 {
                qw.connection.pending.impulse
            } else {
                cmd.impulse
            };
            qw.connection.pending = UserCmd { impulse, ..cmd };
        }
    }

    /// The hulls of the level's brush models, by model index, which the prediction clips
    /// against (QW-14.13), or a Quake client's static entities take their efrags in
    /// (VIEW-7.12): the host's to give once the model list is read.
    pub fn set_collision(&mut self, collision: Collision) {
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            qw.prediction.collision = Some(collision);
            qw.set_solid_entities();
        } else {
            // VIEW-7.12: a Quake client's static entities take their efrags in it.
            self.level.world = Some(collision);
            self.level.efrags = None;
        }
    }

    /// The packets the client sent since the last call, oldest first, for the host to carry
    /// to the server.
    pub fn take_sent_packets(&mut self) -> Vec<Vec<u8>> {
        match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .map_or_else(Vec::new, |qw| core::mem::take(&mut qw.connection.sent))
    }

    /// `Host_Frame` from `CL_ReadPackets` on (QW-14.9): each packet out of band read as such
    /// and each its end of the connection accepts parsed (QW-21.10), the string commands the
    /// messages asked for written, the timeout checked (QW-21.12), `CL_CheckForResend` while
    /// disconnected (QW-21.11) or else `CL_SendCmd`, the prediction,
    /// `CL_SetUpPlayerPrediction(false)`, `CL_PredictMove`, `CL_SetUpPlayerPrediction(true)`,
    /// then `CL_EmitEntities`.
    pub(in crate::client) fn frame_quakeworld(
        &mut self,
        frametime: f32,
        packets: &[Vec<u8>],
        models: &mut dyn Models,
        rand: &mut dyn Random,
    ) -> Result<Vec<Event>, ParseError> {
        self.advance(frametime);
        let mut events = Vec::new();
        // QW-26.5: "`if (cls.demoplayback) return CL_GetDemoMessage ();`".
        if self.quakeworld_demo_playing() {
            self.read_demo(models, rand, &mut events)?;
        } else {
            for packet in packets {
                // QW-26.2: `CL_GetMessage`'s `CL_WriteDemoMessage (&net_message);`.
                let qw = self.qw_reading()?;
                let realtime = qw.connection.realtime;
                qw.demos.write_message(realtime, packet);
                self.read_packet(packet, models, rand, &mut events)?;
            }
        }
        self.check_timeout(&mut events);
        // `CL_BaseMove`'s `VectorCopy (cl.viewangles, cmd->angles);`, before `Cam_Track`.
        let base = self.player.viewangles;
        // QW-26.5: "`if (cls.demoplayback) return; // sendcmds come from the demo`".
        let playing = self.quakeworld_demo_playing();
        if !self.resend_if_disconnected(&mut events)
            && !playing
            && let Some(qw) = match &mut self.state {
                GameState::QuakeWorld(state) => Some(&mut **state),
                GameState::Quake | GameState::Hexen2(_) => None,
            }
        {
            let moves = qw
                .cam_track(&self.level.scores, &mut self.player.viewangles)
                .map_err(|e| ParseError::Predict(e.to_string()))?;
            let view = ViewCmd {
                base,
                viewangles: self.player.viewangles,
                moves,
            };
            let (mut cmd, printed) = qw.next_cmd(view, frametime, &self.level.scores);
            events.extend(printed);
            let sequence = qw.connection.netchan.outgoing();
            self.program_changes_move(sequence, &mut cmd, models);
            let qw = self.qw_reading()?;
            qw.send_cmd(cmd, view.viewangles);
            qw.print_netchan(&mut events);
        }
        let life = self.life();
        self.qw_reading()?
            .set_up_player_prediction(PlayerPrediction::Unmoved, life)
            .map_err(|e| ParseError::Predict(e.to_string()))?;
        self.predict_move()?;
        self.qw_reading()?
            .set_up_player_prediction(PlayerPrediction::Moved, life)
            .map_err(|e| ParseError::Predict(e.to_string()))?;
        self.emit_entities(models, rand, &mut events)?;
        self.finish_frame(rand, &mut events)?;
        Ok(events)
    }

    /// `CL_ReadPackets`' packet (QW-14.9): one out of band read as such, a runt passed over,
    /// and one its end of the connection accepts parsed, the string commands its messages
    /// asked for written to go out with the next packet.
    pub(super) fn read_packet(
        &mut self,
        packet: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let Some(payload) = self.accept_packet(packet, events) else {
            // "wasn't accepted for some reason"
            return Ok(());
        };
        let start = events.len();
        self.read_quakeworld(&payload, models, rand, events)?;
        // `MSG_WriteByte (&cls.netchan.message, clc_stringcmd);`: the client's answers go out
        // with its next packet.
        let answers: Vec<Vec<u8>> = events
            .get(start..)
            .unwrap_or_default()
            .iter()
            .filter_map(|event| match event {
                Event::ServerCommand(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        for text in answers {
            self.qw_reading()?.forward(&text);
        }
        Ok(())
    }
}

impl QuakeWorld {
    /// What the channel printed, `showpackets`', `showdrop`'s and an overflow's lines
    /// (QW-12.9), on the console.
    pub(super) fn print_netchan(&mut self, events: &mut Vec<Event>) {
        let printed = self.connection.netchan.take_printed();
        if !printed.is_empty() {
            events.push(Event::Print(printed));
        }
    }

    /// `clc_stringcmd` and `text` on the reliable message, `MSG_WriteString`'s NUL after it;
    /// nothing while a demo plays, which sends nothing, "`if (cls.demoplayback) return; // not
    /// really connected`" (QW-26.5).
    pub(super) fn forward(&mut self, text: &[u8]) {
        if self.demos.playing() {
            return;
        }
        let mut msg = vec![CLC_STRINGCMD];
        msg.extend_from_slice(text);
        msg.push(0);
        self.connection.netchan.write_reliable(&msg);
    }

    /// `CL_SendCmd`'s command (QW-14.10), `Cam_FinishMove` (QW-19.6) after it, and what the camera
    /// printed.
    fn next_cmd(
        &mut self,
        view: ViewCmd,
        frametime: f32,
        scores: &[Score],
    ) -> (MoveCmd, Option<Event>) {
        let mut cmd = self.finish_move(view, frametime);
        let printed = self.cam_finish_move(&mut cmd, view.viewangles, scores);
        (cmd, printed)
    }

    /// The rest of `CL_SendCmd` (QW-14.10): `cmd` is the command of the next sequence, kept with
    /// when it was sent and no reply yet, `clc_move` with it
    /// and the two before it and the loss, a `validsequence` too old forgotten, `clc_delta`
    /// from it for an active client under `cl_nodelta 0`, and the packet sent.
    fn send_cmd(&mut self, cmd: MoveCmd, viewangles: [f32; 3]) {
        let sequence = self.connection.netchan.outgoing();
        let realtime = self.connection.realtime;
        if let Some(frame) = self.frame_mut(sequence) {
            frame.senttime = realtime;
            // "we haven't gotten a reply yet"
            frame.reply = Reply::Waiting;
            frame.cmd = cmd;
        }
        let lost = self.calc_net();
        let cmd_of = |back: u32| {
            self.frame(sequence.wrapping_sub(back))
                .map_or_default(|f| f.cmd)
        };
        let mut message = MoveMessage::write([cmd_of(2), cmd_of(1), cmd], sequence, lost);
        // "request delta compression of entities"
        if too_old(sequence, self.packets.validsequence) {
            self.packets.validsequence = 0;
        }
        // QW-26.2: "`&& !cls.demorecording`".
        let delta = (self.packets.validsequence != 0
            && self.settings.nodelta == 0.0
            && self.connection.stage == Stage::Active
            && !self.demos.recording())
        .then_some(self.packets.validsequence);
        if let Some(frame) = self.frame_mut(sequence) {
            frame.delta_sequence = delta;
        }
        if let Some(validsequence) = delta {
            message.ask_delta(validsequence);
        }
        // QW-26.2: "`if (cls.demorecording) CL_WriteDemoCmd(cmd);`".
        if self.demos.recording() {
            self.demos.write_cmd(realtime, &cmd, viewangles);
        }
        if let Some(packet) =
            self.connection
                .netchan
                .transmit(message.bytes(), realtime, self.settings.shown)
        {
            self.connection.sent.push(packet);
        }
    }

    /// `CL_BaseMove` then `CL_FinishMove` (QW-14.10): the view's angles before `Cam_Track` and
    /// the input's moves, or none when the camera stopped them (QW-19.2); from the third
    /// command of the level on, the buttons, the frame in whole milliseconds, the impulse once,
    /// the moves to `MakeChar`'s steps and the view's angles to 16 bits.
    pub(super) fn finish_move(&mut self, view: ViewCmd, frametime: f32) -> MoveCmd {
        let input = match view.moves {
            Moves::Kept => self.connection.pending,
            Moves::Stopped => UserCmd {
                forward: 0.0,
                side: 0.0,
                up: 0.0,
                ..self.connection.pending
            },
        };
        // `cmd->forwardmove += ...`: each move a short.
        let short = |m: f32| {
            let [low, high, ..] = float_to_int(m).to_le_bytes();
            i16::from_le_bytes([low, high])
        };
        let mut cmd = MoveCmd {
            angles: view.base,
            moves: [input.forward, input.side, input.up].map(short),
            ..MoveCmd::default()
        };
        self.movemessages = self.movemessages.saturating_add(1);
        if self.movemessages <= DUMPED_MOVES {
            return cmd;
        }
        cmd.buttons = input.buttons;
        // "send milliseconds of time to apply the move"
        let mut ms = double_to_int(f64::from(frametime) * MS_PER_SECOND);
        if ms > UNREASONABLE_MS.0 {
            ms = UNREASONABLE_MS.1;
        }
        cmd.msec = u8::try_from(ms & i32::from(u8::MAX)).unwrap_or(0);
        cmd.angles = view.viewangles;
        cmd.impulse = core::mem::take(&mut self.connection.pending.impulse);
        // "chop down so no extra bits are kept that the server wouldn't get"
        cmd.moves = cmd.moves.map(|m| {
            let m = (i32::from(m) & MOVE_STEP_MASK).clamp(-MOVE_LIMIT, MOVE_LIMIT);
            i16::try_from(m).unwrap_or(0)
        });
        cmd.angles = cmd.angles.map(|a| {
            let steps = double_to_int(f64::from(a) * ANGLE16_STEPS / DEGREES) & ANGLE16_MASK;
            double_to_float(f64::from(steps) * (DEGREES / ANGLE16_STEPS))
        });
        cmd
    }

    /// `CL_CalcNet` (QW-14.10): each of the last 64 sequences' latency recorded, dropped,
    /// choked, an invalid delta, or the time its reply took times 20; the loss, in percent of
    /// the last 256, those dropped.
    pub(super) fn calc_net(&mut self) -> u8 {
        let outgoing = self.connection.netchan.outgoing();
        for back in 0..=UPDATE_BACKUP_LIMIT {
            let i = outgoing.wrapping_sub(back);
            let Some(frame) = self.frame(i) else {
                continue;
            };
            let latency = match frame.reply {
                Reply::Waiting => DROPPED,
                Reply::Choked => CHOKED,
                Reply::At(_) if frame.entities == Entities::Flushed => INVALID_DELTA,
                Reply::At(received) => double_to_int((received - frame.senttime) * LATENCY_SCALE),
            };
            if let Some(slot) = self.connection.packet_latency.get_mut(timing_index(i)) {
                *slot = latency;
            }
        }
        let lost = self
            .connection
            .packet_latency
            .iter()
            .filter(|&&l| l == DROPPED)
            .count();
        let percent = lost
            .saturating_mul(PERCENT)
            .checked_div(NET_TIMINGS)
            .unwrap_or(0);
        u8::try_from(percent).unwrap_or(u8::MAX)
    }
}

/// `i&NET_TIMINGSMASK`.
pub(super) fn timing_index(sequence: u32) -> usize {
    usize::try_from(sequence).unwrap_or(0) % NET_TIMINGS
}
