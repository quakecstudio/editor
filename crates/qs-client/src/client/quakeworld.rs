// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_parse.c, CL_ParseServerMessage, CL_ParseServerData, CL_ParseSoundlist, CL_ParseModellist, Sound_NextDownload, Model_NextDownload, CL_ParseStartSoundPacket, CL_ProcessUserInfo, CL_NewTranslation, CL_UpdateUserinfo, CL_SetInfo, CL_ServerInfo, CL_SetStat, CL_MuzzleFlash, CL_ParseDownload
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_ents.c, CL_ParseDelta, FlushEntityPacket, CL_ParsePacketEntities, CL_ParseProjectiles, CL_LinkProjectiles, CL_ParsePlayerinfo, CL_LinkPlayers, CL_LinkPacketEntities
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_tent.c, CL_ParseTEnt, CL_AllocExplosion, CL_UpdateExplosions
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_pred.c, CL_PredictMove
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_main.c, CL_Changing_f, CL_Reconnect_f, CL_FullServerinfo_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cmd.c, Cmd_ForwardToServer_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/skin.c, Skin_Skins_f, Skin_NextDownload
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/view.c, V_CalcRefdef, V_RenderView, DropPunchAngle

//! QuakeWorld's client (`docs/spec/quakeworld.md`, QW-14): it reads protocol 28's messages
//! into the client's state, answers the signon with the string commands id's client sends,
//! runs the client commands of the text the server stuffs, and each frame places the players
//! and the entities of the latest packet where the server put them, as `CL_LinkPlayers` and
//! `CL_LinkPacketEntities` do with no interpolation, so the client's relink and the renderer
//! draw them.

use qc_builtins::info::{HighChars, InfoString, MAX_INFO_STRING, MAX_SERVERINFO_STRING};
use qc_builtins::math::makevectors;
use qc_edict::SoundEntity;
use qc_vm::convert::{double_to_float, float_to_int};
use qs_sim::protocol::quakeworld::{
    CM_ANGLES, CM_BUTTONS, CM_IMPULSE, CM_MOVES, DEFAULT_SOUND_PACKET_ATTENUATION,
    DEFAULT_SOUND_PACKET_VOLUME, MAX_CL_STATS, MAX_CLIENTS, MAX_PACKET_ENTITIES, PF_COMMAND,
    PF_DEAD, PF_EFFECTS, PF_GIB, PF_MODEL, PF_MSEC, PF_SKINNUM, PF_VELOCITY1, PF_WEAPONFRAME,
    PROTOCOL_VERSION, SND_ATTENUATION, SND_VOLUME, STAT_ITEMS, SVC_BIGKICK, SVC_CDTRACK,
    SVC_CENTERPRINT, SVC_CHOKECOUNT, SVC_DAMAGE, SVC_DELTAPACKETENTITIES, SVC_DISCONNECT,
    SVC_DOWNLOAD, SVC_ENTGRAVITY, SVC_FINALE, SVC_FOUNDSECRET, SVC_INTERMISSION, SVC_KILLEDMONSTER,
    SVC_LIGHTSTYLE, SVC_MAXSPEED, SVC_MODELLIST, SVC_MUZZLEFLASH, SVC_NAILS, SVC_NOP,
    SVC_PACKETENTITIES, SVC_PLAYERINFO, SVC_PRINT, SVC_SELLSCREEN, SVC_SERVERDATA, SVC_SERVERINFO,
    SVC_SETANGLE, SVC_SETINFO, SVC_SETPAUSE, SVC_SMALLKICK, SVC_SOUND, SVC_SOUNDLIST,
    SVC_SPAWNBASELINE, SVC_SPAWNSTATIC, SVC_SPAWNSTATICSOUND, SVC_STOPSOUND, SVC_STUFFTEXT,
    SVC_TEMP_ENTITY, SVC_UPDATEENTERTIME, SVC_UPDATEFRAGS, SVC_UPDATEPING, SVC_UPDATEPL,
    SVC_UPDATESTAT, SVC_UPDATESTATLONG, SVC_UPDATEUSERINFO, TE_BLOOD, TE_EXPLOSION, TE_GUNSHOT,
    TE_LIGHTNINGBLOOD, U_ANGLE1, U_ANGLE2, U_ANGLE3, U_COLORMAP, U_EFFECTS, U_FRAME, U_MODEL,
    U_MOREBITS, U_NUMBER_MASK, U_ORIGIN1, U_ORIGIN2, U_ORIGIN3, U_REMOVE, U_SKIN,
};
use qs_sim::{next_line, tokenize};

use super::{
    BaselineForm, CLIENT_BEAM_MODELS, CONSOLE_MARK, Client, DIVIDER_LENGTH, DIVIDER_MIDDLE, Event,
    INTERMISSION_FINALE, INTERMISSION_LEVEL_END, ParseError, SHORT_BITS, SOUND_ATTENUATION_STEP,
    SOUND_CHANNEL_MASK, SOUND_CHANNEL_SHIFT, SOUND_VOLUME_FULL, Score, SoundRef, SoundStart, stat,
};
use crate::entity::Baseline;
use crate::message::Reader;
use crate::models::{ModelInfo, ModelKind, Models, Random};
use crate::scene::{EntitySlot, PoseBlend, SceneEntity};
use crate::view::{AXES, Footing, calc_roll};
use qs_sim::protocol::{EntAlpha, EntScale};

#[cfg(test)]
mod tests;

