// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_parse.c, CL_ParseServerMessage, CL_ParseClientdata, CL_ParseServerData, CL_ParseSoundlist, CL_ParseModellist, Sound_NextDownload, Model_NextDownload, CL_ParseStartSoundPacket, CL_ProcessUserInfo, CL_NewTranslation, CL_UpdateUserinfo, CL_SetInfo, CL_ServerInfo, CL_SetStat, CL_MuzzleFlash, CL_ParseDownload
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_ents.c, CL_ParseDelta, FlushEntityPacket, CL_ParsePacketEntities, CL_ParseProjectiles, CL_LinkProjectiles, CL_ParsePlayerinfo, CL_LinkPlayers, CL_LinkPacketEntities
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_tent.c, CL_ParseTEnt, CL_AllocExplosion, CL_UpdateExplosions
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_main.c, CL_Changing_f, CL_Reconnect_f, CL_FullServerinfo_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cmd.c, Cmd_ForwardToServer_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/skin.c, Skin_Skins_f, Skin_NextDownload
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/view.c, V_CalcRefdef, V_RenderView, DropPunchAngle

//! QuakeWorld's client (`docs/spec/quakeworld.md`, QW-14): it reads the packets of its own end
//! of the connection, protocol 28's messages, into the client's state and its frames, answers
//! the signon with the string commands id's client sends, runs the client commands of the text
//! the server stuffs, sends its commands (`send`), predicts its own move and the other players'
//! (`predict`), and each frame places the players and the entities as `CL_LinkPlayers` and
//! `CL_LinkPacketEntities` do, so the client's relink and the renderer draw them.

use qc_builtins::info::{HighChars, InfoString, MAX_INFO_STRING, MAX_SERVERINFO_STRING};
use qc_edict::SoundEntity;
use qc_vm::convert::{double_to_float, double_to_int, float_to_int};
use qs_sim::protocol::quakeworld::{
    CM_ANGLES, CM_BUTTONS, CM_IMPULSE, CM_MOVES, DEFAULT_SOUND_PACKET_ATTENUATION,
    DEFAULT_SOUND_PACKET_VOLUME, MAX_CL_STATS, MAX_CLIENTS, MAX_PACKET_ENTITIES, PF_COMMAND,
    PF_DEAD, PF_EFFECTS, PF_GIB, PF_MODEL, PF_MSEC, PF_SKINNUM, PF_VELOCITY1, PF_WEAPONFRAME,
    SND_ATTENUATION, SND_VOLUME, STAT_ITEMS, SVC_BIGKICK, SVC_CDTRACK, SVC_CENTERPRINT,
    SVC_CHOKECOUNT, SVC_DAMAGE, SVC_DELTAPACKETENTITIES, SVC_DISCONNECT, SVC_DOWNLOAD,
    SVC_ENTGRAVITY, SVC_FINALE, SVC_FOUNDSECRET, SVC_INTERMISSION, SVC_KILLEDMONSTER,
    SVC_LIGHTSTYLE, SVC_MAXSPEED, SVC_MODELLIST, SVC_MUZZLEFLASH, SVC_NAILS, SVC_NOP,
    SVC_PACKETENTITIES, SVC_PLAYERINFO, SVC_PRINT, SVC_SELLSCREEN, SVC_SERVERDATA, SVC_SERVERINFO,
    SVC_SETANGLE, SVC_SETINFO, SVC_SETPAUSE, SVC_SMALLKICK, SVC_SOUND, SVC_SOUNDLIST,
    SVC_SPAWNBASELINE, SVC_SPAWNSTATIC, SVC_SPAWNSTATICSOUND, SVC_STOPSOUND, SVC_STUFFTEXT,
    SVC_TEMP_ENTITY, SVC_UPDATEENTERTIME, SVC_UPDATEFRAGS, SVC_UPDATEPING, SVC_UPDATEPL,
    SVC_UPDATESTAT, SVC_UPDATESTATLONG, SVC_UPDATEUSERINFO, TE_BLOOD, TE_EXPLOSION, TE_GUNSHOT,
    TE_LIGHTNINGBLOOD, U_ANGLE1, U_ANGLE2, U_ANGLE3, U_COLORMAP, U_EFFECTS, U_FRAME, U_MODEL,
    U_MOREBITS, U_NUMBER_MASK, U_ORIGIN1, U_ORIGIN2, U_ORIGIN3, U_REMOVE, U_SKIN, UPDATE_BACKUP,
    UPDATE_MASK,
};
use qs_sim::quakeworld_client::{
    Collision, MoveCmd, MoveVars, NetAdr, Netchan, PhysEnt, PmoveGlobals, Side,
};
use qs_sim::{ParseRules, angle_vectors, next_line, tokenize};
use qs_units::{Axis, Vec3};

use super::{
    CLIENT_BEAM_MODELS, Client, Event, GameState, ModelIndex, ParseError, Score, SentEntity,
    SoundRef, SoundStart, stat,
};
use crate::client::intermission::{INTERMISSION_FINALE, INTERMISSION_LEVEL_END};
use crate::client::quake::{BaselineForm, CONSOLE_MARK, DIVIDER_LENGTH, DIVIDER_MIDDLE};
use crate::entity::Baseline;
use crate::hud::{Board, NET_GRAPH_SIZE};
use crate::message::{
    Reader, SHORT_BITS, SOUND_ATTENUATION_STEP, SOUND_CHANNEL_MASK, SOUND_CHANNEL_SHIFT,
    SOUND_VOLUME_FULL,
};
use crate::models::{ModelInfo, ModelKind, Models, Random};
use crate::scene::{EntitySlot, PlayerTexture, PoseBlend, SceneEntity};
use crate::view::{AXES, Body, Dialect, Footing, Hit, QuakeWorldView};
use qs_sim::protocol::{EntAlpha, EntScale};

mod bar;
mod cam;
mod connectionless;
mod demo;
mod download;
mod link;
mod net_graph;
mod predict;
mod send;
mod skin;
#[cfg(test)]
mod tests;
mod upload;

pub use self::demo::QuakeWorldDemo;
pub use self::send::QuakeWorldSettings;
pub use self::skin::{SKIN_HEIGHT, SKIN_WIDTH, SkinFault, SkinPic};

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
/// `NET_TIMINGS`, the sequences `CL_CalcNet` keeps a latency for, which the net graph's
/// columns are (QW-17.2).
const NET_TIMINGS: usize = NET_GRAPH_SIZE[0];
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

