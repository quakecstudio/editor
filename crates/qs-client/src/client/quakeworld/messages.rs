// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_parse.c, CL_ParseServerMessage, CL_ParseClientdata, CL_ParseServerData, CL_ParseSoundlist, CL_ParseModellist, Sound_NextDownload, Model_NextDownload, CL_ParseStartSoundPacket, CL_ProcessUserInfo, CL_NewTranslation, CL_UpdateUserinfo, CL_SetInfo, CL_ServerInfo, CL_SetStat, CL_ParseDownload
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_main.c, CL_Changing_f, CL_Reconnect_f, CL_FullServerinfo_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cmd.c, Cmd_ForwardToServer_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/skin.c, Skin_Skins_f, Skin_NextDownload

//! QuakeWorld's messages, `cl_parse.c`: what each `svc_` command changes, and the signon it answers
//! (QW-14).

use crate::client::intermission::{INTERMISSION_FINALE, INTERMISSION_LEVEL_END};
use crate::client::quake::{BaselineForm, CONSOLE_MARK, DIVIDER_LENGTH, DIVIDER_MIDDLE};
use crate::client::quakeworld::entities::Update;
use crate::client::quakeworld::{
    COLOR_SHIFT, EXPLOSION_SPRITE, GAME_DEATHMATCH, PlayerNum, QW_MAX_EDICTS, QuakeWorld, Reply,
    Role, SCOREBOARD_NAME, SPECTATOR_BIT, Stage, download, frame_index,
};
use crate::client::{
    CLIENT_BEAM_MODELS, CLIENT_MAX_MODELS, CLIENT_MAX_SOUNDS, Client, Event, GameState, ParseError,
    Score, SoundRef, SoundStart, stat,
};
use crate::message::{
    Reader, SOUND_ATTENUATION_STEP, SOUND_CHANNEL_MASK, SOUND_CHANNEL_SHIFT, SOUND_VOLUME_FULL,
};
use crate::models::{ModelInfo, Models, Random};
use crate::view::{AXES, Dialect, Hit};
use qc_builtins::info::{HighChars, InfoString, MAX_INFO_STRING, MAX_SERVERINFO_STRING};
use qc_edict::SoundEntity;
use qc_vm::convert::{double_to_float, double_to_int};
use qs_sim::protocol::quakeworld::{
    DEFAULT_SOUND_PACKET_ATTENUATION, DEFAULT_SOUND_PACKET_VOLUME, MAX_CL_STATS, MAX_CLIENTS,
    SND_ATTENUATION, SND_VOLUME, STAT_ITEMS, SVC_BIGKICK, SVC_CDTRACK, SVC_CENTERPRINT,
    SVC_CHOKECOUNT, SVC_DAMAGE, SVC_DELTAPACKETENTITIES, SVC_DISCONNECT, SVC_DOWNLOAD,
    SVC_ENTGRAVITY, SVC_FINALE, SVC_FOUNDSECRET, SVC_INTERMISSION, SVC_KILLEDMONSTER,
    SVC_LIGHTSTYLE, SVC_MAXSPEED, SVC_MODELLIST, SVC_MUZZLEFLASH, SVC_NAILS, SVC_NOP,
    SVC_PACKETENTITIES, SVC_PLAYERINFO, SVC_PRINT, SVC_SELLSCREEN, SVC_SERVERDATA, SVC_SERVERINFO,
    SVC_SETANGLE, SVC_SETINFO, SVC_SETPAUSE, SVC_SMALLKICK, SVC_SOUND, SVC_SOUNDLIST,
    SVC_SPAWNBASELINE, SVC_SPAWNSTATIC, SVC_SPAWNSTATICSOUND, SVC_STOPSOUND, SVC_STUFFTEXT,
    SVC_TEMP_ENTITY, SVC_UPDATEENTERTIME, SVC_UPDATEFRAGS, SVC_UPDATEPING, SVC_UPDATEPL,
    SVC_UPDATESTAT, SVC_UPDATESTATLONG, SVC_UPDATEUSERINFO,
};
use qs_sim::quakeworld_client::MoveVars;
use qs_sim::{ParseRules, next_line, tokenize};
use qs_sound::Playing;
use qs_units::Vec3;