/// `MAX_EDICTS`, the baselines the client keeps, `cl_baselines[MAX_EDICTS]`.
pub const QW_MAX_EDICTS: usize = 768;
/// `MAX_MODELS` and `MAX_SOUNDS`: the precache lists are sent as bytes.
const MAX_PRECACHES: usize = 256;
/// `MAX_PROJECTILES`, the nails a packet's `svc_nails` places.
const MAX_PROJECTILES: usize = 32;
/// `MAX_EXPLOSIONS`.
const MAX_EXPLOSIONS: usize = 8;
/// The high bit of `svc_serverdata`'s player byte, a spectator's: `if (cl.playernum & 128)`.
const SPECTATOR_BIT: i32 = 128;
/// `PRINT_CHAT`: a print that plays `misc/talk.wav` and is drawn in the high characters.
const PRINT_CHAT: i32 = 3;
/// What `Con_Print` reads as a chat line's mark, standing for `con_ormask = 128`.
const CHAT_MARK: u8 = 1;
/// `svc_serverdata`'s movevars, `gravity` to `entgravity`.
const MOVEVARS: usize = 10;
/// The models the client loads itself, `Mod_ForName (..., true)`: the beams' and the explosion
/// sprite, after the server's (QW-14.6).
const EXPLOSION_SPRITE: &str = "progs/s_explod.spr";
/// `progs/player.mdl`, whose entities wear their client's colours.
const PLAYER_MODEL: &str = "progs/player.mdl";
/// The models whose file's CRC the client sends the server, each with its userinfo key:
/// `Mod_LoadAliasModel`'s `!strcmp(loadmodel->name, "progs/player.mdl") ? pmodel_name :
/// emodel_name` for `progs/player.mdl` and `progs/eyes.mdl` (QW-14.2).
const CHECKED_MODELS: [(&str, &str); 2] = [(PLAYER_MODEL, "pmodel"), ("progs/eyes.mdl", "emodel")];
/// `progs/spike.mdl`, `cl_spikeindex`: what a nail is drawn with.
const SPIKE_MODEL: &str = "progs/spike.mdl";
/// The view heights of `V_CalcRefdef`: `+= 8` gibbed, `-= 16` dead, `+= 22` otherwise.
const GIB_VIEWHEIGHT: f32 = 8.0;
/// See [`GIB_VIEWHEIGHT`].
const DEAD_VIEWHEIGHT: f32 = -16.0;
/// See [`GIB_VIEWHEIGHT`].
const VIEWHEIGHT: f32 = 22.0;
/// `ent->angles[PITCH] = -state->viewangles[PITCH]/3;`.
const PITCH_SCALE: f32 = 3.0;
/// `ent->angles[ROLL] = V_CalcRoll (ent->angles, state->velocity)*4;`.
const ROLL_SCALE: f32 = 4.0;
/// `cl.punchangle = -2` for `svc_smallkick`.
const SMALL_KICK: f32 = -2.0;
/// `cl.punchangle = -4` for `svc_bigkick`.
const BIG_KICK: f32 = -4.0;
/// `cl.punchangle -= 10*host_frametime;`.
const PUNCH_RETURN: f32 = 10.0;
/// `f = 10*(cl.time - ex->start)`: an explosion sprite's frames per second.
const EXPLOSION_FRAME_RATE: f32 = 10.0;
/// `R_RunParticleEffect (pos, vec3_origin, 0, 20*cnt)`: a gunshot's colour and count step.
const GUNSHOT_COLOR: i32 = 0;
/// See [`GUNSHOT_COLOR`].
const SHOT_PARTICLES: i32 = 20;
/// `R_RunParticleEffect (pos, vec3_origin, 73, 20*cnt)`: blood's colour.
const BLOOD_COLOR: i32 = 73;
/// `R_RunParticleEffect (pos, vec3_origin, 225, 50)`: lightning blood's colour and count.
const LIGHTNING_BLOOD: (i32, i32) = (225, 50);
/// A muzzle flash: `dl->radius = 200 + (rand()&31); dl->minlight = 32; dl->die = cl.time +
/// 0.1;`, 18 units ahead of the player's origin.
const FLASH_RADIUS: f32 = 200.0;
/// See [`FLASH_RADIUS`].
const FLASH_JITTER: i32 = 31;
/// See [`FLASH_RADIUS`].
const FLASH_MINLIGHT: f32 = 32.0;
/// See [`FLASH_RADIUS`].
const FLASH_TIME: f32 = 0.1;
/// See [`FLASH_RADIUS`].
const FLASH_AHEAD: f32 = 18.0;
/// A nail's 48 bits, six bytes: `byte bits[6]`.
const NAIL_BYTES: usize = 6;
/// A nail's coordinate: 12 bits of 2 units from -4096, `((x<<1) - 4096)`.
const NAIL_ORIGIN: i32 = 4096;
/// A nail's 12-bit coordinate's high nibble, `(bits[1]&15)<<8`.
const NIBBLE: i32 = 15;
/// The shift of a nibble.
const NIBBLE_SHIFT: i32 = 4;
/// The shift of a byte.
const BYTE_SHIFT: i32 = 8;
/// A nail's pitch, 16 steps of a turn, `360*(bits[4]>>4)/16`, and yaw, 256 steps.
const NAIL_PITCH_STEPS: i32 = 16;
/// See [`NAIL_PITCH_STEPS`].
const NAIL_YAW_STEPS: i32 = 256;
/// A full turn in whole degrees, as the nail's angles are counted in `int`.
const TURN_DEGREES: i32 = 360;
/// `cl.gametype`: QuakeWorld's status bar is always a deathmatch's (QW-14.5).
const GAME_DEATHMATCH: i32 = 1;

/// Whether the client plays or watches, the high bit of `svc_serverdata`'s player byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// A player.
    #[default]
    Player,
    /// A spectator, `cl.spectator`.
    Spectator,
}

/// How far the client is through its signon, `cls.state` from `ca_connected` (QW-14.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// `ca_connected`: connected, the serverdata not yet read.
    #[default]
    Connected,
    /// `ca_onserver`: the serverdata read, the lists and signon buffers coming.
    OnServer,
    /// `ca_active`: the first frame after the signon was read.
    Active,
}

/// One entity of a packet, `entity_state_t` (QW-14.3).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct EntityState {
    number: usize,
    modelindex: usize,
    frame: i32,
    colormap: i32,
    skin: i32,
    effects: i32,
    origin: [f32; 3],
    angles: [f32; 3],
}

impl EntityState {
    /// The state an entity's baseline gives, before its delta.
    fn of_baseline(number: usize, base: &Baseline) -> Self {
        Self {
            number,
            modelindex: base.modelindex,
            frame: base.frame,
            colormap: base.colormap,
            skin: base.skin,
            effects: base.effects,
            origin: base.origin,
            angles: base.angles,
        }
    }

    /// `CL_ParseDelta (from, to, bits)`: the low bits read when `U_MOREBITS` is set, then each
    /// field its bit names, in the order the server writes them.
    fn read_delta(from: Self, word: i32, r: &mut Reader<'_>) -> Self {
        let mut to = from;
        to.number = usize::try_from(word & U_NUMBER_MASK).unwrap_or(0);
        let mut bits = word & !U_NUMBER_MASK;
        if bits & U_MOREBITS != 0 {
            bits |= r.byte();
        }
        if bits & U_MODEL != 0 {
            to.modelindex = usize::try_from(r.byte()).unwrap_or(0);
        }
        if bits & U_FRAME != 0 {
            to.frame = r.byte();
        }
        if bits & U_COLORMAP != 0 {
            to.colormap = r.byte();
        }
        if bits & U_SKIN != 0 {
            to.skin = r.byte();
        }
        if bits & U_EFFECTS != 0 {
            to.effects = r.byte();
        }
        for (axis, (origin_bit, angle_bit)) in [
            (U_ORIGIN1, U_ANGLE1),
            (U_ORIGIN2, U_ANGLE2),
            (U_ORIGIN3, U_ANGLE3),
        ]
        .into_iter()
        .enumerate()
        {
            if bits & origin_bit != 0
                && let Some(origin) = to.origin.get_mut(axis)
            {
                *origin = r.coord();
            }
            if bits & angle_bit != 0
                && let Some(angle) = to.angles.get_mut(axis)
            {
                *angle = r.angle();
            }
        }
        to
    }
}