/// A player's slot on the server, `cl.playernum`: its place in each frame's player states,
/// and one less than its entity's number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerNum(usize);

impl PlayerNum {
    /// The player in slot `slot`.
    #[must_use]
    pub const fn new(slot: usize) -> Self {
        Self(slot)
    }

    /// The slot, the player's place in `cl.players` and each frame's `playerstate`.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }

    /// The player's entity, `cl.playernum + 1`.
    #[must_use]
    pub const fn entity(self) -> usize {
        self.0.saturating_add(1)
    }
}

/// How far the client is through its connection and signon, `cls.state` (QW-14.2, QW-21.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// `ca_disconnected`: no link with a server; connecting asks for a challenge.
    Disconnected,
    /// `ca_demostart`: a demo opened, its first message not yet read (QW-26.5).
    DemoStart,
    /// `ca_connected`: connected, the serverdata not yet read.
    #[default]
    Connected,
    /// `ca_onserver`: the serverdata read, the lists and signon buffers coming.
    OnServer,
    /// `ca_active`: the first frame after the signon was read.
    Active,
}

impl Stage {
    /// `cls.state >= ca_connected`.
    #[must_use]
    pub const fn connected(self) -> bool {
        match self {
            Self::Disconnected | Self::DemoStart => false,
            Self::Connected | Self::OnServer | Self::Active => true,
        }
    }
}

/// One entity of a packet, `entity_state_t` (QW-14.12).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct EntityState {
    number: usize,
    modelindex: usize,
    frame: i32,
    colormap: i32,
    skin: i32,
    effects: i32,
    origin: Vec3,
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
        for (i, (axis, origin_bit, angle_bit)) in [
            (Axis::X, U_ORIGIN1, U_ANGLE1),
            (Axis::Y, U_ORIGIN2, U_ANGLE2),
            (Axis::Z, U_ORIGIN3, U_ANGLE3),
        ]
        .into_iter()
        .enumerate()
        {
            if bits & origin_bit != 0 {
                to.origin[axis] = r.coord();
            }
            if bits & angle_bit != 0
                && let Some(angle) = to.angles.get_mut(i)
            {
                *angle = r.angle();
            }
        }
        to
    }
}

/// A player in a frame, `player_state_t`: as `CL_ParsePlayerinfo` reads it (QW-14.12), and as
/// the prediction moves it (QW-14.14).
#[derive(Clone, Copy, Debug, PartialEq)]
struct PlayerState {
    /// `messagenum`, the `cl.parsecount` of the packet that held it.
    messagenum: u32,
    /// `state_time`, when its last move was valid.
    state_time: f64,
    /// `command`, its last command, for the prediction.
    command: MoveCmd,
    /// `waterjumptime`.
    waterjumptime: f32,
    /// `onground`, the physent it stands on, `None` for `-1`.
    onground: Option<usize>,
    /// `oldbuttons`.
    oldbuttons: u8,
    flags: i32,
    origin: Vec3,
    frame: i32,
    viewangles: [f32; 3],
    velocity: Vec3,
    modelindex: usize,
    skin: i32,
    effects: i32,
    weaponframe: i32,
}

impl Default for PlayerState {
    /// `memset`'s: every field 0, so on physent 0.
    fn default() -> Self {
        Self {
            messagenum: 0,
            state_time: 0.0,
            command: MoveCmd::default(),
            waterjumptime: 0.0,
            onground: Some(0),
            oldbuttons: 0,
            flags: 0,
            origin: Vec3::from([0.0; AXES]),
            frame: 0,
            viewangles: [0.0; AXES],
            velocity: Vec3::from([0.0; AXES]),
            modelindex: 0,
            skin: 0,
            effects: 0,
            weaponframe: 0,
        }
    }
}

/// When a frame's packet came back, `frame_t`'s `receivedtime` (QW-14.11).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reply {
    /// The time it was read, from `realtime`; 0 before any.
    At(f64),
    /// `-1`: sent, and no reply read.
    Waiting,
    /// `-2`: the server choked its reply.
    Choked,
}

/// Whether a frame's packet entities were read whole, `frame_t`'s `invalid` (QW-14.12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Entities {
    /// Read.
    #[default]
    Read,
    /// Passed over, `FlushEntityPacket`.
    Flushed,
}

/// `frame_t` (QW-14.10): one sequence's command, when it was sent and answered, and the
/// players and packet entities read for it.
#[derive(Clone, Debug, PartialEq)]
struct Frame {
    /// `cmd`, the command sent with the sequence.
    cmd: MoveCmd,
    /// `senttime`.
    senttime: f64,
    /// `delta_sequence`, the frame the server was asked to send its entities from; `None` for
    /// `-1`.
    delta_sequence: Option<u32>,
    /// `receivedtime`.
    reply: Reply,
    /// `invalid`.
    entities: Entities,
    /// `playerstate`, each player's.
    playerstate: Vec<PlayerState>,
    /// `packet_entities`.
    packet_entities: Vec<EntityState>,
}

impl Default for Frame {
    /// `CL_ClearState`'s `memset`.
    fn default() -> Self {
        Self {
            cmd: MoveCmd::default(),
            senttime: 0.0,
            delta_sequence: Some(0),
            reply: Reply::At(0.0),
            entities: Entities::Read,
            playerstate: vec![PlayerState::default(); MAX_CLIENTS],
            packet_entities: Vec::new(),
        }
    }
}

/// `struct predicted_player` (QW-14.15): where a player of the latest packet is, for the
/// players' boxes the prediction clips against.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PredictedPlayer {
    /// `active`: present in the latest packet with a model.
    active: Presence,
    flags: i32,
    /// `origin`, predicted.
    origin: Vec3,
}

/// Whether a player is in the latest packet with a model, `predicted_player`'s `active`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Presence {
    /// Not in it, or with no model.
    #[default]
    Absent,
    /// In it.
    Present,
}

/// A player's details, `player_info_t` (QW-14.4).
#[derive(Clone, Debug, PartialEq)]
struct PlayerInfo {
    userid: i32,
    userinfo: InfoString,
    ping: i32,
    pl: i32,
    entertime: f32,
    /// `topcolor` and `bottomcolor`, `atoi` of the userinfo's (QW-25.6).
    topcolor: i32,
    bottomcolor: i32,
    /// `sc->skin`, its place in `skin.c`'s cache, `None` for none (QW-25.2).
    skin: Option<usize>,
    /// `_topcolor` and `_bottomcolor`: the colours its texture was last made in (QW-25.6).
    translated: [i32; 2],
}