/// `PRINT_CHAT`: a print that plays `misc/talk.wav` and is drawn in the high characters.
const PRINT_CHAT: i32 = 3;
/// What `Con_Print` reads as a chat line's mark, standing for `con_ormask = 128`.
const CHAT_MARK: u8 = 1;
/// `cl.punchangle = -2` for `svc_smallkick`.
const SMALL_KICK: f32 = -2.0;
/// `cl.punchangle = -4` for `svc_bigkick`.
const BIG_KICK: f32 = -4.0;
/// QuakeWorld's beams are `bolt.mdl` to `bolt3.mdl`, the first three of the client's.
const TE_BEAM_MODELS: usize = 3;
/// `cls.latency += 0.001;`.
const LATENCY_DRIFT: f64 = 0.001;
/// `ent = (channel>>3)&1023`: a sound's entity bits.
const ENTITY_BITS: i32 = 1023;
/// The colours byte's shirt and trousers bits.
const TOP_BITS: i32 = 0xf0;
/// See [`TOP_BITS`].
const BOTTOM_BITS: i32 = 0x0f;
/// The last colour a player's translation takes, `CL_NewTranslation`'s 13.
const MAX_PLAYER_COLOR: i32 = 13;

impl QuakeWorld {
    /// The `clc_stringcmd` that asks for `list` from `n`: `soundlist %i %i` or `modellist`.
    pub(super) fn list_command(&self, list: &str, n: i32) -> Event {
        Event::ServerCommand(format!("{list} {} {n}", self.servercount).into_bytes())
    }

    /// `CL_ParseClientdata` (QW-14.11): the packet answers the client's sequence the server
    /// acknowledged, `cl.parsecount = i;`, read now, `frame->receivedtime = realtime;`; the
    /// latency drifts toward what it took, down at once and up a millisecond a packet,
    /// unless it is below 0 or above a second.
    pub(super) fn parse_clientdata(&mut self) {
        let realtime = self.connection.realtime;
        self.packets.parsecount = self.connection.netchan.acknowledged();
        let Some(frame) = self
            .packets
            .frames
            .get_mut(frame_index(self.packets.parsecount))
        else {
            return;
        };
        self.packets.parsecounttime = frame.senttime;
        frame.reply = Reply::At(realtime);
        // `float latency;`
        let latency = f64::from(double_to_float(realtime - frame.senttime));
        if (0.0..=1.0).contains(&latency) {
            if latency < self.connection.latency {
                self.connection.latency = latency;
            } else {
                // "drift up, so correction are needed"
                self.connection.latency += LATENCY_DRIFT;
            }
        }
    }

    /// `svc_chokecount` (QW-14.11): the `count` frames before the one acknowledged were choked,
    /// `cl.frames[ (cls.netchan.incoming_acknowledged-1-j)&UPDATE_MASK ].receivedtime = -2;`.
    fn mark_choked(&mut self, count: i32) {
        let acknowledged = self.connection.netchan.acknowledged();
        for j in 0..u32::try_from(count).unwrap_or(0) {
            let sequence = acknowledged.wrapping_sub(1).wrapping_sub(j);
            if let Some(frame) = self.frame_mut(sequence) {
                frame.reply = Reply::Choked;
            }
        }
    }

    /// The models the client loads itself after the server's, `Mod_ForName (..., true)`.
    pub(super) fn client_models() -> impl Iterator<Item = &'static str> {
        CLIENT_BEAM_MODELS
            .into_iter()
            .take(TE_BEAM_MODELS)
            .chain([EXPLOSION_SPRITE])
    }
}