/// A player in this frame, `player_state_t` as `CL_ParsePlayerinfo` reads it (QW-14.3).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PlayerState {
    flags: i32,
    origin: [f32; 3],
    frame: i32,
    viewangles: [f32; 3],
    velocity: [f32; 3],
    modelindex: usize,
    skin: i32,
    effects: i32,
    weaponframe: i32,
}

/// A player's details, `player_info_t` (QW-14.4).
#[derive(Clone, Debug, PartialEq)]
struct PlayerInfo {
    userid: i32,
    userinfo: InfoString,
    ping: i32,
    pl: i32,
    entertime: f32,
}

impl Default for PlayerInfo {
    fn default() -> Self {
        Self {
            userid: 0,
            userinfo: InfoString::new(MAX_INFO_STRING),
            ping: 0,
            pl: 0,
            entertime: 0.0,
        }
    }
}

/// A nail, `projectile_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Projectile {
    origin: [f32; 3],
    angles: [f32; 3],
}

/// A rocket's explosion sprite, `explosion_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Explosion {
    origin: [f32; 3],
    start: f32,
}

/// What a QuakeWorld client keeps beside the client's state (QW-14).
#[derive(Clone, Debug)]
pub struct QuakeWorld {
    /// The map's `checksum2`, which `prespawn` sends (QW-13.8): the host loads the map the
    /// client would.
    map_check: u32,
    stage: Stage,
    /// `cl.servercount`.
    servercount: i32,
    /// `cl.playernum`.
    playernum: usize,
    role: Role,
    sound_names: Vec<String>,
    model_names: Vec<String>,
    baselines: Vec<Baseline>,
    /// The latest packet's entities, `cl.frames[...].packet_entities`.
    entities: Vec<EntityState>,
    /// `cl.validsequence`: whether a packet's entities were read whole.
    valid: bool,
    players: Vec<PlayerInfo>,
    /// Each player's state in the packet read, `None` for one not in it.
    states: Vec<Option<PlayerState>>,
    projectiles: Vec<Projectile>,
    explosions: Vec<Option<Explosion>>,
    /// `cl.serverinfo`.
    serverinfo: InfoString,
    /// `movevars` from the serverdata, `svc_maxspeed` and `svc_entgravity`: what the
    /// prediction would read.
    movevars: [f32; MOVEVARS],
    /// `cl.punchangle`.
    punch: f32,
    /// Whether a packet this frame placed the players or the entities.
    placed: bool,
}

impl QuakeWorld {
    /// A client that has read nothing, for a map whose `checksum2` is `map_check`.
    fn new(map_check: u32) -> Self {
        Self {
            map_check,
            stage: Stage::Connected,
            servercount: 0,
            playernum: 0,
            role: Role::Player,
            sound_names: Vec::new(),
            model_names: Vec::new(),
            baselines: vec![Baseline::default(); QW_MAX_EDICTS],
            entities: Vec::new(),
            valid: false,
            players: vec![PlayerInfo::default(); MAX_CLIENTS],
            states: vec![None; MAX_CLIENTS],
            projectiles: Vec::new(),
            explosions: vec![None; MAX_EXPLOSIONS],
            serverinfo: InfoString::new(MAX_SERVERINFO_STRING),
            movevars: [0.0; MOVEVARS],
            punch: 0.0,
            placed: false,
        }
    }

    /// `CL_ClearState`: everything but the map's checksum and how far the signon is.
    fn cleared(&self) -> Self {
        Self {
            stage: self.stage,
            ..Self::new(self.map_check)
        }
    }

    /// The map's `checksum2` it sends with `prespawn`.
    #[must_use]
    pub const fn map_check(&self) -> u32 {
        self.map_check
    }

    /// The client's state in the signon (QW-14.2).
    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.stage
    }

    /// Whether it plays or watches.
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }

    /// `cl.serverinfo`.
    #[must_use]
    pub fn serverinfo(&self) -> &[u8] {
        self.serverinfo.as_bytes()
    }

    /// `cl.playernum`, its slot on the server.
    #[must_use]
    pub const fn playernum(&self) -> usize {
        self.playernum
    }

    /// The `clc_stringcmd` that asks for `list` from `n`: `soundlist %i %i` or `modellist`.
    fn list_command(&self, list: &str, n: i32) -> Event {
        Event::ServerCommand(format!("{list} {} {n}", self.servercount).into_bytes())
    }

    /// The models the client loads itself after the server's, `Mod_ForName (..., true)`.
    fn client_models() -> impl Iterator<Item = &'static str> {
        CLIENT_BEAM_MODELS
            .into_iter()
            .take(TE_BEAM_MODELS)
            .chain([EXPLOSION_SPRITE])
    }
}

/// QuakeWorld's beams are `bolt.mdl` to `bolt3.mdl`, the first three of the client's.
const TE_BEAM_MODELS: usize = 3;

impl Client {
    /// A QuakeWorld client (QW-14) that has read nothing, playing `game` on a map whose
    /// `checksum2` is `map_check`: it is connected, and waits for the serverdata.
    #[must_use]
    pub fn quake_world(game: super::MissionPacks, map_check: u32) -> Self {
        let mut client = Self::new(game);
        client.quake_world = Some(Box::new(QuakeWorld::new(map_check)));
        client
    }

    /// Its QuakeWorld state, `None` for a client of Quake's protocol.
    #[must_use]
    pub fn quake_world_state(&self) -> Option<&QuakeWorld> {
        self.quake_world.as_deref()
    }