impl PlayerInfo {
    /// `player->spectator`: a spectator when its userinfo's `*spectator` is not empty
    /// (`CL_ProcessUserInfo`, QW-14.4).
    fn role(&self) -> Role {
        if self.userinfo.value_for_key(b"*spectator").is_empty() {
            Role::Player
        } else {
            Role::Spectator
        }
    }
}

impl Default for PlayerInfo {
    fn default() -> Self {
        Self {
            userid: 0,
            userinfo: InfoString::new(MAX_INFO_STRING),
            ping: 0,
            pl: 0,
            entertime: 0.0,
            topcolor: 0,
            bottomcolor: 0,
            skin: None,
            translated: [0; 2],
        }
    }
}

/// A nail, `projectile_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Projectile {
    origin: Vec3,
    angles: [f32; 3],
}

/// A rocket's explosion sprite, `explosion_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Explosion {
    origin: Vec3,
    start: f32,
}

/// What a QuakeWorld client keeps beside the client's state (QW-14).
#[derive(Clone, Debug)]
pub struct QuakeWorld {
    /// The map's `checksum2`, which `prespawn` sends (QW-13.8): the host loads the map the
    /// client would.
    map_check: u32,
    /// `cls.qport`, which every packet it sends carries (QW-21.1).
    qport: u16,
    stage: Stage,
    /// `cl.servercount`.
    servercount: i32,
    /// `cl.playernum`.
    playernum: PlayerNum,
    role: Role,
    sound_names: Vec<String>,
    model_names: Vec<String>,
    baselines: Vec<Baseline>,
    /// `cls.netchan`, the client's end of the connection (QW-14.9).
    netchan: Netchan,
    /// `cl.frames`, indexed by sequence `& UPDATE_MASK`.
    frames: Vec<Frame>,
    /// `cl.parsecount`, the client's sequence the last packet read answered.
    parsecount: u32,
    /// `parsecounttime`, when that sequence was sent.
    parsecounttime: f64,
    /// `cl.validsequence`: the sequence whose packet entities were last read whole, 0 for
    /// none.
    validsequence: u32,
    /// `cl.movemessages`, the commands made this level (QW-14.10).
    movemessages: u32,
    /// `cls.latency`.
    latency: f64,
    /// `realtime`, the client's clock (QW-14.9).
    realtime: f64,
    /// `oldrealtime`, when its last frame ran.
    oldrealtime: f64,
    /// `packet_latency`, `CL_CalcNet`'s record of the last `NET_TIMINGS` sequences.
    packet_latency: Vec<i32>,
    /// The move the input made for the next command, `CL_BaseMove`'s, with the impulse not
    /// yet sent.
    pending: qs_sim::UserCmd,
    /// The packets the client sent this frame, for the host to carry.
    sent: Vec<Vec<u8>>,
    /// `cl.simorg`, the predicted origin.
    simorg: Vec3,
    /// `cl.simvel`.
    simvel: Vec3,
    /// `cl.simangles`: `cl.viewangles` as the prediction found them, or the intermission's.
    simangles: [f32; 3],
    /// What `pmove.c`'s globals keep from one move to the next.
    pmove: PmoveGlobals,
    /// `pmove.physents` as `CL_SetSolidEntities` left them, the world first.
    physents: Vec<PhysEnt>,
    /// `predicted_players`.
    predicted: Vec<PredictedPlayer>,
    /// The hulls of the level's brush models, `cl.model_precache[...]->hulls`, the host's to
    /// give.
    collision: Option<Collision>,
    /// The client's settings.
    settings: QuakeWorldSettings,
    /// Where each packet entity was drawn last frame, `cl_oldvisedicts`' keys and origins.
    old_origins: Vec<(usize, Vec3)>,
    /// The entity slots this frame links, `cl_visedicts`: `CL_EmitEntities` starts the list
    /// empty, so a slot not linked again is not drawn.
    linked: Vec<usize>,
    /// The flags the players carry this frame, `CL_AddFlagModels`' entities.
    flags: Vec<SceneEntity>,
    players: Vec<PlayerInfo>,
    projectiles: Vec<Projectile>,
    explosions: Vec<Option<Explosion>>,
    /// `cl.serverinfo`.
    serverinfo: InfoString,
    /// `movevars` from the serverdata, `svc_maxspeed` and `svc_entgravity`, which the
    /// prediction reads.
    movevars: MoveVars,
    /// `cl.punchangle`.
    punch: f32,
    /// `cl.completed_time`, the int `realtime` the intermission or finale began (QW-16.6).
    completed_time: i32,
    /// What the scoreboard keeps between frames (QW-16.7).
    board: Board,
    /// `upload_data` and `upload_pos`, the upload being sent, `None` for none (QW-18.6).
    upload: Option<upload::Upload>,
    /// The spectator camera, `cl_cam.c`'s statics (QW-19.1).
    cam: cam::Cam,
    /// The out-of-band state of `cls`, connecting and after (QW-21.10).
    link: connectionless::Connecting,
    /// `cls`'s download (QW-24.1).
    download: download::Download,
    /// The client's game directory and files (QW-24.6).
    gamedir: download::GameDir,
    /// `skin.c`'s cache and `allskins` (QW-25.1).
    skins: skin::Skins,
    /// Each player's texture, `playertextures + i`, as `R_TranslatePlayerSkin` last made it
    /// (QW-25.6).
    textures: Vec<Option<PlayerTexture>>,
    /// The client's settings that are text: `baseskin` (QW-25.2).
    baseskin: Vec<u8>,
    /// The textures made so far, which numbers the next (QW-25.6).
    uploads: u32,
    /// `cls`'s demo being recorded or played (QW-26).
    demos: demo::Demos,
    /// The model of the server's list that could not be loaded, which disconnected the client
    /// (QW-14.2), until it next connects.
    missing_model: Option<String>,
}

impl QuakeWorld {
    /// The players and the entities of the packet last read (AGPLAY-2.6): each player of
    /// `cl.frames[cl.parsecount]` whose state that packet held, numbered from 1, and its packet
    /// entities.
    pub(in crate::client) fn sent_entities(&self) -> Vec<SentEntity> {
        let Some(frame) = self.frame(self.parsecount) else {
            return Vec::new();
        };
        let players = (1..)
            .zip(&frame.playerstate)
            .filter(|(_, state)| state.messagenum == self.parsecount && state.modelindex != 0)
            .map(|(number, state)| SentEntity {
                number,
                origin: state.origin,
                model: ModelIndex::new(state.modelindex),
                frame: state.frame,
            });
        let entities = frame.packet_entities.iter().map(|state| SentEntity {
            number: state.number,
            origin: state.origin,
            model: ModelIndex::new(state.modelindex),
            frame: state.frame,
        });
        players.chain(entities).collect()
    }