impl Client {
    /// `CL_ParseServerMessage` (QW-14.9): the projectiles of the last message dropped,
    /// `CL_ParseClientdata` (QW-14.11), then each message of the packet until its end; a read
    /// past the end, or a byte that names no message, ends the connection. Then
    /// `CL_SetSolidEntities` (QW-14.13).
    #[expect(
        clippy::too_many_lines,
        reason = "CL_ParseServerMessage is one switch over the messages, which reads best whole"
    )]
    pub(in crate::client) fn read_quakeworld(
        &mut self,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let mut r = Reader::new(bytes);
        let qw = self.qw_reading()?;
        qw.placed.projectiles.clear();
        qw.parse_clientdata();
        let mut stuffed = Vec::new();
        loop {
            if r.bad() {
                return Err(ParseError::BadMessage);
            }
            if r.done() {
                break;
            }
            let cmd = r.byte();
            let Ok(cmd) = u8::try_from(cmd) else {
                return Err(ParseError::Illegible(cmd));
            };
            match cmd {
                SVC_NOP => {}
                // `Host_EndGame` leaves what `Cbuf_AddText` added earlier in the packet in the
                // buffer, which runs (QW-15.10).
                SVC_DISCONNECT => {
                    self.run_stuffed(&stuffed, models, events);
                    // `Host_EndGame`'s `CL_Disconnect` (QW-21.13), with `CL_StopUpload();`
                    // (QW-18.6) and `Cam_Reset();` (QW-19.7).
                    self.disconnect_quake_world(events);
                    events.push(Event::Disconnect);
                    return Ok(());
                }
                SVC_PRINT => {
                    let level = r.byte();
                    let mut text = r.string();
                    if level == PRINT_CHAT {
                        text.insert(0, CHAT_MARK);
                    }
                    events.push(Event::Print(text));
                }
                SVC_CENTERPRINT => events.push(Event::CenterPrint(r.string())),
                // `Cbuf_AddText (s);`: the packet's stuffed text runs as one buffer once it
                // is read, so a command stuffed in pieces runs whole (QW-15.10).
                SVC_STUFFTEXT => stuffed.extend_from_slice(&r.string()),
                SVC_DAMAGE => self.parse_damage(&mut r),
                SVC_SERVERDATA => self.parse_serverdata(&mut r, events, &mut stuffed)?,
                SVC_SETANGLE => {
                    self.player.viewangles = [r.angle(), r.angle(), r.angle()];
                }
                SVC_LIGHTSTYLE => {
                    let i = r.byte();
                    self.set_light_style(i, r.string())?;
                }
                SVC_SOUND => {
                    let sound = Self::parse_sound_quakeworld(&mut r)?;
                    events.push(self.started(sound));
                }
                SVC_STOPSOUND => {
                    let i = r.short();
                    events.push(Event::StopSound {
                        entity: SoundEntity::new(i >> SOUND_CHANNEL_SHIFT),
                        channel: i & SOUND_CHANNEL_MASK,
                    });
                }
                SVC_UPDATEFRAGS => {
                    let i = r.byte();
                    let frags = r.short();
                    self.score_quakeworld(i)?.frags = frags;
                }
                SVC_UPDATEPING => {
                    let i = r.byte();
                    let ping = r.short();
                    self.player_mut(i)?.ping = ping;
                }
                SVC_UPDATEPL => {
                    let i = r.byte();
                    let pl = r.byte();
                    self.player_mut(i)?.pl = pl;
                }
                SVC_UPDATEENTERTIME => {
                    // "time is sent over as seconds ago"
                    let i = r.byte();
                    let ago = r.float();
                    let time = self.clock.time;
                    self.player_mut(i)?.entertime = time - ago;
                }
                SVC_SPAWNBASELINE => {
                    let i = r.short();
                    let baseline = r.baseline(BaselineForm::Id, self.limits.models)?;
                    let slot = usize::try_from(i)
                        .ok()
                        .and_then(|i| self.qw_mut()?.baselines.get_mut(i))
                        .ok_or(ParseError::EntityNumber(i))?;
                    *slot = baseline;
                }
                SVC_SPAWNSTATIC => self.parse_static(&mut r, BaselineForm::Id)?,
                SVC_TEMP_ENTITY => self.parse_temp_entity_quakeworld(&mut r, rand, events)?,
                SVC_KILLEDMONSTER => {
                    self.player.stats[stat::MONSTERS] =
                        self.player.stats[stat::MONSTERS].wrapping_add(1);
                }
                SVC_FOUNDSECRET => {
                    self.player.stats[stat::SECRETS] =
                        self.player.stats[stat::SECRETS].wrapping_add(1);
                }
                SVC_UPDATESTAT => {
                    let i = r.byte();
                    let value = r.byte();
                    self.set_stat_quakeworld(i, value)?;
                }
                SVC_UPDATESTATLONG => {
                    let i = r.byte();
                    let value = r.long();
                    self.set_stat_quakeworld(i, value)?;
                }
                SVC_SPAWNSTATICSOUND => {
                    let origin = r.coords();
                    let sound = usize::try_from(r.byte()).unwrap_or(0);
                    let volume = r.byte();
                    let attenuation = r.byte();
                    events.push(Event::StaticSound {
                        origin,
                        sound,
                        volume,
                        attenuation,
                    });
                }
                SVC_CDTRACK => {
                    // `CDAudio_Play ((byte)cl.cdtrack, true);`: the track, looped.
                    let track = r.byte();
                    self.level.cdtrack = (track, track);
                    events.push(Event::CdTrack {
                        track,
                        loop_track: track,
                    });
                }
                SVC_INTERMISSION => {
                    self.level.intermission = INTERMISSION_LEVEL_END;
                    // "`cl.completed_time = realtime;`", stored in an int.
                    let qw = self.qw_reading()?;
                    qw.completed_time = double_to_int(qw.connection.realtime);
                    let origin = r.coords();
                    let angles = [r.angle(), r.angle(), r.angle()];
                    // "`cl.simorg[i] = MSG_ReadCoord ();`", "`cl.simangles[i] = MSG_ReadAngle
                    // ();`", "`VectorCopy (vec3_origin, cl.simvel);`" (VIEW-5.1).
                    qw.prediction.simorg = origin;
                    qw.prediction.simangles = angles;
                    qw.prediction.simvel = Vec3::from([0.0; AXES]);
                }
                SVC_FINALE => {
                    self.level.intermission = INTERMISSION_FINALE;
                    let qw = self.qw_reading()?;
                    qw.completed_time = double_to_int(qw.connection.realtime);
                    events.push(Event::CenterPrint(r.string()));
                }
                SVC_SELLSCREEN => events.push(Event::SellScreen),
                SVC_SMALLKICK => self.qw_reading()?.punch = SMALL_KICK,
                SVC_BIGKICK => self.qw_reading()?.punch = BIG_KICK,
                SVC_MUZZLEFLASH => {
                    let i = r.short();
                    self.muzzle_flash(i, rand);
                }
                SVC_UPDATEUSERINFO => {
                    let slot = r.byte();
                    let userid = r.long();
                    let userinfo = r.string();
                    let player = self.player_mut(slot)?;
                    player.userid = userid;
                    player.userinfo = InfoString::of(&userinfo, MAX_INFO_STRING);
                    self.process_userinfo(slot, models, events)?;
                }
                SVC_SETINFO => {
                    let slot = r.byte();
                    let key = r.string();
                    let value = r.string();
                    let player = self.player_mut(slot)?;
                    // A refused key prints and leaves the userinfo as it was.
                    let _refused =
                        player
                            .userinfo
                            .set_value_for_key(&key, &value, HighChars::Client);
                    self.process_userinfo(slot, models, events)?;
                }
                SVC_SERVERINFO => {
                    let key = r.string();
                    let value = r.string();
                    // `CL_ServerInfo`: `Info_SetValueForKey (cl.serverinfo, key, value,
                    // MAX_SERVERINFO_STRING);`, which refuses a `*` key.
                    let _refused = self.qw_reading()?.serverinfo.set_value_for_key(
                        &key,
                        &value,
                        HighChars::Client,
                    );
                    self.read_move_settings();
                }
                SVC_DOWNLOAD => self.parse_download(&mut r, models, events)?,
                SVC_PLAYERINFO => self.parse_playerinfo(&mut r)?,
                SVC_NAILS => self.parse_projectiles(&mut r),
                SVC_CHOKECOUNT => {
                    // "some preceding packets were choked" (QW-14.11).
                    let choked = r.byte();
                    self.qw_reading()?.mark_choked(choked);
                }
                SVC_MODELLIST => {
                    let before = r.byte();
                    self.parse_modellist(before, &mut r, models, events)?;
                }
                SVC_SOUNDLIST => {
                    let before = r.byte();
                    self.parse_soundlist(before, &mut r, models, events)?;
                }
                SVC_PACKETENTITIES => self.parse_packet_entities(&mut r, Update::Full)?,
                SVC_DELTAPACKETENTITIES => self.parse_packet_entities(&mut r, Update::Delta)?,
                SVC_MAXSPEED => self.qw_reading()?.prediction.movevars.maxspeed = r.float(),
                SVC_ENTGRAVITY => self.qw_reading()?.prediction.movevars.entgravity = r.float(),
                SVC_SETPAUSE => {
                    self.level.paused = r.byte() != 0;
                    events.push(Event::Pause(self.level.paused));
                }
                // Nothing of this game's holds a model's number that may move.
                other => drop(self.read_fteqw(i32::from(other), &mut r, (models, rand), events)?),
            }
        }
        if r.bad() {
            return Err(ParseError::BadMessage);
        }
        self.qw_reading()?.set_solid_entities();
        self.run_stuffed(&stuffed, models, events);
        Ok(())
    }

    /// `CL_ParseServerData` (QW-14.2): the client's state cleared, the protocol checked, the
    /// level count, game directory (QW-24.6), player slot, level name and movevars read, the
    /// level's name printed under the divider, and the sound list asked for.
    fn parse_serverdata(
        &mut self,
        r: &mut Reader<'_>,
        events: &mut Vec<Event>,
        stuffed: &mut Vec<u8>,
    ) -> Result<(), ParseError> {
        let kept = self.qw_reading()?.cleared();
        self.clear_state();
        self.state = GameState::QuakeWorld(Box::new(kept));
        self.level.maxclients = MAX_CLIENTS;
        self.level.scores = vec![Score::default(); MAX_CLIENTS];
        self.level.gametype = GAME_DEATHMATCH;
        let protover = r.long();
        if !self.protocol_allowed(protover) {
            return Err(ParseError::Version(protover));
        }
        self.qw_reading()?.demo_serverdata();
        let servercount = r.long();
        let gamedir = r.string();
        self.serverdata_gamedir(&gamedir, events, stuffed);
        let mut playernum = r.byte();
        let role = if playernum & SPECTATOR_BIT == 0 {
            Role::Player
        } else {
            playernum &= !SPECTATOR_BIT;
            Role::Spectator
        };
        self.level.name = r.string();
        let movevars = MoveVars {
            gravity: r.float(),
            stopspeed: r.float(),
            maxspeed: r.float(),
            spectatormaxspeed: r.float(),
            accelerate: r.float(),
            airaccelerate: r.float(),
            wateraccelerate: r.float(),
            friction: r.float(),
            waterfriction: r.float(),
            entgravity: r.float(),
            ..MoveVars::default()
        };
        let playernum = PlayerNum(usize::try_from(playernum).unwrap_or(0));
        self.level.viewentity = playernum.entity();
        let qw = self.qw_reading()?;
        qw.servercount = servercount;
        qw.playernum = playernum;
        qw.role = role;
        qw.prediction.movevars = movevars;
        self.read_move_settings();
        let qw = self.qw_reading()?;
        qw.connection.stage = Stage::OnServer;
        let mut divider = b"\n\n\x1d".to_vec();
        divider.extend([DIVIDER_MIDDLE; DIVIDER_LENGTH]);
        divider.extend(b"\x1f\n\n");
        events.push(Event::Print(divider));
        let mut name = vec![CONSOLE_MARK];
        name.extend_from_slice(&self.level.name);
        name.push(b'\n');
        events.push(Event::Print(name));
        events.push(self.qw_reading()?.list_command("soundlist", 0));
        Ok(())
    }

    /// `CL_ParseSoundlist` (QW-14.2): the names from the count the message starts at, then
    /// the next part asked for, or with the list whole `Sound_NextDownload` from its start
    /// (QW-24.3).
    pub(in crate::client) fn parse_soundlist(
        &mut self,
        before: i32,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let limit = self.list_limit(CLIENT_MAX_SOUNDS, self.limits.sounds);
        let names = Self::read_list(before, limit, r)?;
        let n = self.next_part(r.byte(), before, names.len());
        let qw = self.qw_reading()?;
        qw.sound_names.extend(names);
        if n != 0 {
            events.push(qw.list_command("soundlist", n));
            return Ok(());
        }
        qw.download.number = 0;
        qw.download.kind = download::DownloadType::Sound;
        self.sound_next_download(models, events);
        Ok(())
    }

    /// `CL_ParseModellist` (QW-14.2): the names from the count, then the next part asked for,
    /// or with the list whole `Model_NextDownload` from its start (QW-24.3).
    pub(in crate::client) fn parse_modellist(
        &mut self,
        before: i32,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let limit = self.list_limit(CLIENT_MAX_MODELS, self.limits.models);
        let names = Self::read_list(before, limit, r)?;
        let n = self.next_part(r.byte(), before, names.len());
        self.qw_reading()?.model_names.extend(names);
        if n != 0 {
            events.push(self.qw_reading()?.list_command("modellist", n));
            return Ok(());
        }
        let qw = self.qw_reading()?;
        qw.download.number = 0;
        qw.download.kind = download::DownloadType::Model;
        self.model_next_download(models, events)
    }

    /// `Model_NextDownload`'s end (QW-14.2): the models `infos` describes, by `names`, the
    /// client's, the world's model the map's, and the first signon buffer asked for with the
    /// map's checksum.
    pub(super) fn finish_model_list(
        &mut self,
        names: Vec<String>,
        infos: Vec<Option<ModelInfo>>,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let sounds = self.qw_reading()?.sound_names.clone();
        self.level.models = infos;
        self.level.model_names = vec![String::new()];
        self.level.model_names.extend(names.iter().cloned());
        self.entity_num(0)?;
        if let Some(world) = self.entities.first_mut() {
            world.model = 1;
        }
        events.push(Event::NewMap {
            level: self.level.name.clone(),
            models: names,
            sounds,
        });
        let qw = self.qw_reading()?;
        events.push(Event::ServerCommand(
            format!(
                "prespawn {} 0 {}",
                qw.servercount,
                qw.map_check.cast_signed()
            )
            .into_bytes(),
        ));
        Ok(())
    }

    /// A list's names after the `before` of its earlier parts: strings to an empty one, each
    /// counted, `if (numsounds == MAX_SOUNDS) Host_EndGame ("Server sent too many sound_precache");`.
    fn read_list(before: i32, limit: usize, r: &mut Reader<'_>) -> Result<Vec<String>, ParseError> {
        let mut count = usize::try_from(before).unwrap_or(0);
        let mut names = Vec::new();
        loop {
            let name = r.string();
            if name.is_empty() || r.bad() {
                return Ok(names);
            }
            count = count.saturating_add(1);
            if count == limit {
                return Err(ParseError::TooManyPrecaches);
            }
            names.push(String::from_utf8_lossy(&name).into_owned());
        }
    }

    /// `CL_ParseStartSoundPacket` (QW-14.9): the channel short with the volume and
    /// attenuation bits, the bytes they name, the sound and the origin; an entity past
    /// `MAX_EDICTS` ends the connection.
    fn parse_sound_quakeworld(r: &mut Reader<'_>) -> Result<SoundStart, ParseError> {
        let mut channel = r.short();
        let volume = if channel & SND_VOLUME != 0 {
            r.byte()
        } else {
            DEFAULT_SOUND_PACKET_VOLUME
        };
        let attenuation = if channel & SND_ATTENUATION != 0 {
            double_to_float(f64::from(r.byte()) / SOUND_ATTENUATION_STEP)
        } else {
            DEFAULT_SOUND_PACKET_ATTENUATION
        };
        let sound_num = r.byte();
        let origin = r.coords();
        let ent = (channel >> SOUND_CHANNEL_SHIFT) & ENTITY_BITS;
        channel &= SOUND_CHANNEL_MASK;
        if usize::try_from(ent).unwrap_or(usize::MAX) > QW_MAX_EDICTS {
            return Err(ParseError::SoundEntity(ent));
        }
        Ok(SoundStart {
            entity: SoundEntity::new(ent),
            channel,
            sound: SoundRef::Index(usize::try_from(sound_num).unwrap_or(0)),
            origin,
            volume: double_to_float(f64::from(volume) / SOUND_VOLUME_FULL),
            attenuation,
            playing: Playing::default(),
        })
    }

    /// `V_ParseDamage`: QuakeWorld's is Quake's.
    fn parse_damage(&mut self, r: &mut Reader<'_>) {
        let armor = r.byte();
        let blood = r.byte();
        let from = r.coords();
        // "`VectorSubtract (from, cl.simorg, from);`", "`AngleVectors (cl.simangles, ...)`".
        let (origin, angles) = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .map_or_default(|qw| (qw.prediction.simorg, qw.prediction.simangles));
        let hit = Hit {
            armor,
            blood,
            from,
            origin,
            angles,
        };
        self.view.damage(
            self.clock.time,
            &hit,
            Dialect::QuakeWorld,
            &self.settings.view,
        );
    }

    /// `CL_SetStat` (QW-14.4): a stat past `MAX_CL_STATS` ends the connection; a new item bit
    /// of `STAT_ITEMS` is timed for its flash.
    fn set_stat_quakeworld(&mut self, i: i32, value: i32) -> Result<(), ParseError> {
        let index = usize::try_from(i)
            .ok()
            .filter(|&i| i < MAX_CL_STATS)
            .ok_or(ParseError::Stat(i))?;
        if index == STAT_ITEMS {
            for (j, gettime) in self.player.item_gettime.iter_mut().enumerate() {
                let bit = 1_i32
                    .checked_shl(u32::try_from(j).unwrap_or(0))
                    .unwrap_or(0);
                if value & bit != 0 && self.player.items & bit == 0 {
                    *gettime = self.clock.time;
                }
            }
            self.player.items = value;
        }
        if let Some(slot) = self.player.stats.get_mut(index) {
            *slot = value;
        }
        Ok(())
    }

    /// `CL_ProcessUserInfo` (QW-14.4): the player's name and colours from its userinfo, which
    /// the status bar and its entity's colours read; an active client finds the player's skin
    /// (QW-25.2), and GLQuakeWorld's `CL_NewTranslation` makes its texture (QW-25.6).
    fn process_userinfo(
        &mut self,
        slot: i32,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let (name, top, bottom) = {
            let player = self.player_mut(slot)?;
            let info = &player.userinfo;
            let top = qs_sim::atoi(&info.value_for_key(b"topcolor"));
            let bottom = qs_sim::atoi(&info.value_for_key(b"bottomcolor"));
            player.topcolor = top;
            player.bottomcolor = bottom;
            (info.value_for_key(b"name"), top, bottom)
        };
        // `CL_NewTranslation`: `if (top > 13 || top < 0) top = 13;`, and the bottom the same.
        let [top, bottom] = [top, bottom].map(|c| {
            if (0..=MAX_PLAYER_COLOR).contains(&c) {
                c
            } else {
                MAX_PLAYER_COLOR
            }
        });
        let score = self.score_quakeworld(slot)?;
        // "`strncpy (player->name, ..., sizeof(player->name)-1);`", `MAX_SCOREBOARDNAME` 16.
        score.name = name.get(..SCOREBOARD_NAME).unwrap_or(&name).to_vec();
        score.colors = (top.wrapping_shl(COLOR_SHIFT) & TOP_BITS) | (bottom & BOTTOM_BITS);
        let i = usize::try_from(slot).unwrap_or(0);
        if self.qw_reading()?.connection.stage == Stage::Active {
            let _found = self.skin_find(i, models, events);
        }
        self.translate_player_skin(i, models, events);
        Ok(())
    }

    /// The client commands of text the server stuffed, `Cbuf_AddText` and `Cbuf_Execute`
    /// (QW-14.2): each line's command, named in any case, run when it is one of the client's
    /// own (`cmd`, `skins`, `fullserverinfo`, `changing`, `reconnect`, and QW-18's `snap`,
    /// `nextul` and `stopul`), else given to the host as Quake's stuffed text is.
    fn run_stuffed(&mut self, text: &[u8], models: &mut dyn Models, events: &mut Vec<Event>) {
        let mut rest = text;
        while !rest.is_empty() {
            let (line, next) = next_line(rest);
            rest = next;
            let words = tokenize(line, ParseRules::QuakeWorld);
            let Some(name) = words.argv.first() else {
                continue;
            };
            // `Cmd_ExecuteString`: "`if (!Q_strcasecmp (cmd_argv[0],cmd->name))`".
            match name.to_ascii_lowercase().as_slice() {
                // `Cmd_ForwardToServer_f`: `cmd snap` runs the client's own `snap` (QW-18.1);
                // else the rest of the line, after its first word.
                b"cmd" => match words.argv.get(1) {
                    Some(word) if word.eq_ignore_ascii_case(b"snap") => {
                        events.push(Event::RemoteScreenshot);
                    }
                    Some(_) => events.push(Event::ServerCommand(words.args.clone())),
                    None => {}
                },
                b"snap" => events.push(Event::RemoteScreenshot),
                b"nextul" => {
                    let printed = self.next_upload();
                    events.extend(printed);
                }
                b"stopul" => self.stop_upload(),
                // QW-25.4: `Skin_Skins_f`.
                b"skins" => self.skins_quakeworld(models, events),
                b"allskins" => {
                    let word = words.argv.get(1).cloned().unwrap_or_default();
                    self.allskins(&word, models, events);
                }
                b"fullserverinfo" => {
                    if let [_, info] = words.argv.as_slice() {
                        if let Some(qw) = self.qw_mut() {
                            qw.serverinfo = InfoString::of(info, MAX_SERVERINFO_STRING);
                        }
                        self.read_move_settings();
                    } else {
                        events.push(Event::Print(
                            b"usage: fullserverinfo <complete info string>\n".to_vec(),
                        ));
                    }
                }
                // QW-22.6: "`if (cls.download) return;`".
                b"changing" if self.qw_mut().is_some_and(|qw| qw.download.is_open()) => {}
                b"changing" => {
                    events.push(Event::StopAllSounds);
                    self.level.intermission = 0;
                    if let Some(qw) = self.qw_mut() {
                        qw.connection.stage = Stage::Connected;
                    }
                    events.push(Event::Print(b"\nChanging map...\n".to_vec()));
                }
                b"reconnect" if self.qw_mut().is_some_and(|qw| qw.download.is_open()) => {}
                b"reconnect" => self.reconnect_quake_world(events),
                _ => self.run_stuffed_line(line, &words, Dialect::QuakeWorld, events),
            }
        }
    }
}