    /// `CL_ParseServerMessage` (QW-14.1): the projectiles and player states of the last
    /// message dropped, then each message of the packet until its end; a read past the end, or
    /// a byte that names no message, ends the connection.
    #[expect(
        clippy::too_many_lines,
        reason = "CL_ParseServerMessage is one switch over the messages, which reads best whole"
    )]
    pub(super) fn read_quakeworld(
        &mut self,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let mut r = Reader::new(bytes);
        if let Some(qw) = self.quake_world.as_deref_mut() {
            qw.projectiles.clear();
            // `CL_ParseClientdata` moves `cl.parsecount` on with each packet, and
            // `CL_LinkPlayers` skips a state of an earlier one: `if (state->messagenum !=
            // cl.parsecount) continue; // not present this frame` (QW-14.3).
            qw.states.fill(None);
        }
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
                    self.run_stuffed(&stuffed, events);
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
                SVC_SERVERDATA => self.parse_serverdata(&mut r, events)?,
                SVC_SETANGLE => {
                    self.viewangles = [r.angle(), r.angle(), r.angle()];
                }
                SVC_LIGHTSTYLE => {
                    let i = r.byte();
                    let slot = usize::try_from(i)
                        .ok()
                        .and_then(|i| self.lightstyles.get_mut(i))
                        .ok_or(ParseError::LightStyle(i))?;
                    *slot = r.string();
                }
                SVC_SOUND => {
                    let sound = Self::parse_sound_quakeworld(&mut r)?;
                    events.push(Event::Sound(sound));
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
                    let time = self.time;
                    self.player_mut(i)?.entertime = time - ago;
                }
                SVC_SPAWNBASELINE => {
                    let i = r.short();
                    let baseline = r.baseline(BaselineForm::Id)?;
                    let slot = usize::try_from(i)
                        .ok()
                        .and_then(|i| self.qw_mut().baselines.get_mut(i))
                        .ok_or(ParseError::EntityNumber(i))?;
                    *slot = baseline;
                }
                SVC_SPAWNSTATIC => self.parse_static(&mut r, BaselineForm::Id)?,
                SVC_TEMP_ENTITY => self.parse_temp_entity_quakeworld(&mut r, rand, events)?,
                SVC_KILLEDMONSTER => {
                    self.stats[stat::MONSTERS] = self.stats[stat::MONSTERS].wrapping_add(1);
                }
                SVC_FOUNDSECRET => {
                    self.stats[stat::SECRETS] = self.stats[stat::SECRETS].wrapping_add(1);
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
                    let origin = [r.coord(), r.coord(), r.coord()];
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
                    self.cdtrack = (track, track);
                    events.push(Event::CdTrack {
                        track,
                        loop_track: track,
                    });
                }
                SVC_INTERMISSION => {
                    self.intermission = INTERMISSION_LEVEL_END;
                    self.completed_time = self.time;
                    let origin = [r.coord(), r.coord(), r.coord()];
                    let angles = [r.angle(), r.angle(), r.angle()];
                    self.mvelocity = [[0.0; AXES]; 2];
                    let viewentity = self.viewentity;
                    if let Some(ent) = self.entities.get_mut(viewentity) {
                        ent.msg_origins = [origin; 2];
                        ent.origin = origin;
                        ent.msg_angles = [angles; 2];
                        ent.angles = angles;
                    }
                    self.viewangles = angles;
                }
                SVC_FINALE => {
                    self.intermission = INTERMISSION_FINALE;
                    self.completed_time = self.time;
                    events.push(Event::CenterPrint(r.string()));
                }
                SVC_SELLSCREEN => events.push(Event::SellScreen),
                SVC_SMALLKICK => self.qw_mut().punch = SMALL_KICK,
                SVC_BIGKICK => self.qw_mut().punch = BIG_KICK,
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
                    self.process_userinfo(slot)?;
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
                    self.process_userinfo(slot)?;
                }
                SVC_SERVERINFO => {
                    let key = r.string();
                    let value = r.string();
                    // `CL_ServerInfo`: `Info_SetValueForKey (cl.serverinfo, key, value,
                    // MAX_SERVERINFO_STRING);`, which refuses a `*` key.
                    let _refused =
                        self.qw_mut()
                            .serverinfo
                            .set_value_for_key(&key, &value, HighChars::Client);
                }
                SVC_DOWNLOAD => {
                    // QW-14.1: the client asks for no download, so a download's bytes are
                    // passed over.
                    let size = r.short();
                    let _percent = r.byte();
                    for _ in 0..size.max(0) {
                        let _byte = r.byte();
                    }
                }
                SVC_PLAYERINFO => self.parse_playerinfo(&mut r)?,
                SVC_NAILS => self.parse_projectiles(&mut r),
                SVC_CHOKECOUNT => {
                    // The choked packets mark frames for the net graph, which the client does
                    // not keep.
                    let _choked = r.byte();
                }
                SVC_MODELLIST => self.parse_modellist(&mut r, models, events)?,
                SVC_SOUNDLIST => self.parse_soundlist(&mut r, events)?,
                SVC_PACKETENTITIES => self.parse_packet_entities(&mut r)?,
                // QW-14.3: the client sends no `clc_delta`, as with `cl_nodelta 1`, so the
                // server sends no delta.
                SVC_DELTAPACKETENTITIES => {
                    return Err(ParseError::Illegible(i32::from(cmd)));
                }
                SVC_MAXSPEED => {
                    let maxspeed = r.float();
                    if let Some(slot) = self.qw_mut().movevars.get_mut(MAXSPEED) {
                        *slot = maxspeed;
                    }
                }
                SVC_ENTGRAVITY => {
                    let entgravity = r.float();
                    if let Some(slot) = self.qw_mut().movevars.get_mut(ENTGRAVITY) {
                        *slot = entgravity;
                    }
                }
                SVC_SETPAUSE => {
                    self.paused = r.byte() != 0;
                    events.push(Event::Pause(self.paused));
                }
                other => return Err(ParseError::Illegible(i32::from(other))),
            }
        }
        if r.bad() {
            return Err(ParseError::BadMessage);
        }
        self.place_quakeworld();
        self.run_stuffed(&stuffed, events);
        Ok(())
    }

    /// The client's QuakeWorld state, which a client reading QuakeWorld's messages has.
    fn qw_mut(&mut self) -> &mut QuakeWorld {
        self.quake_world
            .get_or_insert_with(|| Box::new(QuakeWorld::new(0)))
    }

    /// Player `i`'s details: `if (i >= MAX_CLIENTS) Host_EndGame (...)`.
    fn player_mut(&mut self, i: i32) -> Result<&mut PlayerInfo, ParseError> {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.qw_mut().players.get_mut(i))
            .ok_or(ParseError::Scoreboard(i))
    }

    /// Player `i`'s score, as the status bar draws it.
    fn score_quakeworld(&mut self, i: i32) -> Result<&mut Score, ParseError> {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.scores.get_mut(i))
            .ok_or(ParseError::Scoreboard(i))
    }

    /// `CL_ParseServerData` (QW-14.2): the client's state cleared, the protocol checked, the
    /// level count, game directory, player slot, level name and movevars read, the level's
    /// name printed under the divider, and the sound list asked for.
    fn parse_serverdata(
        &mut self,
        r: &mut Reader<'_>,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let kept = self.qw_mut().cleared();
        self.clear_state();
        self.quake_world = Some(Box::new(kept));
        self.maxclients = MAX_CLIENTS;
        self.scores = vec![Score::default(); MAX_CLIENTS];
        self.gametype = GAME_DEATHMATCH;
        let protover = r.long();
        if protover != PROTOCOL_VERSION {
            return Err(ParseError::Version(protover));
        }
        let servercount = r.long();
        let _gamedir = r.string();
        let mut playernum = r.byte();
        let role = if playernum & SPECTATOR_BIT == 0 {
            Role::Player
        } else {
            playernum &= !SPECTATOR_BIT;
            Role::Spectator
        };
        self.levelname = r.string();
        let mut movevars = [0.0; MOVEVARS];
        for var in &mut movevars {
            *var = r.float();
        }
        let playernum = usize::try_from(playernum).unwrap_or(0);
        self.viewentity = playernum.saturating_add(1);
        let qw = self.qw_mut();
        qw.servercount = servercount;
        qw.playernum = playernum;
        qw.role = role;
        qw.movevars = movevars;
        qw.stage = Stage::OnServer;
        let mut divider = b"\n\n\x1d".to_vec();
        divider.extend([DIVIDER_MIDDLE; DIVIDER_LENGTH]);
        divider.extend(b"\x1f\n\n");
        events.push(Event::Print(divider));
        let mut name = vec![CONSOLE_MARK];
        name.extend_from_slice(&self.levelname);
        name.push(b'\n');
        events.push(Event::Print(name));
        events.push(self.qw_mut().list_command("soundlist", 0));
        Ok(())
    }

    /// `CL_ParseSoundlist` (QW-14.2): the names from the count the message starts at, then
    /// the next part asked for, or with the list whole the model list.
    fn parse_soundlist(
        &mut self,
        r: &mut Reader<'_>,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let names = Self::read_list(r)?;
        let qw = self.qw_mut();
        qw.sound_names.extend(names);
        let n = r.byte();
        if n != 0 {
            events.push(qw.list_command("soundlist", n));
            return Ok(());
        }
        // Sound_NextDownload: every sound is the host's to load.
        events.push(qw.list_command("modellist", 0));
        Ok(())
    }

    /// `CL_ParseModellist` (QW-14.2): the names from the count, then the next part asked for;
    /// with the list whole, `Model_NextDownload` loads each model, the world first, and asks
    /// for the first signon buffer with the map's checksum.
    fn parse_modellist(
        &mut self,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let names = Self::read_list(r)?;
        self.qw_mut().model_names.extend(names);
        let n = r.byte();
        if n != 0 {
            events.push(self.qw_mut().list_command("modellist", n));
            return Ok(());
        }
        let qw = self.qw_mut();
        let mut names: Vec<String> = qw.model_names.clone();
        names.extend(QuakeWorld::client_models().map(str::to_owned));
        let sounds = qw.sound_names.clone();
        let mut infos = vec![None];
        for name in &names {
            let info: ModelInfo = models
                .describe(name)
                .ok_or_else(|| ParseError::ModelNotFound(name.clone()))?;
            // `Mod_LoadAliasModel`, connected: `sprintf(st, "setinfo %s %d", ..., (int)crc);`.
            if let Some((_, key)) = CHECKED_MODELS.iter().find(|(model, _)| model == name) {
                events.push(Event::ServerCommand(
                    format!("setinfo {key} {}", info.crc).into_bytes(),
                ));
            }
            infos.push(Some(info));
        }
        self.models = infos;
        self.model_names = vec![String::new()];
        self.model_names.extend(names.iter().cloned());
        self.sound_count = sounds.len().saturating_add(1);
        self.entity_num(0)?;
        if let Some(world) = self.entities.first_mut() {
            world.model = 1;
        }
        events.push(Event::NewMap {
            level: self.levelname.clone(),
            models: names,
            sounds,
        });
        let qw = self.qw_mut();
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

    /// A list's names: its first count byte, then strings to an empty one, each counted,
    /// `if (numsounds == MAX_SOUNDS) Host_EndGame ("Server sent too many sound_precache");`.
    fn read_list(r: &mut Reader<'_>) -> Result<Vec<String>, ParseError> {
        let mut count = usize::try_from(r.byte()).unwrap_or(0);
        let mut names = Vec::new();
        loop {
            let name = r.string();
            if name.is_empty() || r.bad() {
                return Ok(names);
            }
            count = count.saturating_add(1);
            if count == MAX_PRECACHES {
                return Err(ParseError::TooManyPrecaches);
            }
            names.push(String::from_utf8_lossy(&name).into_owned());
        }
    }

    /// `CL_ParseStartSoundPacket` (QW-14.1): the channel short with the volume and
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
        let origin = [r.coord(), r.coord(), r.coord()];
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
        })
    }

    /// `V_ParseDamage`: QuakeWorld's is Quake's.
    fn parse_damage(&mut self, r: &mut Reader<'_>) {
        let armor = r.byte();
        let blood = r.byte();
        let from = [r.coord(), r.coord(), r.coord()];
        let entity = self
            .entities
            .get(self.viewentity)
            .copied()
            .unwrap_or_default();
        self.view
            .damage(self.time, armor, blood, from, entity.origin, entity.angles);
    }

    /// `CL_SetStat` (QW-14.4): a stat past `MAX_CL_STATS` ends the connection; a new item bit
    /// of `STAT_ITEMS` is timed for its flash.
    fn set_stat_quakeworld(&mut self, i: i32, value: i32) -> Result<(), ParseError> {
        let index = usize::try_from(i)
            .ok()
            .filter(|&i| i < MAX_CL_STATS)
            .ok_or(ParseError::Stat(i))?;
        if index == STAT_ITEMS {
            for (j, gettime) in self.item_gettime.iter_mut().enumerate() {
                let bit = 1_i32
                    .checked_shl(u32::try_from(j).unwrap_or(0))
                    .unwrap_or(0);
                if value & bit != 0 && self.items & bit == 0 {
                    *gettime = self.time;
                }
            }
            self.items = value;
        }
        if let Some(slot) = self.stats.get_mut(index) {
            *slot = value;
        }
        Ok(())
    }

    /// `CL_ProcessUserInfo` (QW-14.4): the player's name and colours from its userinfo, which
    /// the status bar and its entity's colours read.
    fn process_userinfo(&mut self, slot: i32) -> Result<(), ParseError> {
        let (name, top, bottom) = {
            let player = self.player_mut(slot)?;
            let info = &player.userinfo;
            (
                info.value_for_key(b"name"),
                qs_sim::atoi(&info.value_for_key(b"topcolor")),
                qs_sim::atoi(&info.value_for_key(b"bottomcolor")),
            )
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
        score.name = name;
        score.colors = (top.wrapping_shl(COLOR_SHIFT) & TOP_BITS) | (bottom & BOTTOM_BITS);
        Ok(())
    }

    /// `CL_ParsePlayerinfo` (QW-14.3): player `num`'s state in this frame, its fields as its
    /// flags name them; a number past `MAX_CLIENTS` stops the client.
    fn parse_playerinfo(&mut self, r: &mut Reader<'_>) -> Result<(), ParseError> {
        let num = r.byte();
        let flags = r.short();
        let origin = [r.coord(), r.coord(), r.coord()];
        let frame = r.byte();
        if flags & PF_MSEC != 0 {
            let _msec = r.byte();
        }
        let mut viewangles = [0.0; AXES];
        if flags & PF_COMMAND != 0 {
            viewangles = r.command_angles();
        }
        let mut velocity = [0.0; AXES];
        for (axis, v) in velocity.iter_mut().enumerate() {
            let bit = PF_VELOCITY1
                .checked_shl(u32::try_from(axis).unwrap_or(0))
                .unwrap_or(0);
            if flags & bit != 0 {
                *v = f32::from(i16::try_from(r.short()).unwrap_or(0));
            }
        }
        let playerindex = self.model_index(PLAYER_MODEL);
        let modelindex = if flags & PF_MODEL != 0 {
            usize::try_from(r.byte()).unwrap_or(0)
        } else {
            playerindex
        };
        let skin = if flags & PF_SKINNUM != 0 { r.byte() } else { 0 };
        let effects = if flags & PF_EFFECTS != 0 { r.byte() } else { 0 };
        let weaponframe = if flags & PF_WEAPONFRAME != 0 {
            r.byte()
        } else {
            0
        };
        let slot = usize::try_from(num)
            .ok()
            .and_then(|n| self.qw_mut().states.get_mut(n))
            .ok_or(ParseError::Scoreboard(num))?;
        *slot = Some(PlayerState {
            flags,
            origin,
            frame,
            viewangles,
            velocity,
            modelindex,
            skin,
            effects,
            weaponframe,
        });
        Ok(())
    }

    /// The precache index of the server's model `name`, 0 when it has none (`cl_playerindex`
    /// and `cl_spikeindex` are -1 then, which draws nothing).
    fn model_index(&self, name: &str) -> usize {
        self.quake_world
            .as_deref()
            .and_then(|qw| qw.model_names.iter().position(|n| n == name))
            .map_or(0, |i| i.saturating_add(1))
    }

    /// `CL_ParsePacketEntities (false)` (QW-14.3): each entity from its baseline, to the
    /// short 0 that ends them; a removal in the full update makes the frame invalid and the
    /// rest is read and passed over, `FlushEntityPacket`; more than `MAX_PACKET_ENTITIES`
    /// ends the connection.
    fn parse_packet_entities(&mut self, r: &mut Reader<'_>) -> Result<(), ParseError> {
        let mut entities = Vec::new();
        let mut valid = true;
        loop {
            let word = r.short() & SHORT_BITS;
            if r.bad() {
                return Err(ParseError::BadMessage);
            }
            if word == 0 {
                break;
            }
            let number = usize::try_from(word & U_NUMBER_MASK).unwrap_or(0);
            if !valid {
                let _passed = EntityState::read_delta(EntityState::default(), word, r);
                continue;
            }
            if word & U_REMOVE != 0 {
                // "WARNING: U_REMOVE on full update"
                valid = false;
                let _passed = EntityState::read_delta(EntityState::default(), word, r);
                continue;
            }
            if entities.len() >= MAX_PACKET_ENTITIES {
                return Err(ParseError::PacketEntities);
            }
            let qw = self.qw_mut();
            let base = qw.baselines.get(number).copied().unwrap_or_default();
            entities.push(EntityState::read_delta(
                EntityState::of_baseline(number, &base),
                word,
                r,
            ));
        }
        let qw = self.qw_mut();
        qw.valid = valid;
        if valid {
            qw.entities = entities;
        }
        qw.placed = true;
        Ok(())
    }

    /// `CL_ParseProjectiles` (QW-14.3): each nail's six bytes, 12 bits per coordinate of 2
    /// units from -4096, a pitch of 16 steps and a yaw of 256; past `MAX_PROJECTILES` the
    /// rest are read and dropped.
    fn parse_projectiles(&mut self, r: &mut Reader<'_>) {
        let count = r.byte();
        for _ in 0..count {
            let mut bits = [0_i32; NAIL_BYTES];
            for byte in &mut bits {
                *byte = r.byte();
            }
            let qw = self.qw_mut();
            if qw.projectiles.len() == MAX_PROJECTILES {
                continue;
            }
            let [b0, b1, b2, b3, b4, b5] = bits;
            let coord = |low: i32, high: i32| {
                let steps = low.wrapping_add(high);
                // `x<<1`: two units a step.
                f32::from(
                    i16::try_from(steps.wrapping_mul(2).wrapping_sub(NAIL_ORIGIN)).unwrap_or(0),
                )
            };
            let origin = [
                coord(b0, (b1 & NIBBLE).wrapping_shl(BYTE_SHIFT.cast_unsigned())),
                coord(
                    b1 >> NIBBLE_SHIFT,
                    b2.wrapping_shl(NIBBLE_SHIFT.cast_unsigned()),
                ),
                coord(b3, (b4 & NIBBLE).wrapping_shl(BYTE_SHIFT.cast_unsigned())),
            ];
            let pitch = TURN_DEGREES
                .wrapping_mul(b4 >> NIBBLE_SHIFT)
                .checked_div(NAIL_PITCH_STEPS)
                .unwrap_or(0);
            let yaw = TURN_DEGREES
                .wrapping_mul(b5)
                .checked_div(NAIL_YAW_STEPS)
                .unwrap_or(0);
            qw.projectiles.push(Projectile {
                origin,
                angles: [
                    f32::from(i16::try_from(pitch).unwrap_or(0)),
                    f32::from(i16::try_from(yaw).unwrap_or(0)),
                    0.0,
                ],
            });
        }
    }

    /// `CL_ParseTEnt` (QW-14.6): QuakeWorld's gunshot and blood carry a count, lightning blood
    /// is its own, and a rocket's explosion adds its sprite; the rest are Quake's.
    fn parse_temp_entity_quakeworld(
        &mut self,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let kind = r.byte();
        let time = self.time;
        match u8::try_from(kind) {
            Ok(TE_GUNSHOT | TE_BLOOD) => {
                let count = r.byte();
                let pos = [r.coord(), r.coord(), r.coord()];
                let color = if kind == i32::from(TE_GUNSHOT) {
                    GUNSHOT_COLOR
                } else {
                    BLOOD_COLOR
                };
                self.particles.run_effect(
                    rand,
                    time,
                    pos,
                    [0.0; AXES],
                    color,
                    SHOT_PARTICLES.wrapping_mul(count),
                );
            }
            Ok(TE_LIGHTNINGBLOOD) => {
                let pos = [r.coord(), r.coord(), r.coord()];
                let (color, count) = LIGHTNING_BLOOD;
                self.particles
                    .run_effect(rand, time, pos, [0.0; AXES], color, count);
            }
            Ok(TE_EXPLOSION) => {
                let before = r.clone();
                self.temp_entity(kind, r, rand, events)?;
                let mut again = before;
                let origin = [again.coord(), again.coord(), again.coord()];
                self.alloc_explosion(origin);
            }
            _ => self.temp_entity(kind, r, rand, events)?,
        }
        Ok(())
    }

    /// `CL_AllocExplosion`: a free slot, else the one that started first.
    fn alloc_explosion(&mut self, origin: [f32; 3]) {
        let time = self.time;
        let qw = self.qw_mut();
        let index = qw
            .explosions
            .iter()
            .position(Option::is_none)
            .unwrap_or_else(|| {
                let mut oldest = time;
                let mut index = 0;
                for (i, ex) in qw.explosions.iter().enumerate() {
                    if let Some(ex) = ex
                        && ex.start < oldest
                    {
                        oldest = ex.start;
                        index = i;
                    }
                }
                index
            });
        if let Some(slot) = qw.explosions.get_mut(index) {
            *slot = Some(Explosion {
                origin,
                start: time,
            });
        }
    }

    /// `CL_MuzzleFlash` (QW-14.4): a light 18 units ahead of player `i - 1`'s origin, along
    /// its view; nothing for a number outside the players.
    fn muzzle_flash(&mut self, i: i32, rand: &mut dyn Random) {
        let Some(player) = usize::try_from(i)
            .ok()
            .and_then(|i| i.checked_sub(1))
            .filter(|&n| n < MAX_CLIENTS)
        else {
            return;
        };
        let state = self
            .quake_world
            .as_deref()
            .and_then(|qw| qw.states.get(player).copied().flatten())
            .unwrap_or_default();
        let (forward, _, _) = makevectors(state.viewangles);
        let jitter = rand.rand() & FLASH_JITTER;
        let time = self.time;
        let dl = self.alloc_dlight(i);
        for (o, (s, f)) in dl.origin.iter_mut().zip(state.origin.iter().zip(forward)) {
            *o = s + FLASH_AHEAD * f;
        }
        dl.radius = FLASH_RADIUS + f32::from(i16::try_from(jitter).unwrap_or(0));
        dl.minlight = FLASH_MINLIGHT;
        dl.die = time + FLASH_TIME;
    }

    /// The client commands of text the server stuffed, `Cbuf_AddText` and `Cbuf_Execute`
    /// (QW-14.2): each line's command run when it is one of the client's own (`cmd`, `skins`,
    /// `fullserverinfo`, `changing`, `reconnect`, `bf`), else given to the host as Quake's
    /// stuffed text is.
    fn run_stuffed(&mut self, text: &[u8], events: &mut Vec<Event>) {
        let mut rest = text;
        while !rest.is_empty() {
            let (line, next) = next_line(rest);
            rest = next;
            let words = tokenize(line);
            let Some(name) = words.argv.first() else {
                continue;
            };
            match name.as_slice() {
                // `Cmd_ForwardToServer_f`: the rest of the line, after its first word.
                b"cmd" => {
                    if words.argv.len() > 1 {
                        events.push(Event::ServerCommand(words.args.clone()));
                    }
                }
                // `Skin_Skins_f`, then `Skin_NextDownload`: a client not yet active asks to
                // begin (QW-14.5).
                b"skins" => {
                    let qw = self.qw_mut();
                    if qw.stage != Stage::Active {
                        events.push(Event::ServerCommand(
                            format!("begin {}", qw.servercount).into_bytes(),
                        ));
                    }
                }
                b"fullserverinfo" => {
                    if let [_, info] = words.argv.as_slice() {
                        self.qw_mut().serverinfo = InfoString::of(info, MAX_SERVERINFO_STRING);
                    } else {
                        events.push(Event::Print(
                            b"usage: fullserverinfo <complete info string>\n".to_vec(),
                        ));
                    }
                }
                b"changing" => {
                    self.intermission = 0;
                    self.qw_mut().stage = Stage::Connected;
                    events.push(Event::Print(b"\nChanging map...\n".to_vec()));
                }
                b"reconnect" => {
                    if self.qw_mut().stage == Stage::Connected {
                        events.push(Event::Print(b"reconnecting...\n".to_vec()));
                        events.push(Event::ServerCommand(b"new".to_vec()));
                    }
                }
                _ => self.run_stuffed_line(line, &words, events),
            }
        }
    }

    /// The players and entities of the packet read placed in the client's entity slots
    /// (QW-14.3), as `CL_LinkPlayers` and `CL_LinkPacketEntities` draw them with no
    /// interpolation: each one in the latest packet at its place, every other one dropped by
    /// the relink; the client's own player is the view's, at its state's origin as
    /// `CL_PredictMove` puts it under `cl_nopred` (QW-14.7).
    fn place_quakeworld(&mut self) {
        let Some(qw) = self.quake_world.as_deref_mut() else {
            return;
        };
        if !core::mem::take(&mut qw.placed) {
            return;
        }
        // `CL_PredictMove`: "first update is the final signon stage".
        if qw.stage == Stage::OnServer {
            qw.stage = Stage::Active;
        }
        let states = qw.states.clone();
        let entities = if qw.valid {
            qw.entities.clone()
        } else {
            Vec::new()
        };
        let playernum = qw.playernum;
        self.mtime = [self.time, self.mtime[0]];
        for (j, state) in states.iter().enumerate() {
            let Some(state) = state else {
                continue;
            };
            let n = j.saturating_add(1);
            if j == playernum {
                self.place_view(state);
                if self.intermission != 0 {
                    continue;
                }
            }
            let angles = [
                -state.viewangles[0] / PITCH_SCALE,
                state.viewangles[1],
                calc_roll(
                    [-state.viewangles[0] / PITCH_SCALE, state.viewangles[1], 0.0],
                    state.velocity,
                ) * ROLL_SCALE,
            ];
            let colormap = i32::try_from(n).unwrap_or(0);
            self.place_entity(
                n,
                &EntityState {
                    number: n,
                    modelindex: state.modelindex,
                    frame: state.frame,
                    colormap,
                    skin: state.skin,
                    effects: state.effects,
                    origin: state.origin,
                    angles,
                },
            );
        }
        for state in &entities {
            let wears_colours = usize::try_from(state.colormap)
                .is_ok_and(|c| (1..MAX_CLIENTS).contains(&c))
                && self.model_names.get(state.modelindex).map(String::as_str) == Some(PLAYER_MODEL);
            let colormap = if wears_colours { state.colormap } else { 0 };
            self.place_entity(state.number, &EntityState { colormap, ..*state });
        }
    }

    /// The client's own player's state as the view's (QW-14.7): its origin and velocity, the
    /// view height `V_CalcRefdef` gives a living, dead or gibbed player, the weapon frame, and
    /// a footing on the ground, as the prediction's zeroed frames leave it.
    fn place_view(&mut self, state: &PlayerState) {
        self.viewheight = if state.flags & PF_GIB != 0 {
            GIB_VIEWHEIGHT
        } else if state.flags & PF_DEAD != 0 {
            DEAD_VIEWHEIGHT
        } else {
            VIEWHEIGHT
        };
        if self.intermission == 0 {
            self.mvelocity = [state.velocity; 2];
        }
        self.stats[stat::WEAPONFRAME] = state.weaponframe;
        self.onground = Footing::OnGround;
    }

    /// Entity slot `n` at `state`, updated in the latest message and drawn where it is.
    fn place_entity(&mut self, n: usize, state: &EntityState) {
        let Ok(n) = self.entity_num(i32::try_from(n).unwrap_or(-1)) else {
            return;
        };
        let time = self.mtime[0];
        let Some(ent) = self.entities.get_mut(n) else {
            return;
        };
        if ent.model != state.modelindex {
            ent.lerpflags.reset_anim = true;
        }
        ent.msgtime = time;
        ent.model = state.modelindex;
        ent.frame = state.frame;
        ent.colormap = state.colormap;
        ent.skin = state.skin;
        ent.effects = state.effects;
        ent.msg_origins = [state.origin; 2];
        ent.msg_angles = [state.angles; 2];
        ent.forcelink = true;
    }

    /// The frame's QuakeWorld work after the relink (QW-14.3, QW-14.6): the nails and the
    /// explosion sprites drawn, and the punch angle dropped, `DropPunchAngle`.
    pub(super) fn finish_quakeworld(&mut self) {
        if self.quake_world.is_none() {
            return;
        }
        let time = self.time;
        let frametime = self.time - self.oldtime;
        let spikeindex = self.model_index(SPIKE_MODEL);
        let explosion = self
            .model_names
            .iter()
            .rposition(|name| name == EXPLOSION_SPRITE)
            .unwrap_or(0);
        let frames =
            self.models
                .get(explosion)
                .and_then(Option::as_ref)
                .map_or(0, |info| match info.kind {
                    ModelKind::Sprite { frames } => frames,
                    ModelKind::Alias { .. } | ModelKind::Brush => 0,
                });
        let Some(qw) = self.quake_world.as_deref_mut() else {
            return;
        };
        // `DropPunchAngle`, which `V_RenderView` runs before `V_CalcRefdef` reads the punch:
        // `cl.punchangle -= 10*host_frametime; if (cl.punchangle < 0) cl.punchangle = 0;`, so
        // a kick, which is negative, is gone before it is drawn (QW-14.7).
        qw.punch = (qw.punch - PUNCH_RETURN * frametime).max(0.0);
        self.punchangle = [qw.punch, 0.0, 0.0];
        let mut drawn = Vec::new();
        if spikeindex != 0 {
            for pr in &qw.projectiles {
                drawn.push(scene_entity(spikeindex, pr.origin, pr.angles, 0));
            }
        }
        for slot in &mut qw.explosions {
            let Some(ex) = slot else {
                continue;
            };
            // `int f = 10*(cl.time - ex->start)`, truncated toward 0.
            let f = float_to_int(EXPLOSION_FRAME_RATE * (time - ex.start));
            if usize::try_from(f).is_ok_and(|f| f >= frames) || frames == 0 {
                *slot = None;
                continue;
            }
            drawn.push(scene_entity(explosion, ex.origin, [0.0; AXES], f));
        }
        for entity in drawn {
            if self.visedicts.len() >= self.limits.visedicts {
                break;
            }
            self.visedicts.push(entity);
        }
    }
}