    /// A client that has read nothing, for a map whose `checksum2` is `map_check`, with
    /// `qport` its `cls.qport` (QW-21.1).
    fn new(map_check: u32, qport: u16) -> Self {
        Self {
            map_check,
            qport,
            stage: Stage::Connected,
            servercount: 0,
            playernum: PlayerNum::default(),
            role: Role::Player,
            sound_names: Vec::new(),
            model_names: Vec::new(),
            baselines: vec![Baseline::default(); QW_MAX_EDICTS],
            // `memset`'s channel, to no address, until the server's connection.
            netchan: Netchan::setup(
                Side::Client {
                    qport: i32::from(qport),
                },
                NetAdr::default(),
                0.0,
            ),
            frames: vec![Frame::default(); UPDATE_BACKUP],
            parsecount: 0,
            parsecounttime: 0.0,
            validsequence: 0,
            movemessages: 0,
            latency: 0.0,
            realtime: 0.0,
            oldrealtime: 0.0,
            packet_latency: vec![0; NET_TIMINGS],
            pending: qs_sim::UserCmd::default(),
            sent: Vec::new(),
            simorg: Vec3::from([0.0; AXES]),
            simvel: Vec3::from([0.0; AXES]),
            simangles: [0.0; AXES],
            pmove: PmoveGlobals::default(),
            physents: Vec::new(),
            predicted: vec![PredictedPlayer::default(); MAX_CLIENTS],
            collision: None,
            settings: QuakeWorldSettings::default(),
            old_origins: Vec::new(),
            linked: Vec::new(),
            flags: Vec::new(),
            players: vec![PlayerInfo::default(); MAX_CLIENTS],
            projectiles: Vec::new(),
            explosions: vec![None; MAX_EXPLOSIONS],
            serverinfo: InfoString::new(MAX_SERVERINFO_STRING),
            movevars: MoveVars::default(),
            punch: 0.0,
            completed_time: 0,
            board: Board::default(),
            upload: None,
            cam: cam::Cam::default(),
            link: connectionless::Connecting::default(),
            download: download::Download::default(),
            gamedir: download::GameDir::default(),
            skins: skin::Skins::default(),
            textures: vec![None; MAX_CLIENTS],
            baseskin: skin::BASESKIN.to_vec(),
            uploads: 0,
            demos: demo::Demos::default(),
            missing_model: None,
        }
    }

    /// `cl.simorg`, the predicted origin (QW-14.14).
    pub(super) const fn simorg(&self) -> Vec3 {
        self.simorg
    }

    /// `CL_ClearState`: `cl` cleared, the models' hulls with it, and what is not `cl`'s kept:
    /// the map's checksum, how far the signon is, the connection, its latency and clock
    /// (`cls`), the net timings, the move being made, the packets to send, what `pmove.c`'s
    /// globals hold, the settings, the upload, `cl_parse.c`'s own, the camera, `cl_cam.c`'s,
    /// `cls`'s out-of-band state, the download and the game directory, `skin.c`'s cache, the
    /// players' textures and the base skin.
    fn cleared(&mut self) -> Self {
        Self {
            stage: self.stage,
            netchan: self.netchan.clone(),
            latency: self.latency,
            realtime: self.realtime,
            oldrealtime: self.oldrealtime,
            packet_latency: core::mem::take(&mut self.packet_latency),
            pending: self.pending,
            sent: core::mem::take(&mut self.sent),
            pmove: self.pmove,
            settings: self.settings,
            board: self.board.cleared(),
            upload: self.upload.take(),
            cam: self.cam,
            link: core::mem::take(&mut self.link),
            download: core::mem::take(&mut self.download),
            gamedir: self.gamedir.clone(),
            skins: core::mem::take(&mut self.skins),
            textures: core::mem::take(&mut self.textures),
            baseskin: core::mem::take(&mut self.baseskin),
            uploads: self.uploads,
            demos: core::mem::take(&mut self.demos),
            ..Self::new(self.map_check, self.qport)
        }
    }

    /// The map's `checksum2` it sends with `prespawn`.
    #[must_use]
    pub const fn map_check(&self) -> u32 {
        self.map_check
    }

    /// `cls.qport` (QW-21.1).
    #[must_use]
    pub const fn qport(&self) -> u16 {
        self.qport
    }

    /// The model of the server's list that could not be loaded, which disconnected it
    /// (QW-14.2), until it next connects.
    pub(crate) fn missing_model(&self) -> Option<&str> {
        self.missing_model.as_deref()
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
    pub const fn playernum(&self) -> PlayerNum {
        self.playernum
    }

    /// The `clc_stringcmd` that asks for `list` from `n`: `soundlist %i %i` or `modellist`.
    fn list_command(&self, list: &str, n: i32) -> Event {
        Event::ServerCommand(format!("{list} {} {n}", self.servercount).into_bytes())
    }

    /// `cls.netchan.outgoing_sequence - cls.netchan.incoming_acknowledged`, the sequences
    /// sent the server has not answered (VIEW-7.4).
    pub(in crate::client) const fn unacknowledged(&self) -> u32 {
        self.netchan
            .outgoing()
            .wrapping_sub(self.netchan.acknowledged())
    }

    /// The frame of sequence `sequence`, `cl.frames[sequence & UPDATE_MASK]`.
    fn frame(&self, sequence: u32) -> Option<&Frame> {
        self.frames.get(frame_index(sequence))
    }

    /// The frame of sequence `sequence`, to write.
    fn frame_mut(&mut self, sequence: u32) -> Option<&mut Frame> {
        self.frames.get_mut(frame_index(sequence))
    }

    /// `CL_ParseClientdata` (QW-14.11): the packet answers the client's sequence the server
    /// acknowledged, `cl.parsecount = i;`, read now, `frame->receivedtime = realtime;`; the
    /// latency drifts toward what it took, down at once and up a millisecond a packet,
    /// unless it is below 0 or above a second.
    fn parse_clientdata(&mut self) {
        let realtime = self.realtime;
        self.parsecount = self.netchan.acknowledged();
        let Some(frame) = self.frames.get_mut(frame_index(self.parsecount)) else {
            return;
        };
        self.parsecounttime = frame.senttime;
        frame.reply = Reply::At(realtime);
        // `float latency;`
        let latency = f64::from(double_to_float(realtime - frame.senttime));
        if (0.0..=1.0).contains(&latency) {
            if latency < self.latency {
                self.latency = latency;
            } else {
                // "drift up, so correction are needed"
                self.latency += LATENCY_DRIFT;
            }
        }
    }

    /// `svc_chokecount` (QW-14.11): the `count` frames before the one acknowledged were choked,
    /// `cl.frames[ (cls.netchan.incoming_acknowledged-1-j)&UPDATE_MASK ].receivedtime = -2;`.
    fn mark_choked(&mut self, count: i32) {
        let acknowledged = self.netchan.acknowledged();
        for j in 0..u32::try_from(count).unwrap_or(0) {
            let sequence = acknowledged.wrapping_sub(1).wrapping_sub(j);
            if let Some(frame) = self.frame_mut(sequence) {
                frame.reply = Reply::Choked;
            }
        }
    }

    /// `FlushEntityPacket` (QW-14.12): "can't render a frame", `cl.validsequence = 0;`, the
    /// packet's frame marked invalid, and its entities read to the short 0 and passed over.
    fn flush_entity_packet(&mut self, r: &mut Reader<'_>) -> Result<(), ParseError> {
        self.validsequence = 0;
        let incoming = self.netchan.incoming();
        if let Some(frame) = self.frame_mut(incoming) {
            frame.entities = Entities::Flushed;
        }
        loop {
            let word = r.short() & SHORT_BITS;
            if r.bad() {
                // "something didn't parse right..."
                return Err(ParseError::BadMessage);
            }
            if word == 0 {
                return Ok(());
            }
            let _passed = EntityState::read_delta(EntityState::default(), word, r);
        }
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
/// `UPDATE_BACKUP-1`: a frame this many sequences old, or older, is not used.
const UPDATE_BACKUP_LIMIT: u32 = 63;
/// `oldnum = ... 9999`: the number past the old frame's last entity.
const NO_OLD_ENTITY: usize = 9999;
/// `cls.latency += 0.001;`.
const LATENCY_DRIFT: f64 = 0.001;
/// `msec*0.001`, a millisecond in seconds.
const MSEC: f64 = 0.001;

/// Whether `svc_packetentities` or `svc_deltapacketentities` was read, `CL_ParsePacketEntities`'
/// `delta`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Update {
    /// `svc_packetentities`, every entity.
    Full,
    /// `svc_deltapacketentities`, the differences from an earlier frame.
    Delta,
}

/// `later - earlier >= UPDATE_BACKUP-1`: `earlier`'s frame is too old to use. id's sequences
/// are `int`s and the two may count different ends' packets, so `earlier` past `later` is a
/// negative difference, never too old.
fn too_old(later: u32, earlier: u32) -> bool {
    i64::from(later).saturating_sub(i64::from(earlier)) >= i64::from(UPDATE_BACKUP_LIMIT)
}

/// `sequence & UPDATE_MASK`, a frame's place.
fn frame_index(sequence: u32) -> usize {
    usize::try_from(sequence & UPDATE_MASK).unwrap_or(0)
}

/// What QuakeWorld's `V_CalcRefdef` builds the view from (VIEW-5.1): the predicted player,
/// `cl.simorg`, `cl.simangles` and `cl.simvel`, and the drift's `forwardmove` (VIEW-5.3).
#[derive(Clone, Copy, Debug)]
pub(super) struct SimulatedView {
    /// The own player's body and role, and the ground the last move left.
    pub(super) view: QuakeWorldView,
    /// `cl.simorg`.
    pub(super) origin: Vec3,
    /// `cl.simangles`, its roll zeroed.
    pub(super) angles: [f32; 3],
    /// `cl.simvel`.
    pub(super) velocity: Vec3,
    /// The last command sent's `forwardmove`.
    pub(super) forwardmove: f32,
}

impl Client {
    /// A QuakeWorld client (QW-14) that has read nothing, playing `game` on a map whose
    /// `checksum2` is `map_check`, with `qport` its `cls.qport` (QW-21.1): it is connected, and
    /// waits for the serverdata.
    #[must_use]
    pub fn quake_world(game: super::MissionPacks, map_check: u32, qport: u16) -> Self {
        let mut client = Self::new(game);
        client.state = GameState::QuakeWorld(Box::new(QuakeWorld::new(map_check, qport)));
        client
    }

    /// The `checksum2` of the map the server goes on to, which a QuakeWorld client kept over
    /// the level change sends with its next `prespawn` (QW-22.6): id's client reads it from
    /// the map it loads, `cl.worldmodel->checksum2`, and the host, which reads the map, gives
    /// it. Nothing for a client of Quake's protocol.
    pub fn set_map_check(&mut self, map_check: u32) {
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            qw.map_check = map_check;
        }
    }

    /// `CL_ParseServerMessage` (QW-14.9): the projectiles of the last message dropped,
    /// `CL_ParseClientdata` (QW-14.11), then each message of the packet until its end; a read
    /// past the end, or a byte that names no message, ends the connection. Then
    /// `CL_SetSolidEntities` (QW-14.13).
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
        let qw = self.qw_reading()?;
        qw.projectiles.clear();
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
                    let slot = usize::try_from(i)
                        .ok()
                        .and_then(|i| self.level.lightstyles.get_mut(i))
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
                    qw.completed_time = double_to_int(qw.realtime);
                    let origin = r.coords();
                    let angles = [r.angle(), r.angle(), r.angle()];
                    // "`cl.simorg[i] = MSG_ReadCoord ();`", "`cl.simangles[i] = MSG_ReadAngle
                    // ();`", "`VectorCopy (vec3_origin, cl.simvel);`" (VIEW-5.1).
                    qw.simorg = origin;
                    qw.simangles = angles;
                    qw.simvel = Vec3::from([0.0; AXES]);
                }
                SVC_FINALE => {
                    self.level.intermission = INTERMISSION_FINALE;
                    let qw = self.qw_reading()?;
                    qw.completed_time = double_to_int(qw.realtime);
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
                }
                SVC_DOWNLOAD => self.parse_download(&mut r, models, events)?,
                SVC_PLAYERINFO => self.parse_playerinfo(&mut r)?,
                SVC_NAILS => self.parse_projectiles(&mut r),
                SVC_CHOKECOUNT => {
                    // "some preceding packets were choked" (QW-14.11).
                    let choked = r.byte();
                    self.qw_reading()?.mark_choked(choked);
                }
                SVC_MODELLIST => self.parse_modellist(&mut r, models, events)?,
                SVC_SOUNDLIST => self.parse_soundlist(&mut r, models, events)?,
                SVC_PACKETENTITIES => self.parse_packet_entities(&mut r, Update::Full)?,
                SVC_DELTAPACKETENTITIES => self.parse_packet_entities(&mut r, Update::Delta)?,
                SVC_MAXSPEED => self.qw_reading()?.movevars.maxspeed = r.float(),
                SVC_ENTGRAVITY => self.qw_reading()?.movevars.entgravity = r.float(),
                SVC_SETPAUSE => {
                    self.level.paused = r.byte() != 0;
                    events.push(Event::Pause(self.level.paused));
                }
                other => return Err(ParseError::Illegible(i32::from(other))),
            }
        }
        if r.bad() {
            return Err(ParseError::BadMessage);
        }
        self.qw_reading()?.set_solid_entities();
        self.run_stuffed(&stuffed, models, events);
        Ok(())
    }

    /// The client's QuakeWorld state, which a client reading QuakeWorld's messages has; `None`
    /// for another game's client, which is never given one.
    fn qw_mut(&mut self) -> Option<&mut QuakeWorld> {
        match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
    }

    /// [`Self::qw_mut`] for a reader of QuakeWorld's messages.
    ///
    /// # Errors
    ///
    /// [`ParseError::NotQuakeWorld`] for another game's client.
    fn qw_reading(&mut self) -> Result<&mut QuakeWorld, ParseError> {
        self.qw_mut().ok_or(ParseError::NotQuakeWorld)
    }

    /// Player `i`'s details: `if (i >= MAX_CLIENTS) Host_EndGame (...)`.
    fn player_mut(&mut self, i: i32) -> Result<&mut PlayerInfo, ParseError> {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.qw_mut()?.players.get_mut(i))
            .ok_or(ParseError::Scoreboard(i))
    }

    /// Player `i`'s score, as the status bar draws it.
    fn score_quakeworld(&mut self, i: i32) -> Result<&mut Score, ParseError> {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.level.scores.get_mut(i))
            .ok_or(ParseError::Scoreboard(i))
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
        };
        let playernum = PlayerNum(usize::try_from(playernum).unwrap_or(0));
        self.level.viewentity = playernum.entity();
        let qw = self.qw_reading()?;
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
        name.extend_from_slice(&self.level.name);
        name.push(b'\n');
        events.push(Event::Print(name));
        events.push(self.qw_reading()?.list_command("soundlist", 0));
        Ok(())
    }

    /// `CL_ParseSoundlist` (QW-14.2): the names from the count the message starts at, then
    /// the next part asked for, or with the list whole `Sound_NextDownload` from its start
    /// (QW-24.3).
    fn parse_soundlist(
        &mut self,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let names = Self::read_list(r)?;
        let qw = self.qw_reading()?;
        qw.sound_names.extend(names);
        let n = r.byte();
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
    fn parse_modellist(
        &mut self,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let names = Self::read_list(r)?;
        self.qw_reading()?.model_names.extend(names);
        let n = r.byte();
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
    fn finish_model_list(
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
        .map_or_default(|qw| (qw.simorg, qw.simangles));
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

    /// What QuakeWorld's `V_RenderView` reads (VIEW-5.1 to VIEW-5.3): the own player's body in
    /// the frame read last, `view_message`, whether it watches, the ground the last player
    /// move left, `cl.simangles` with its roll zeroed, "`cl.simangles[ROLL] = 0; // FIXME @@@`",
    /// and the last command sent's `forwardmove`, which the drift reads; the eye is `cl.simorg`,
    /// never the view entity, which has no model before a mod gives the player one.
    pub(super) fn quakeworld_view(&mut self) -> Option<SimulatedView> {
        let qw = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }?;
        qw.simangles[2] = 0.0;
        let flags = qw
            .frame(qw.netchan.incoming())
            .and_then(|f| f.playerstate.get(qw.playernum.index()))
            .map_or(0, |state| state.flags);
        let body = if flags & PF_GIB != 0 {
            Body::Gibbed
        } else if flags & PF_DEAD != 0 {
            Body::Dead
        } else {
            Body::Alive
        };
        let moved = match qw.pmove.onground() {
            Some(_) => Footing::OnGround,
            None => Footing::InAir,
        };
        let forwardmove = qw
            .frame(qw.netchan.outgoing().wrapping_sub(1))
            .and_then(|f| f.cmd.moves.first().copied())
            .map_or(0.0, f32::from);
        let view = QuakeWorldView {
            body,
            role: qw.role,
            moved,
        };
        Some(SimulatedView {
            view,
            origin: qw.simorg,
            angles: qw.simangles,
            velocity: qw.simvel,
            forwardmove,
        })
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
        if self.qw_reading()?.stage == Stage::Active {
            let _found = self.skin_find(i, models, events);
        }
        self.translate_player_skin(i, models, events);
        Ok(())
    }

    /// `CL_ParsePlayerinfo` (QW-14.12): player `num`'s state in the frame of `cl.parsecount`,
    /// its fields as its flags name them, the time its move was valid and its last command;
    /// a number past `MAX_CLIENTS` stops the client.
    fn parse_playerinfo(&mut self, r: &mut Reader<'_>) -> Result<(), ParseError> {
        let num = r.byte();
        let flags = r.short();
        let origin = r.coords();
        let frame = r.byte();
        let (parsecount, parsecounttime) = {
            let qw = self.qw_reading()?;
            (qw.parsecount, qw.parsecounttime)
        };
        // "the other player's last move was likely some time before the packet was sent out,
        // so accurately track the exact time it was valid at"
        let state_time = if flags & PF_MSEC == 0 {
            parsecounttime
        } else {
            parsecounttime - f64::from(r.byte()) * MSEC
        };
        let slot = usize::try_from(num)
            .ok()
            .filter(|&n| n < MAX_CLIENTS)
            .ok_or(ParseError::Scoreboard(num))?;
        let qw = self.qw_reading()?;
        let earlier = qw
            .frame(parsecount)
            .and_then(|f| f.playerstate.get(slot))
            .copied()
            .unwrap_or_default();
        let command = if flags & PF_COMMAND == 0 {
            earlier.command
        } else {
            r.delta_usercmd()
        };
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
        let qw = self.qw_reading()?;
        if let Some(state) = qw
            .frame_mut(parsecount)
            .and_then(|f| f.playerstate.get_mut(slot))
        {
            *state = PlayerState {
                messagenum: parsecount,
                state_time,
                command,
                flags,
                origin,
                frame,
                viewangles: command.angles,
                velocity: Vec3::from(velocity),
                modelindex,
                skin,
                effects,
                weaponframe,
                ..earlier
            };
        }
        Ok(())
    }

    /// The precache index of the server's model `name`, 0 when it has none (`cl_playerindex`
    /// and `cl_spikeindex` are -1 then, which draws nothing).
    fn model_index(&self, name: &str) -> usize {
        match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .and_then(|qw| qw.model_names.iter().position(|n| n == name))
        .map_or(0, |i| i.saturating_add(1))
    }

    /// `CL_ParsePacketEntities (delta)` (QW-14.12): the frame of the packet's sequence
    /// read whole, or as differences from the frame the client asked for, each entity from its
    /// baseline, from the old frame's or copied from it, to the short 0 that ends them.
    /// `FlushEntityPacket` passes over the rest of a full update with an old entity's copy or a
    /// removal in it, and of a delta from a frame too old to use; more than
    /// `MAX_PACKET_ENTITIES` ends the connection.
    fn parse_packet_entities(
        &mut self,
        r: &mut Reader<'_>,
        update: Update,
    ) -> Result<(), ParseError> {
        let qw = self.qw_reading()?;
        let newpacket = qw.netchan.incoming();
        if let Some(frame) = qw.frame_mut(newpacket) {
            frame.entities = Entities::Read;
        }
        let oldpacket = match update {
            Update::Delta => {
                // The sequence the server deltas from; a mismatch is only `Con_DPrintf
                // ("WARNING: from mismatch\n");`.
                let _from = r.byte();
                qw.frame(newpacket).and_then(|f| f.delta_sequence)
            }
            Update::Full => None,
        };
        let full = oldpacket.is_none();
        let old = match oldpacket {
            Some(oldpacket) => {
                if too_old(qw.netchan.outgoing(), oldpacket) {
                    // "we can't use this, it is too old"
                    return qw.flush_entity_packet(r);
                }
                qw.validsequence = newpacket;
                qw.frame(oldpacket)
                    .map_or_default(|f| f.packet_entities.clone())
            }
            // "this is a full update that we can start delta compressing from now"
            None => {
                qw.validsequence = newpacket;
                Vec::new()
            }
        };
        let mut entities = Vec::new();
        let mut oldindex = 0;
        let push = |entities: &mut Vec<EntityState>, state: EntityState| {
            if entities.len() >= MAX_PACKET_ENTITIES {
                return Err(ParseError::PacketEntities);
            }
            entities.push(state);
            Ok(())
        };
        loop {
            let word = r.short() & SHORT_BITS;
            if r.bad() {
                return Err(ParseError::BadMessage);
            }
            if word == 0 {
                // "copy all the rest of the entities from the old packet"
                for state in old.iter().skip(oldindex) {
                    push(&mut entities, *state)?;
                }
                break;
            }
            let newnum = usize::try_from(word & U_NUMBER_MASK).unwrap_or(0);
            let oldnum = |at: usize| old.get(at).map_or(NO_OLD_ENTITY, |e| e.number);
            while newnum > oldnum(oldindex) {
                if full {
                    // "WARNING: oldcopy on full update"
                    return qw.flush_entity_packet(r);
                }
                // "copy one of the old entities over to the new packet unchanged"
                if let Some(state) = old.get(oldindex) {
                    push(&mut entities, *state)?;
                }
                oldindex = oldindex.saturating_add(1);
            }
            if newnum < oldnum(oldindex) {
                // "new from baseline"
                if word & U_REMOVE != 0 {
                    if full {
                        qw.validsequence = 0;
                        // "WARNING: U_REMOVE on full update"
                        return qw.flush_entity_packet(r);
                    }
                    continue;
                }
                let base = qw.baselines.get(newnum).copied().unwrap_or_default();
                let state =
                    EntityState::read_delta(EntityState::of_baseline(newnum, &base), word, r);
                push(&mut entities, state)?;
                continue;
            }
            // `newnum == oldnum`: "delta from previous"
            if full {
                // "WARNING: delta on full update", and the packet read on.
                qw.validsequence = 0;
            }
            if word & U_REMOVE != 0 {
                oldindex = oldindex.saturating_add(1);
                continue;
            }
            let from = old.get(oldindex).copied().unwrap_or_default();
            push(&mut entities, EntityState::read_delta(from, word, r))?;
            oldindex = oldindex.saturating_add(1);
        }
        if let Some(frame) = qw.frame_mut(newpacket) {
            frame.packet_entities = entities;
        }
        Ok(())
    }

    /// `CL_ParseProjectiles` (QW-14.12): each nail's six bytes, 12 bits per coordinate of 2
    /// units from -4096, a pitch of 16 steps and a yaw of 256; past `MAX_PROJECTILES` the
    /// rest are read and dropped.
    fn parse_projectiles(&mut self, r: &mut Reader<'_>) {
        let count = r.byte();
        for _ in 0..count {
            let mut bits = [0_i32; NAIL_BYTES];
            for byte in &mut bits {
                *byte = r.byte();
            }
            let Some(qw) = self.qw_mut() else {
                continue;
            };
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
                origin: Vec3::from(origin),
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
        let time = self.clock.time;
        match u8::try_from(kind) {
            Ok(TE_GUNSHOT | TE_BLOOD) => {
                let count = r.byte();
                let pos = r.coords();
                let color = if kind == i32::from(TE_GUNSHOT) {
                    GUNSHOT_COLOR
                } else {
                    BLOOD_COLOR
                };
                self.particles.run_effect(
                    rand,
                    time,
                    pos,
                    Vec3::from([0.0; AXES]),
                    color,
                    SHOT_PARTICLES.wrapping_mul(count),
                );
            }
            Ok(TE_LIGHTNINGBLOOD) => {
                let pos = r.coords();
                let (color, count) = LIGHTNING_BLOOD;
                self.particles
                    .run_effect(rand, time, pos, Vec3::from([0.0; AXES]), color, count);
            }
            Ok(TE_EXPLOSION) => {
                let before = r.clone();
                self.temp_entity(kind, r, rand, events)?;
                let mut again = before;
                let origin = [again.coord(), again.coord(), again.coord()];
                self.alloc_explosion(Vec3::from(origin));
            }
            _ => self.temp_entity(kind, r, rand, events)?,
        }
        Ok(())
    }

    /// `CL_AllocExplosion`: a free slot, else the one that started first.
    fn alloc_explosion(&mut self, origin: Vec3) {
        let time = self.clock.time;
        let Some(qw) = self.qw_mut() else {
            return;
        };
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
        // `pl = &cl.frames[parsecountmod].playerstate[i-1];`
        let state = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .and_then(|qw| qw.frame(qw.parsecount))
        .and_then(|f| f.playerstate.get(player).copied())
        .unwrap_or_default();
        let (forward, _, _) = angle_vectors(state.viewangles);
        let jitter = rand.rand() & FLASH_JITTER;
        let time = self.clock.time;
        let dl = self.lights.alloc(i, self.clock.time);
        dl.origin = state.origin.scaled_add(FLASH_AHEAD, forward);
        dl.radius = FLASH_RADIUS + f32::from(i16::try_from(jitter).unwrap_or(0));
        dl.minlight = FLASH_MINLIGHT;
        dl.die = time + FLASH_TIME;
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
                        qw.stage = Stage::Connected;
                    }
                    events.push(Event::Print(b"\nChanging map...\n".to_vec()));
                }
                b"reconnect" if self.qw_mut().is_some_and(|qw| qw.download.is_open()) => {}
                b"reconnect" => self.reconnect_quake_world(events),
                _ => self.run_stuffed_line(line, &words, Dialect::QuakeWorld, events),
            }
        }
    }

    /// The view from the client's own player (QW-14.14): `cl.simvel`, `view_message`'s weapon
    /// frame, and its footing, `view_message->onground`; its flags give the view's height
    /// (VIEW-5.1).
    fn place_view(&mut self, state: &PlayerState) {
        let simvel = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .map_or(Vec3::ZERO, |qw| qw.simvel);
        if self.level.intermission == 0 {
            self.player.mvelocity = [simvel; 2];
        }
        self.player.stats[stat::WEAPONFRAME] = state.weaponframe;
        self.player.onground = match state.onground {
            Some(_) => Footing::OnGround,
            None => Footing::InAir,
        };
    }

    /// Entity slot `n` at `state`, updated in the latest message and drawn where it is.
    fn place_entity(&mut self, n: usize, state: &EntityState) {
        let Ok(n) = self.entity_num(i32::try_from(n).unwrap_or(-1)) else {
            return;
        };
        let time = self.clock.messages[0];
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            qw.linked.push(n);
        }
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

    /// The frame's QuakeWorld work after the relink (QW-14.12, QW-14.6): the nails and the
    /// explosion sprites drawn, and the punch angle dropped, `DropPunchAngle`.
    pub(super) fn finish_quakeworld(&mut self) {
        if match &self.state {
            GameState::QuakeWorld(_) => false,
            GameState::Quake | GameState::Hexen2(_) => true,
        } {
            return;
        }
        let time = self.clock.time;
        let frametime = self.clock.time - self.clock.old_time;
        let spikeindex = self.model_index(SPIKE_MODEL);
        let explosion = self
            .level
            .model_names
            .iter()
            .rposition(|name| name == EXPLOSION_SPRITE)
            .unwrap_or(0);
        let frames = self
            .level
            .models
            .get(explosion)
            .and_then(Option::as_ref)
            .map_or(0, |info| match info.kind {
                ModelKind::Sprite { frames } => frames,
                ModelKind::Alias { .. } | ModelKind::Brush => 0,
            });
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return;
        };
        // `DropPunchAngle`, which `V_RenderView` runs before `V_CalcRefdef` reads the punch:
        // `cl.punchangle -= 10*host_frametime; if (cl.punchangle < 0) cl.punchangle = 0;`, so
        // a kick, which is negative, is gone before it is drawn (QW-14.14).
        qw.punch = (qw.punch - PUNCH_RETURN * frametime).max(0.0);
        self.player.punchangle = [qw.punch, 0.0, 0.0];
        let mut drawn = core::mem::take(&mut qw.flags);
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
            if self.drawn.entities.len() >= self.limits.visedicts {
                break;
            }
            self.drawn.entities.push(entity);
        }
    }
}