/// A drawn entity with no slot of its own: a nail or an explosion's sprite.
fn scene_entity(model: usize, origin: [f32; 3], angles: [f32; 3], frame: i32) -> SceneEntity {
    SceneEntity {
        entity: EntitySlot::NONE,
        model: super::ModelIndex::new(model),
        origin,
        angles,
        frame,
        colormap: 0,
        skin: 0,
        syncbase: 0.0,
        poses: Some(PoseBlend {
            previous: 0,
            current: 0,
            blend: 1.0,
        }),
        alpha: EntAlpha::DEFAULT,
        scale: EntScale::DEFAULT,
    }
}

impl Reader<'_> {
    /// `MSG_ReadDeltaUsercmd (&nullcmd, &state->command)`'s angles: the bits, each angle that
    /// differs as 16 bits, the moves as shorts, the buttons and impulse as bytes, then `msec`.
    fn command_angles(&mut self) -> [f32; 3] {
        let bits = self.byte();
        let mut angles = [0.0; AXES];
        for (angle, bit) in angles.iter_mut().zip(CM_ANGLES) {
            if bits & i32::from(bit) != 0 {
                *angle = self.angle16();
            }
        }
        for bit in CM_MOVES {
            if bits & i32::from(bit) != 0 {
                let _move = self.short();
            }
        }
        if bits & i32::from(CM_BUTTONS) != 0 {
            let _buttons = self.byte();
        }
        if bits & i32::from(CM_IMPULSE) != 0 {
            let _impulse = self.byte();
        }
        let _msec = self.byte();
        angles
    }
}

/// `ent = (channel>>3)&1023`: a sound's entity bits.
const ENTITY_BITS: i32 = 1023;
/// `movevars.maxspeed`, the third of the serverdata's.
const MAXSPEED: usize = 2;
/// `movevars.entgravity`, the last.
const ENTGRAVITY: usize = 9;
/// `topcolor`'s place in a score's colours byte, shirt high.
const COLOR_SHIFT: u32 = 4;
/// The colours byte's shirt and trousers bits.
const TOP_BITS: i32 = 0xf0;
/// See [`TOP_BITS`].
const BOTTOM_BITS: i32 = 0x0f;
/// The last colour a player's translation takes, `CL_NewTranslation`'s 13.
const MAX_PLAYER_COLOR: i32 = 13;