/// A drawn entity with no slot of its own: a nail or an explosion's sprite.
fn scene_entity(model: usize, origin: Vec3, angles: [f32; 3], frame: i32) -> SceneEntity {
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
        looks: None,
    }
}

impl Reader<'_> {
    /// `MSG_ReadDeltaUsercmd (&nullcmd, &state->command)`: the bits, each angle that differs
    /// as 16 bits, the moves as shorts, the buttons and impulse as bytes, then `msec`.
    fn delta_usercmd(&mut self) -> MoveCmd {
        let bits = self.byte();
        let mut cmd = MoveCmd::default();
        for (angle, bit) in cmd.angles.iter_mut().zip(CM_ANGLES) {
            if bits & i32::from(bit) != 0 {
                *angle = self.angle16();
            }
        }
        for (axis, bit) in cmd.moves.iter_mut().zip(CM_MOVES) {
            if bits & i32::from(bit) != 0 {
                let [low, high, ..] = self.short().to_le_bytes();
                *axis = i16::from_le_bytes([low, high]);
            }
        }
        let byte = |r: &mut Self| {
            let [low, ..] = r.byte().to_le_bytes();
            low
        };
        if bits & i32::from(CM_BUTTONS) != 0 {
            cmd.buttons = byte(self);
        }
        if bits & i32::from(CM_IMPULSE) != 0 {
            cmd.impulse = byte(self);
        }
        cmd.msec = byte(self);
        cmd
    }
}

/// `ent = (channel>>3)&1023`: a sound's entity bits.
const ENTITY_BITS: i32 = 1023;
/// `topcolor`'s place in a score's colours byte, shirt high.
const COLOR_SHIFT: u32 = 4;
/// `MAX_SCOREBOARDNAME - 1`, the characters of a player's name the client keeps.
const SCOREBOARD_NAME: usize = 15;
/// The colours byte's shirt and trousers bits.
const TOP_BITS: i32 = 0xf0;
/// See [`TOP_BITS`].
const BOTTOM_BITS: i32 = 0x0f;
/// The last colour a player's translation takes, `CL_NewTranslation`'s 13.
const MAX_PLAYER_COLOR: i32 = 13;
